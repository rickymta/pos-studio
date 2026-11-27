//! Khách hàng. Đọc (kể cả công nợ, S8) cần `partner.view`, ghi cần `partner.edit`.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{Page, clamp_limit, clean_name, decode_cursor, encode_cursor, soft_delete};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::text::normalize_search;

const CODE_PREFIX: &str = "KH";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customer {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub note: String,
    /// `> 0` là khách đang nợ cửa hàng. Chỉ đọc.
    pub debt_balance: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct NewCustomer {
    /// Để trống thì tự sinh `KH000001`, ...
    pub code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub note: Option<String>,
}

/// Các trường `None` giữ nguyên.
#[derive(Debug, Clone, Default)]
pub struct CustomerPatch {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CustomerQuery {
    /// Toàn chữ số và dài từ 3 thì tìm theo đầu số điện thoại; còn lại tìm theo tên / mã /
    /// điện thoại (không dấu, khớp một phần).
    pub q: Option<String>,
    /// Chỉ khách có công nợ khác 0.
    pub with_debt_only: bool,
    pub cursor: Option<String>,
    pub limit: i64,
}

const COLS: &str = "id, code, name, phone, address, note, debt_balance, updated_at";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Customer> {
    Ok(Customer {
        id: r.get(0)?,
        code: r.get(1)?,
        name: r.get(2)?,
        phone: r.get(3)?,
        address: r.get(4)?,
        note: r.get(5)?,
        debt_balance: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

pub(crate) fn load(conn: &Connection, id: &str) -> Result<Customer, CoreError> {
    conn.query_row(
        &format!("SELECT {COLS} FROM customers WHERE id = ?1 AND deleted_at IS NULL"),
        [id],
        row,
    )
    .optional()?
    .ok_or(CoreError::NotFound)
}

fn audit_json(c: &Customer) -> serde_json::Value {
    json!({
        "code": c.code,
        "name": c.name,
        "phone": c.phone,
        "address": c.address,
        "note": c.note,
    })
}

fn clean_text(field: &str, value: &str, max: usize) -> Result<String, CoreError> {
    let value = value.trim();
    if value.chars().count() > max {
        return Err(CoreError::validation(field, &format!("tối đa {max} ký tự")));
    }
    Ok(value.to_string())
}

/// Chỉ các chữ số của số điện thoại.
pub(crate) fn phone_digits(phone: &str) -> String {
    phone.chars().filter(char::is_ascii_digit).collect()
}

/// `search_text` = tên + mã + điện thoại, đã bỏ dấu.
fn search_text(name: &str, code: &str, phone: &str) -> String {
    normalize_search(&format!("{name} {code} {phone}"))
}

fn code_taken(conn: &Connection, code: &str) -> Result<bool, CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM customers WHERE code = ?1 COLLATE NOCASE AND deleted_at IS NULL",
        [code],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Customer, CoreError> {
    actor.require(Permission::PartnerView)?;
    load(db.conn(), id)
}

/// Danh sách theo `code` tăng dần, phân trang bằng cursor `(code, id)`.
pub fn list(db: &Db, actor: &Actor, q: CustomerQuery) -> Result<Page<Customer>, CoreError> {
    actor.require(Permission::PartnerView)?;
    let limit = if q.limit <= 0 {
        super::DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(q.limit)
    };
    let after = q.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_code, after_id) = match &after {
        Some((c, i)) => (Some(c.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let raw = q.q.as_deref().map(str::trim).unwrap_or("");
    let (phone_prefix, needle) = if raw.len() >= 3 && raw.chars().all(|c| c.is_ascii_digit()) {
        (Some(raw.to_string()), None)
    } else {
        (None, Some(normalize_search(raw)).filter(|s| !s.is_empty()))
    };
    // Tiền tố số điện thoại so bằng `substr` (không dùng LIKE nên không cần thoát ký tự);
    // `instr` so khớp nguyên văn đoạn đã bỏ dấu.
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLS} FROM customers WHERE deleted_at IS NULL \
         AND (?1 IS NULL OR substr(phone_digits, 1, length(?1)) = ?1) \
         AND (?2 IS NULL OR instr(search_text, ?2) > 0) \
         AND (?3 = 0 OR debt_balance <> 0) \
         AND (?4 IS NULL OR (code, id) > (?4, ?5)) \
         ORDER BY code, id LIMIT ?6"
    ))?;
    let mut items: Vec<Customer> = stmt
        .query_map(
            params![
                phone_prefix,
                needle,
                q.with_debt_only,
                after_code,
                after_id,
                limit + 1
            ],
            row,
        )?
        .collect::<Result<_, _>>()?;
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|c| encode_cursor(&c.code, &c.id))
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}

pub fn create(db: &mut Db, actor: &Actor, new: NewCustomer) -> Result<Customer, CoreError> {
    actor.require(Permission::PartnerEdit)?;
    let id = db.write(actor, |ctx| create_tx(ctx, &new))?;
    load(db.conn(), &id)
}

/// Phần ghi của [`create`], dùng chung với nhập Excel. Không kiểm quyền; trả id mới.
pub(crate) fn create_tx(ctx: &WriteCtx, new: &NewCustomer) -> Result<String, CoreError> {
    let name = clean_name("name", &new.name)?;
    let phone = clean_text("phone", new.phone.as_deref().unwrap_or(""), 30)?;
    let address = clean_text("address", new.address.as_deref().unwrap_or(""), 255)?;
    let note = clean_text("note", new.note.as_deref().unwrap_or(""), 1000)?;
    let manual_code = match new.code.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(c) => Some(clean_text("code", c, 30)?),
    };
    let id = new_id();
    let code = match manual_code {
        Some(c) => {
            if code_taken(ctx.tx, &c)? {
                return Err(CoreError::validation("code", "mã khách hàng đã tồn tại"));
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
        "INSERT INTO customers(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, name, phone, phone_digits, address, note, debt_balance, \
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
            phone_digits(&phone),
            address,
            note,
            search_text(&name, &code, &phone)
        ],
    )?;
    let after = load(ctx.tx, &id)?;
    audit::record(
        ctx,
        "customer.create",
        "customer",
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
    patch: CustomerPatch,
) -> Result<Customer, CoreError> {
    actor.require(Permission::PartnerEdit)?;
    db.write(actor, |ctx| update_tx(ctx, id, &patch))?;
    load(db.conn(), id)
}

/// Phần ghi của [`update`], dùng chung với nhập Excel. Không kiểm quyền.
pub(crate) fn update_tx(ctx: &WriteCtx, id: &str, patch: &CustomerPatch) -> Result<(), CoreError> {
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
    let before = load(ctx.tx, id)?;
    let new_name = name.as_deref().unwrap_or(&before.name);
    let new_phone = phone.as_deref().unwrap_or(&before.phone);
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE customers SET name = ?1, phone = ?2, phone_digits = ?3, address = ?4, \
         note = ?5, search_text = ?6, updated_at = ?7, row_version = ?8, \
         updated_by_device = ?9 WHERE id = ?10",
        params![
            new_name,
            new_phone,
            phone_digits(new_phone),
            address.as_deref().unwrap_or(&before.address),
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
        "customer.update",
        "customer",
        id,
        Some(audit_json(&before)),
        Some(audit_json(&after)),
    )
}

/// Xoá mềm; khách còn công nợ (khác 0) thì lỗi field `debt_balance`.
pub fn delete(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::PartnerEdit)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        if before.debt_balance != 0 {
            return Err(CoreError::validation(
                "debt_balance",
                "khách hàng còn công nợ, không xoá được",
            ));
        }
        // Hoá đơn / phiếu trả chưa huỷ còn có thể bị huỷ hoặc trả tiếp, việc đó cần ghi công nợ
        // của khách: không cho xoá.
        let docs: i64 = ctx.tx.query_row(
            "SELECT (SELECT COUNT(*) FROM invoices WHERE customer_id = ?1 \
                       AND status = 'completed' AND deleted_at IS NULL) \
                  + (SELECT COUNT(*) FROM sale_returns WHERE customer_id = ?1 \
                       AND status = 'completed' AND deleted_at IS NULL)",
            [id],
            |r| r.get(0),
        )?;
        if docs > 0 {
            return Err(CoreError::validation(
                "id",
                "khách hàng đã có hoá đơn hoặc phiếu trả hàng, không xoá được",
            ));
        }
        soft_delete(ctx, "customers", id)?;
        audit::record(
            ctx,
            "customer.delete",
            "customer",
            id,
            Some(audit_json(&before)),
            None,
        )
    })
}
