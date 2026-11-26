//! Ngành hàng. Đọc cần `product.view`, ghi cần `product.edit`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{clean_name, soft_delete};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Industry {
    pub id: String,
    pub name: String,
    pub sort: i64,
}

pub(crate) fn get(conn: &Connection, id: &str) -> Result<Industry, CoreError> {
    conn.query_row(
        "SELECT id, name, sort FROM industries WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| {
            Ok(Industry {
                id: r.get(0)?,
                name: r.get(1)?,
                sort: r.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or(CoreError::NotFound)
}

fn audit_json(i: &Industry) -> serde_json::Value {
    json!({"name": i.name, "sort": i.sort})
}

pub fn list(db: &Db, actor: &Actor) -> Result<Vec<Industry>, CoreError> {
    actor.require(Permission::ProductView)?;
    let mut stmt = db.conn().prepare(
        "SELECT id, name, sort FROM industries WHERE deleted_at IS NULL ORDER BY sort, name, id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Industry {
            id: r.get(0)?,
            name: r.get(1)?,
            sort: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn create(
    db: &mut Db,
    actor: &Actor,
    name: &str,
    sort: Option<i64>,
) -> Result<Industry, CoreError> {
    actor.require(Permission::ProductEdit)?;
    let name = clean_name("name", name)?;
    let id = db.write(actor, |ctx| create_tx(ctx, &name, sort))?;
    get(db.conn(), &id)
}

/// Phần ghi của [`create`], dùng chung với nhập Excel. Không kiểm quyền; trả id mới.
pub(crate) fn create_tx(
    ctx: &WriteCtx,
    name: &str,
    sort: Option<i64>,
) -> Result<String, CoreError> {
    let name = clean_name("name", name)?;
    let id = new_id();
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO industries(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, name, sort) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            name,
            sort.unwrap_or(0)
        ],
    )?;
    let after = get(ctx.tx, &id)?;
    audit::record(
        ctx,
        "industry.create",
        "industry",
        &id,
        None,
        Some(audit_json(&after)),
    )?;
    Ok(id)
}

/// Các trường `None` giữ nguyên giá trị cũ.
pub fn update(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    name: Option<&str>,
    sort: Option<i64>,
) -> Result<Industry, CoreError> {
    actor.require(Permission::ProductEdit)?;
    let name = name.map(|n| clean_name("name", n)).transpose()?;
    db.write(actor, |ctx| {
        let before = get(ctx.tx, id)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE industries SET name = ?1, sort = ?2, updated_at = ?3, row_version = ?4, \
             updated_by_device = ?5 WHERE id = ?6",
            params![
                name.as_deref().unwrap_or(&before.name),
                sort.unwrap_or(before.sort),
                s.now,
                s.row_version,
                s.device_id,
                id
            ],
        )?;
        let after = get(ctx.tx, id)?;
        audit::record(
            ctx,
            "industry.update",
            "industry",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    get(db.conn(), id)
}

/// Xoá mềm; ngành còn danh mục thì `CATEGORY_NOT_EMPTY`.
pub fn delete(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| {
        let before = get(ctx.tx, id)?;
        let used: i64 = ctx.tx.query_row(
            "SELECT COUNT(*) FROM categories WHERE industry_id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if used > 0 {
            return Err(CoreError::CategoryNotEmpty);
        }
        soft_delete(ctx, "industries", id)?;
        audit::record(
            ctx,
            "industry.delete",
            "industry",
            id,
            Some(audit_json(&before)),
            None,
        )
    })
}
