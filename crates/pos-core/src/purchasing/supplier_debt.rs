//! Công nợ nhà cung cấp: trả nợ (cần `partner.debt`) và lịch sử công nợ (cần `partner.view` và
//! `product.view_cost`, vì công nợ là thông tin tài chính).

use rusqlite::{OptionalExtension, params};
use serde_json::json;

use super::add_supplier_debt;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{self, CashEntry, CashKind, NewCashEntry, PayMethod};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;

const MAX_MONEY: i64 = 1_000_000_000_000;

#[derive(Debug, Clone)]
pub struct SupplierPayment {
    /// UUID v7 do client sinh (tuỳ chọn); gửi lại cùng `id` thì trả phiếu cũ, không ghi gì (V17).
    pub id: Option<String>,
    /// VND, lớn hơn 0. Được phép trả vượt nợ (số dư âm: NCC nợ lại cửa hàng).
    pub amount: i64,
    pub method: PayMethod,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtEntry {
    pub id: String,
    pub created_at: String,
    /// `opening`, `purchase`, `purchase_return`, `payment`, `purchase_cancel`,
    /// `purchase_return_cancel`.
    pub kind: String,
    /// `> 0` là cửa hàng nợ thêm NCC.
    pub delta: i64,
    pub balance_after: i64,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    /// Mã chứng từ tham chiếu (phiếu nhập, phiếu trả, phiếu chi).
    pub ref_code: Option<String>,
    pub note: String,
}

fn ensure_supplier(ctx: &WriteCtx, id: &str) -> Result<(), CoreError> {
    let n: i64 = ctx.tx.query_row(
        "SELECT COUNT(*) FROM suppliers WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )?;
    if n == 0 {
        return Err(CoreError::NotFound);
    }
    Ok(())
}

/// Trả nợ NCC: ghi phiếu chi `supplier_payment` và dòng công nợ `payment` (`-amount`).
/// Idempotent theo `id` client (như thu nợ khách): gặp `id` đã có thì trả phiếu cũ với
/// `replayed = true` mà không kiểm tra hay ghi gì thêm; `id` của phiếu khác (loại khác / NCC
/// khác) → `VALIDATION_FAILED` field `id`.
pub fn pay(
    db: &mut Db,
    actor: &Actor,
    supplier_id: &str,
    input: SupplierPayment,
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
            return if e.category == "supplier_payment" && partner.as_deref() == Some(supplier_id) {
                Ok(e)
            } else {
                Err(cash::id_taken())
            };
        }
        ensure_supplier(ctx, supplier_id)?;
        let e = cash::record_with_id(
            ctx,
            client_id.clone().unwrap_or_else(crate::ids::new_id),
            NewCashEntry {
                kind: CashKind::Payment,
                method: input.method,
                amount: input.amount,
                category: "supplier_payment",
                ref_type: None,
                ref_id: None,
                partner_type: Some("supplier"),
                partner_id: Some(supplier_id),
                shift_id: None,
                note: note.clone(),
            },
        )?;
        add_supplier_debt(
            ctx,
            supplier_id,
            -input.amount,
            "payment",
            Some("cash_entry"),
            Some(&e.id),
            &note,
        )?;
        audit::record(
            ctx,
            "supplier.payment",
            "supplier",
            supplier_id,
            None,
            Some(json!({ "amount": e.amount, "method": e.method.as_str(), "code": e.code })),
        )?;
        Ok(e)
    })
}

/// Lịch sử công nợ, mới nhất trước, kèm số dư sau mỗi bút toán.
pub fn history(
    db: &Db,
    actor: &Actor,
    supplier_id: &str,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Page<DebtEntry>, CoreError> {
    actor.require(Permission::PartnerView)?;
    actor.require(Permission::ProductViewCost)?;
    let conn = db.conn();
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM suppliers WHERE id = ?1 AND deleted_at IS NULL",
            [supplier_id],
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
    // Số dư chạy tính trên toàn bộ sổ của NCC (theo `created_at`, `id`), rồi mới lọc theo cursor.
    let mut stmt = conn.prepare(
        "SELECT t.id, t.created_at, t.kind, t.delta, t.bal, t.ref_type, t.ref_id, \
         CASE t.ref_type \
           WHEN 'purchase_order' THEN (SELECT code FROM purchase_orders WHERE id = t.ref_id) \
           WHEN 'purchase_return' THEN (SELECT code FROM purchase_returns WHERE id = t.ref_id) \
           WHEN 'cash_entry' THEN (SELECT code FROM cash_entries WHERE id = t.ref_id) \
         END, t.note \
         FROM (SELECT d.id, d.created_at, d.kind, d.delta, d.ref_type, d.ref_id, d.note, \
                      SUM(d.delta) OVER (ORDER BY d.created_at, d.id) AS bal \
               FROM supplier_debt_ledger d \
               WHERE d.supplier_id = ?1 AND d.deleted_at IS NULL) t \
         WHERE (?2 IS NULL OR (t.created_at, t.id) < (?2, ?3)) \
         ORDER BY t.created_at DESC, t.id DESC LIMIT ?4",
    )?;
    let mut items: Vec<DebtEntry> = stmt
        .query_map(params![supplier_id, after_at, after_id, limit + 1], |r| {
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
