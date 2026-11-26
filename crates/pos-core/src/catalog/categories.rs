//! Danh mục (cây trong một ngành hàng). Đọc cần `product.view`, ghi cần `product.edit`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{clean_name, soft_delete};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i64,
}

#[derive(Debug, Clone)]
pub struct NewCategory {
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: Option<i64>,
}

/// Các trường `None` giữ nguyên; `parent_id: Some(None)` đưa danh mục về gốc.
#[derive(Debug, Clone, Default)]
pub struct CategoryPatch {
    pub name: Option<String>,
    pub parent_id: Option<Option<String>>,
    pub sort: Option<i64>,
}

const COLS: &str = "id, industry_id, parent_id, name, sort";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Category> {
    Ok(Category {
        id: r.get(0)?,
        industry_id: r.get(1)?,
        parent_id: r.get(2)?,
        name: r.get(3)?,
        sort: r.get(4)?,
    })
}

pub(crate) fn get(conn: &Connection, id: &str) -> Result<Category, CoreError> {
    conn.query_row(
        &format!("SELECT {COLS} FROM categories WHERE id = ?1 AND deleted_at IS NULL"),
        [id],
        row,
    )
    .optional()?
    .ok_or(CoreError::NotFound)
}

fn audit_json(c: &Category) -> serde_json::Value {
    json!({
        "industry_id": c.industry_id,
        "parent_id": c.parent_id,
        "name": c.name,
        "sort": c.sort,
    })
}

pub fn list(db: &Db, actor: &Actor, industry_id: Option<&str>) -> Result<Vec<Category>, CoreError> {
    actor.require(Permission::ProductView)?;
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLS} FROM categories WHERE deleted_at IS NULL \
         AND (?1 IS NULL OR industry_id = ?1) ORDER BY sort, name, id"
    ))?;
    let rows = stmt.query_map([industry_id], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Cha phải tồn tại và cùng ngành hàng với `industry_id`.
fn check_parent(conn: &Connection, industry_id: &str, parent_id: &str) -> Result<(), CoreError> {
    let parent = match get(conn, parent_id) {
        Ok(p) => p,
        Err(CoreError::NotFound) => {
            return Err(CoreError::validation(
                "parent_id",
                "danh mục cha không tồn tại",
            ));
        }
        Err(e) => return Err(e),
    };
    if parent.industry_id != industry_id {
        return Err(CoreError::validation(
            "parent_id",
            "danh mục cha phải thuộc cùng ngành hàng",
        ));
    }
    Ok(())
}

/// `candidate` có là `id` hoặc con cháu của `id` không (đi ngược từ `candidate` lên gốc).
fn is_self_or_descendant(conn: &Connection, id: &str, candidate: &str) -> Result<bool, CoreError> {
    let mut current = Some(candidate.to_string());
    // Giới hạn bước để không treo nếu dữ liệu đã có vòng.
    for _ in 0..10_000 {
        let Some(c) = current else {
            return Ok(false);
        };
        if c == id {
            return Ok(true);
        }
        current = conn
            .query_row(
                "SELECT parent_id FROM categories WHERE id = ?1",
                [&c],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
    }
    Ok(true)
}

pub fn create(db: &mut Db, actor: &Actor, new: NewCategory) -> Result<Category, CoreError> {
    actor.require(Permission::ProductEdit)?;
    clean_name("name", &new.name)?;
    let id = db.write(actor, |ctx| create_tx(ctx, &new))?;
    get(db.conn(), &id)
}

/// Phần ghi của [`create`], dùng chung với nhập Excel. Không kiểm quyền; trả id mới.
pub(crate) fn create_tx(ctx: &WriteCtx, new: &NewCategory) -> Result<String, CoreError> {
    let name = clean_name("name", &new.name)?;
    let id = new_id();
    if super::industries::get(ctx.tx, &new.industry_id).is_err() {
        return Err(CoreError::validation(
            "industry_id",
            "ngành hàng không tồn tại",
        ));
    }
    if let Some(p) = &new.parent_id {
        check_parent(ctx.tx, &new.industry_id, p)?;
    }
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO categories(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, industry_id, parent_id, name, sort) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            new.industry_id,
            new.parent_id,
            name,
            new.sort.unwrap_or(0)
        ],
    )?;
    let after = get(ctx.tx, &id)?;
    audit::record(
        ctx,
        "category.create",
        "category",
        &id,
        None,
        Some(audit_json(&after)),
    )?;
    Ok(id)
}

pub fn update(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    patch: CategoryPatch,
) -> Result<Category, CoreError> {
    actor.require(Permission::ProductEdit)?;
    let name = patch
        .name
        .as_deref()
        .map(|n| clean_name("name", n))
        .transpose()?;
    db.write(actor, |ctx| {
        let before = get(ctx.tx, id)?;
        let parent_id = match &patch.parent_id {
            Some(p) => p.clone(),
            None => before.parent_id.clone(),
        };
        if parent_id != before.parent_id
            && let Some(p) = &parent_id
        {
            check_parent(ctx.tx, &before.industry_id, p)?;
            if is_self_or_descendant(ctx.tx, id, p)? {
                return Err(CoreError::validation(
                    "parent_id",
                    "danh mục cha không được là chính nó hoặc danh mục con của nó",
                ));
            }
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE categories SET name = ?1, parent_id = ?2, sort = ?3, updated_at = ?4, \
             row_version = ?5, updated_by_device = ?6 WHERE id = ?7",
            params![
                name.as_deref().unwrap_or(&before.name),
                parent_id,
                patch.sort.unwrap_or(before.sort),
                s.now,
                s.row_version,
                s.device_id,
                id
            ],
        )?;
        let after = get(ctx.tx, id)?;
        audit::record(
            ctx,
            "category.update",
            "category",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    get(db.conn(), id)
}

/// Xoá mềm; còn danh mục con hoặc sản phẩm chưa xoá thì `CATEGORY_NOT_EMPTY`.
pub fn delete(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| {
        let before = get(ctx.tx, id)?;
        let used: i64 = ctx.tx.query_row(
            "SELECT (SELECT COUNT(*) FROM categories WHERE parent_id = ?1 AND deleted_at IS NULL) \
                  + (SELECT COUNT(*) FROM products WHERE category_id = ?1 AND deleted_at IS NULL)",
            [id],
            |r| r.get(0),
        )?;
        if used > 0 {
            return Err(CoreError::CategoryNotEmpty);
        }
        soft_delete(ctx, "categories", id)?;
        audit::record(
            ctx,
            "category.delete",
            "category",
            id,
            Some(audit_json(&before)),
            None,
        )
    })
}
