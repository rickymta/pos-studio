//! Chỉ định máy dự phòng (V9): cài đặt **đồng bộ** `settings.standby = {device_id, since}` —
//! một máy, là quầy phụ desktop (`kind = 'counter'`) chưa thu hồi. Đổi khoá này làm mọi client
//! nhận `settings.changed` id `standby`.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::now_utc;
use crate::store::{read_setting_conn, write_setting};

/// Khoá `settings` của máy dự phòng.
pub const STANDBY_KEY: &str = "standby";

/// Giá trị `settings.standby`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandbySetting {
    pub device_id: String,
    /// Lúc chỉ định (UTC ISO-8601).
    pub since: String,
}

/// Máy dự phòng đang được chỉ định (`None` khi chưa có / giá trị hỏng).
pub fn get(conn: &Connection) -> Option<StandbySetting> {
    read_setting_conn(conn, STANDBY_KEY).and_then(|v| serde_json::from_value(v).ok())
}

/// Thiết bị đủ điều kiện làm máy dự phòng: tồn tại, chưa xoá, `counter`, chưa thu hồi.
fn eligible(conn: &Connection, device_id: &str) -> Result<bool, CoreError> {
    let ok: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM devices WHERE id = ?1 AND deleted_at IS NULL AND kind = 'counter' \
             AND revoked_at IS NULL",
            [device_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(ok.is_some())
}

/// `device_id` là máy dự phòng được chỉ định **và** vẫn đủ điều kiện (quầy phụ chưa thu hồi).
pub fn is_standby(conn: &Connection, device_id: &str) -> Result<bool, CoreError> {
    match get(conn) {
        Some(s) if s.device_id == device_id => eligible(conn, device_id),
        _ => Ok(false),
    }
}

/// Chỉ định `device_id` làm máy dự phòng (cần `system.backup`). Chỉ quầy phụ desktop chưa thu
/// hồi (lỗi field `device_id`). Chỉ định lại đúng máy đang là dự phòng giữ nguyên `since`.
/// Audit `standby.designate`.
pub fn designate(db: &mut Db, actor: &Actor, device_id: &str) -> Result<StandbySetting, CoreError> {
    actor.require(Permission::SystemBackup)?;
    let device_id = device_id.trim();
    if device_id.is_empty() || !eligible(db.conn(), device_id)? {
        return Err(CoreError::validation(
            "device_id",
            "máy dự phòng phải là quầy phụ desktop đã ghép nối, chưa thu hồi",
        ));
    }
    let before = get(db.conn());
    if let Some(b) = &before
        && b.device_id == device_id
    {
        return Ok(b.clone());
    }
    let after = StandbySetting {
        device_id: device_id.to_string(),
        since: now_utc(),
    };
    let value = json!(after);
    db.write(actor, |ctx| {
        write_setting(ctx, STANDBY_KEY, &value)?;
        audit::record(
            ctx,
            "standby.designate",
            "settings",
            STANDBY_KEY,
            before.as_ref().map(|b| json!(b)),
            Some(value.clone()),
        )
    })?;
    Ok(after)
}

/// Bỏ chỉ định máy dự phòng (xoá mềm `settings.standby`, cần `system.backup`). Trả máy vừa bỏ
/// (`None` khi chưa có). Audit `standby.clear`.
pub fn clear(db: &mut Db, actor: &Actor) -> Result<Option<StandbySetting>, CoreError> {
    actor.require(Permission::SystemBackup)?;
    let exists: Option<String> = db
        .conn()
        .query_row(
            "SELECT id FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [STANDBY_KEY],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Ok(None);
    }
    let before = get(db.conn());
    db.write(actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE settings SET deleted_at = ?1, updated_at = ?1, row_version = ?2, \
             updated_by_device = ?3 WHERE key = ?4 AND deleted_at IS NULL",
            rusqlite::params![s.now, s.row_version, s.device_id, STANDBY_KEY],
        )?;
        audit::record(
            ctx,
            "standby.clear",
            "settings",
            STANDBY_KEY,
            before.as_ref().map(|b| json!(b)),
            None,
        )
    })?;
    Ok(before)
}
