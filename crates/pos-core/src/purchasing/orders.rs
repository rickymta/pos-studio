//! Phiếu nhập hàng. Tạo / sửa nháp cần `purchase.create`; đặt giá nhập khác giá nhập gần nhất
//! cần thêm `purchase.edit_cost`; hoàn thành cần `purchase.complete` và `product.view_cost`;
//! huỷ cần `purchase.complete`. Các trường tiền chỉ có khi người xem có `product.view_cost`.
//!
//! Chỉ phiếu `Draft` sửa được. Hoàn thành ghi sổ kho (qua `ledger::post`), công nợ NCC và
//! sổ quỹ trong một transaction; mọi lỗi (kể cả của `post`) làm cả giao dịch rollback.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::add_supplier_debt;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{self, CashKind, NewCashEntry, PayMethod};
use crate::catalog::products::set_last_purchase_price;
use crate::catalog::search::lookup_barcode;
use crate::catalog::{
    DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor, soft_delete,
};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{new_id, now_utc};
use crate::inventory::costing::round_div;
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind, valid_date};
use crate::requests::{self, Claim};

const CODE_PREFIX: &str = "PN";
const MAX_MONEY: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PurchaseStatus {
    Draft,
    Completed,
    Cancelled,
}

impl PurchaseStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PurchaseStatus::Draft => "draft",
            PurchaseStatus::Completed => "completed",
            PurchaseStatus::Cancelled => "cancelled",
        }
    }

    fn parse(s: &str) -> Result<PurchaseStatus, CoreError> {
        match s {
            "draft" => Ok(PurchaseStatus::Draft),
            "completed" => Ok(PurchaseStatus::Completed),
            "cancelled" => Ok(PurchaseStatus::Cancelled),
            other => Err(CoreError::Database(format!("trạng thái phiếu lạ: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseLine {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub track_lot: bool,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub qty_milli: i64,
    pub unit_price: Option<i64>,
    pub discount: Option<i64>,
    pub line_total: Option<i64>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseOrder {
    pub id: String,
    pub code: String,
    pub status: PurchaseStatus,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    pub subtotal: Option<i64>,
    pub discount: Option<i64>,
    pub total: Option<i64>,
    pub paid: Option<i64>,
    pub paid_method: PayMethod,
    pub debt: Option<i64>,
    pub note: String,
    pub lines: Vec<PurchaseLine>,
    pub created_by_name: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseSummary {
    pub id: String,
    pub code: String,
    pub status: PurchaseStatus,
    pub supplier_name: Option<String>,
    pub total: Option<i64>,
    pub line_count: i64,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewPurchase {
    pub supplier_id: Option<String>,
    pub note: String,
}

/// Trường `None` giữ nguyên; `supplier_id: Some(None)` bỏ chọn NCC.
#[derive(Debug, Clone, Default)]
pub struct PurchaseHeaderPatch {
    pub supplier_id: Option<Option<String>>,
    pub discount: Option<i64>,
    pub paid: Option<i64>,
    pub paid_method: Option<PayMethod>,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewPurchaseLine {
    pub product_id: String,
    /// `None` = đơn vị nhập mặc định.
    pub unit_id: Option<String>,
    pub qty_milli: i64,
    /// `None` = giá nhập gần nhất của đơn vị.
    pub unit_price: Option<i64>,
    pub discount: i64,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    /// UUID do client sinh để gửi lại an toàn (A10): gửi lại cùng id thì không thêm dòng.
    pub request_id: Option<String>,
    /// `true`: cộng vào dòng cùng (hàng, đơn vị, lô, hạn dùng, đơn giá) không chiết khấu thay vì
    /// thêm dòng mới, để nhiều thiết bị cùng thêm một hàng không đè số của nhau (spec 7.5).
    pub merge: bool,
}

/// Trường `None` giữ nguyên; `lot_no` / `expiry_date` `Some(None)` xoá giá trị.
#[derive(Debug, Clone, Default)]
pub struct PurchaseLinePatch {
    pub unit_id: Option<String>,
    pub qty_milli: Option<i64>,
    pub unit_price: Option<i64>,
    pub discount: Option<i64>,
    pub lot_no: Option<Option<String>>,
    pub expiry_date: Option<Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct PurchaseQuery {
    pub status: Option<PurchaseStatus>,
    pub supplier_id: Option<String>,
    /// Khớp một phần mã phiếu.
    pub q: Option<String>,
    /// `YYYY-MM-DD`, tính theo ngày tạo (UTC).
    pub from: Option<String>,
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

/// Xem phiếu nhập: cần `purchase.create` hoặc `purchase.complete`.
fn require_view(actor: &Actor) -> Result<(), CoreError> {
    if actor.permissions.contains(&Permission::PurchaseCreate) {
        Ok(())
    } else {
        actor.require(Permission::PurchaseComplete)
    }
}

// ===== Đọc =====

/// Đọc đầy đủ (mọi trường tiền là `Some`); `redact` bỏ tiền theo quyền người xem.
fn load(conn: &Connection, id: &str) -> Result<PurchaseOrder, CoreError> {
    type Head = (
        PurchaseOrder,
        String,         // status
        Option<String>, // paid_method
    );
    let (mut order, status, method): Head = conn
        .query_row(
            "SELECT o.id, o.code, o.status, o.supplier_id, s.name, o.subtotal, o.discount, \
             o.total, o.paid, o.paid_method, o.debt, o.note, u.display_name, o.created_at, \
             o.completed_at \
             FROM purchase_orders o \
             LEFT JOIN suppliers s ON s.id = o.supplier_id \
             LEFT JOIN users u ON u.id = o.created_by \
             WHERE o.id = ?1 AND o.deleted_at IS NULL",
            [id],
            |r| {
                Ok((
                    PurchaseOrder {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: PurchaseStatus::Draft,
                        supplier_id: r.get(3)?,
                        supplier_name: r.get(4)?,
                        subtotal: Some(r.get(5)?),
                        discount: Some(r.get(6)?),
                        total: Some(r.get(7)?),
                        paid: Some(r.get(8)?),
                        paid_method: PayMethod::Cash,
                        debt: Some(r.get(10)?),
                        note: r.get(11)?,
                        lines: Vec::new(),
                        created_by_name: r.get(12)?,
                        created_at: r.get(13)?,
                        completed_at: r.get(14)?,
                    },
                    r.get(2)?,
                    r.get(9)?,
                ))
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    order.status = PurchaseStatus::parse(&status)?;
    order.paid_method = method
        .as_deref()
        .and_then(PayMethod::parse)
        .unwrap_or(PayMethod::Cash);

    let mut stmt = conn.prepare(
        "SELECT l.id, l.product_id, p.sku, p.name, p.track_lot, l.unit_id, u.name, \
         u.factor_milli, l.qty_milli, l.unit_price, l.discount, l.line_total, l.lot_no, \
         l.expiry_date \
         FROM purchase_order_lines l \
         JOIN products p ON p.id = l.product_id \
         JOIN product_units u ON u.id = l.unit_id \
         WHERE l.order_id = ?1 AND l.deleted_at IS NULL ORDER BY l.sort, l.id",
    )?;
    order.lines = stmt
        .query_map([id], |r| {
            Ok(PurchaseLine {
                id: r.get(0)?,
                product_id: r.get(1)?,
                sku: r.get(2)?,
                product_name: r.get(3)?,
                track_lot: r.get(4)?,
                unit_id: r.get(5)?,
                unit_name: r.get(6)?,
                factor_milli: r.get(7)?,
                qty_milli: r.get(8)?,
                unit_price: Some(r.get(9)?),
                discount: Some(r.get(10)?),
                line_total: Some(r.get(11)?),
                lot_no: r.get(12)?,
                expiry_date: r.get(13)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(order)
}

/// Bỏ các trường tiền nếu người xem thiếu `product.view_cost`.
fn redact(mut o: PurchaseOrder, actor: &Actor) -> PurchaseOrder {
    if !has_cost(actor) {
        o.subtotal = None;
        o.discount = None;
        o.total = None;
        o.paid = None;
        o.debt = None;
        for l in &mut o.lines {
            l.unit_price = None;
            l.discount = None;
            l.line_total = None;
        }
    }
    o
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<PurchaseOrder, CoreError> {
    require_view(actor)?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn list(
    db: &Db,
    actor: &Actor,
    query: PurchaseQuery,
) -> Result<Page<PurchaseSummary>, CoreError> {
    require_view(actor)?;
    let with_cost = has_cost(actor);
    let limit = if query.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(query.limit)
    };
    for (field, v) in [("from", &query.from), ("to", &query.to)] {
        if v.as_deref().is_some_and(|d| !valid_date(d)) {
            return Err(bad(field, "ngày phải có dạng YYYY-MM-DD"));
        }
    }
    let after = query.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_at, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let q = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut stmt = db.conn().prepare(
        "SELECT o.id, o.code, o.status, s.name, o.total, \
         (SELECT COUNT(*) FROM purchase_order_lines l \
          WHERE l.order_id = o.id AND l.deleted_at IS NULL), o.created_at, o.completed_at \
         FROM purchase_orders o LEFT JOIN suppliers s ON s.id = o.supplier_id \
         WHERE o.deleted_at IS NULL \
           AND (?1 IS NULL OR o.status = ?1) \
           AND (?2 IS NULL OR o.supplier_id = ?2) \
           AND (?3 IS NULL OR instr(upper(o.code), upper(?3)) > 0) \
           AND (?4 IS NULL OR substr(o.created_at, 1, 10) >= ?4) \
           AND (?5 IS NULL OR substr(o.created_at, 1, 10) <= ?5) \
           AND (?6 IS NULL OR (o.created_at, o.id) < (?6, ?7)) \
         ORDER BY o.created_at DESC, o.id DESC LIMIT ?8",
    )?;
    let rows: Vec<(PurchaseSummary, String)> = stmt
        .query_map(
            params![
                query.status.map(|s| s.as_str()),
                query.supplier_id,
                q,
                query.from,
                query.to,
                after_at,
                after_id,
                limit + 1
            ],
            |r| {
                Ok((
                    PurchaseSummary {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: PurchaseStatus::Draft,
                        supplier_name: r.get(3)?,
                        total: with_cost.then_some(r.get::<_, i64>(4)).transpose()?,
                        line_count: r.get(5)?,
                        created_at: r.get(6)?,
                        completed_at: r.get(7)?,
                    },
                    r.get::<_, String>(2)?,
                ))
            },
        )?
        .collect::<Result<_, _>>()?;
    let mut items = Vec::with_capacity(rows.len());
    for (mut s, status) in rows {
        s.status = PurchaseStatus::parse(&status)?;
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

// ===== Kiểm tra =====

fn require_draft(o: &PurchaseOrder) -> Result<(), CoreError> {
    if o.status == PurchaseStatus::Draft {
        Ok(())
    } else {
        Err(bad("status", "chỉ sửa được phiếu nhập ở trạng thái nháp"))
    }
}

fn check_supplier(conn: &Connection, id: &str) -> Result<(), CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM suppliers WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )?;
    if n == 0 {
        return Err(bad("supplier_id", "nhà cung cấp không tồn tại"));
    }
    Ok(())
}

fn clean_note(note: &str) -> Result<String, CoreError> {
    let note = note.trim();
    if note.chars().count() > 500 {
        return Err(bad("note", "ghi chú tối đa 500 ký tự"));
    }
    Ok(note.to_string())
}

struct UnitInfo {
    id: String,
    product_id: String,
    factor_milli: i64,
    last_purchase_price: i64,
    for_purchase: bool,
    track_lot: bool,
}

/// Đơn vị của sản phẩm đang hoạt động (đơn vị nhập mặc định nếu `unit_id` là `None`).
fn unit_info(
    conn: &Connection,
    product_id: &str,
    unit_id: Option<&str>,
) -> Result<UnitInfo, CoreError> {
    let active: Option<bool> = conn
        .query_row(
            "SELECT active FROM products WHERE id = ?1 AND deleted_at IS NULL",
            [product_id],
            |r| r.get(0),
        )
        .optional()?;
    match active {
        None => return Err(CoreError::NotFound),
        Some(false) => return Err(bad("product_id", "hàng đã ngừng kinh doanh")),
        Some(true) => {}
    }
    let info = conn
        .query_row(
            "SELECT u.id, u.product_id, u.factor_milli, u.last_purchase_price, u.for_purchase, \
             p.track_lot FROM product_units u JOIN products p ON p.id = u.product_id \
             WHERE u.product_id = ?1 AND u.deleted_at IS NULL \
             AND ((?2 IS NOT NULL AND u.id = ?2) OR (?2 IS NULL AND u.is_default_purchase = 1))",
            params![product_id, unit_id],
            |r| {
                Ok(UnitInfo {
                    id: r.get(0)?,
                    product_id: r.get(1)?,
                    factor_milli: r.get(2)?,
                    last_purchase_price: r.get(3)?,
                    for_purchase: r.get(4)?,
                    track_lot: r.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| bad("unit_id", "đơn vị không thuộc hàng này"))?;
    if !info.for_purchase {
        return Err(bad("unit_id", "đơn vị này không dùng để nhập hàng"));
    }
    Ok(info)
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

/// `round_div(qty * price, 1000) - discount`, kiểm các giới hạn.
fn line_total(qty_milli: i64, unit_price: i64, discount: i64) -> Result<i64, CoreError> {
    if !(0..=MAX_MONEY).contains(&unit_price) {
        return Err(bad(
            "unit_price",
            "giá phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    if !(0..=MAX_MONEY).contains(&discount) {
        return Err(bad(
            "discount",
            "chiết khấu phải từ 0 đến 1.000.000.000.000",
        ));
    }
    let gross = round_div(qty_milli as i128 * unit_price as i128, 1000);
    if gross > MAX_MONEY {
        return Err(bad("qty_milli", "thành tiền vượt giới hạn cho phép"));
    }
    let total = gross - discount;
    if total < 0 {
        return Err(bad("discount", "chiết khấu không được vượt thành tiền"));
    }
    Ok(total)
}

/// Làm sạch số lô / hạn dùng. Hàng không theo lô không nhận hai trường này.
fn clean_lot(
    track_lot: bool,
    lot_no: Option<String>,
    expiry: Option<String>,
) -> Result<(Option<String>, Option<String>), CoreError> {
    let lot_no = lot_no
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let expiry = expiry
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if !track_lot {
        if lot_no.is_some() {
            return Err(bad("lot_no", "hàng không theo lô không có số lô"));
        }
        if expiry.is_some() {
            return Err(bad("expiry_date", "hàng không theo lô không có hạn dùng"));
        }
    }
    if lot_no.as_ref().is_some_and(|n| n.chars().count() > 50) {
        return Err(bad("lot_no", "tối đa 50 ký tự"));
    }
    if expiry.as_deref().is_some_and(|d| !valid_date(d)) {
        return Err(bad(
            "expiry_date",
            "hạn dùng phải là ngày hợp lệ dạng YYYY-MM-DD",
        ));
    }
    Ok((lot_no, expiry))
}

// ===== Ghi (nháp) =====

/// Tính lại `subtotal`, `total`, `debt` của phiếu từ các dòng. Chiết khấu phiếu và số đã trả
/// bị kẹp về giới hạn mới (`discount <= subtotal`, `paid <= total`) khi dòng thay đổi.
fn recalc(ctx: &WriteCtx, id: &str) -> Result<(), CoreError> {
    let subtotal: i64 = ctx.tx.query_row(
        "SELECT COALESCE(SUM(line_total), 0) FROM purchase_order_lines \
         WHERE order_id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )?;
    if subtotal > MAX_MONEY {
        return Err(bad("lines", "tổng tiền hàng vượt giới hạn cho phép"));
    }
    let (discount, paid): (i64, i64) = ctx.tx.query_row(
        "SELECT discount, paid FROM purchase_orders WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let discount = discount.min(subtotal);
    let total = subtotal - discount;
    let paid = paid.min(total);
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE purchase_orders SET subtotal = ?1, discount = ?2, total = ?3, paid = ?4, \
         debt = ?5, updated_at = ?6, row_version = ?7, updated_by_device = ?8 WHERE id = ?9",
        params![
            subtotal,
            discount,
            total,
            paid,
            total - paid,
            s.now,
            s.row_version,
            s.device_id,
            id
        ],
    )?;
    Ok(())
}

/// Chạy `f` trên phiếu nháp rồi tính lại tổng; trả phiếu sau khi sửa.
fn edit_draft(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    f: impl FnOnce(&WriteCtx, &PurchaseOrder) -> Result<(), CoreError>,
) -> Result<PurchaseOrder, CoreError> {
    edit_draft_once(db, actor, id, None, f)
}

/// Như [`edit_draft`], kèm `request` = `(kind, request_id)`: giữ `request_id` ngay sau khi kiểm
/// phiếu còn nháp; đã áp dụng thì không chạy `f`, không tính lại (không đổi cả `updated_at`) và
/// trả phiếu hiện tại.
fn edit_draft_once(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    request: Option<(&str, Option<&str>)>,
    f: impl FnOnce(&WriteCtx, &PurchaseOrder) -> Result<(), CoreError>,
) -> Result<PurchaseOrder, CoreError> {
    actor.require(Permission::PurchaseCreate)?;
    db.write(actor, |ctx| {
        let order = load(ctx.tx, id)?;
        require_draft(&order)?;
        if let Some((kind, request_id)) = request
            && requests::claim(ctx.tx, request_id, kind, id, &now_utc())? == Claim::Replayed
        {
            return Ok(());
        }
        f(ctx, &order)?;
        recalc(ctx, id)
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn create_draft(
    db: &mut Db,
    actor: &Actor,
    input: NewPurchase,
) -> Result<PurchaseOrder, CoreError> {
    actor.require(Permission::PurchaseCreate)?;
    let note = clean_note(&input.note)?;
    let id = new_id();
    db.write(actor, |ctx| {
        if let Some(sid) = &input.supplier_id {
            check_supplier(ctx.tx, sid)?;
        }
        let code = next_code(ctx, CODE_PREFIX)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO purchase_orders(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, supplier_id, status, paid_method, note, created_by) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 'draft', 'cash', ?8, ?9)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                code,
                input.supplier_id,
                note,
                ctx.actor.user_id
            ],
        )?;
        Ok(())
    })?;
    Ok(redact(load(db.conn(), &id)?, actor))
}

pub fn update_header(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    patch: PurchaseHeaderPatch,
) -> Result<PurchaseOrder, CoreError> {
    edit_draft(db, actor, id, |ctx, order| {
        let supplier_id = match &patch.supplier_id {
            Some(Some(sid)) => {
                check_supplier(ctx.tx, sid)?;
                Some(sid.clone())
            }
            Some(None) => None,
            None => order.supplier_id.clone(),
        };
        let subtotal = order.subtotal.unwrap_or(0);
        let discount = patch.discount.unwrap_or(order.discount.unwrap_or(0));
        // Chiết khấu đổi giá vốn thực: đổi giá trị cần `purchase.edit_cost` (gửi lại y nguyên thì không).
        if discount != order.discount.unwrap_or(0) {
            ctx.actor.require(Permission::PurchaseEditCost)?;
        }
        if !(0..=subtotal).contains(&discount) {
            return Err(bad("discount", "chiết khấu phải từ 0 đến tổng tiền hàng"));
        }
        let total = subtotal - discount;
        let paid = patch.paid.unwrap_or(order.paid.unwrap_or(0));
        if !(0..=total).contains(&paid) {
            return Err(bad("paid", "số đã trả phải từ 0 đến tổng thanh toán"));
        }
        let method = patch.paid_method.unwrap_or(order.paid_method);
        let note = match &patch.note {
            Some(n) => clean_note(n)?,
            None => order.note.clone(),
        };
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE purchase_orders SET supplier_id = ?1, discount = ?2, paid = ?3, \
             paid_method = ?4, note = ?5, updated_at = ?6, row_version = ?7, \
             updated_by_device = ?8 WHERE id = ?9",
            params![
                supplier_id,
                discount,
                paid,
                method.as_str(),
                note,
                s.now,
                s.row_version,
                s.device_id,
                order.id
            ],
        )?;
        Ok(())
    })
}

fn next_sort(ctx: &WriteCtx, order_id: &str) -> Result<i64, CoreError> {
    Ok(ctx.tx.query_row(
        "SELECT COALESCE(MAX(sort), -1) + 1 FROM purchase_order_lines \
         WHERE order_id = ?1 AND deleted_at IS NULL",
        [order_id],
        |r| r.get(0),
    )?)
}

#[allow(clippy::too_many_arguments)]
fn insert_line(
    ctx: &WriteCtx,
    order_id: &str,
    unit: &UnitInfo,
    qty_milli: i64,
    unit_price: i64,
    discount: i64,
    lot_no: Option<&str>,
    expiry: Option<&str>,
) -> Result<(), CoreError> {
    base_qty(qty_milli, unit.factor_milli)?;
    let total = line_total(qty_milli, unit_price, discount)?;
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO purchase_order_lines(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, order_id, product_id, unit_id, qty_milli, unit_price, discount, \
         line_total, lot_no, expiry_date, sort) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            order_id,
            unit.product_id,
            unit.id,
            qty_milli,
            unit_price,
            discount,
            total,
            lot_no,
            expiry,
            next_sort(ctx, order_id)?
        ],
    )?;
    Ok(())
}

/// Thêm một dòng. `merge` cộng vào dòng cùng (hàng, đơn vị, lô, hạn dùng, đơn giá) không chiết
/// khấu (dòng mới cũng không chiết khấu), kiểm chia hết trên số lượng sau khi cộng. Gửi lại cùng
/// `request_id` thì không ghi gì và trả phiếu hiện tại.
pub fn add_line(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    line: NewPurchaseLine,
) -> Result<PurchaseOrder, CoreError> {
    let request = Some((requests::PURCHASE_LINE, line.request_id.as_deref()));
    edit_draft_once(db, actor, id, request, |ctx, order| {
        let unit = unit_info(ctx.tx, &line.product_id, line.unit_id.as_deref())?;
        let price = match line.unit_price {
            Some(p) => {
                if p != unit.last_purchase_price {
                    ctx.actor.require(Permission::PurchaseEditCost)?;
                }
                p
            }
            None => unit.last_purchase_price,
        };
        if line.discount != 0 {
            ctx.actor.require(Permission::PurchaseEditCost)?;
        }
        let (lot_no, expiry) = clean_lot(unit.track_lot, line.lot_no, line.expiry_date)?;
        let target = (line.merge && line.discount == 0)
            .then(|| {
                order.lines.iter().find(|l| {
                    l.product_id == unit.product_id
                        && l.unit_id == unit.id
                        && l.lot_no == lot_no
                        && l.expiry_date == expiry
                        && l.unit_price == Some(price)
                        && l.discount == Some(0)
                })
            })
            .flatten();
        match target {
            Some(l) => add_to_line(ctx, l, unit.factor_milli, line.qty_milli),
            None => insert_line(
                ctx,
                &order.id,
                &unit,
                line.qty_milli,
                price,
                line.discount,
                lot_no.as_deref(),
                expiry.as_deref(),
            ),
        }
    })
}

/// Cộng `qty_milli` (> 0) vào dòng có sẵn, giữ đơn giá và chiết khấu của dòng; kiểm chia hết
/// trên số lượng sau khi cộng.
fn add_to_line(
    ctx: &WriteCtx,
    l: &PurchaseLine,
    factor_milli: i64,
    qty_milli: i64,
) -> Result<(), CoreError> {
    if qty_milli <= 0 {
        return Err(bad("qty_milli", "số lượng phải lớn hơn 0"));
    }
    let qty = l
        .qty_milli
        .checked_add(qty_milli)
        .ok_or_else(|| bad("qty_milli", "số lượng quá lớn"))?;
    base_qty(qty, factor_milli)?;
    let total = line_total(qty, l.unit_price.unwrap_or(0), l.discount.unwrap_or(0))?;
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE purchase_order_lines SET qty_milli = ?1, line_total = ?2, \
         updated_at = ?3, row_version = ?4, updated_by_device = ?5 WHERE id = ?6",
        params![qty, total, s.now, s.row_version, s.device_id, l.id],
    )?;
    Ok(())
}

/// Quét mã vạch: cộng dồn vào dòng cùng (hàng, đơn vị) chưa có lô / hạn, không thì thêm dòng mới
/// (giá = giá nhập gần nhất). Mã không tồn tại trả `NOT_FOUND`. Gửi lại cùng `request_id` thì
/// không cộng thêm và trả phiếu hiện tại.
pub fn add_scan(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    barcode: &str,
    qty_milli: i64,
    request_id: Option<&str>,
) -> Result<PurchaseOrder, CoreError> {
    actor.require(Permission::PurchaseCreate)?;
    let hit = lookup_barcode(db, actor, barcode)?.ok_or(CoreError::NotFound)?;
    let request = Some((requests::PURCHASE_SCAN, request_id));
    edit_draft_once(db, actor, id, request, |ctx, order| {
        let unit = unit_info(ctx.tx, &hit.product_id, Some(&hit.unit_id))?;
        let existing = order.lines.iter().find(|l| {
            l.product_id == unit.product_id
                && l.unit_id == unit.id
                && l.lot_no.is_none()
                && l.expiry_date.is_none()
        });
        match existing {
            Some(l) => add_to_line(ctx, l, unit.factor_milli, qty_milli),
            None => insert_line(
                ctx,
                &order.id,
                &unit,
                qty_milli,
                unit.last_purchase_price,
                0,
                None,
                None,
            ),
        }
    })
}

pub fn update_line(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    line_id: &str,
    patch: PurchaseLinePatch,
) -> Result<PurchaseOrder, CoreError> {
    edit_draft(db, actor, id, |ctx, order| {
        let line = order
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .ok_or(CoreError::NotFound)?;
        let unit = unit_info(
            ctx.tx,
            &line.product_id,
            Some(patch.unit_id.as_deref().unwrap_or(&line.unit_id)),
        )?;
        let unit_changed = unit.id != line.unit_id;
        let price = match patch.unit_price {
            Some(p) => {
                let echoed = !unit_changed && Some(p) == line.unit_price;
                if p != unit.last_purchase_price && !echoed {
                    ctx.actor.require(Permission::PurchaseEditCost)?;
                }
                p
            }
            // Đổi đơn vị mà không nêu giá: lấy giá nhập gần nhất của đơn vị mới.
            None if unit_changed => unit.last_purchase_price,
            None => line.unit_price.unwrap_or(0),
        };
        let qty = patch.qty_milli.unwrap_or(line.qty_milli);
        let discount = patch.discount.unwrap_or(line.discount.unwrap_or(0));
        if discount != line.discount.unwrap_or(0) {
            ctx.actor.require(Permission::PurchaseEditCost)?;
        }
        let (lot_no, expiry) = clean_lot(
            unit.track_lot,
            match &patch.lot_no {
                Some(v) => v.clone(),
                None => line.lot_no.clone(),
            },
            match &patch.expiry_date {
                Some(v) => v.clone(),
                None => line.expiry_date.clone(),
            },
        )?;
        base_qty(qty, unit.factor_milli)?;
        let total = line_total(qty, price, discount)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE purchase_order_lines SET unit_id = ?1, qty_milli = ?2, unit_price = ?3, \
             discount = ?4, line_total = ?5, lot_no = ?6, expiry_date = ?7, updated_at = ?8, \
             row_version = ?9, updated_by_device = ?10 WHERE id = ?11",
            params![
                unit.id,
                qty,
                price,
                discount,
                total,
                lot_no,
                expiry,
                s.now,
                s.row_version,
                s.device_id,
                line.id
            ],
        )?;
        Ok(())
    })
}

pub fn remove_line(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    line_id: &str,
) -> Result<PurchaseOrder, CoreError> {
    edit_draft(db, actor, id, |ctx, order| {
        let line = order
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .ok_or(CoreError::NotFound)?;
        soft_delete(ctx, "purchase_order_lines", &line.id)
    })
}

// ===== Hoàn thành / huỷ =====

/// Chia chiết khấu phiếu cho các dòng theo tỉ lệ `line_total`; phần dư dồn về dòng cuối
/// (nếu vượt thành tiền của dòng cuối thì chuyển ngược lên các dòng trước còn chỗ).
pub(crate) fn allocate_discount(totals: &[i64], discount: i64) -> Vec<i64> {
    let subtotal: i64 = totals.iter().sum();
    let n = totals.len();
    let mut alloc = vec![0i64; n];
    if n == 0 || discount == 0 || subtotal == 0 {
        return alloc;
    }
    // Phần nguyên (chia sàn) cho từng dòng; phần dư (< n đồng) phát từng đồng cho các dòng có
    // phần lẻ lớn nhất, bằng nhau thì dòng sau trước. Mỗi dòng nhận thêm chỉ khi phần lẻ > 0
    // nên luôn trong 0..=line_total, và tổng đúng bằng `discount`.
    let mut rems: Vec<(i128, usize)> = Vec::with_capacity(n);
    let mut used = 0i64;
    for (i, &t) in totals.iter().enumerate() {
        let num = discount as i128 * t as i128;
        alloc[i] = (num / subtotal as i128) as i64;
        used += alloc[i];
        rems.push((num % subtotal as i128, i));
    }
    rems.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for &(_, i) in rems.iter().take((discount - used) as usize) {
        alloc[i] += 1;
    }
    alloc
}

fn lot_ref(l: &PurchaseLine) -> Result<LotRef, CoreError> {
    if !l.track_lot {
        return Ok(LotRef::None);
    }
    match &l.expiry_date {
        Some(e) => Ok(LotRef::ByExpiry {
            lot_no: l.lot_no.clone(),
            expiry_date: e.clone(),
        }),
        None => Err(bad("expiry_date", "hàng theo lô phải có hạn dùng")),
    }
}

fn audit_json(o: &PurchaseOrder) -> serde_json::Value {
    json!({
        "code": o.code,
        "status": o.status.as_str(),
        "supplier_id": o.supplier_id,
        "subtotal": o.subtotal,
        "discount": o.discount,
        "total": o.total,
        "paid": o.paid,
        "debt": o.debt,
        "lines": o.lines.len(),
    })
}

fn set_status(
    ctx: &WriteCtx,
    id: &str,
    status: PurchaseStatus,
    completed: bool,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE purchase_orders SET status = ?1, \
         completed_at = CASE WHEN ?2 THEN ?3 ELSE completed_at END, \
         updated_at = ?3, row_version = ?4, updated_by_device = ?5 WHERE id = ?6",
        params![
            status.as_str(),
            completed,
            s.now,
            s.row_version,
            s.device_id,
            id
        ],
    )?;
    Ok(())
}

pub fn complete(db: &mut Db, actor: &Actor, id: &str) -> Result<PurchaseOrder, CoreError> {
    actor.require(Permission::PurchaseComplete)?;
    actor.require(Permission::ProductViewCost)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        require_draft(&before)?;
        if before.lines.is_empty() {
            return Err(bad("lines", "phiếu nhập cần ít nhất một dòng hàng"));
        }
        if let Some(l) = before
            .lines
            .iter()
            .find(|l| l.track_lot && l.expiry_date.is_none())
        {
            return Err(bad(
                "expiry_date",
                &format!("hàng theo lô \"{}\" phải có hạn dùng", l.product_name),
            ));
        }
        let (paid, debt) = (before.paid.unwrap_or(0), before.debt.unwrap_or(0));
        let supplier = match (&before.supplier_id, debt > 0) {
            (Some(sid), _) => {
                check_supplier(ctx.tx, sid)?;
                Some(sid.as_str())
            }
            (None, true) => {
                return Err(bad("supplier_id", "phiếu còn nợ phải có nhà cung cấp"));
            }
            (None, false) => None,
        };

        let totals: Vec<i64> = before
            .lines
            .iter()
            .map(|l| l.line_total.unwrap_or(0))
            .collect();
        let alloc = allocate_discount(&totals, before.discount.unwrap_or(0));
        for (i, l) in before.lines.iter().enumerate() {
            let base = base_qty(l.qty_milli, l.factor_milli)?;
            // Mọi lỗi của `post` làm cả giao dịch rollback.
            ledger::post(
                ctx,
                &Movement {
                    product_id: &l.product_id,
                    lot: lot_ref(l)?,
                    qty_delta_milli: base,
                    kind: MovementKind::Purchase,
                    ref_type: "purchase_order",
                    ref_id: &before.id,
                    ref_line_id: Some(&l.id),
                    amount: Some(totals[i] - alloc[i]),
                },
            )?;
            set_last_purchase_price(ctx, &l.unit_id, l.unit_price.unwrap_or(0))?;
        }
        if debt > 0
            && let Some(sid) = supplier
        {
            add_supplier_debt(
                ctx,
                sid,
                debt,
                "purchase",
                Some("purchase_order"),
                Some(&before.id),
                &format!("Nhập hàng {}", before.code),
            )?;
        }
        if paid > 0 {
            cash::record(
                ctx,
                NewCashEntry {
                    kind: CashKind::Payment,
                    method: before.paid_method,
                    amount: paid,
                    category: "purchase",
                    ref_type: Some("purchase_order"),
                    ref_id: Some(&before.id),
                    partner_type: supplier.map(|_| "supplier"),
                    partner_id: supplier,
                    shift_id: None,
                    note: format!("Thanh toán phiếu nhập {}", before.code),
                },
            )?;
        }
        set_status(ctx, id, PurchaseStatus::Completed, true)?;
        let after = load(ctx.tx, id)?;
        audit::record(
            ctx,
            "purchase.complete",
            "purchase_order",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn cancel(db: &mut Db, actor: &Actor, id: &str) -> Result<PurchaseOrder, CoreError> {
    actor.require(Permission::PurchaseComplete)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        match before.status {
            PurchaseStatus::Cancelled => {
                return Err(bad("status", "phiếu nhập đã huỷ"));
            }
            PurchaseStatus::Draft => {
                set_status(ctx, id, PurchaseStatus::Cancelled, false)?;
            }
            PurchaseStatus::Completed => cancel_completed(ctx, &before)?,
        }
        let after = load(ctx.tx, id)?;
        audit::record(
            ctx,
            "purchase.cancel",
            "purchase_order",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

/// Đảo sổ của phiếu đã hoàn thành.
fn cancel_completed(ctx: &WriteCtx, o: &PurchaseOrder) -> Result<(), CoreError> {
    let returns: i64 = ctx.tx.query_row(
        "SELECT COUNT(*) FROM purchase_returns WHERE purchase_order_id = ?1 \
         AND status != 'cancelled' AND deleted_at IS NULL",
        [&o.id],
        |r| r.get(0),
    )?;
    if returns > 0 {
        return Err(bad(
            "status",
            "phiếu đã có phiếu trả hàng NCC, không thể huỷ",
        ));
    }
    // Đảo đúng các dòng sổ gốc (cùng hàng, cùng lô, số lượng và giá trị đối nhau), không tính
    // lại từ hệ số đơn vị hiện tại hay giá bình quân hiện tại (M2-R8).
    type Original = (String, Option<String>, i64, i64, Option<String>);
    let originals: Vec<Original> = {
        let mut stmt = ctx.tx.prepare(
            "SELECT product_id, lot_id, qty_delta_milli, value_delta, ref_line_id \
             FROM stock_ledger WHERE ref_type = 'purchase_order' AND ref_id = ?1 \
             AND kind = 'purchase' AND deleted_at IS NULL ORDER BY created_at DESC, rowid DESC",
        )?;
        stmt.query_map([&o.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?
    };
    // Các dòng `cost_adjust` ghi lúc nhập cũng phải đảo (đọc trước khi đảo vì việc đảo có thể
    // tự ghi thêm dòng `cost_adjust` cùng tham chiếu).
    let adjusts: Vec<String> = {
        let mut stmt = ctx.tx.prepare(
            "SELECT id FROM stock_ledger WHERE ref_type = 'purchase_order' AND ref_id = ?1 \
             AND kind = 'cost_adjust' AND deleted_at IS NULL ORDER BY created_at DESC, rowid DESC",
        )?;
        stmt.query_map([&o.id], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    for (product_id, lot_id, qty, value, line_id) in &originals {
        let res = ledger::post(
            ctx,
            &Movement {
                product_id,
                lot: match lot_id {
                    Some(id) => LotRef::Existing(id.clone()),
                    None => LotRef::None,
                },
                qty_delta_milli: -qty,
                kind: MovementKind::PurchaseCancel,
                ref_type: "purchase_order",
                ref_id: &o.id,
                ref_line_id: line_id.as_deref(),
                amount: Some(*value),
            },
        );
        match res {
            Ok(_) => {}
            Err(CoreError::ValidationFailed { field, reason })
                if field == "qty_milli" && reason == "vượt tồn" =>
            {
                let name = o
                    .lines
                    .iter()
                    .find(|l| &l.product_id == product_id)
                    .map_or("", |l| l.product_name.as_str());
                return Err(bad(
                    "status",
                    &format!(
                        "không đủ tồn của \"{name}\" để huỷ phiếu nhập (đã xuất hoặc trả bớt)"
                    ),
                ));
            }
            Err(e) => return Err(e),
        }
    }
    for id in &adjusts {
        ledger::reverse_cost_adjust(ctx, id)?;
    }
    let debt = o.debt.unwrap_or(0);
    if debt > 0
        && let Some(sid) = &o.supplier_id
    {
        add_supplier_debt(
            ctx,
            sid,
            -debt,
            "purchase_cancel",
            Some("purchase_order"),
            Some(&o.id),
            &format!("Huỷ phiếu nhập {}", o.code),
        )?;
    }
    let paid = o.paid.unwrap_or(0);
    if paid > 0 {
        cash::record(
            ctx,
            NewCashEntry {
                kind: CashKind::Receipt,
                method: o.paid_method,
                amount: paid,
                category: "purchase",
                ref_type: Some("purchase_order"),
                ref_id: Some(&o.id),
                partner_type: o.supplier_id.as_ref().map(|_| "supplier"),
                partner_id: o.supplier_id.as_deref(),
                shift_id: None,
                note: format!("Hoàn tiền huỷ phiếu nhập {}", o.code),
            },
        )?;
    }
    set_status(ctx, &o.id, PurchaseStatus::Cancelled, false)
}

#[cfg(test)]
mod tests {
    use super::allocate_discount;

    fn check(totals: &[i64], discount: i64) -> Vec<i64> {
        let a = allocate_discount(totals, discount);
        assert_eq!(a.iter().sum::<i64>(), discount, "{totals:?} {discount}");
        for (x, t) in a.iter().zip(totals) {
            assert!((0..=*t).contains(x), "{a:?} vs {totals:?}");
        }
        a
    }

    #[test]
    fn four_ones_discount_two() {
        assert_eq!(check(&[1, 1, 1, 1], 2), [0, 0, 1, 1]);
    }

    #[test]
    fn zero_total_line_gets_nothing() {
        let a = check(&[0, 5, 0, 3], 4);
        assert_eq!((a[0], a[2]), (0, 0));
        check(&[0, 1, 0], 1);
    }

    #[test]
    fn seven_uneven_lines() {
        let totals = [13, 7, 101, 1, 55, 2, 999];
        for d in [0, 1, 2, 7, 100, 555, 1177] {
            check(&totals, d);
        }
    }

    #[test]
    fn discount_equals_subtotal() {
        let totals = [3, 0, 9, 1];
        assert_eq!(check(&totals, 13), totals);
    }

    #[test]
    fn proportional_exact() {
        assert_eq!(check(&[100_000, 200_000], 30_000), [10_000, 20_000]);
    }
}
