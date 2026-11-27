//! Trả hàng nhà cung cấp. Tạo cần `purchase.return` và hoàn thành ngay; huỷ cần
//! `purchase.complete` và đảo đúng các dòng sổ gốc (M2-R8). Các trường tiền chỉ có khi người xem
//! có `product.view_cost`.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::add_supplier_debt;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{self, CashKind, NewCashEntry, PayMethod};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::inventory::costing::round_div;
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind};

const CODE_PREFIX: &str = "TN";
const MAX_MONEY: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefundMethod {
    /// Trừ vào công nợ NCC.
    Debt,
    Cash,
    Transfer,
}

impl RefundMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            RefundMethod::Debt => "debt",
            RefundMethod::Cash => "cash",
            RefundMethod::Transfer => "transfer",
        }
    }

    fn parse(s: &str) -> Result<RefundMethod, CoreError> {
        match s {
            "debt" => Ok(RefundMethod::Debt),
            "cash" => Ok(RefundMethod::Cash),
            "transfer" => Ok(RefundMethod::Transfer),
            other => Err(CoreError::Database(format!(
                "hình thức hoàn tiền lạ: {other}"
            ))),
        }
    }

    /// Phương thức tiền mặt / chuyển khoản tương ứng; `None` với `Debt`.
    fn pay_method(&self) -> Option<PayMethod> {
        match self {
            RefundMethod::Debt => None,
            RefundMethod::Cash => Some(PayMethod::Cash),
            RefundMethod::Transfer => Some(PayMethod::Transfer),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReturnStatus {
    Completed,
    Cancelled,
}

impl ReturnStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReturnStatus::Completed => "completed",
            ReturnStatus::Cancelled => "cancelled",
        }
    }

    pub(crate) fn parse(s: &str) -> Result<ReturnStatus, CoreError> {
        match s {
            "completed" => Ok(ReturnStatus::Completed),
            "cancelled" => Ok(ReturnStatus::Cancelled),
            other => Err(CoreError::Database(format!(
                "trạng thái phiếu trả lạ: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewReturnLine {
    pub product_id: String,
    pub unit_id: String,
    /// Bắt buộc với hàng theo lô; không được có với hàng không theo lô.
    pub lot_id: Option<String>,
    pub qty_milli: i64,
    /// Giá trả theo đơn vị `unit_id`. `None`: giá trên phiếu nhập gốc (cùng hàng, cùng đơn vị),
    /// không có thì giá nhập gần nhất của đơn vị — để người không xem được giá vốn vẫn trả đúng
    /// giá mà không phải tự gõ.
    pub unit_price: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct NewPurchaseReturn {
    pub supplier_id: String,
    pub purchase_order_id: Option<String>,
    pub refund_method: RefundMethod,
    pub note: String,
    pub lines: Vec<NewReturnLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnLine {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_id: String,
    pub unit_name: String,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_milli: i64,
    pub unit_price: Option<i64>,
    pub line_total: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseReturn {
    pub id: String,
    pub code: String,
    pub status: ReturnStatus,
    pub supplier_id: String,
    pub supplier_name: String,
    pub purchase_order_id: Option<String>,
    pub purchase_order_code: Option<String>,
    pub total: Option<i64>,
    pub refund_method: RefundMethod,
    pub note: String,
    pub lines: Vec<ReturnLine>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnSummary {
    pub id: String,
    pub code: String,
    pub status: ReturnStatus,
    pub supplier_id: String,
    pub supplier_name: String,
    pub purchase_order_code: Option<String>,
    pub total: Option<i64>,
    pub refund_method: RefundMethod,
    pub line_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct ReturnQuery {
    pub supplier_id: Option<String>,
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

/// Xem phiếu trả: cần `purchase.return` hoặc `purchase.complete`.
fn require_view(actor: &Actor) -> Result<(), CoreError> {
    if actor.permissions.contains(&Permission::PurchaseReturn) {
        Ok(())
    } else {
        actor.require(Permission::PurchaseComplete)
    }
}

// ===== Đọc =====

fn load(conn: &Connection, id: &str) -> Result<PurchaseReturn, CoreError> {
    let (mut ret, status, method): (PurchaseReturn, String, String) = conn
        .query_row(
            "SELECT r.id, r.code, r.status, r.supplier_id, s.name, r.purchase_order_id, o.code, \
             r.total, r.refund_method, r.note, r.created_at \
             FROM purchase_returns r JOIN suppliers s ON s.id = r.supplier_id \
             LEFT JOIN purchase_orders o ON o.id = r.purchase_order_id \
             WHERE r.id = ?1 AND r.deleted_at IS NULL",
            [id],
            |r| {
                Ok((
                    PurchaseReturn {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: ReturnStatus::Completed,
                        supplier_id: r.get(3)?,
                        supplier_name: r.get(4)?,
                        purchase_order_id: r.get(5)?,
                        purchase_order_code: r.get(6)?,
                        total: Some(r.get(7)?),
                        refund_method: RefundMethod::Debt,
                        note: r.get(9)?,
                        lines: Vec::new(),
                        created_at: r.get(10)?,
                    },
                    r.get(2)?,
                    r.get(8)?,
                ))
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    ret.status = ReturnStatus::parse(&status)?;
    ret.refund_method = RefundMethod::parse(&method)?;
    let mut stmt = conn.prepare(
        "SELECT l.id, l.product_id, p.sku, p.name, l.unit_id, u.name, l.lot_id, t.lot_no, \
         t.expiry_date, l.qty_milli, l.unit_price, l.line_total \
         FROM purchase_return_lines l \
         JOIN products p ON p.id = l.product_id \
         JOIN product_units u ON u.id = l.unit_id \
         LEFT JOIN lots t ON t.id = l.lot_id \
         WHERE l.return_id = ?1 AND l.deleted_at IS NULL ORDER BY l.created_at, l.id",
    )?;
    ret.lines = stmt
        .query_map([id], |r| {
            Ok(ReturnLine {
                id: r.get(0)?,
                product_id: r.get(1)?,
                sku: r.get(2)?,
                product_name: r.get(3)?,
                unit_id: r.get(4)?,
                unit_name: r.get(5)?,
                lot_id: r.get(6)?,
                lot_no: r.get(7)?,
                expiry_date: r.get(8)?,
                qty_milli: r.get(9)?,
                unit_price: Some(r.get(10)?),
                line_total: Some(r.get(11)?),
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(ret)
}

fn redact(mut r: PurchaseReturn, actor: &Actor) -> PurchaseReturn {
    if !has_cost(actor) {
        r.total = None;
        for l in &mut r.lines {
            l.unit_price = None;
            l.line_total = None;
        }
    }
    r
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<PurchaseReturn, CoreError> {
    require_view(actor)?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn list(db: &Db, actor: &Actor, query: ReturnQuery) -> Result<Page<ReturnSummary>, CoreError> {
    require_view(actor)?;
    let with_cost = has_cost(actor);
    let limit = if query.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(query.limit)
    };
    let after = query.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_at, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let mut stmt = db.conn().prepare(
        "SELECT r.id, r.code, r.status, r.supplier_id, s.name, o.code, r.total, r.refund_method, \
         (SELECT COUNT(*) FROM purchase_return_lines l \
          WHERE l.return_id = r.id AND l.deleted_at IS NULL), r.created_at \
         FROM purchase_returns r JOIN suppliers s ON s.id = r.supplier_id \
         LEFT JOIN purchase_orders o ON o.id = r.purchase_order_id \
         WHERE r.deleted_at IS NULL \
           AND (?1 IS NULL OR r.supplier_id = ?1) \
           AND (?2 IS NULL OR (r.created_at, r.id) < (?2, ?3)) \
         ORDER BY r.created_at DESC, r.id DESC LIMIT ?4",
    )?;
    type Raw = (ReturnSummary, String, String);
    let rows: Vec<Raw> = stmt
        .query_map(
            params![query.supplier_id, after_at, after_id, limit + 1],
            |r| {
                Ok((
                    ReturnSummary {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: ReturnStatus::Completed,
                        supplier_id: r.get(3)?,
                        supplier_name: r.get(4)?,
                        purchase_order_code: r.get(5)?,
                        total: with_cost.then_some(r.get::<_, i64>(6)).transpose()?,
                        refund_method: RefundMethod::Debt,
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
        s.refund_method = RefundMethod::parse(&method)?;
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

struct UnitRow {
    factor_milli: i64,
    track_lot: bool,
}

/// Đơn vị của sản phẩm (không đòi `for_purchase`: trả hàng không phụ thuộc cờ nhập).
fn unit_row(conn: &Connection, product_id: &str, unit_id: &str) -> Result<UnitRow, CoreError> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM products WHERE id = ?1 AND deleted_at IS NULL",
        [product_id],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Err(CoreError::NotFound);
    }
    conn.query_row(
        "SELECT u.factor_milli, p.track_lot FROM product_units u \
         JOIN products p ON p.id = u.product_id \
         WHERE u.id = ?1 AND u.product_id = ?2 AND u.deleted_at IS NULL",
        params![unit_id, product_id],
        |r| {
            Ok(UnitRow {
                factor_milli: r.get(0)?,
                track_lot: r.get(1)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| bad("unit_id", "đơn vị không thuộc hàng này"))
}

/// Giá trả mặc định khi dòng không gửi giá: giá dòng phiếu nhập gốc cùng hàng và đơn vị (dòng
/// đầu tiên theo thứ tự trên phiếu), không có thì giá nhập gần nhất của đơn vị.
fn default_return_price(
    conn: &Connection,
    order_id: Option<&str>,
    product_id: &str,
    unit_id: &str,
) -> Result<i64, CoreError> {
    if let Some(oid) = order_id {
        let from_order: Option<i64> = conn
            .query_row(
                "SELECT unit_price FROM purchase_order_lines \
                 WHERE order_id = ?1 AND product_id = ?2 AND unit_id = ?3 AND deleted_at IS NULL \
                 ORDER BY sort, id LIMIT 1",
                params![oid, product_id, unit_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(p) = from_order {
            return Ok(p);
        }
    }
    Ok(conn.query_row(
        "SELECT last_purchase_price FROM product_units WHERE id = ?1",
        [unit_id],
        |r| r.get(0),
    )?)
}

/// Số lượng theo đơn vị cơ bản; phải chia hết (không lẻ phần nghìn).
fn base_qty(qty_milli: i64, factor_milli: i64) -> Result<i64, CoreError> {
    if qty_milli <= 0 {
        return Err(bad("qty_milli", "số lượng phải lớn hơn 0"));
    }
    let prod = qty_milli as i128 * factor_milli as i128;
    if prod % 1000 != 0 {
        return Err(bad(
            "qty_milli",
            "số lượng quy ra đơn vị cơ bản phải là số nguyên phần nghìn",
        ));
    }
    i64::try_from(prod / 1000).map_err(|_| bad("qty_milli", "số lượng quá lớn"))
}

fn line_total(qty_milli: i64, unit_price: i64) -> Result<i64, CoreError> {
    if !(0..=MAX_MONEY).contains(&unit_price) {
        return Err(bad(
            "unit_price",
            "giá phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    let total = round_div(qty_milli as i128 * unit_price as i128, 1000);
    if total > MAX_MONEY {
        return Err(bad("qty_milli", "thành tiền vượt giới hạn cho phép"));
    }
    Ok(total)
}

fn check_lot(
    conn: &Connection,
    track_lot: bool,
    product_id: &str,
    lot_id: Option<&str>,
) -> Result<(), CoreError> {
    match (track_lot, lot_id) {
        (true, None) => Err(bad("lot_id", "hàng theo lô phải chọn lô")),
        (false, Some(_)) => Err(bad("lot_id", "hàng không theo lô không có lô")),
        (false, None) => Ok(()),
        (true, Some(lot)) => {
            let n: i64 = conn.query_row(
                "SELECT COUNT(*) FROM lots WHERE id = ?1 AND product_id = ?2 \
                 AND deleted_at IS NULL",
                params![lot, product_id],
                |r| r.get(0),
            )?;
            if n == 0 {
                return Err(bad("lot_id", "lô không thuộc hàng này"));
            }
            Ok(())
        }
    }
}

/// Số lượng cơ bản đã nhập của phiếu nhập, theo sản phẩm (cộng các dòng sổ gốc `purchase`).
fn received_by_product(
    conn: &Connection,
    order_id: &str,
) -> Result<BTreeMap<String, i64>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT product_id, SUM(qty_delta_milli) FROM stock_ledger \
         WHERE ref_type = 'purchase_order' AND ref_id = ?1 AND kind = 'purchase' \
         AND deleted_at IS NULL GROUP BY product_id",
    )?;
    Ok(stmt
        .query_map([order_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// Số lượng cơ bản đã trả (phiếu trả chưa huỷ) tham chiếu phiếu nhập, theo sản phẩm.
fn returned_by_product(
    conn: &Connection,
    order_id: &str,
) -> Result<BTreeMap<String, i64>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT l.product_id, SUM(l.base_qty_milli) FROM purchase_return_lines l \
         JOIN purchase_returns r ON r.id = l.return_id \
         WHERE r.purchase_order_id = ?1 AND r.status != 'cancelled' \
         AND r.deleted_at IS NULL AND l.deleted_at IS NULL GROUP BY l.product_id",
    )?;
    Ok(stmt
        .query_map([order_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

fn audit_json(r: &PurchaseReturn) -> serde_json::Value {
    json!({
        "code": r.code,
        "status": r.status.as_str(),
        "supplier_id": r.supplier_id,
        "purchase_order_id": r.purchase_order_id,
        "refund_method": r.refund_method.as_str(),
        "total": r.total,
        "lines": r.lines.len(),
    })
}

pub fn create(
    db: &mut Db,
    actor: &Actor,
    input: NewPurchaseReturn,
) -> Result<PurchaseReturn, CoreError> {
    actor.require(Permission::PurchaseReturn)?;
    if input.lines.is_empty() {
        return Err(bad("lines", "phiếu trả cần ít nhất một dòng hàng"));
    }
    let note = input.note.trim().to_string();
    if note.chars().count() > 500 {
        return Err(bad("note", "ghi chú tối đa 500 ký tự"));
    }
    let id = new_id();
    db.write(actor, |ctx| {
        let supplier_ok: i64 = ctx.tx.query_row(
            "SELECT COUNT(*) FROM suppliers WHERE id = ?1 AND deleted_at IS NULL",
            [&input.supplier_id],
            |r| r.get(0),
        )?;
        if supplier_ok == 0 {
            return Err(bad("supplier_id", "nhà cung cấp không tồn tại"));
        }
        if let Some(oid) = &input.purchase_order_id {
            let row: Option<(String, Option<String>)> = ctx
                .tx
                .query_row(
                    "SELECT status, supplier_id FROM purchase_orders \
                     WHERE id = ?1 AND deleted_at IS NULL",
                    [oid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (status, sid) =
                row.ok_or_else(|| bad("purchase_order_id", "phiếu nhập không tồn tại"))?;
            if status != "completed" {
                return Err(bad(
                    "purchase_order_id",
                    "chỉ trả hàng theo phiếu nhập đã hoàn thành",
                ));
            }
            if sid.as_deref() != Some(input.supplier_id.as_str()) {
                return Err(bad(
                    "purchase_order_id",
                    "phiếu nhập thuộc nhà cung cấp khác",
                ));
            }
        }

        // Kiểm tra từng dòng và tính số lượng cơ bản theo hệ số đơn vị hiện tại (ghi lại để huỷ).
        struct Prepared<'a> {
            line: &'a NewReturnLine,
            base: i64,
            price: i64,
            total: i64,
        }
        let mut prepared = Vec::with_capacity(input.lines.len());
        let mut by_product: BTreeMap<&str, i64> = BTreeMap::new();
        let mut total: i64 = 0;
        for l in &input.lines {
            let unit = unit_row(ctx.tx, &l.product_id, &l.unit_id)?;
            check_lot(ctx.tx, unit.track_lot, &l.product_id, l.lot_id.as_deref())?;
            let base = base_qty(l.qty_milli, unit.factor_milli)?;
            let price = match l.unit_price {
                Some(p) => p,
                None => default_return_price(
                    ctx.tx,
                    input.purchase_order_id.as_deref(),
                    &l.product_id,
                    &l.unit_id,
                )?,
            };
            let lt = line_total(l.qty_milli, price)?;
            total = total
                .checked_add(lt)
                .filter(|t| *t <= MAX_MONEY)
                .ok_or_else(|| bad("lines", "tổng tiền trả vượt giới hạn cho phép"))?;
            *by_product.entry(&l.product_id).or_default() += base;
            prepared.push(Prepared {
                line: l,
                base,
                price,
                total: lt,
            });
        }
        if let Some(oid) = &input.purchase_order_id {
            let received = received_by_product(ctx.tx, oid)?;
            let returned = returned_by_product(ctx.tx, oid)?;
            for (product, want) in &by_product {
                let left = received.get(*product).copied().unwrap_or(0)
                    - returned.get(*product).copied().unwrap_or(0);
                if *want > left {
                    return Err(bad(
                        "qty_milli",
                        "số lượng trả vượt số đã nhập chưa trả của phiếu nhập",
                    ));
                }
            }
        }

        let code = next_code(ctx, CODE_PREFIX)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO purchase_returns(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, supplier_id, purchase_order_id, refund_method, status, \
             total, note, created_by) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'completed', ?10, ?11, ?12)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                code,
                input.supplier_id,
                input.purchase_order_id,
                input.refund_method.as_str(),
                total,
                note,
                ctx.actor.user_id
            ],
        )?;
        for p in &prepared {
            let line_id = new_id();
            let posted = ledger::post(
                ctx,
                &Movement {
                    product_id: &p.line.product_id,
                    lot: match &p.line.lot_id {
                        Some(l) => LotRef::Existing(l.clone()),
                        None => LotRef::None,
                    },
                    qty_delta_milli: -p.base,
                    kind: MovementKind::PurchaseReturn,
                    ref_type: "purchase_return",
                    ref_id: &id,
                    ref_line_id: Some(&line_id),
                    amount: None,
                },
            )?;
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO purchase_return_lines(id, store_id, created_at, updated_at, \
                 row_version, updated_by_device, return_id, product_id, unit_id, lot_id, \
                 qty_milli, unit_price, line_total, base_qty_milli, cost_value) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    line_id,
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    id,
                    p.line.product_id,
                    p.line.unit_id,
                    p.line.lot_id,
                    p.line.qty_milli,
                    p.price,
                    p.total,
                    p.base,
                    -posted.value_delta
                ],
            )?;
        }
        if total > 0 {
            match input.refund_method.pay_method() {
                None => add_supplier_debt(
                    ctx,
                    &input.supplier_id,
                    -total,
                    "purchase_return",
                    Some("purchase_return"),
                    Some(&id),
                    &format!("Trả hàng {code}"),
                )?,
                Some(method) => {
                    cash::record(
                        ctx,
                        NewCashEntry {
                            kind: CashKind::Receipt,
                            method,
                            amount: total,
                            category: "purchase_return",
                            ref_type: Some("purchase_return"),
                            ref_id: Some(&id),
                            partner_type: Some("supplier"),
                            partner_id: Some(&input.supplier_id),
                            shift_id: None,
                            note: format!("NCC hoàn tiền trả hàng {code}"),
                        },
                    )?;
                }
            }
        }
        let after = load(ctx.tx, &id)?;
        audit::record(
            ctx,
            "purchase_return.create",
            "purchase_return",
            &id,
            None,
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), &id)?, actor))
}

// ===== Huỷ =====

pub fn cancel(db: &mut Db, actor: &Actor, id: &str) -> Result<PurchaseReturn, CoreError> {
    actor.require(Permission::PurchaseComplete)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        if before.status == ReturnStatus::Cancelled {
            return Err(bad("status", "phiếu trả hàng đã huỷ"));
        }
        reverse_ledger(ctx, &before)?;
        let total = before.total.unwrap_or(0);
        if total > 0 {
            match before.refund_method.pay_method() {
                None => add_supplier_debt(
                    ctx,
                    &before.supplier_id,
                    total,
                    "purchase_return_cancel",
                    Some("purchase_return"),
                    Some(&before.id),
                    &format!("Huỷ phiếu trả hàng {}", before.code),
                )?,
                Some(method) => {
                    cash::record(
                        ctx,
                        NewCashEntry {
                            kind: CashKind::Payment,
                            method,
                            amount: total,
                            category: "purchase_return",
                            ref_type: Some("purchase_return"),
                            ref_id: Some(&before.id),
                            partner_type: Some("supplier"),
                            partner_id: Some(&before.supplier_id),
                            shift_id: None,
                            note: format!("Hoàn lại tiền huỷ phiếu trả hàng {}", before.code),
                        },
                    )?;
                }
            }
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE purchase_returns SET status = 'cancelled', updated_at = ?1, \
             row_version = ?2, updated_by_device = ?3 WHERE id = ?4",
            params![s.now, s.row_version, s.device_id, id],
        )?;
        let after = load(ctx.tx, id)?;
        audit::record(
            ctx,
            "purchase_return.cancel",
            "purchase_return",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

/// Nhập lại kho đúng các dòng sổ gốc của phiếu trả (cùng hàng, lô, số lượng đối nhau, giá trị
/// bằng đúng phần đã xuất), không tính lại từ hệ số đơn vị hay giá bình quân hiện tại (M2-R8).
fn reverse_ledger(ctx: &WriteCtx, r: &PurchaseReturn) -> Result<(), CoreError> {
    type Original = (String, Option<String>, i64, i64, Option<String>);
    let originals: Vec<Original> = {
        let mut stmt = ctx.tx.prepare(
            "SELECT product_id, lot_id, qty_delta_milli, value_delta, ref_line_id \
             FROM stock_ledger WHERE ref_type = 'purchase_return' AND ref_id = ?1 \
             AND kind = 'purchase_return' AND deleted_at IS NULL \
             ORDER BY created_at DESC, rowid DESC",
        )?;
        stmt.query_map([&r.id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?
    };
    for (product_id, lot_id, qty, value, line_id) in &originals {
        ledger::post(
            ctx,
            &Movement {
                product_id,
                lot: match lot_id {
                    Some(id) => LotRef::Existing(id.clone()),
                    None => LotRef::None,
                },
                qty_delta_milli: -qty,
                kind: MovementKind::PurchaseReturnCancel,
                ref_type: "purchase_return",
                ref_id: &r.id,
                ref_line_id: line_id.as_deref(),
                amount: Some(-value),
            },
        )?;
    }
    Ok(())
}
