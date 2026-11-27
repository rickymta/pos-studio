//! Quản lý người dùng. Mọi hàm đều cần quyền `system.users`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::roles::{is_owner_role, require_owner, require_role_scope, role_info};
use super::session::{MAX_PASSWORD_LEN, revoke_user_sessions};
use super::setup::MIN_PASSWORD_LEN;
use super::{Actor, Permission, password};
use crate::audit;
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInfo {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role_id: String,
    pub role_name: String,
    pub active: bool,
    pub has_pin: bool,
}

#[derive(Debug, Clone)]
pub struct NewUser {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role_id: String,
    pub pin: Option<String>,
}

/// Hash argon2 của mật khẩu hoặc PIN đã qua kiểm tra định dạng. Chỉ tạo được bằng
/// [`hash_password`] / [`hash_pin`], nên bản `_hashed` không nhận nhầm chuỗi chưa băm.
#[derive(Debug, Clone)]
pub struct SecretHash(String);

/// Kiểm tra mật khẩu (8–128 ký tự) rồi băm. Chạy được ngoài khoá DB.
pub fn hash_password(plain: &str) -> Result<SecretHash, CoreError> {
    validate_password(plain)?;
    Ok(SecretHash(password::hash(plain)))
}

/// Kiểm tra PIN (4–6 chữ số) rồi băm. Chạy được ngoài khoá DB.
pub fn hash_pin(plain: &str) -> Result<SecretHash, CoreError> {
    validate_pin(plain)?;
    Ok(SecretHash(password::hash(plain)))
}

/// Như [`NewUser`] nhưng mật khẩu / PIN đã băm sẵn.
#[derive(Debug, Clone)]
pub struct NewUserHashed {
    pub username: String,
    pub display_name: String,
    pub password: SecretHash,
    pub role_id: String,
    pub pin: Option<SecretHash>,
}

/// Các trường `None` giữ nguyên giá trị cũ.
#[derive(Debug, Clone, Default)]
pub struct UserPatch {
    pub display_name: Option<String>,
    pub role_id: Option<String>,
    pub active: Option<bool>,
}

pub(crate) fn get_user_info(conn: &Connection, id: &str) -> Result<UserInfo, CoreError> {
    conn.query_row(
        "SELECT u.id, u.username, u.display_name, u.role_id, r.name, u.active, \
                u.pin_hash IS NOT NULL \
         FROM users u JOIN roles r ON r.id = u.role_id \
         WHERE u.id = ?1 AND u.deleted_at IS NULL",
        [id],
        |r| {
            Ok(UserInfo {
                id: r.get(0)?,
                username: r.get(1)?,
                display_name: r.get(2)?,
                role_id: r.get(3)?,
                role_name: r.get(4)?,
                active: r.get(5)?,
                has_pin: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or(CoreError::NotFound)
}

fn audit_json(u: &UserInfo) -> serde_json::Value {
    json!({
        "username": u.username,
        "display_name": u.display_name,
        "role_id": u.role_id,
        "active": u.active,
        "has_pin": u.has_pin,
    })
}

fn validate_username(username: &str) -> Result<(), CoreError> {
    let ok = (3..=32).contains(&username.len())
        && username
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.');
    if ok {
        Ok(())
    } else {
        Err(CoreError::validation(
            "username",
            "tên đăng nhập gồm 3–32 ký tự a-z, 0-9, dấu gạch dưới hoặc dấu chấm",
        ))
    }
}

fn validate_password(password: &str) -> Result<(), CoreError> {
    let len = password.chars().count();
    if len < MIN_PASSWORD_LEN {
        return Err(CoreError::validation(
            "password",
            "mật khẩu phải có ít nhất 8 ký tự",
        ));
    }
    if len > MAX_PASSWORD_LEN {
        return Err(CoreError::validation(
            "password",
            "mật khẩu tối đa 128 ký tự",
        ));
    }
    Ok(())
}

fn validate_pin(pin: &str) -> Result<(), CoreError> {
    if (4..=6).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(CoreError::validation("pin", "PIN phải gồm 4–6 chữ số"))
    }
}

fn validate_display_name(name: &str) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::validation(
            "display_name",
            "tên hiển thị không được để trống",
        ));
    }
    Ok(name.to_string())
}

/// Vai trò phải tồn tại (chưa xoá).
fn ensure_role(conn: &Connection, role_id: &str) -> Result<(), CoreError> {
    match role_info(conn, role_id) {
        Ok(_) => Ok(()),
        Err(CoreError::NotFound) => Err(CoreError::validation("role_id", "vai trò không tồn tại")),
        Err(e) => Err(e),
    }
}

pub fn list_users(db: &Db, actor: &Actor) -> Result<Vec<UserInfo>, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let ids: Vec<String> = {
        let mut stmt = db.conn().prepare(
            "SELECT id FROM users WHERE deleted_at IS NULL ORDER BY created_at, username",
        )?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    ids.iter().map(|id| get_user_info(db.conn(), id)).collect()
}

pub fn create_user(db: &mut Db, actor: &Actor, new: NewUser) -> Result<UserInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    validate_username(&new.username)?;
    validate_display_name(&new.display_name)?;
    validate_password(&new.password)?;
    if let Some(pin) = &new.pin {
        validate_pin(pin)?;
    }
    let hashed = NewUserHashed {
        password: hash_password(&new.password)?,
        pin: new.pin.as_deref().map(hash_pin).transpose()?,
        username: new.username,
        display_name: new.display_name,
        role_id: new.role_id,
    };
    create_user_hashed(db, actor, hashed)
}

/// Tạo user với mật khẩu / PIN đã băm (băm bằng [`hash_password`] / [`hash_pin`] ngoài khoá DB).
pub fn create_user_hashed(
    db: &mut Db,
    actor: &Actor,
    new: NewUserHashed,
) -> Result<UserInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    validate_username(&new.username)?;
    let display_name = validate_display_name(&new.display_name)?;
    let password_hash = new.password.0;
    let pin_hash = new.pin.map(|h| h.0);
    let id = new_id();
    db.write(actor, |ctx| {
        ensure_role(ctx.tx, &new.role_id)?;
        if is_owner_role(ctx.tx, &new.role_id)? {
            require_owner(ctx.tx, ctx.actor)?;
        }
        require_role_scope(ctx.tx, ctx.actor, &new.role_id)?;
        let taken: i64 = ctx.tx.query_row(
            "SELECT COUNT(*) FROM users WHERE username = ?1 COLLATE NOCASE AND deleted_at IS NULL",
            [&new.username],
            |r| r.get(0),
        )?;
        if taken > 0 {
            return Err(CoreError::validation(
                "username",
                "tên đăng nhập đã tồn tại",
            ));
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO users(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, username, display_name, password_hash, pin_hash, role_id, active) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                new.username,
                display_name,
                password_hash,
                pin_hash,
                new.role_id
            ],
        )?;
        let after = get_user_info(ctx.tx, &id)?;
        audit::record(
            ctx,
            "user.create",
            "user",
            &id,
            None,
            Some(audit_json(&after)),
        )
    })?;
    get_user_info(db.conn(), &id)
}

/// Số chủ cửa hàng đang hoạt động.
fn active_owner_count(conn: &Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM users u JOIN roles r ON r.id = u.role_id \
         WHERE u.active = 1 AND u.deleted_at IS NULL AND r.deleted_at IS NULL \
           AND r.code = ?1",
        [super::roles::OWNER_ROLE_CODE],
        |r| r.get(0),
    )?)
}

/// Khoá user hoặc đổi vai trò sẽ huỷ mọi phiên của user đó. Không được khoá hoặc hạ vai trò
/// của chủ cửa hàng hoạt động cuối cùng (`LAST_OWNER`).
pub fn update_user(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    patch: UserPatch,
) -> Result<UserInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let display_name = match &patch.display_name {
        Some(n) => Some(validate_display_name(n)?),
        None => None,
    };
    db.write(actor, |ctx| {
        let before = get_user_info(ctx.tx, id)?;
        let role_id = patch
            .role_id
            .clone()
            .unwrap_or_else(|| before.role_id.clone());
        let active = patch.active.unwrap_or(before.active);
        if role_id != before.role_id {
            ensure_role(ctx.tx, &role_id)?;
        }
        let was_owner = is_owner_role(ctx.tx, &before.role_id)?;
        let becomes_owner = is_owner_role(ctx.tx, &role_id)?;
        if was_owner || becomes_owner {
            require_owner(ctx.tx, ctx.actor)?;
        }
        require_role_scope(ctx.tx, ctx.actor, &before.role_id)?;
        if role_id != before.role_id {
            require_role_scope(ctx.tx, ctx.actor, &role_id)?;
        }
        let was_active_owner = before.active && was_owner;
        let stays_active_owner = active && becomes_owner;
        if was_active_owner && !stays_active_owner && active_owner_count(ctx.tx)? <= 1 {
            return Err(CoreError::LastOwner);
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE users SET display_name = ?1, role_id = ?2, active = ?3, updated_at = ?4, \
             row_version = ?5, updated_by_device = ?6 WHERE id = ?7",
            params![
                display_name.as_deref().unwrap_or(&before.display_name),
                role_id,
                active,
                s.now,
                s.row_version,
                s.device_id,
                id
            ],
        )?;
        if role_id != before.role_id || (before.active && !active) {
            revoke_user_sessions(ctx.tx, id)?;
        }
        let after = get_user_info(ctx.tx, id)?;
        audit::record(
            ctx,
            "user.update",
            "user",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    get_user_info(db.conn(), id)
}

/// Đặt lại mật khẩu; huỷ mọi phiên đang đăng nhập của user đó.
pub fn set_password(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    new_password: &str,
) -> Result<(), CoreError> {
    actor.require(Permission::SystemUsers)?;
    let hash = hash_password(new_password)?;
    set_password_hashed(db, actor, id, hash)
}

/// Như [`set_password`] với mật khẩu đã băm bằng [`hash_password`].
pub fn set_password_hashed(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    hash: SecretHash,
) -> Result<(), CoreError> {
    actor.require(Permission::SystemUsers)?;
    let hash = hash.0;
    db.write(actor, |ctx| {
        let target = get_user_info(ctx.tx, id)?;
        if is_owner_role(ctx.tx, &target.role_id)? {
            require_owner(ctx.tx, ctx.actor)?;
        }
        require_role_scope(ctx.tx, ctx.actor, &target.role_id)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE users SET password_hash = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE id = ?5",
            params![hash, s.now, s.row_version, s.device_id, id],
        )?;
        revoke_user_sessions(ctx.tx, id)?;
        audit::record(ctx, "user.password", "user", id, None, None)
    })
}

/// Đặt hoặc xoá (`None`) PIN; huỷ mọi phiên đang đăng nhập của user đó.
pub fn set_pin(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    pin: Option<String>,
) -> Result<UserInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let hash = pin.as_deref().map(hash_pin).transpose()?;
    set_pin_hashed(db, actor, id, hash)
}

/// Như [`set_pin`] với PIN đã băm bằng [`hash_pin`] (`None` = xoá PIN).
pub fn set_pin_hashed(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    pin: Option<SecretHash>,
) -> Result<UserInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let hash = pin.map(|h| h.0);
    db.write(actor, |ctx| {
        let before = get_user_info(ctx.tx, id)?;
        if is_owner_role(ctx.tx, &before.role_id)? {
            require_owner(ctx.tx, ctx.actor)?;
        }
        require_role_scope(ctx.tx, ctx.actor, &before.role_id)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE users SET pin_hash = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE id = ?5",
            params![hash, s.now, s.row_version, s.device_id, id],
        )?;
        revoke_user_sessions(ctx.tx, id)?;
        let after = get_user_info(ctx.tx, id)?;
        audit::record(
            ctx,
            "user.update",
            "user",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    get_user_info(db.conn(), id)
}

/// Thông tin một người dùng theo id (không kiểm quyền; dùng cho `GET /auth/me`).
pub fn get_user(db: &Db, id: &str) -> Result<UserInfo, CoreError> {
    get_user_info(db.conn(), id)
}
