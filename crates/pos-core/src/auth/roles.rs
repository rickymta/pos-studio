//! Vai trò và quyền của vai trò.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::session::revoke_role_sessions;
use super::{Actor, DeviceKind, Permission, mobile_denied};
use crate::audit;
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

/// Mã (`roles.code`) của vai trò chủ cửa hàng dựng sẵn (xem `setup.rs`); vai trò này bị khoá.
pub(crate) const OWNER_ROLE_CODE: &str = "owner";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionGrant {
    pub permission: Permission,
    /// Chỉ dùng cho `sale.discount`: mức giảm giá tối đa (%); các quyền khác là `None`.
    pub value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleInfo {
    pub id: String,
    pub name: String,
    pub is_builtin: bool,
    /// Mã vai trò dựng sẵn (`owner`, `cashier`, `warehouse`); vai trò tự tạo là `None`.
    pub code: Option<String>,
    pub permissions: Vec<PermissionGrant>,
}

fn grants_json(grants: &[PermissionGrant]) -> serde_json::Value {
    grants
        .iter()
        .map(|g| json!({"permission": g.permission.as_str(), "value": g.value}))
        .collect()
}

/// Quyền đang hiệu lực của một vai trò, sắp theo khoá quyền.
pub(crate) fn load_grants(
    conn: &Connection,
    role_id: &str,
) -> Result<Vec<PermissionGrant>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT permission, value FROM role_permissions \
         WHERE role_id = ?1 AND deleted_at IS NULL ORDER BY permission",
    )?;
    let rows: Vec<(String, Option<i64>)> = stmt
        .query_map([role_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(key, value)| {
            Ok(PermissionGrant {
                permission: key.parse()?,
                value,
            })
        })
        .collect()
}

pub(crate) fn role_info(conn: &Connection, id: &str) -> Result<RoleInfo, CoreError> {
    let (name, builtin, code): (String, bool, Option<String>) = conn
        .query_row(
            "SELECT name, is_builtin, code FROM roles WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    Ok(RoleInfo {
        id: id.to_string(),
        name,
        is_builtin: builtin,
        code,
        permissions: load_grants(conn, id)?,
    })
}

/// `true` nếu `role_id` là vai trò chủ cửa hàng dựng sẵn.
pub(crate) fn is_owner_role(conn: &Connection, role_id: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM roles WHERE id = ?1 AND code = ?2 AND deleted_at IS NULL",
        params![role_id, OWNER_ROLE_CODE],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

fn deny_users() -> CoreError {
    CoreError::PermissionDenied {
        permission: Permission::SystemUsers.as_str().to_string(),
    }
}

/// `true` nếu actor là chủ cửa hàng đang hoạt động. Actor không gắn user (system) coi như chủ.
pub(crate) fn actor_is_owner(conn: &Connection, actor: &Actor) -> Result<bool, CoreError> {
    let Some(user_id) = &actor.user_id else {
        return Ok(true);
    };
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM users u JOIN roles r ON r.id = u.role_id \
         WHERE u.id = ?1 AND u.active = 1 AND u.deleted_at IS NULL \
           AND r.code = ?2 AND r.deleted_at IS NULL",
        params![user_id, OWNER_ROLE_CODE],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Chỉ chủ cửa hàng được làm thao tác này, nếu không trả `PERMISSION_DENIED` (`system.users`).
pub(crate) fn require_owner(conn: &Connection, actor: &Actor) -> Result<(), CoreError> {
    if actor_is_owner(conn, actor)? {
        Ok(())
    } else {
        Err(deny_users())
    }
}

/// Người không phải chủ chỉ được cấp quyền mà chính họ có, và mức giảm giá không vượt mức của họ.
fn require_grant_scope(
    conn: &Connection,
    actor: &Actor,
    grants: &[PermissionGrant],
) -> Result<(), CoreError> {
    if actor_is_owner(conn, actor)? {
        return Ok(());
    }
    for g in grants {
        if !actor.permissions.contains(&g.permission) {
            return Err(deny_users());
        }
        if g.permission == Permission::SaleDiscount
            && let Some(cap) = actor.discount_max_pct
            && g.value.is_none_or(|v| v > i64::from(cap))
        {
            return Err(deny_users());
        }
    }
    Ok(())
}

/// Gán vai trò cho user (kể cả cho chính mình): người không phải chủ chỉ được gán vai trò
/// có tập quyền nằm trong quyền của họ.
pub(crate) fn require_role_scope(
    conn: &Connection,
    actor: &Actor,
    role_id: &str,
) -> Result<(), CoreError> {
    require_grant_scope(conn, actor, &load_grants(conn, role_id)?)
}

/// Dựng `Actor` từ vai trò của user (dùng chung cho `authenticate` và `testing::actor_for`).
/// Chủ cửa hàng có mức giảm giá tối đa 100%; vai trò khác lấy từ `value` của quyền
/// `sale.discount`, và là 0% khi không có quyền đó hoặc `value` NULL (dữ liệu cũ). Vì vậy
/// actor của user luôn có `discount_max_pct = Some(_)`. Thiết bị `mobile` bị gỡ các quyền
/// [`mobile_denied`] (V18).
pub(crate) fn build_actor(
    conn: &Connection,
    user_id: &str,
    role_id: &str,
    device_id: &str,
    device_kind: Option<DeviceKind>,
) -> Result<Actor, CoreError> {
    let grants = load_grants(conn, role_id)?;
    let discount_max_pct = if is_owner_role(conn, role_id)? {
        100
    } else {
        grants
            .iter()
            .find(|g| g.permission == Permission::SaleDiscount)
            .and_then(|g| g.value)
            .map_or(0, |v| v.clamp(0, 100) as u8)
    };
    Ok(Actor {
        user_id: Some(user_id.to_string()),
        device_id: device_id.to_string(),
        // Điện thoại (V18): gỡ bán / ca / báo cáo / hệ thống / công nợ dù vai trò có.
        permissions: grants
            .iter()
            .map(|g| g.permission)
            .filter(|p| device_kind != Some(DeviceKind::Mobile) || !mobile_denied(*p))
            .collect(),
        device_kind,
        discount_max_pct: Some(discount_max_pct),
    })
}

fn validate_name(name: &str) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::validation(
            "name",
            "tên vai trò không được để trống",
        ));
    }
    Ok(name.to_string())
}

fn name_taken(conn: &Connection, name: &str, except_id: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM roles WHERE name = ?1 COLLATE NOCASE AND id <> ?2 \
         AND deleted_at IS NULL",
        params![name, except_id],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

fn validate_grants(grants: &[PermissionGrant]) -> Result<(), CoreError> {
    let mut seen = HashSet::new();
    for g in grants {
        if !seen.insert(g.permission) {
            return Err(CoreError::validation("permissions", "quyền bị lặp"));
        }
        match (g.permission, g.value) {
            (Permission::SaleDiscount, None) => {
                return Err(CoreError::validation(
                    "permissions",
                    "quyền giảm giá phải kèm mức tối đa từ 0 đến 100%",
                ));
            }
            (_, None) => {}
            (Permission::SaleDiscount, Some(v)) if (0..=100).contains(&v) => {}
            (Permission::SaleDiscount, Some(_)) => {
                return Err(CoreError::validation(
                    "permissions",
                    "mức giảm giá phải từ 0 đến 100%",
                ));
            }
            (_, Some(_)) => {
                return Err(CoreError::validation(
                    "permissions",
                    "quyền này không có giá trị đi kèm",
                ));
            }
        }
    }
    Ok(())
}

fn insert_grant(ctx: &WriteCtx, role_id: &str, g: &PermissionGrant) -> Result<(), CoreError> {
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
            g.permission.as_str(),
            g.value
        ],
    )?;
    Ok(())
}

/// Đưa quyền của vai trò về đúng `grants`: thêm mới, đổi giá trị, xoá mềm phần thừa.
fn sync_grants(ctx: &WriteCtx, role_id: &str, grants: &[PermissionGrant]) -> Result<(), CoreError> {
    let existing: HashMap<String, (String, Option<i64>)> = {
        let mut stmt = ctx.tx.prepare(
            "SELECT permission, id, value FROM role_permissions \
             WHERE role_id = ?1 AND deleted_at IS NULL",
        )?;
        stmt.query_map([role_id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<Result<_, _>>()?
    };
    for g in grants {
        match existing.get(g.permission.as_str()) {
            None => insert_grant(ctx, role_id, g)?,
            Some((_, value)) if *value == g.value => {}
            Some((id, _)) => {
                let s = ctx.stamp();
                ctx.tx.execute(
                    "UPDATE role_permissions SET value = ?1, updated_at = ?2, row_version = ?3, \
                     updated_by_device = ?4 WHERE id = ?5",
                    params![g.value, s.now, s.row_version, s.device_id, id],
                )?;
            }
        }
    }
    let wanted: HashSet<&str> = grants.iter().map(|g| g.permission.as_str()).collect();
    for (key, (id, _)) in &existing {
        if !wanted.contains(key.as_str()) {
            soft_delete(ctx, "role_permissions", id)?;
        }
    }
    Ok(())
}

fn soft_delete(ctx: &WriteCtx, table: &str, id: &str) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        &format!(
            "UPDATE {table} SET deleted_at = ?1, updated_at = ?1, row_version = ?2, \
             updated_by_device = ?3 WHERE id = ?4"
        ),
        params![s.now, s.row_version, s.device_id, id],
    )?;
    Ok(())
}

/// Danh sách vai trò (dựng sẵn trước); cần quyền `system.users`.
pub fn list_roles(db: &Db, actor: &Actor) -> Result<Vec<RoleInfo>, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let ids: Vec<String> = {
        let mut stmt = db.conn().prepare(
            "SELECT id FROM roles WHERE deleted_at IS NULL \
             ORDER BY is_builtin DESC, created_at, name",
        )?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    ids.iter().map(|id| role_info(db.conn(), id)).collect()
}

pub fn create_role(
    db: &mut Db,
    actor: &Actor,
    name: &str,
    grants: Vec<PermissionGrant>,
) -> Result<RoleInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let name = validate_name(name)?;
    validate_grants(&grants)?;
    require_grant_scope(db.conn(), actor, &grants)?;
    let id = new_id();
    db.write(actor, |ctx| {
        if name_taken(ctx.tx, &name, "")? {
            return Err(CoreError::validation("name", "tên vai trò đã tồn tại"));
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO roles(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, name, is_builtin) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 0)",
            params![id, ctx.store_id, s.now, s.row_version, s.device_id, name],
        )?;
        for g in &grants {
            insert_grant(ctx, &id, g)?;
        }
        audit::record(
            ctx,
            "role.create",
            "role",
            &id,
            None,
            Some(json!({"name": name, "permissions": grants_json(&grants)})),
        )
    })?;
    role_info(db.conn(), &id)
}

/// Sửa tên và/hoặc quyền. `owner` bị khoá hoàn toàn; vai trò dựng sẵn khác chỉ đổi được quyền.
/// Đổi quyền huỷ mọi phiên đang dùng vai trò này.
pub fn update_role(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    name: Option<String>,
    grants: Option<Vec<PermissionGrant>>,
) -> Result<RoleInfo, CoreError> {
    actor.require(Permission::SystemUsers)?;
    let before = role_info(db.conn(), id)?;
    if is_owner_role(db.conn(), id)? {
        return Err(CoreError::BuiltinRoleLocked);
    }
    let new_name = match name {
        Some(n) => Some(validate_name(&n)?),
        None => None,
    };
    if let Some(g) = &grants {
        validate_grants(g)?;
        require_grant_scope(db.conn(), actor, g)?;
    }
    db.write(actor, |ctx| {
        if let Some(n) = &new_name {
            if name_taken(ctx.tx, n, id)? {
                return Err(CoreError::validation("name", "tên vai trò đã tồn tại"));
            }
            let s = ctx.stamp();
            ctx.tx.execute(
                "UPDATE roles SET name = ?1, updated_at = ?2, row_version = ?3, \
                 updated_by_device = ?4 WHERE id = ?5",
                params![n, s.now, s.row_version, s.device_id, id],
            )?;
        }
        if let Some(g) = &grants {
            sync_grants(ctx, id, g)?;
            revoke_role_sessions(ctx.tx, id)?;
        }
        let after = role_info(ctx.tx, id)?;
        audit::record(
            ctx,
            "role.update",
            "role",
            id,
            Some(json!({"name": before.name, "permissions": grants_json(&before.permissions)})),
            Some(json!({"name": after.name, "permissions": grants_json(&after.permissions)})),
        )
    })?;
    role_info(db.conn(), id)
}

/// Xoá mềm vai trò tự tạo; vai trò dựng sẵn không xoá được, vai trò còn người dùng cũng không.
pub fn delete_role(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::SystemUsers)?;
    let before = role_info(db.conn(), id)?;
    if before.is_builtin {
        return Err(CoreError::BuiltinRoleLocked);
    }
    db.write(actor, |ctx| {
        let in_use: i64 = ctx.tx.query_row(
            "SELECT COUNT(*) FROM users WHERE role_id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if in_use > 0 {
            return Err(CoreError::validation(
                "role_id",
                "vai trò còn người dùng, hãy chuyển họ sang vai trò khác trước",
            ));
        }
        let grant_ids: Vec<String> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT id FROM role_permissions WHERE role_id = ?1 AND deleted_at IS NULL",
            )?;
            stmt.query_map([id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        for gid in &grant_ids {
            soft_delete(ctx, "role_permissions", gid)?;
        }
        soft_delete(ctx, "roles", id)?;
        audit::record(
            ctx,
            "role.delete",
            "role",
            id,
            Some(json!({"name": before.name, "permissions": grants_json(&before.permissions)})),
            None,
        )
    })
}
