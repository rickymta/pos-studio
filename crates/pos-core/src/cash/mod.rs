//! Sổ quỹ: phiếu thu (`PT`) và phiếu chi (`PC`).
//!
//! Mỗi phiếu thuộc **ca** của một két (`shift_id`) hoặc **quỹ cửa hàng** (`shift_id` NULL).
//! Các chứng từ khác (nhập hàng, trả NCC, bán hàng, thu nợ…) ghi phiếu qua [`record`]; người
//! dùng chỉ lập tay được phiếu `other_receipt` / `other_payment` ([`create_manual`]). Ca nằm ở
//! [`shifts`], sổ quỹ (đọc) ở [`book`].

pub mod book;
pub mod shifts;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{is_uuid_v7, new_id};

pub(crate) const MAX_MONEY: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CashKind {
    Receipt,
    Payment,
}

impl CashKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CashKind::Receipt => "receipt",
            CashKind::Payment => "payment",
        }
    }

    pub fn parse(s: &str) -> Option<CashKind> {
        match s {
            "receipt" => Some(CashKind::Receipt),
            "payment" => Some(CashKind::Payment),
            _ => None,
        }
    }

    fn prefix(&self) -> &'static str {
        match self {
            CashKind::Receipt => "PT",
            CashKind::Payment => "PC",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayMethod {
    Cash,
    Transfer,
}

impl PayMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            PayMethod::Cash => "cash",
            PayMethod::Transfer => "transfer",
        }
    }

    pub fn parse(s: &str) -> Option<PayMethod> {
        match s {
            "cash" => Some(PayMethod::Cash),
            "transfer" => Some(PayMethod::Transfer),
            _ => None,
        }
    }
}

/// Một phiếu cần ghi. `category` ∈ `purchase`, `supplier_payment`, `purchase_return`, `sale`,
/// `sale_return`, `sale_cancel`, `sale_return_cancel`, `customer_payment`, `fund_transfer`,
/// `other_receipt`, `other_payment`.
#[derive(Debug, Clone)]
pub struct NewCashEntry<'a> {
    pub kind: CashKind,
    pub method: PayMethod,
    pub amount: i64,
    pub category: &'a str,
    pub ref_type: Option<&'a str>,
    pub ref_id: Option<&'a str>,
    pub partner_type: Option<&'a str>,
    pub partner_id: Option<&'a str>,
    /// Ca của két; `None` = quỹ cửa hàng.
    pub shift_id: Option<&'a str>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashEntry {
    pub id: String,
    pub code: String,
    pub kind: CashKind,
    pub method: PayMethod,
    pub amount: i64,
    pub category: String,
    /// `YYYY-MM-DD` theo giờ máy.
    pub entry_date: String,
    /// `None` = quỹ cửa hàng.
    pub shift_id: Option<String>,
    pub note: String,
    /// UTC ISO.
    pub created_at: String,
    /// `true` khi phiếu lập với `id` client đã có: trả phiếu cũ, không ghi gì.
    pub replayed: bool,
}

/// Tiền của phiếu tay đi vào / ra từ đâu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CashSource {
    /// Ca đang mở của thiết bị (két) của actor.
    Shift,
    /// Quỹ cửa hàng (không thuộc ca).
    StoreFund,
}

/// Ghi một phiếu thu / chi trong transaction hiện tại (ca hoặc quỹ cửa hàng theo `shift_id`).
pub(crate) fn record(ctx: &WriteCtx, e: NewCashEntry) -> Result<CashEntry, CoreError> {
    record_with_id(ctx, new_id(), e)
}

/// Như [`record`] nhưng với `id` cho trước (id client của phiếu idempotent).
pub(crate) fn record_with_id(
    ctx: &WriteCtx,
    id: String,
    e: NewCashEntry,
) -> Result<CashEntry, CoreError> {
    if !(0..=MAX_MONEY).contains(&e.amount) {
        return Err(CoreError::validation(
            "amount",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    if let Some(shift_id) = e.shift_id {
        // `cash_entries.shift_id` không có FK (xem 0004): kiểm tra ở đây.
        let exists: Option<i64> = ctx
            .tx
            .query_row(
                "SELECT 1 FROM shifts WHERE id = ?1 AND deleted_at IS NULL",
                [shift_id],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(CoreError::validation("shift_id", "ca không tồn tại"));
        }
    }
    let code = next_code(ctx, e.kind.prefix())?;
    let entry_date = today_local();
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO cash_entries(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, kind, method, amount, category, ref_type, ref_id, \
         partner_type, partner_id, shift_id, note, entry_date, created_by) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
         ?17, ?18)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            code,
            e.kind.as_str(),
            e.method.as_str(),
            e.amount,
            e.category,
            e.ref_type,
            e.ref_id,
            e.partner_type,
            e.partner_id,
            e.shift_id,
            e.note,
            entry_date,
            ctx.actor.user_id
        ],
    )?;
    Ok(CashEntry {
        id,
        code,
        kind: e.kind,
        method: e.method,
        amount: e.amount,
        category: e.category.to_string(),
        entry_date,
        shift_id: e.shift_id.map(str::to_string),
        note: e.note,
        created_at: s.now,
        replayed: false,
    })
}

/// `id` client của phiếu idempotent: `None` thì sinh mới, có thì phải là UUID v7 chữ thường.
pub(crate) fn client_id(id: Option<&str>) -> Result<Option<String>, CoreError> {
    match id.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(id) if is_uuid_v7(id) => Ok(Some(id.to_string())),
        Some(_) => Err(CoreError::validation("id", "id phiếu phải là UUID v7")),
    }
}

/// Phiếu đã có với `id` (gửi lại cùng id): `(phiếu, category, partner_id)`, `replayed = true`.
pub(crate) fn existing_entry(
    conn: &Connection,
    id: &str,
) -> Result<Option<(CashEntry, Option<String>)>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id, code, kind, method, amount, category, entry_date, shift_id, note, \
             created_at, partner_id FROM cash_entries WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| {
                let kind: String = r.get(2)?;
                let method: String = r.get(3)?;
                Ok((
                    CashEntry {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        kind: CashKind::parse(&kind).unwrap_or(CashKind::Receipt),
                        method: PayMethod::parse(&method).unwrap_or(PayMethod::Cash),
                        amount: r.get(4)?,
                        category: r.get(5)?,
                        entry_date: r.get(6)?,
                        shift_id: r.get(7)?,
                        note: r.get(8)?,
                        created_at: r.get(9)?,
                        replayed: true,
                    },
                    r.get(10)?,
                ))
            },
        )
        .optional()?)
}

/// Lỗi khi `id` client đã dùng cho một phiếu khác loại.
pub(crate) fn id_taken() -> CoreError {
    CoreError::validation("id", "id này đã dùng cho một phiếu khác")
}

/// Hôm nay theo giờ máy, `YYYY-MM-DD`.
pub(crate) fn today_local() -> String {
    chrono::Local::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string()
}

/// Ca đang mở của thiết bị `device_id`, nếu có.
pub(crate) fn open_shift_id(
    conn: &Connection,
    device_id: &str,
) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM shifts WHERE device_id = ?1 AND closed_at IS NULL \
             AND deleted_at IS NULL",
            [device_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// `shift_id` của phiếu theo nguồn tiền người dùng chọn. Chọn `Shift` mà két (thiết bị của
/// actor) chưa mở ca thì lỗi field `source`.
pub(crate) fn resolve_source(ctx: &WriteCtx, s: CashSource) -> Result<Option<String>, CoreError> {
    match s {
        CashSource::StoreFund => Ok(None),
        CashSource::Shift => match open_shift_id(ctx.tx, &ctx.actor.device_id)? {
            Some(id) => Ok(Some(id)),
            None => Err(CoreError::validation("source", "quầy chưa mở ca")),
        },
    }
}

/// Ca đang mở của thiết bị actor nếu có, không thì quỹ cửa hàng. Dùng cho hoàn tiền và huỷ
/// (S3).
pub(crate) fn auto_source(ctx: &WriteCtx) -> Result<Option<String>, CoreError> {
    open_shift_id(ctx.tx, &ctx.actor.device_id)
}

/// Phiếu thu / chi lập tay (`other_receipt` / `other_payment`). Không huỷ được (S15): ghi sai
/// thì lập phiếu ngược kèm ghi chú.
#[derive(Debug, Clone)]
pub struct ManualCashEntry {
    /// UUID v7 do client sinh (tuỳ chọn); gửi lại cùng `id` thì trả phiếu cũ, không ghi gì.
    pub id: Option<String>,
    pub kind: CashKind,
    pub method: PayMethod,
    /// VND, `1..=1_000_000_000_000`.
    pub amount: i64,
    pub source: CashSource,
    /// `customer`, `supplier` hoặc `other`.
    pub partner_type: Option<String>,
    /// Bắt buộc khi `partner_type` là `customer` / `supplier`; không dùng với `other`.
    pub partner_id: Option<String>,
    /// Bắt buộc, 1..=500 ký tự.
    pub note: String,
}

fn check_partner(
    conn: &Connection,
    partner_type: Option<&str>,
    partner_id: Option<&str>,
) -> Result<(), CoreError> {
    let table = match partner_type {
        None | Some("other") => {
            if partner_id.is_some() {
                return Err(CoreError::validation(
                    "partner_id",
                    "chỉ dùng khi đối tượng là khách hàng hoặc nhà cung cấp",
                ));
            }
            return Ok(());
        }
        Some("customer") => "customers",
        Some("supplier") => "suppliers",
        Some(_) => {
            return Err(CoreError::validation(
                "partner_type",
                "phải là customer, supplier hoặc other",
            ));
        }
    };
    let Some(id) = partner_id else {
        return Err(CoreError::validation("partner_id", "không được để trống"));
    };
    let exists: Option<i64> = conn
        .query_row(
            &format!("SELECT 1 FROM {table} WHERE id = ?1 AND deleted_at IS NULL"),
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(CoreError::validation(
            "partner_id",
            "không tìm thấy đối tượng",
        ));
    }
    Ok(())
}

/// Lập phiếu thu / chi tay; cần `cash.entry`. Audit `cash.manual`. Idempotent theo `id` client:
/// gặp `id` đã có thì trả phiếu cũ với `replayed = true` mà không kiểm tra hay ghi gì thêm.
pub fn create_manual(
    db: &mut Db,
    actor: &Actor,
    input: ManualCashEntry,
) -> Result<CashEntry, CoreError> {
    actor.require(Permission::CashEntry)?;
    if !(1..=MAX_MONEY).contains(&input.amount) {
        return Err(CoreError::validation(
            "amount",
            "số tiền phải lớn hơn 0 và không vượt 1.000.000.000.000",
        ));
    }
    let note = input.note.trim().to_string();
    if note.is_empty() {
        return Err(CoreError::validation("note", "không được để trống"));
    }
    if note.chars().count() > 500 {
        return Err(CoreError::validation("note", "tối đa 500 ký tự"));
    }
    let client_id = client_id(input.id.as_deref())?;
    let partner_type = input
        .partner_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let partner_id = input
        .partner_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    db.write(actor, |ctx| {
        // Trước mọi kiểm tra khác: gửi lại cùng id thì không ghi gì.
        if let Some(id) = &client_id
            && let Some((e, _)) = existing_entry(ctx.tx, id)?
        {
            return if e.category == "other_receipt" || e.category == "other_payment" {
                Ok(e)
            } else {
                Err(id_taken())
            };
        }
        check_partner(ctx.tx, partner_type, partner_id)?;
        let shift_id = resolve_source(ctx, input.source)?;
        let category = match input.kind {
            CashKind::Receipt => "other_receipt",
            CashKind::Payment => "other_payment",
        };
        let e = record_with_id(
            ctx,
            client_id.clone().unwrap_or_else(new_id),
            NewCashEntry {
                kind: input.kind,
                method: input.method,
                amount: input.amount,
                category,
                ref_type: None,
                ref_id: None,
                partner_type,
                partner_id,
                shift_id: shift_id.as_deref(),
                note: note.clone(),
            },
        )?;
        audit::record(
            ctx,
            "cash.manual",
            "cash_entry",
            &e.id,
            None,
            Some(json!({
                "code": e.code,
                "kind": e.kind.as_str(),
                "method": e.method.as_str(),
                "amount": e.amount,
                "shift_id": e.shift_id,
                "partner_type": partner_type,
                "partner_id": partner_id,
                "note": e.note,
            })),
        )?;
        Ok(e)
    })
}
