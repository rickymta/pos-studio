//! Nhật ký kiểm toán (`audit_log`).

use crate::db::WriteCtx;
use crate::error::CoreError;
use crate::ids::new_id;

/// Ghi một dòng audit trong transaction hiện tại; `user_id` lấy từ actor.
pub fn record(
    ctx: &WriteCtx,
    action: &str,
    entity_type: &str,
    entity_id: &str,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO audit_log(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, user_id, action, entity_type, entity_id, before_json, after_json) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        rusqlite::params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            ctx.actor.user_id,
            action,
            entity_type,
            entity_id,
            before.map(|v| v.to_string()),
            after.map(|v| v.to_string()),
        ],
    )?;
    Ok(())
}
