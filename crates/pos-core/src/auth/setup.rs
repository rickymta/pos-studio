//! Khởi tạo cửa hàng lần đầu: store_id, 3 vai trò dựng sẵn, user chủ, thiết bị chính.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::params;
use sha2::{Digest, Sha256};

use super::{Actor, Permission, password};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::store::{StoreInfo, write_store_info};

const MIN_PASSWORD_LEN: usize = 8;

pub struct SetupInput {
    pub store_name: String,
    pub owner_username: String,
    pub owner_display_name: String,
    pub owner_password: String,
    pub device_name: String,
}

#[derive(Debug, Clone)]
pub struct SetupOutput {
    pub store_id: String,
    pub owner_user_id: String,
    pub device_id: String,
    /// Token thô, chỉ trả về một lần; DB chỉ lưu SHA-256.
    pub device_token: String,
}

/// Vai trò dựng sẵn: (tên, danh sách (quyền, giá trị)); `None` = mọi quyền.
type BuiltinRole = (&'static str, Option<&'static [(Permission, Option<i64>)]>);

const CASHIER: &[(Permission, Option<i64>)] = &[
    (Permission::ProductView, None),
    (Permission::SaleSell, None),
    (Permission::SaleDiscount, Some(10)),
    (Permission::SaleReturn, None),
    (Permission::PartnerView, None),
    (Permission::PartnerEdit, None),
    (Permission::CashShift, None),
];

const WAREHOUSE: &[(Permission, Option<i64>)] = &[
    (Permission::ProductView, None),
    (Permission::ProductEdit, None),
    (Permission::ProductViewCost, None),
    (Permission::PurchaseCreate, None),
    (Permission::PurchaseReturn, None),
    (Permission::StocktakeCount, None),
    (Permission::PartnerView, None),
    (Permission::PartnerEdit, None),
];

const ROLES: [BuiltinRole; 3] = [
    ("Chủ cửa hàng", None),
    ("Thu ngân", Some(CASHIER)),
    ("Thủ kho", Some(WAREHOUSE)),
];

pub fn is_setup_done(db: &Db) -> bool {
    db.store_id().is_some()
}

/// SHA-256 dạng hex thường (64 ký tự); dùng cho token thiết bị và phiên.
pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 32 byte ngẫu nhiên, mã hoá base64url không đệm.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("RNG hệ điều hành không khả dụng");
    URL_SAFE_NO_PAD.encode(bytes)
}

fn required(field: &str, value: &str) -> Result<String, CoreError> {
    let v = value.trim();
    if v.is_empty() {
        Err(CoreError::validation(field, "không được để trống"))
    } else {
        Ok(v.to_string())
    }
}

pub fn setup_store(db: &mut Db, input: SetupInput) -> Result<SetupOutput, CoreError> {
    if is_setup_done(db) {
        return Err(CoreError::SetupAlreadyDone);
    }
    let store_name = required("store_name", &input.store_name)?;
    let username = required("owner_username", &input.owner_username)?;
    let display_name = required("owner_display_name", &input.owner_display_name)?;
    let device_name = required("device_name", &input.device_name)?;
    if input.owner_password.chars().count() < MIN_PASSWORD_LEN {
        return Err(CoreError::validation(
            "owner_password",
            "mật khẩu phải có ít nhất 8 ký tự",
        ));
    }

    let store_id = new_id();
    let device_id = new_id();
    let owner_user_id = new_id();
    let device_token = new_token();
    let password_hash = password::hash(&input.owner_password);
    let token_hash = sha256_hex(&device_token);
    let actor = Actor::system(device_id.clone());

    db.write_setup(&store_id.clone(), &actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'store_id', ?6)",
            params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                serde_json::Value::String(ctx.store_id.clone()).to_string()
            ],
        )?;
        write_store_info(
            ctx,
            &StoreInfo {
                store_id: ctx.store_id.clone(),
                name: store_name,
                address: String::new(),
                phone: String::new(),
            },
        )?;

        let mut owner_role_id = String::new();
        for (name, perms) in ROLES {
            let role_id = new_id();
            insert_role(ctx, &role_id, name)?;
            match perms {
                None => {
                    owner_role_id = role_id.clone();
                    for p in Permission::ALL {
                        insert_role_permission(ctx, &role_id, *p, None)?;
                    }
                }
                Some(list) => {
                    for (p, v) in list {
                        insert_role_permission(ctx, &role_id, *p, *v)?;
                    }
                }
            }
        }

        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO users(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, username, display_name, password_hash, role_id, active) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1)",
            params![
                owner_user_id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                username,
                display_name,
                password_hash,
                owner_role_id
            ],
        )?;

        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO devices(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, name, kind, token_hash) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 'main', ?7)",
            params![
                device_id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                device_name,
                token_hash
            ],
        )?;
        Ok(())
    })?;

    Ok(SetupOutput {
        store_id,
        owner_user_id,
        device_id,
        device_token,
    })
}

fn insert_role(ctx: &WriteCtx, id: &str, name: &str) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO roles(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, name, is_builtin) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 1)",
        params![id, ctx.store_id, s.now, s.row_version, s.device_id, name],
    )?;
    Ok(())
}

fn insert_role_permission(
    ctx: &WriteCtx,
    role_id: &str,
    p: Permission,
    value: Option<i64>,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO role_permissions(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, role_id, permission, value) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            role_id,
            p.as_str(),
            value
        ],
    )?;
    Ok(())
}
