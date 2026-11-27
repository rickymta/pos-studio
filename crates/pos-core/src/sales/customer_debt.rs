//! Công nợ khách hàng: thu nợ (cần `partner.debt`) và lịch sử công nợ (cần `partner.view`, S8).

use rusqlite::{OptionalExtension, params};
use serde_json::json;

use super::add_customer_debt;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{self, CashEntry, CashKind, CashSource, MAX_MONEY, NewCashEntry, PayMethod};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::purchasing::supplier_debt::DebtEntry;

#[derive(Debug, Clone)]
pub struct CustomerPayment {
    /// UUID v7 do client sinh (tuỳ chọn); gửi lại cùng `id` thì trả phiếu cũ, không ghi gì.
    pub id: Option<String>,
    /// VND, lớn hơn 0. Được thu vượt nợ (số dư âm: cửa hàng nợ lại khách).
    pub amount: i64,
    pub method: PayMethod,
    /// Tiền vào ca của két hay quỹ cửa hàng.
    pub source: CashSource,
    pub note: String,
}

fn customer_code(ctx: &WriteCtx, id: &str) -> Result<String, CoreError> {
    ctx.tx
        .query_row(
            "SELECT code FROM customers WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(CoreError::NotFound)
}

/// Thu nợ khách: ghi phiếu thu `customer_payment` và dòng công nợ `payment` (`-amount`).
/// Idempotent theo `id` client: gặp `id` đã có thì trả phiếu cũ với `replayed = true` mà không
/// kiểm tra hay ghi gì thêm.
pub fn collect(
    db: &mut Db,
    actor: &Actor,
    customer_id: &str,
    input: CustomerPayment,
) -> Result<CashEntry, CoreError> {
    actor.require(Permission::PartnerDebt)?;
    if !(1..=MAX_MONEY).contains(&input.amount) {
        return Err(CoreError::validation(
            "amount",
            "số tiền phải lớn hơn 0 và không vượt 1.000.000.000.000",
        ));
    }
    let note = input.note.trim().to_string();
    if note.chars().count() > 500 {
        return Err(CoreError::validation("note", "ghi chú tối đa 500 ký tự"));
    }
    let client_id = cash::client_id(input.id.as_deref())?;
    db.write(actor, |ctx| {
        // Trước mọi kiểm tra khác: gửi lại cùng id thì không ghi gì.
        if let Some(id) = &client_id
            && let Some((e, partner)) = cash::existing_entry(ctx.tx, id)?
        {
            return if e.category == "customer_payment" && partner.as_deref() == Some(customer_id) {
                Ok(e)
            } else {
                Err(cash::id_taken())
            };
        }
        let code = customer_code(ctx, customer_id)?;
        let shift_id = cash::resolve_source(ctx, input.source)?;
        let e = cash::record_with_id(
            ctx,
            client_id.clone().unwrap_or_else(crate::ids::new_id),
            NewCashEntry {
                kind: CashKind::Receipt,
                method: input.method,
                amount: input.amount,
                category: "customer_payment",
                ref_type: Some("customer"),
                ref_id: Some(customer_id),
                partner_type: Some("customer"),
                partner_id: Some(customer_id),
                shift_id: shift_id.as_deref(),
                note: if note.is_empty() {
                    format!("Thu nợ khách hàng {code}")
                } else {
                    note.clone()
                },
            },
        )?;
        add_customer_debt(
            ctx,
            customer_id,
            -input.amount,
            "payment",
            Some("cash_entry"),
            Some(&e.id),
            &note,
        )?;
        audit::record(
            ctx,
            "customer.payment",
            "customer",
            customer_id,
            None,
            Some(json!({
                "amount": e.amount,
                "method": e.method.as_str(),
                "code": e.code,
                "shift_id": e.shift_id,
            })),
        )?;
        Ok(e)
    })
}

/// Lịch sử công nợ của khách, mới nhất trước, kèm số dư sau mỗi bút toán.
pub fn history(
    db: &Db,
    actor: &Actor,
    customer_id: &str,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Page<DebtEntry>, CoreError> {
    actor.require(Permission::PartnerView)?;
    let conn = db.conn();
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM customers WHERE id = ?1 AND deleted_at IS NULL",
            [customer_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(CoreError::NotFound);
    }
    let limit = if limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(limit)
    };
    let after = cursor.map(decode_cursor).transpose()?;
    let (after_at, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    // Số dư chạy tính trên toàn bộ sổ của khách (theo `created_at`, `id`), rồi mới lọc cursor.
    let mut stmt = conn.prepare(
        "SELECT t.id, t.created_at, t.kind, t.delta, t.bal, t.ref_type, t.ref_id, \
         CASE t.ref_type \
           WHEN 'invoice' THEN (SELECT code FROM invoices WHERE id = t.ref_id) \
           WHEN 'sale_return' THEN (SELECT code FROM sale_returns WHERE id = t.ref_id) \
           WHEN 'cash_entry' THEN (SELECT code FROM cash_entries WHERE id = t.ref_id) \
         END, t.note \
         FROM (SELECT d.id, d.created_at, d.kind, d.delta, d.ref_type, d.ref_id, d.note, \
                      SUM(d.delta) OVER (ORDER BY d.created_at, d.id) AS bal \
               FROM customer_debt_ledger d \
               WHERE d.customer_id = ?1 AND d.deleted_at IS NULL) t \
         WHERE (?2 IS NULL OR (t.created_at, t.id) < (?2, ?3)) \
         ORDER BY t.created_at DESC, t.id DESC LIMIT ?4",
    )?;
    let mut items: Vec<DebtEntry> = stmt
        .query_map(params![customer_id, after_at, after_id, limit + 1], |r| {
            Ok(DebtEntry {
                id: r.get(0)?,
                created_at: r.get(1)?,
                kind: r.get(2)?,
                delta: r.get(3)?,
                balance_after: r.get(4)?,
                ref_type: r.get(5)?,
                ref_id: r.get(6)?,
                ref_code: r.get(7)?,
                note: r.get(8)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|e| encode_cursor(&e.created_at, &e.id))
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}
