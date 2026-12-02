//! Nâng bản sao thành CSDL máy chính (V11) và xác thực chủ trên bản sao (máy chính đã chết nên
//! không hỏi được).
//!
//! Không dời file, không hỏi mạng: tầng API (`pos_api::promote`) dừng bản sao, kiểm máy chính cũ
//! còn sống, sao lưu bản sao rồi gọi [`promote`] và dời file vào thư mục dữ liệu.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit;
use crate::auth::roles::build_actor;
use crate::auth::{Actor, Permission, password};
use crate::db::Db;
use crate::error::CoreError;
use crate::integrity::{self, IntegrityReport, RepairReport};
use crate::store::{MainEpoch, main_epoch, set_main_epoch};

/// Bảng cục bộ bị xoá khi nâng (phiên, mã ghép nối, đếm sai, hiện diện, mã giữ chỗ, request đã
/// áp, máy dự phòng của máy chính cũ) và `replica_state` (từ đây không còn là bản sao).
const LOCAL_TABLES_CLEARED: [&str; 8] = [
    "sessions",
    "pairing_codes",
    "login_attempts",
    "device_presence",
    "doc_code_reservations",
    "applied_requests",
    "replica_peers",
    "replica_state",
];

/// Xác thực chủ cửa hàng trên `conn` (bản sao): người dùng chưa xoá, đang hoạt động, đúng mật
/// khẩu (argon2) → không thì `INVALID_CREDENTIALS`; vai trò phải có `system.backup` → không thì
/// `PERMISSION_DENIED`. Trả `user_id`. Chạy argon2 nên tầng API gọi trên luồng chặn.
pub fn verify_owner(
    conn: &Connection,
    username: &str,
    password: &str,
) -> Result<String, CoreError> {
    let user: Option<(String, String, String, bool)> = conn
        .query_row(
            "SELECT id, role_id, password_hash, active FROM users \
             WHERE username = ?1 COLLATE NOCASE AND deleted_at IS NULL",
            [username.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((user_id, role_id, hash, active)) = user else {
        // Cùng thời gian xử lý dù username không tồn tại.
        let _ = password::verify(password, &password::hash("khong-ai-dung-mat-khau-nay"));
        return Err(CoreError::InvalidCredentials);
    };
    if password.chars().count() > 256 || !password::verify(password, &hash) || !active {
        return Err(CoreError::InvalidCredentials);
    }
    let actor = build_actor(conn, &user_id, &role_id, "", None)?;
    actor.require(Permission::SystemBackup)?;
    Ok(user_id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromoteInput<'a> {
    /// Thiết bị máy dự phòng (quầy đã ghép nối, có dòng trong `devices` của bản sao).
    pub this_device_id: &'a str,
    /// Người nâng (`user_id` từ [`verify_owner`]).
    pub by_user: &'a str,
    /// Khoảng nhảy số chứng từ (V11: 100).
    pub seq_gap: i64,
}

/// Kết quả nâng.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PromoteReport {
    pub epoch: i64,
    pub generation: String,
    /// Máy chính cũ đã thành quầy và bị thu hồi.
    pub revoked_devices: Vec<String>,
    /// `(tiền tố, số cũ, số mới)` của dãy số đã nâng.
    pub sequences: Vec<(String, i64, i64)>,
    /// Kiểm tra toàn vẹn sau cùng (sau khi dựng lại số dư nếu có).
    pub integrity: IntegrityReport,
    /// Có khi số dư lệch sổ và đã được dựng lại.
    pub repaired: Option<RepairReport>,
}

#[derive(Debug, Deserialize)]
struct SavedIndex {
    name: String,
    sql: String,
}

fn inconsistent(reason: &str) -> CoreError {
    CoreError::validation("replica", &format!("bản sao không nhất quán: {reason}"))
}

/// Kiểm bản sao (có `replica_state`, có thiết bị `this_device_id`) rồi tạo lại chỉ mục UNIQUE đã
/// gỡ lúc cài ảnh chụp, trong một giao dịch (vi phạm → field `replica`, bản sao không đổi).
/// `replica_state` được xoá sau, cùng giao dịch nâng.
fn restore_unique_indexes(path: &Path, this_device_id: &str) -> Result<(), CoreError> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    let has_state: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'replica_state'",
        [],
        |r| r.get(0),
    )?;
    let saved: Option<String> = if has_state > 0 {
        conn.query_row(
            "SELECT unique_indexes_json FROM replica_state WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()?
    } else {
        None
    };
    let Some(saved) = saved else {
        return Err(CoreError::validation("replica", "không phải bản sao"));
    };
    let known: Option<String> = conn
        .query_row(
            "SELECT id FROM devices WHERE id = ?1 AND deleted_at IS NULL",
            [this_device_id],
            |r| r.get(0),
        )
        .optional()?;
    if known.is_none() {
        return Err(CoreError::validation(
            "device_id",
            "thiết bị này không có trong bản sao",
        ));
    }
    let tx = conn.transaction()?;
    recreate_indexes(&tx, &saved)?;
    tx.commit()?;
    conn.close().map_err(|(_, e)| CoreError::from(e))?;
    Ok(())
}

/// Tạo các chỉ mục trong danh sách đã lưu (`[{name, sql}]`) còn thiếu.
fn recreate_indexes(conn: &Connection, saved: &str) -> Result<(), CoreError> {
    let indexes: Vec<SavedIndex> = serde_json::from_str(saved)
        .map_err(|e| inconsistent(&format!("danh sách chỉ mục hỏng: {e}")))?;
    for ix in &indexes {
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [&ix.name],
            |r| r.get(0),
        )?;
        if exists == 0 {
            conn.execute_batch(&ix.sql)
                .map_err(|e| inconsistent(&format!("chỉ mục {}: {e}", ix.name)))?;
        }
    }
    Ok(())
}

/// CSDL đang mở là bản sao (bản sao lưu chụp từ bản sao, vd. `pre_promote`): tạo lại chỉ mục
/// UNIQUE đã gỡ lúc cài ảnh chụp và xoá `replica_state` / `replica_peers`, trên `conn` (người gọi
/// lo giao dịch). Trigger `change_log` do `Db::open` sinh lại. Trả `false` (không đổi gì) khi
/// không phải bản sao.
pub(crate) fn unreplica(conn: &Connection) -> Result<bool, CoreError> {
    let saved: Option<String> = conn
        .query_row(
            "SELECT unique_indexes_json FROM replica_state WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(saved) = saved else {
        return Ok(false);
    };
    recreate_indexes(conn, &saved)?;
    conn.execute_batch("DELETE FROM replica_state; DELETE FROM replica_peers;")?;
    Ok(true)
}

/// Nâng bản sao ở `replica_db` thành CSDL máy chính, tại chỗ:
/// 1. kiểm bản sao và thiết bị (field `replica` / `device_id`), tạo lại chỉ mục UNIQUE đã lưu
///    (lỗi → field `replica`); chưa đổi gì khác;
/// 2. `Db::open` (sinh lại trigger `change_log`, `foreign_keys = ON`);
/// 3. một `Db::write` của thiết bị này: xoá bảng cục bộ (cả `replica_state`), thiết bị này
///    thành `main`, các `main` khác thành quầy + thu hồi, kỷ nguyên +1, `settings.standby` xoá mềm, thế hệ mới, audit
///    `standby.promote`;
/// 4. dãy số chứng từ nhảy `seq_gap`, dựng lại FTS, kiểm toàn vẹn nhanh; số dư lệch → dựng lại
///    từ sổ.
///
/// Bước 3 là điểm không quay lại: lỗi ở bước 4 (hoặc khi dời file sau đó) thì gọi
/// [`resume_promote`] trên chính file này để làm tiếp.
pub fn promote(replica_db: &Path, input: PromoteInput) -> Result<PromoteReport, CoreError> {
    let (db, actor, epoch, revoked_devices) = commit(replica_db, &input)?;
    finish(db, &actor, epoch, revoked_devices, input.seq_gap)
}

/// Chỉ bước 1–3 của [`promote`] (giả lập nâng bị ngắt sau khi đã ghi, cho test).
#[doc(hidden)]
pub fn promote_commit_only(replica_db: &Path, input: PromoteInput) -> Result<(), CoreError> {
    let (mut db, ..) = commit(replica_db, &input)?;
    db.close()
}

/// CSDL đã nâng xong bước 3 của [`promote`] (không còn dòng `replica_state`, kỷ nguyên hiện tại
/// thuộc `this_device_id`) nhưng có thể chưa xong bước 4: lần nâng trước lỗi giữa chừng.
pub fn is_promoted_by(conn: &Connection, this_device_id: &str) -> Result<bool, CoreError> {
    let has_state: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'replica_state'",
        [],
        |r| r.get(0),
    )?;
    if has_state == 0 {
        return Ok(false);
    }
    let rows: i64 = conn.query_row("SELECT COUNT(*) FROM replica_state", [], |r| r.get(0))?;
    Ok(rows == 0 && main_epoch(conn).device_id.as_deref() == Some(this_device_id))
}

/// Làm tiếp bước 4 của [`promote`] trên CSDL đã qua bước 3 ([`is_promoted_by`]; không thì field
/// `replica`). Lặp lại được: dãy số chỉ nâng khi còn thấp hơn, FTS dựng lại từ đầu.
/// `revoked_devices` của báo cáo rỗng (đã thu hồi ở lần trước).
pub fn resume_promote(promoted_db: &Path, input: PromoteInput) -> Result<PromoteReport, CoreError> {
    let mut db = Db::open(promoted_db)?;
    if !is_promoted_by(db.conn(), input.this_device_id)? {
        db.close()?;
        return Err(CoreError::validation(
            "replica",
            "CSDL không phải bản sao đã nâng dở của thiết bị này",
        ));
    }
    let epoch = main_epoch(db.conn()).epoch;
    let mut actor = Actor::system(input.this_device_id.to_string());
    actor.user_id = Some(input.by_user.to_string());
    finish(db, &actor, epoch, Vec::new(), input.seq_gap)
}

/// Bước 1–3 của [`promote`]; trả CSDL đang mở.
fn commit(
    replica_db: &Path,
    input: &PromoteInput,
) -> Result<(Db, Actor, i64, Vec<String>), CoreError> {
    restore_unique_indexes(replica_db, input.this_device_id)?;
    let mut db = Db::open(replica_db)?;
    let this = input.this_device_id.to_string();
    let current = main_epoch(db.conn());
    let mut actor = Actor::system(this.clone());
    actor.user_id = Some(input.by_user.to_string());
    let (epoch, revoked_devices) = db.write(&actor, |ctx| {
        for t in LOCAL_TABLES_CLEARED {
            ctx.tx.execute(&format!("DELETE FROM \"{t}\""), [])?;
        }
        let revoked: Vec<String> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT id FROM devices WHERE kind = 'main' AND id <> ?1 AND deleted_at IS NULL \
                 ORDER BY id",
            )?;
            stmt.query_map([&this], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        for id in &revoked {
            let s = ctx.stamp();
            ctx.tx.execute(
                "UPDATE devices SET kind = 'counter', revoked_at = COALESCE(revoked_at, ?1), \
                 updated_at = ?1, row_version = ?2, updated_by_device = ?3 WHERE id = ?4",
                params![s.now, s.row_version, s.device_id, id],
            )?;
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE devices SET kind = 'main', revoked_at = NULL, updated_at = ?1, \
             row_version = ?2, updated_by_device = ?3 WHERE id = ?4",
            params![s.now, s.row_version, s.device_id, this],
        )?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE settings SET deleted_at = ?1, updated_at = ?1, row_version = ?2, \
             updated_by_device = ?3 WHERE key = 'standby' AND deleted_at IS NULL",
            params![s.now, s.row_version, s.device_id],
        )?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE db_identity SET generation = lower(hex(randomblob(16))), created_at = ?1 \
             WHERE id = 1",
            [&s.now],
        )?;
        let e = MainEpoch {
            epoch: current.epoch + 1,
            device_id: Some(this.clone()),
            since: Some(s.now.clone()),
        };
        set_main_epoch(ctx, &e)?;
        audit::record(
            ctx,
            "standby.promote",
            "device",
            &this,
            None,
            Some(json!({
                "main_epoch": e.epoch,
                "previous_epoch": current.epoch,
                "previous_main": current.device_id,
                "revoked_devices": revoked,
                "seq_gap": input.seq_gap,
            })),
        )?;
        Ok((e.epoch, revoked))
    })?;
    Ok((db, actor, epoch, revoked_devices))
}

/// Bước 4 của [`promote`], rồi đóng CSDL.
fn finish(
    mut db: Db,
    actor: &Actor,
    epoch: i64,
    revoked_devices: Vec<String>,
    seq_gap: i64,
) -> Result<PromoteReport, CoreError> {
    // Bảng cục bộ (không có `change_log`): dãy số và FTS.
    let sequences = {
        let tx = db.conn().unchecked_transaction()?;
        let seqs = integrity::rebuild_doc_sequences(&tx, seq_gap)?;
        integrity::rebuild_product_search(&tx)?;
        tx.commit()?;
        seqs
    };
    let generation = crate::db::generation(db.conn())?;
    let mut report = integrity::check(db.conn(), actor, true)?;
    let mut repaired = None;
    let balances_off = !report.stock.is_empty()
        || !report.customer_debt.is_empty()
        || !report.supplier_debt.is_empty();
    if balances_off {
        repaired = Some(integrity::repair(&mut db, actor)?);
        report = integrity::check(db.conn(), actor, true)?;
    }
    db.close()?;
    Ok(PromoteReport {
        epoch,
        generation,
        revoked_devices,
        sequences,
        integrity: report,
        repaired,
    })
}
