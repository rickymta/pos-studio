//! Khôi phục bản sao lưu (spec 11.1, V5): chuẩn bị CSDL từ gói (kiểm cửa hàng, phiên bản) và
//! chỉnh CSDL đã khôi phục cho máy đang chạy (xoá phiên, thế hệ mới, kỷ nguyên, máy chính).
//!
//! Không đổi file đang dùng: tầng API (`pos_api::restore`) lo bảo trì, đóng kết nối, đổi tên
//! file, mở lại.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::archive::{Manifest, extract_db, open_read, read_manifest};
use crate::audit;
use crate::auth::Actor;
use crate::db::{Db, supported_schema_version};
use crate::error::CoreError;
use crate::store::{MainEpoch, main_epoch, set_main_epoch};

/// Thiết bị máy chính đang chạy (đọc từ CSDL hiện tại), để giữ vai trò máy chính và token của
/// nó trong CSDL đã khôi phục.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainDevice {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    pub created_at: String,
}

/// Danh tính của CSDL hiện tại (trước khi khôi phục).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CurrentIdentity {
    /// `None` = chưa thiết lập.
    pub store_id: Option<String>,
    pub main_epoch: i64,
    /// Thiết bị máy chính đang chạy; `None` khi chưa thiết lập.
    pub main_device: Option<MainDevice>,
}

/// CSDL đã giải nén và kiểm, chờ thay vào chỗ `pos.db`.
#[derive(Debug, Clone)]
pub struct PreparedRestore {
    pub db_path: PathBuf,
    pub manifest: Manifest,
}

fn read_store_id(conn: &Connection) -> Result<Option<String>, CoreError> {
    let has_settings: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
        [],
        |r| r.get(0),
    )?;
    if has_settings == 0 {
        return Ok(None);
    }
    let json: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = 'store_id' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.map(|j| j.trim().trim_matches('"').to_string()))
}

/// Danh tính của CSDL đang mở. `this_device` = thiết bị máy chính đang chạy (thiết bị của người
/// khôi phục); `None` thì lấy thiết bị máy chính theo kỷ nguyên hiện tại.
pub fn current_identity(
    conn: &Connection,
    this_device: Option<&str>,
) -> Result<CurrentIdentity, CoreError> {
    let Some(store_id) = read_store_id(conn)? else {
        return Ok(CurrentIdentity::default());
    };
    let epoch = main_epoch(conn);
    let device_id = this_device.map(str::to_string).or(epoch.device_id);
    let main_device = match device_id {
        Some(id) => conn
            .query_row(
                "SELECT id, name, token_hash, created_at FROM devices \
                 WHERE id = ?1 AND kind = 'main' AND deleted_at IS NULL",
                [&id],
                |r| {
                    Ok(MainDevice {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        token_hash: r.get(2)?,
                        created_at: r.get(3)?,
                    })
                },
            )
            .optional()?,
        None => None,
    };
    Ok(CurrentIdentity {
        store_id: Some(store_id),
        main_epoch: epoch.epoch,
        main_device,
    })
}

/// Như [`current_identity`] nhưng đọc thẳng file CSDL (server chưa chạy, `pos-server
/// --restore`), không chạy migration. File không có → chưa thiết lập.
pub fn current_identity_from_file(db_path: &Path) -> Result<CurrentIdentity, CoreError> {
    if !db_path.is_file() {
        return Ok(CurrentIdentity::default());
    }
    let conn = open_read(db_path)?;
    current_identity(&conn, None)
}

fn wrong_file(reason: &str) -> CoreError {
    CoreError::validation("file", reason)
}

/// Giải nén CSDL của gói vào `work_dir/pos.db` và kiểm: phiên bản CSDL không mới hơn ứng dụng
/// (`SCHEMA_TOO_NEW`), gói có cửa hàng, cùng cửa hàng với CSDL hiện tại khi đã thiết lập
/// (field `file`), SHA-256 / `quick_check` (field `file`, xem [`extract_db`]). Không đụng
/// CSDL hiện tại.
pub fn prepare_restore(
    archive: &Path,
    work_dir: &Path,
    current: &CurrentIdentity,
) -> Result<PreparedRestore, CoreError> {
    let manifest = read_manifest(archive)?;
    let supported = supported_schema_version();
    if manifest.schema_version > supported {
        return Err(CoreError::SchemaTooNew {
            found: manifest.schema_version,
            supported,
        });
    }
    fs::create_dir_all(work_dir)
        .map_err(|e| CoreError::Database(format!("không tạo được thư mục tạm: {e}")))?;
    let db_path = work_dir.join("pos.db");
    for p in [
        db_path.clone(),
        work_dir.join("pos.db-wal"),
        work_dir.join("pos.db-shm"),
    ] {
        if p.exists() {
            fs::remove_file(&p)
                .map_err(|e| CoreError::Database(format!("không xoá được file tạm: {e}")))?;
        }
    }
    let manifest = extract_db(archive, &db_path)?;
    // Cửa hàng đọc từ chính CSDL (manifest không nằm trong SHA-256).
    let checked = (|| {
        let conn = open_read(&db_path)?;
        let store = read_store_id(&conn)?;
        drop(conn);
        let Some(store) = store else {
            return Err(wrong_file(
                "bản sao lưu chưa có cửa hàng (chụp trước khi thiết lập)",
            ));
        };
        if let Some(current) = &current.store_id
            && current != &store
        {
            return Err(wrong_file("bản sao lưu của cửa hàng khác"));
        }
        Ok(())
    })();
    if let Err(e) = checked {
        let _ = fs::remove_file(&db_path);
        return Err(e);
    }
    Ok(PreparedRestore { db_path, manifest })
}

/// Chỉnh CSDL vừa khôi phục (đã `Db::open`, đã migrate) cho máy đang chạy, trong một giao dịch:
/// - xoá `sessions`, `pairing_codes`, `login_attempts`, `device_presence` (mọi người đăng nhập
///   lại, kể cả phiên cũ trong bản);
/// - thế hệ CSDL mới (máy dự phòng biết phải chụp lại);
/// - kỷ nguyên = max(kỷ nguyên trong bản, `epoch_floor`), `+1` khi `bump_epoch` (máy mới thay
///   máy cũ);
/// - `this_main` (máy chính đang chạy): dòng của nó thành `main` với token hiện tại (thêm dòng
///   nếu bản chưa có), các dòng `main` khác thành `counter` + thu hồi; `None` (khôi phục lúc
///   chưa thiết lập) giữ nguyên máy chính của bản;
/// - audit `backup.restore` (người khôi phục, file, kind, `created_at` của bản).
pub fn finalize_restored(
    db: &mut Db,
    this_main: Option<&MainDevice>,
    epoch_floor: i64,
    bump_epoch: bool,
    by_user: Option<&str>,
    source: &str,
    manifest: &Manifest,
) -> Result<MainEpoch, CoreError> {
    if db.store_id().is_none() {
        return Err(wrong_file("bản sao lưu chưa có cửa hàng"));
    }
    let backup_epoch = main_epoch(db.conn());
    let mut epoch = backup_epoch.epoch.max(epoch_floor);
    if bump_epoch {
        epoch += 1;
    }
    let main_id = this_main
        .map(|d| d.id.clone())
        .or_else(|| backup_epoch.device_id.clone());
    let mut actor = Actor::system(main_id.clone().unwrap_or_else(|| "restore".into()));
    actor.user_id = by_user.map(str::to_string);
    let source = source.to_string();
    let manifest = manifest.clone();
    let this_main = this_main.cloned();
    db.write(&actor, move |ctx| {
        ctx.tx.execute_batch(
            "DELETE FROM sessions; DELETE FROM pairing_codes; DELETE FROM login_attempts; \
             DELETE FROM device_presence;",
        )?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE db_identity SET generation = lower(hex(randomblob(16))), created_at = ?1 \
             WHERE id = 1",
            [&s.now],
        )?;
        if let Some(d) = &this_main {
            let s = ctx.stamp();
            // Máy chính khác (máy cũ) trong bản: thành quầy và bị thu hồi.
            ctx.tx.execute(
                "UPDATE devices SET kind = 'counter', revoked_at = COALESCE(revoked_at, ?1), \
                 updated_at = ?1, row_version = ?2, updated_by_device = ?3 \
                 WHERE kind = 'main' AND id <> ?4 AND deleted_at IS NULL",
                params![s.now, s.row_version, s.device_id, d.id],
            )?;
            let s = ctx.stamp();
            let updated = ctx.tx.execute(
                "UPDATE devices SET kind = 'main', revoked_at = NULL, deleted_at = NULL, \
                 token_hash = ?1, updated_at = ?2, row_version = ?3, updated_by_device = ?4 \
                 WHERE id = ?5",
                params![d.token_hash, s.now, s.row_version, s.device_id, d.id],
            )?;
            if updated == 0 {
                ctx.tx.execute(
                    "INSERT INTO devices(id, store_id, created_at, updated_at, row_version, \
                     updated_by_device, name, kind, token_hash, paired_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'main', ?8, ?4)",
                    params![
                        d.id,
                        ctx.store_id,
                        d.created_at,
                        s.now,
                        s.row_version,
                        s.device_id,
                        d.name,
                        d.token_hash
                    ],
                )?;
            }
        }
        let s = ctx.stamp();
        let e = MainEpoch {
            epoch,
            device_id: main_id,
            since: Some(s.now.clone()),
        };
        set_main_epoch(ctx, &e)?;
        audit::record(
            ctx,
            "backup.restore",
            "backup",
            &source,
            None,
            Some(json!({
                "file": source,
                "kind": manifest.kind.as_str(),
                "created_at": manifest.created_at,
                "schema_version": manifest.schema_version,
                "main_epoch": epoch,
            })),
        )?;
        Ok(e)
    })
}
