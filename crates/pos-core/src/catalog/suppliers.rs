//! Nhà cung cấp. Đọc cần `partner.view`, ghi cần `partner.edit`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{Page, clamp_limit, clean_name, decode_cursor, encode_cursor, soft_delete};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::text::normalize_search;

const CODE_PREFIX: &str = "NCC";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supplier {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub tax_code: Option<String>,
    pub note: String,
    /// Chỉ đọc; bỏ (`None`) khi người xem thiếu `product.view_cost`.
    pub debt_balance: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct NewSupplier {
    /// Để trống thì tự sinh `NCC000001`, ...
    pub code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub tax_code: Option<String>,
    pub note: Option<String>,
}

/// Các trường `None` giữ nguyên; `tax_code: Some(None)` (hoặc chuỗi rỗng) xoá mã số thuế.
#[derive(Debug, Clone, Default)]
pub struct SupplierPatch {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub tax_code: Option<Option<String>>,
    pub note: Option<String>,
}

const COLS: &str = "id, code, name, phone, address, tax_code, note, debt_balance";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Supplier> {
    Ok(Supplier {
        id: r.get(0)?,
        code: r.get(1)?,
        name: r.get(2)?,
        phone: r.get(3)?,
        address: r.get(4)?,
        tax_code: r.get(5)?,
        note: r.get(6)?,
        debt_balance: Some(r.get(7)?),
    })
}

fn load(conn: &Connection, id: &str) -> Result<Supplier, CoreError> {
    conn.query_row(
        &format!("SELECT {COLS} FROM suppliers WHERE id = ?1 AND deleted_at IS NULL"),
        [id],
        row,
    )
    .optional()?
    .ok_or(CoreError::NotFound)
}

fn audit_json(s: &Supplier) -> serde_json::Value {
    json!({
        "code": s.code,
        "name": s.name,
        "phone": s.phone,
        "address": s.address,
        "tax_code": s.tax_code,
        "note": s.note,
    })
}

fn clean_text(field: &str, value: &str, max: usize) -> Result<String, CoreError> {
    let value = value.trim();
    if value.chars().count() > max {
        return Err(CoreError::validation(field, &format!("tối đa {max} ký tự")));
    }
    Ok(value.to_string())
}

fn clean_tax_code(value: Option<&str>) -> Result<Option<String>, CoreError> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => Ok(Some(clean_text("tax_code", v, 20)?)),
    }
}

/// `search_text` = tên + mã + điện thoại, đã bỏ dấu.
fn search_text(name: &str, code: &str, phone: &str) -> String {
    normalize_search(&format!("{name} {code} {phone}"))
}

fn code_taken(conn: &Connection, code: &str) -> Result<bool, CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM suppliers WHERE code = ?1 COLLATE NOCASE AND deleted_at IS NULL",
        [code],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Công nợ là thông tin tài chính: bỏ khi người xem thiếu `product.view_cost` (M2-R3).
fn redact(mut s: Supplier, actor: &Actor) -> Supplier {
    if !actor.permissions.contains(&Permission::ProductViewCost) {
        s.debt_balance = None;
    }
    s
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Supplier, CoreError> {
    actor.require(Permission::PartnerView)?;
    Ok(redact(load(db.conn(), id)?, actor))
}

/// Danh sách theo `code` tăng dần, phân trang bằng cursor. `q` tìm theo tên, mã, số điện thoại.
pub fn list(
    db: &Db,
    actor: &Actor,
    q: Option<&str>,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Page<Supplier>, CoreError> {
    actor.require(Permission::PartnerView)?;
    let limit = clamp_limit(limit);
    let after = cursor.map(decode_cursor).transpose()?;
    let (after_code, after_id) = match &after {
        Some((c, i)) => (Some(c.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    // `q` đã bỏ dấu, chữ thường phải là một đoạn liền của `search_text` (tên + mã + điện thoại).
    // `instr` so khớp nguyên văn nên `%` và `_` không cần thoát.
    let needle = q.map(normalize_search).filter(|s| !s.is_empty());
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLS} FROM suppliers WHERE deleted_at IS NULL \
         AND (?1 IS NULL OR instr(search_text, ?1) > 0) \
         AND (?2 IS NULL OR (code, id) > (?2, ?3)) \
         ORDER BY code, id LIMIT ?4"
    ))?;
    let mut items: Vec<Supplier> = stmt
        .query_map(params![needle, after_code, after_id, limit + 1], row)?
        .collect::<Result<_, _>>()?;
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|s| encode_cursor(&s.code, &s.id))
    } else {
        None
    };
    let items = items.into_iter().map(|s| redact(s, actor)).collect();
    Ok(Page { items, next_cursor })
}

pub fn create(db: &mut Db, actor: &Actor, new: NewSupplier) -> Result<Supplier, CoreError> {
    actor.require(Permission::PartnerEdit)?;
    let id = db.write(actor, |ctx| create_tx(ctx, &new))?;
    Ok(redact(load(db.conn(), &id)?, actor))
}

/// Phần ghi của [`create`], dùng chung với nhập Excel. Không kiểm quyền; trả id mới.
pub(crate) fn create_tx(ctx: &WriteCtx, new: &NewSupplier) -> Result<String, CoreError> {
    let name = clean_name("name", &new.name)?;
    let phone = clean_text("phone", new.phone.as_deref().unwrap_or(""), 30)?;
    let address = clean_text("address", new.address.as_deref().unwrap_or(""), 255)?;
    let note = clean_text("note", new.note.as_deref().unwrap_or(""), 1000)?;
    let tax_code = clean_tax_code(new.tax_code.as_deref())?;
    let manual_code = match new.code.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(c) => Some(clean_text("code", c, 30)?),
    };
    let id = new_id();
    let code = match manual_code {
        Some(c) => {
            if code_taken(ctx.tx, &c)? {
                return Err(CoreError::validation("code", "mã nhà cung cấp đã tồn tại"));
            }
            c
        }
        None => loop {
            // Bỏ qua mã đã được nhập tay trùng với dãy tự sinh.
            let c = next_code(ctx, CODE_PREFIX)?;
            if !code_taken(ctx.tx, &c)? {
                break c;
            }
        },
    };
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO suppliers(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, name, phone, address, tax_code, note, debt_balance, \
         search_text) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            code,
            name,
            phone,
            address,
            tax_code,
            note,
            search_text(&name, &code, &phone)
        ],
    )?;
    let after = load(ctx.tx, &id)?;
    audit::record(
        ctx,
        "supplier.create",
        "supplier",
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
    patch: SupplierPatch,
) -> Result<Supplier, CoreError> {
    actor.require(Permission::PartnerEdit)?;
    db.write(actor, |ctx| update_tx(ctx, id, &patch))?;
    Ok(redact(load(db.conn(), id)?, actor))
}

/// Phần ghi của [`update`], dùng chung với nhập Excel. Không kiểm quyền.
pub(crate) fn update_tx(ctx: &WriteCtx, id: &str, patch: &SupplierPatch) -> Result<(), CoreError> {
    let name = patch
        .name
        .as_deref()
        .map(|n| clean_name("name", n))
        .transpose()?;
    let phone = patch
        .phone
        .as_deref()
        .map(|v| clean_text("phone", v, 30))
        .transpose()?;
    let address = patch
        .address
        .as_deref()
        .map(|v| clean_text("address", v, 255))
        .transpose()?;
    let note = patch
        .note
        .as_deref()
        .map(|v| clean_text("note", v, 1000))
        .transpose()?;
    let tax_code = match &patch.tax_code {
        Some(v) => Some(clean_tax_code(v.as_deref())?),
        None => None,
    };
    let before = load(ctx.tx, id)?;
    let new_name = name.as_deref().unwrap_or(&before.name);
    let new_phone = phone.as_deref().unwrap_or(&before.phone);
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE suppliers SET name = ?1, phone = ?2, address = ?3, tax_code = ?4, note = ?5, \
         search_text = ?6, updated_at = ?7, row_version = ?8, updated_by_device = ?9 \
         WHERE id = ?10",
        params![
            new_name,
            new_phone,
            address.as_deref().unwrap_or(&before.address),
            tax_code.as_ref().unwrap_or(&before.tax_code),
            note.as_deref().unwrap_or(&before.note),
            search_text(new_name, &before.code, new_phone),
            s.now,
            s.row_version,
            s.device_id,
            id
        ],
    )?;
    let after = load(ctx.tx, id)?;
    audit::record(
        ctx,
        "supplier.update",
        "supplier",
        id,
        Some(audit_json(&before)),
        Some(audit_json(&after)),
    )
}

pub fn delete(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::PartnerEdit)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        soft_delete(ctx, "suppliers", id)?;
        audit::record(
            ctx,
            "supplier.delete",
            "supplier",
            id,
            Some(audit_json(&before)),
            None,
        )
    })
}
