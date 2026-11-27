//! Cài đặt kho, lưu ở `settings` khoá `inventory`.

use rusqlite::Connection;
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

const KEY: &str = "inventory";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InventorySettings {
    /// Số ngày cảnh báo trước hạn dùng, `1..=365`, mặc định 30.
    pub expiry_warning_days: i64,
    /// Chặn bán hàng hết hạn (M3 dùng), mặc định bật.
    pub block_expired_sale: bool,
}

impl Default for InventorySettings {
    fn default() -> Self {
        InventorySettings {
            expiry_warning_days: 30,
            block_expired_sale: true,
        }
    }
}

fn to_json(s: &InventorySettings) -> serde_json::Value {
    json!({
        "expiry_warning_days": s.expiry_warning_days,
        "block_expired_sale": s.block_expired_sale,
    })
}

/// Cài đặt hiện tại; trường thiếu hoặc sai kiểu lấy giá trị mặc định.
pub fn get(db: &Db) -> InventorySettings {
    get_conn(db.conn())
}

/// Như [`get`] trên một kết nối (dùng được trong transaction).
pub(crate) fn get_conn(conn: &Connection) -> InventorySettings {
    let json: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [KEY],
            |r| r.get(0),
        )
        .ok();
    let v: serde_json::Value = json
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or(serde_json::Value::Null);
    let d = InventorySettings::default();
    InventorySettings {
        expiry_warning_days: v
            .get("expiry_warning_days")
            .and_then(|x| x.as_i64())
            .filter(|n| (1..=365).contains(n))
            .unwrap_or(d.expiry_warning_days),
        block_expired_sale: v
            .get("block_expired_sale")
            .and_then(|x| x.as_bool())
            .unwrap_or(d.block_expired_sale),
    }
}

/// Cập nhật cài đặt kho; cần `system.settings`, ghi audit `settings.inventory`.
pub fn update(
    db: &mut Db,
    actor: &Actor,
    new: InventorySettings,
) -> Result<InventorySettings, CoreError> {
    actor.require(Permission::SystemSettings)?;
    if !(1..=365).contains(&new.expiry_warning_days) {
        return Err(CoreError::validation(
            "expiry_warning_days",
            "phải từ 1 đến 365 ngày",
        ));
    }
    let before = get(db);
    db.write(actor, |ctx| {
        let s = ctx.stamp();
        let value = to_json(&new).to_string();
        let updated = ctx.tx.execute(
            "UPDATE settings SET value_json = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE key = ?5 AND deleted_at IS NULL",
            rusqlite::params![value, s.now, s.row_version, s.device_id, KEY],
        )?;
        if updated == 0 {
            ctx.tx.execute(
                "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    new_id(),
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    KEY,
                    value
                ],
            )?;
        }
        audit::record(
            ctx,
            "settings.inventory",
            "settings",
            KEY,
            Some(to_json(&before)),
            Some(to_json(&new)),
        )
    })?;
    Ok(new)
}
