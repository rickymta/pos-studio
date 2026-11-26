//! Thông tin cửa hàng, lưu trong `settings` khoá `store` (`{name, address, phone}`).

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

const STORE_KEY: &str = "store";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreInfo {
    pub store_id: String,
    pub name: String,
    pub address: String,
    pub phone: String,
}

/// Các trường `None` giữ nguyên giá trị cũ.
#[derive(Debug, Clone, Default)]
pub struct StoreInfoPatch {
    pub name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
}

/// Thông tin cửa hàng hiện tại; chuỗi rỗng nếu chưa có.
pub fn get_store_info(db: &Db) -> StoreInfo {
    let json: Option<String> = db
        .conn()
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [STORE_KEY],
            |r| r.get(0),
        )
        .ok();
    from_json(db.store_id().unwrap_or_default(), json.as_deref())
}

fn from_json(store_id: String, json: Option<&str>) -> StoreInfo {
    let v: serde_json::Value = json
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or(serde_json::Value::Null);
    let field = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    StoreInfo {
        store_id,
        name: field("name"),
        address: field("address"),
        phone: field("phone"),
    }
}

fn to_json(info: &StoreInfo) -> serde_json::Value {
    serde_json::json!({"name": info.name, "address": info.address, "phone": info.phone})
}

/// Ghi (thêm hoặc cập nhật) dòng `settings` khoá `store`. Dùng chung với setup.
pub(crate) fn write_store_info(ctx: &WriteCtx, info: &StoreInfo) -> Result<(), CoreError> {
    let s = ctx.stamp();
    let value = to_json(info).to_string();
    let updated = ctx.tx.execute(
        "UPDATE settings SET value_json = ?1, updated_at = ?2, row_version = ?3, \
         updated_by_device = ?4 WHERE key = ?5 AND deleted_at IS NULL",
        rusqlite::params![value, s.now, s.row_version, s.device_id, STORE_KEY],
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
                STORE_KEY,
                value
            ],
        )?;
    }
    Ok(())
}

/// Cập nhật thông tin cửa hàng; cần quyền `system.settings`, ghi audit `store.update`.
pub fn update_store_info(
    db: &mut Db,
    actor: &Actor,
    patch: StoreInfoPatch,
) -> Result<StoreInfo, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let before = get_store_info(db);
    let mut after = before.clone();
    if let Some(name) = patch.name {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::validation(
                "name",
                "tên cửa hàng không được để trống",
            ));
        }
        after.name = name;
    }
    if let Some(address) = patch.address {
        after.address = address.trim().to_string();
    }
    if let Some(phone) = patch.phone {
        after.phone = phone.trim().to_string();
    }
    db.write(actor, |ctx| {
        write_store_info(ctx, &after)?;
        audit::record(
            ctx,
            "store.update",
            "store",
            &ctx.store_id,
            Some(to_json(&before)),
            Some(to_json(&after)),
        )
    })?;
    Ok(after)
}
