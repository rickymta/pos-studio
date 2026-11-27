//! Trả hàng bán (phiếu `TH`) và huỷ phiếu trả.
//!
//! Tạo phiếu idempotent theo `id` do client sinh (như thanh toán): gặp lại `id` đã có thì trả
//! đúng phiếu cũ mà không kiểm tra hay ghi gì. Hàng trả nhập lại đúng các lô đã xuất của dòng
//! hoá đơn, theo thứ tự đã trừ (FEFO, S10), với giá vốn chia theo tỷ lệ từ giá vốn của lô; lần
//! trả hết phần còn lại lấy phần dư nên tổng các lần trả bằng đúng giá vốn và thành tiền của dòng
//! (Review Focus 3). Huỷ phiếu trả xuất lại đúng các dòng sổ gốc (`reverse_in`) và đảo tiền / nợ.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::add_customer_debt;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{CashKind, MAX_MONEY, NewCashEntry, PayMethod, auto_source, record};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{is_uuid_v7, new_id};
use crate::inventory::costing::round_div;
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind, valid_date};
pub use crate::purchasing::returns::ReturnStatus;

const CODE_PREFIX: &str = "TH";
const MAX_LINES: usize = 300;
const MAX_NOTE: usize = 500;

/// Cách hoàn tiền cho khách.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaleRefundMethod {
    Cash,
    Transfer,
    /// Trừ vào công nợ của khách (hoá đơn phải có khách).
    Debt,
}

impl SaleRefundMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            SaleRefundMethod::Cash => "cash",
            SaleRefundMethod::Transfer => "transfer",
            SaleRefundMethod::Debt => "debt",
        }
    }

    fn parse(s: &str) -> Result<SaleRefundMethod, CoreError> {
        match s {
            "cash" => Ok(SaleRefundMethod::Cash),
            "transfer" => Ok(SaleRefundMethod::Transfer),
            "debt" => Ok(SaleRefundMethod::Debt),
            other => Err(CoreError::Database(format!(
                "hình thức hoàn tiền lạ: {other}"
            ))),
        }
    }

    fn pay_method(&self) -> Option<PayMethod> {
        match self {
            SaleRefundMethod::Cash => Some(PayMethod::Cash),
            SaleRefundMethod::Transfer => Some(PayMethod::Transfer),
            SaleRefundMethod::Debt => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewSaleReturnLine {
    pub invoice_line_id: String,
    /// Theo đơn vị của dòng hoá đơn × 1000.
    pub qty_milli: i64,
}

#[derive(Debug, Clone)]
pub struct NewSaleReturn {
    /// UUID v7 do client sinh; gửi lại cùng `id` thì trả phiếu cũ.
    pub id: String,
    pub invoice_id: String,
    /// Dòng trùng `invoice_line_id` được gộp.
    pub lines: Vec<NewSaleReturnLine>,
    pub refund_method: SaleRefundMethod,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleReturnLine {
    pub id: String,
    pub invoice_line_id: String,
    pub product_id: String,
    pub product_name: String,
    pub unit_name: String,
    pub qty_milli: i64,
    pub base_qty_milli: i64,
    /// Tiền hoàn của dòng.
    pub amount: i64,
    /// `None` khi thiếu `product.view_cost`.
    pub cost_value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleReturn {
    pub id: String,
    pub code: String,
    pub status: ReturnStatus,
    pub invoice_id: String,
    pub invoice_code: String,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub total: i64,
    pub refund_method: SaleRefundMethod,
    pub refund_cash: i64,
    pub refund_transfer: i64,
    pub refund_debt: i64,
    /// Ca của két chi tiền hoàn; `None` = quỹ cửa hàng (hoặc hoàn vào nợ).
    pub shift_id: Option<String>,
    pub note: String,
    pub lines: Vec<SaleReturnLine>,
    pub created_by_name: Option<String>,
    /// UTC ISO.
    pub created_at: String,
    pub cancelled_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleReturnSummary {
    pub id: String,
    pub code: String,
    pub status: ReturnStatus,
    pub invoice_id: String,
    pub invoice_code: String,
    pub customer_name: Option<String>,
    pub total: i64,
    pub refund_method: SaleRefundMethod,
    pub line_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct SaleReturnQuery {
    pub invoice_id: Option<String>,
    /// Ngày tạo (giờ máy) từ, `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày tạo (giờ máy) đến, `YYYY-MM-DD`.
    pub to: Option<String>,
    pub cursor: Option<String>,
    /// `<= 0` nghĩa là mặc định (50); tối đa 200.
    pub limit: i64,
}

fn bad(field: &str, reason: &str) -> CoreError {
    CoreError::validation(field, reason)
}

fn has_cost(actor: &Actor) -> bool {
    actor.permissions.contains(&Permission::ProductViewCost)
}

/// Xem phiếu trả: cần `sale.return` hoặc `sale.sell` (như xem hoá đơn).
fn require_view(actor: &Actor) -> Result<(), CoreError> {
    if actor.permissions.contains(&Permission::SaleReturn) {
        Ok(())
    } else {
        actor.require(Permission::SaleSell)
    }
}

// ===== Đọc =====

fn load(conn: &Connection, id: &str, with_cost: bool) -> Result<SaleReturn, CoreError> {
    let (mut ret, status, method): (SaleReturn, String, String) = conn
        .query_row(
            "SELECT r.id, r.code, r.status, r.invoice_id, i.code, r.customer_id, c.name, r.total, \
             r.refund_method, r.refund_cash, r.refund_transfer, r.refund_debt, r.shift_id, \
             r.note, u.display_name, r.created_at, r.cancelled_at \
             FROM sale_returns r JOIN invoices i ON i.id = r.invoice_id \
             LEFT JOIN customers c ON c.id = r.customer_id \
             LEFT JOIN users u ON u.id = r.created_by \
             WHERE r.id = ?1 AND r.deleted_at IS NULL",
            [id],
            |r| {
                Ok((
                    SaleReturn {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: ReturnStatus::Completed,
                        invoice_id: r.get(3)?,
                        invoice_code: r.get(4)?,
                        customer_id: r.get(5)?,
                        customer_name: r.get(6)?,
                        total: r.get(7)?,
                        refund_method: SaleRefundMethod::Cash,
                        refund_cash: r.get(9)?,
                        refund_transfer: r.get(10)?,
                        refund_debt: r.get(11)?,
                        shift_id: r.get(12)?,
                        note: r.get(13)?,
                        lines: Vec::new(),
                        created_by_name: r.get(14)?,
                        created_at: r.get(15)?,
                        cancelled_at: r.get(16)?,
                    },
                    r.get(2)?,
                    r.get(8)?,
                ))
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    ret.status = ReturnStatus::parse(&status)?;
    ret.refund_method = SaleRefundMethod::parse(&method)?;
    let mut stmt = conn.prepare_cached(
        "SELECT rl.id, rl.invoice_line_id, rl.product_id, il.product_name, il.unit_name, \
         rl.qty_milli, rl.base_qty_milli, rl.amount, rl.cost_value \
         FROM sale_return_lines rl JOIN invoice_lines il ON il.id = rl.invoice_line_id \
         WHERE rl.return_id = ?1 AND rl.deleted_at IS NULL ORDER BY rl.rowid",
    )?;
    ret.lines = stmt
        .query_map([id], |r| {
            Ok(SaleReturnLine {
                id: r.get(0)?,
                invoice_line_id: r.get(1)?,
                product_id: r.get(2)?,
                product_name: r.get(3)?,
                unit_name: r.get(4)?,
                qty_milli: r.get(5)?,
                base_qty_milli: r.get(6)?,
                amount: r.get(7)?,
                cost_value: with_cost.then_some(r.get::<_, i64>(8)).transpose()?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(ret)
}

/// Chi tiết phiếu trả; cần `sale.return` hoặc `sale.sell`. `cost_value` là `None` khi thiếu
/// `product.view_cost`.
pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<SaleReturn, CoreError> {
    require_view(actor)?;
    load(db.conn(), id, has_cost(actor))
}

/// Danh sách phiếu trả, mới nhất trước, keyset theo `(created_at, id)`.
pub fn list(
    db: &Db,
    actor: &Actor,
    q: SaleReturnQuery,
) -> Result<Page<SaleReturnSummary>, CoreError> {
    require_view(actor)?;
    for (field, v) in [("from", &q.from), ("to", &q.to)] {
        if let Some(d) = v
            && !valid_date(d)
        {
            return Err(bad(field, "ngày phải dạng YYYY-MM-DD"));
        }
    }
    let limit = if q.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(q.limit)
    };
    let after = q.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_at, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let mut stmt = db.conn().prepare(
        "SELECT r.id, r.code, r.status, r.invoice_id, i.code, c.name, r.total, r.refund_method, \
         (SELECT COUNT(*) FROM sale_return_lines l \
          WHERE l.return_id = r.id AND l.deleted_at IS NULL), r.created_at \
         FROM sale_returns r JOIN invoices i ON i.id = r.invoice_id \
         LEFT JOIN customers c ON c.id = r.customer_id \
         WHERE r.deleted_at IS NULL \
           AND (?1 IS NULL OR r.invoice_id = ?1) \
           AND (?2 IS NULL OR date(r.created_at, 'localtime') >= ?2) \
           AND (?3 IS NULL OR date(r.created_at, 'localtime') <= ?3) \
           AND (?4 IS NULL OR (r.created_at, r.id) < (?4, ?5)) \
         ORDER BY r.created_at DESC, r.id DESC LIMIT ?6",
    )?;
    type Raw = (SaleReturnSummary, String, String);
    let rows: Vec<Raw> = stmt
        .query_map(
            params![q.invoice_id, q.from, q.to, after_at, after_id, limit + 1],
            |r| {
                Ok((
                    SaleReturnSummary {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: ReturnStatus::Completed,
                        invoice_id: r.get(3)?,
                        invoice_code: r.get(4)?,
                        customer_name: r.get(5)?,
                        total: r.get(6)?,
                        refund_method: SaleRefundMethod::Cash,
                        line_count: r.get(8)?,
                        created_at: r.get(9)?,
                    },
                    r.get(2)?,
                    r.get(7)?,
                ))
            },
        )?
        .collect::<Result<_, _>>()?;
    let mut items = Vec::with_capacity(rows.len());
    for (mut s, status, method) in rows {
        s.status = ReturnStatus::parse(&status)?;
        s.refund_method = SaleRefundMethod::parse(&method)?;
        items.push(s);
    }
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|s| encode_cursor(&s.created_at, &s.id))
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}

// ===== Tạo =====

/// Một dòng hoá đơn kèm phần đã trả (phiếu trả chưa huỷ).
struct SoldLine {
    product_id: String,
    unit_id: String,
    factor_milli: i64,
    qty_milli: i64,
    net_total: i64,
    returned_qty: i64,
    returned_amount: i64,
}

fn sold_line(
    conn: &Connection,
    invoice_id: &str,
    line_id: &str,
) -> Result<Option<SoldLine>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT l.product_id, l.unit_id, l.factor_milli, l.qty_milli, l.net_total, \
             COALESCE((SELECT SUM(rl.qty_milli) FROM sale_return_lines rl \
                       JOIN sale_returns r ON r.id = rl.return_id \
                       WHERE rl.invoice_line_id = l.id AND rl.deleted_at IS NULL \
                       AND r.status = 'completed' AND r.deleted_at IS NULL), 0), \
             COALESCE((SELECT SUM(rl.amount) FROM sale_return_lines rl \
                       JOIN sale_returns r ON r.id = rl.return_id \
                       WHERE rl.invoice_line_id = l.id AND rl.deleted_at IS NULL \
                       AND r.status = 'completed' AND r.deleted_at IS NULL), 0) \
             FROM invoice_lines l \
             WHERE l.id = ?1 AND l.invoice_id = ?2 AND l.deleted_at IS NULL",
            params![line_id, invoice_id],
            |r| {
                Ok(SoldLine {
                    product_id: r.get(0)?,
                    unit_id: r.get(1)?,
                    factor_milli: r.get(2)?,
                    qty_milli: r.get(3)?,
                    net_total: r.get(4)?,
                    returned_qty: r.get(5)?,
                    returned_amount: r.get(6)?,
                })
            },
        )
        .optional()?)
}

/// `(số lượng cơ bản, giá vốn)` đã trả về từng lô của dòng hoá đơn (phiếu trả chưa huỷ), đọc từ
/// các dòng sổ `sale_return`. Khoá `""` là phần không theo lô / không rõ lô.
fn returned_by_lot(
    conn: &Connection,
    invoice_line_id: &str,
) -> Result<BTreeMap<String, (i64, i64)>, CoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT COALESCE(s.lot_id, ''), SUM(s.qty_delta_milli), SUM(s.value_delta) \
         FROM stock_ledger s \
         JOIN sale_return_lines rl ON rl.id = s.ref_line_id \
         JOIN sale_returns r ON r.id = rl.return_id \
         WHERE s.kind = 'sale_return' AND s.ref_type = 'sale_return' AND s.deleted_at IS NULL \
           AND rl.invoice_line_id = ?1 AND rl.deleted_at IS NULL \
           AND r.status = 'completed' AND r.deleted_at IS NULL \
         GROUP BY COALESCE(s.lot_id, '')",
    )?;
    let rows = stmt
        .query_map([invoice_line_id], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Một phần nhập lại vào một lô.
struct LotPart {
    lot_id: Option<String>,
    qty: i64,
    cost: i64,
}

/// Chia `base` cần nhập lại vào các lô đã xuất của dòng, theo đúng thứ tự đã trừ (S10). Mỗi lô
/// nhận tối đa phần chưa trả của nó. Giá vốn: trả hết phần còn của lô thì lấy phần dư, không
/// thì chia theo tỷ lệ (kẹp trong phần còn lại để làm tròn không vượt giá vốn gốc).
fn split_to_lots(
    conn: &Connection,
    invoice_line_id: &str,
    base: i64,
) -> Result<Vec<LotPart>, CoreError> {
    let returned = returned_by_lot(conn, invoice_line_id)?;
    let mut stmt = conn.prepare_cached(
        "SELECT lot_id, qty_milli_base, cost_value FROM invoice_line_lots \
         WHERE line_id = ?1 AND deleted_at IS NULL ORDER BY rowid",
    )?;
    let sold: Vec<(Option<String>, i64, i64)> = stmt
        .query_map([invoice_line_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut need = base;
    let mut parts = Vec::new();
    for (lot_id, qty, cost) in sold {
        if need == 0 {
            break;
        }
        let (back_qty, back_cost) = returned
            .get(lot_id.as_deref().unwrap_or(""))
            .copied()
            .unwrap_or((0, 0));
        let avail = qty - back_qty;
        if avail <= 0 {
            continue;
        }
        let take = avail.min(need);
        let left_cost = (cost - back_cost).max(0);
        let part_cost = if take == avail {
            left_cost
        } else {
            round_div(i128::from(cost) * i128::from(take), i128::from(qty)).clamp(0, left_cost)
        };
        parts.push(LotPart {
            lot_id,
            qty: take,
            cost: part_cost,
        });
        need -= take;
    }
    if need > 0 {
        // Không xảy ra khi số lượng đã kiểm tra theo dòng; giữ để không ghi sai sổ.
        return Err(bad("qty_milli", "số lượng trả vượt phần đã xuất của dòng"));
    }
    Ok(parts)
}

/// Một dòng phiếu trả đã kiểm tra, chưa ghi.
struct Prepared {
    invoice_line_id: String,
    product_id: String,
    unit_id: String,
    qty_milli: i64,
    base_qty_milli: i64,
    amount: i64,
    parts: Vec<LotPart>,
}

fn return_exists(conn: &Connection, id: &str) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM sale_returns WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

fn audit_json(r: &SaleReturn) -> serde_json::Value {
    json!({
        "code": r.code,
        "status": r.status.as_str(),
        "invoice_id": r.invoice_id,
        "invoice_code": r.invoice_code,
        "customer_id": r.customer_id,
        "refund_method": r.refund_method.as_str(),
        "total": r.total,
        "shift_id": r.shift_id,
        "lines": r.lines.len(),
    })
}

/// Tạo phiếu trả hàng bán (hoàn thành ngay); cần `sale.return`. `id` đã có thì trả phiếu cũ với
/// `replayed = true` mà không kiểm tra hay ghi gì. Tiền hoàn đi từ ca đang mở của két, không có
/// thì từ quỹ cửa hàng (S3).
pub fn create(
    db: &mut Db,
    actor: &Actor,
    input: NewSaleReturn,
) -> Result<(SaleReturn, bool), CoreError> {
    actor.require(Permission::SaleReturn)?;
    if !is_uuid_v7(&input.id) {
        return Err(bad("id", "id phiếu trả phải là UUID v7"));
    }
    if input.lines.is_empty() || input.lines.len() > MAX_LINES {
        return Err(bad("lines", "phiếu trả phải có từ 1 đến 300 dòng"));
    }
    let note = input.note.trim().to_string();
    if note.chars().count() > MAX_NOTE {
        return Err(bad("note", "tối đa 500 ký tự"));
    }
    let replayed = db.write(actor, |ctx| {
        if return_exists(ctx.tx, &input.id)? {
            return Ok(true);
        }
        create_tx(ctx, &input, &note)?;
        Ok(false)
    })?;
    Ok((load(db.conn(), &input.id, has_cost(actor))?, replayed))
}

fn create_tx(ctx: &WriteCtx, input: &NewSaleReturn, note: &str) -> Result<(), CoreError> {
    let conn: &Connection = ctx.tx;
    let id = input.id.as_str();
    let invoice: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT code, status, customer_id FROM invoices WHERE id = ?1 AND deleted_at IS NULL",
            [&input.invoice_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (invoice_code, status, customer_id) =
        invoice.ok_or_else(|| bad("invoice_id", "không tìm thấy hoá đơn"))?;
    if status != "completed" {
        return Err(bad("invoice_id", "hoá đơn đã huỷ"));
    }

    // Gộp dòng trùng `invoice_line_id`, giữ vị trí lần xuất hiện đầu để báo lỗi.
    let mut merged: Vec<(usize, &str, i64)> = Vec::new();
    for (i, l) in input.lines.iter().enumerate() {
        let lid = l.invoice_line_id.trim();
        if l.qty_milli <= 0 {
            return Err(bad(
                &format!("lines[{i}].qty_milli"),
                "số lượng phải lớn hơn 0",
            ));
        }
        match merged.iter_mut().find(|(_, m, _)| *m == lid) {
            Some((_, _, q)) => {
                *q = q
                    .checked_add(l.qty_milli)
                    .ok_or_else(|| bad(&format!("lines[{i}].qty_milli"), "số lượng quá lớn"))?;
            }
            None => merged.push((i, lid, l.qty_milli)),
        }
    }

    let mut prepared = Vec::with_capacity(merged.len());
    let mut total: i64 = 0;
    for (i, line_id, q) in merged {
        let field = |f: &str| format!("lines[{i}].{f}");
        let sold = sold_line(conn, &input.invoice_id, line_id)?
            .ok_or_else(|| bad(&field("invoice_line_id"), "dòng không thuộc hoá đơn"))?;
        let remaining = sold.qty_milli - sold.returned_qty;
        if q > remaining {
            return Err(bad(
                &field("qty_milli"),
                "số lượng trả vượt số đã mua trừ số đã trả",
            ));
        }
        let prod = i128::from(q) * i128::from(sold.factor_milli);
        if prod % 1000 != 0 {
            return Err(bad(
                &field("qty_milli"),
                "số lượng quy ra đơn vị cơ bản phải là số nguyên phần nghìn",
            ));
        }
        let base = i64::try_from(prod / 1000).map_err(|_| bad(&field("qty_milli"), "quá lớn"))?;
        let left_amount = (sold.net_total - sold.returned_amount).max(0);
        let amount = if q == remaining {
            left_amount
        } else {
            round_div(
                i128::from(sold.net_total) * i128::from(q),
                i128::from(sold.qty_milli),
            )
            .clamp(0, left_amount)
        };
        let parts = split_to_lots(conn, line_id, base).map_err(|e| match e {
            CoreError::ValidationFailed { reason, .. } => CoreError::ValidationFailed {
                field: field("qty_milli"),
                reason,
            },
            other => other,
        })?;
        total += amount;
        prepared.push(Prepared {
            invoice_line_id: line_id.to_string(),
            product_id: sold.product_id,
            unit_id: sold.unit_id,
            qty_milli: q,
            base_qty_milli: base,
            amount,
            parts,
        });
    }
    if total > MAX_MONEY {
        return Err(bad("lines", "tổng tiền trả vượt giới hạn cho phép"));
    }
    if input.refund_method == SaleRefundMethod::Debt && customer_id.is_none() {
        return Err(bad(
            "refund_method",
            "hoá đơn không có khách hàng: không trừ vào công nợ được",
        ));
    }
    let pay_method = input.refund_method.pay_method();
    let shift_id = match pay_method {
        Some(_) => auto_source(ctx)?,
        None => None,
    };
    let (refund_cash, refund_transfer, refund_debt) = match input.refund_method {
        SaleRefundMethod::Cash => (total, 0, 0),
        SaleRefundMethod::Transfer => (0, total, 0),
        SaleRefundMethod::Debt => (0, 0, total),
    };

    let code = next_code(ctx, CODE_PREFIX)?;
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO sale_returns(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, invoice_id, customer_id, refund_method, total, refund_cash, \
         refund_transfer, refund_debt, status, shift_id, device_id, created_by, note) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'completed', ?14, \
         ?15, ?16, ?17)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            code,
            input.invoice_id,
            customer_id,
            input.refund_method.as_str(),
            total,
            refund_cash,
            refund_transfer,
            refund_debt,
            shift_id,
            ctx.actor.device_id,
            ctx.actor.user_id,
            note
        ],
    )?;
    for p in &prepared {
        let line_id = new_id();
        let cost: i64 = p.parts.iter().map(|x| x.cost).sum();
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO sale_return_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, return_id, invoice_line_id, product_id, unit_id, qty_milli, \
             base_qty_milli, amount, cost_value) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                line_id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                id,
                p.invoice_line_id,
                p.product_id,
                p.unit_id,
                p.qty_milli,
                p.base_qty_milli,
                p.amount,
                cost
            ],
        )?;
        for part in &p.parts {
            ledger::post(
                ctx,
                &Movement {
                    product_id: &p.product_id,
                    lot: part.lot_id.clone().map_or(LotRef::None, LotRef::Existing),
                    qty_delta_milli: part.qty,
                    kind: MovementKind::SaleReturn,
                    ref_type: "sale_return",
                    ref_id: id,
                    ref_line_id: Some(&line_id),
                    amount: Some(part.cost),
                },
            )?;
        }
    }

    let partner_type = customer_id.as_deref().map(|_| "customer");
    if total > 0 {
        match pay_method {
            Some(method) => {
                record(
                    ctx,
                    NewCashEntry {
                        kind: CashKind::Payment,
                        method,
                        amount: total,
                        category: "sale_return",
                        ref_type: Some("sale_return"),
                        ref_id: Some(id),
                        partner_type,
                        partner_id: customer_id.as_deref(),
                        shift_id: shift_id.as_deref(),
                        note: format!("Hoàn tiền trả hàng {code} (hoá đơn {invoice_code})"),
                    },
                )?;
            }
            None => {
                if let Some(cid) = &customer_id {
                    add_customer_debt(
                        ctx,
                        cid,
                        -total,
                        "sale_return",
                        Some("sale_return"),
                        Some(id),
                        &format!("Trả hàng {code} (hoá đơn {invoice_code})"),
                    )?;
                }
            }
        }
    }
    let after = load(ctx.tx, id, true)?;
    audit::record(
        ctx,
        "sale_return.create",
        "sale_return",
        id,
        None,
        Some(audit_json(&after)),
    )
}

// ===== Huỷ =====

/// Huỷ phiếu trả hàng bán; cần `sale.cancel`. Xuất lại đúng các dòng sổ gốc của phiếu (không
/// vượt tồn: hàng trả đã bán lại hết thì lỗi field `status`), thu lại tiền đã hoàn (cùng hình
/// thức, ca đang mở hoặc quỹ cửa hàng) hoặc cộng lại nợ. Audit `sale_return.cancel`.
pub fn cancel(db: &mut Db, actor: &Actor, id: &str) -> Result<SaleReturn, CoreError> {
    actor.require(Permission::SaleCancel)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id, true)?;
        if before.status == ReturnStatus::Cancelled {
            return Err(bad("status", "phiếu trả hàng đã huỷ"));
        }
        type Original = (String, Option<String>, i64, i64, Option<String>);
        let originals: Vec<Original> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT product_id, lot_id, qty_delta_milli, value_delta, ref_line_id \
                 FROM stock_ledger WHERE ref_type = 'sale_return' AND ref_id = ?1 \
                 AND kind = 'sale_return' AND deleted_at IS NULL \
                 ORDER BY created_at DESC, rowid DESC",
            )?;
            stmt.query_map([id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?
        };
        for (product_id, lot_id, qty, value, line_id) in &originals {
            ledger::post(
                ctx,
                &Movement {
                    product_id,
                    lot: lot_id.clone().map_or(LotRef::None, LotRef::Existing),
                    qty_delta_milli: -qty,
                    kind: MovementKind::SaleReturnCancel,
                    ref_type: "sale_return",
                    ref_id: id,
                    ref_line_id: line_id.as_deref(),
                    amount: Some(*value),
                },
            )
            .map_err(|e| match e {
                CoreError::ValidationFailed { field, .. } if field == "qty_milli" => {
                    bad("status", "không đủ tồn để huỷ phiếu trả")
                }
                other => other,
            })?;
        }
        let shift_id = auto_source(ctx)?;
        let partner_type = before.customer_id.as_deref().map(|_| "customer");
        for (method, amount) in [
            (PayMethod::Cash, before.refund_cash),
            (PayMethod::Transfer, before.refund_transfer),
        ] {
            if amount > 0 {
                record(
                    ctx,
                    NewCashEntry {
                        kind: CashKind::Receipt,
                        method,
                        amount,
                        category: "sale_return_cancel",
                        ref_type: Some("sale_return"),
                        ref_id: Some(id),
                        partner_type,
                        partner_id: before.customer_id.as_deref(),
                        shift_id: shift_id.as_deref(),
                        note: format!("Thu lại tiền huỷ phiếu trả hàng {}", before.code),
                    },
                )?;
            }
        }
        if let (true, Some(cid)) = (before.refund_debt > 0, before.customer_id.as_deref()) {
            add_customer_debt(
                ctx,
                cid,
                before.refund_debt,
                "sale_return_cancel",
                Some("sale_return"),
                Some(id),
                &format!("Huỷ phiếu trả hàng {}", before.code),
            )?;
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE sale_returns SET status = 'cancelled', cancelled_at = ?1, cancelled_by = ?2, \
             updated_at = ?1, row_version = ?3, updated_by_device = ?4 WHERE id = ?5",
            params![s.now, ctx.actor.user_id, s.row_version, s.device_id, id],
        )?;
        let after = load(ctx.tx, id, true)?;
        audit::record(
            ctx,
            "sale_return.cancel",
            "sale_return",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    load(db.conn(), id, has_cost(actor))
}
