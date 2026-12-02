//! Hoá đơn bán hàng: thanh toán (idempotent theo `id` do client sinh), xem, danh sách, huỷ và dữ
//! liệu in.
//!
//! Thanh toán chạy trong một transaction: kiểm tra dòng, giảm giá theo quyền, xuất kho FEFO qua
//! `inventory::ledger::post(Sale)`, ghi phiếu thu và công nợ khách. Gặp lại `id` đã có thì trả
//! đúng hoá đơn cũ mà không kiểm tra hay ghi gì thêm (Review Focus 1).

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::add_customer_debt;
use super::lookup::{SaleProduct, SaleUnit, sale_unit_checked, weighed_by_plu};
use super::scale::{ScaleRead, parse_scale};
use super::settings::{self, ScaleSettings};
use super::vietqr::{VietQrInput, payload, take_reserved_code};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::cash::{
    CashKind, MAX_MONEY, NewCashEntry, PayMethod, auto_source, open_shift_id, record, today_local,
};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{is_uuid_v7, new_id};
use crate::inventory::costing::round_div;
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind, valid_date};
use crate::inventory::settings as inventory_settings;
use crate::purchasing::orders::allocate_discount;
use crate::store::get_store_info;
use crate::text::normalize_barcode;

/// Số dòng tối đa của một hoá đơn.
const MAX_LINES: usize = 300;
const MAX_NOTE: usize = 500;

/// Giảm giá của một dòng hoặc cả đơn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscountInput {
    /// Số tiền (VND), `0..=thành tiền`.
    Amount(i64),
    /// Phần trăm nguyên `0..=100` (S5).
    Percent(u8),
}

#[derive(Debug, Clone)]
pub struct CheckoutLine {
    pub product_id: String,
    pub unit_id: String,
    /// Số lượng theo đơn vị `unit_id` × 1000. Dòng mã cân phải khớp tem.
    pub qty_milli: i64,
    /// `None` = giá bán của đơn vị; khác giá bán thì cần `product.edit_price` (S6).
    pub unit_price: Option<i64>,
    pub discount: Option<DiscountInput>,
    /// Mã cân đã quét (lấy từ tra hàng bán).
    pub scale_code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Checkout {
    /// UUID v7 do client sinh; gửi lại cùng `id` thì trả hoá đơn cũ.
    pub id: String,
    pub customer_id: Option<String>,
    pub lines: Vec<CheckoutLine>,
    /// Giảm giá cả đơn, tính trên tổng sau giảm giá dòng.
    pub discount: Option<DiscountInput>,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub note: String,
    /// Tổng (VND) quầy đã hiện cho khách. Có thì phải bằng tổng máy chính tính lại, khác thì
    /// `PRICE_CHANGED` và không ghi gì (giá bán đổi trong lúc hoá đơn chờ). Gửi lại `id` đã có thì
    /// không so.
    pub expected_total: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceStatus {
    Completed,
    Cancelled,
}

impl InvoiceStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            InvoiceStatus::Completed => "completed",
            InvoiceStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Result<InvoiceStatus, CoreError> {
        match s {
            "completed" => Ok(InvoiceStatus::Completed),
            "cancelled" => Ok(InvoiceStatus::Cancelled),
            other => Err(CoreError::Database(format!(
                "trạng thái hoá đơn lạ: {other}"
            ))),
        }
    }
}

/// Phần xuất kho của một dòng từ một lô (hoặc phần không theo lô / không rõ lô).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceLineLot {
    /// `None`: hàng không theo lô, hoặc phần "không rõ lô" (bán vượt tồn hàng theo lô).
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_milli_base: i64,
    /// `None` khi thiếu `product.view_cost`.
    pub cost_value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceLine {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub qty_milli: i64,
    pub base_qty_milli: i64,
    /// Giá bán của đơn vị lúc bán.
    pub list_price: i64,
    pub unit_price: i64,
    pub discount: i64,
    /// Thành tiền sau giảm giá dòng.
    pub line_total: i64,
    /// Phần giảm giá cả đơn phân bổ vào dòng.
    pub alloc_discount: i64,
    /// `line_total − alloc_discount`.
    pub net_total: i64,
    /// `None` khi thiếu `product.view_cost`.
    pub cost_value: Option<i64>,
    /// Đã trả (phiếu trả chưa huỷ), theo đơn vị của dòng × 1000.
    pub returned_qty_milli: i64,
    pub returned_amount: i64,
    pub scale_code: Option<String>,
    /// Theo đúng thứ tự đã xuất (FEFO).
    pub lots: Vec<InvoiceLineLot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    pub id: String,
    pub code: String,
    pub status: InvoiceStatus,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub shift_id: String,
    pub device_id: String,
    pub cashier_id: Option<String>,
    pub cashier_name: Option<String>,
    /// Tổng thành tiền các dòng (sau giảm giá dòng).
    pub subtotal: i64,
    /// Giảm giá cả đơn (VND).
    pub discount: i64,
    pub discount_pct: Option<u8>,
    pub total: i64,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub change_amount: i64,
    pub debt_amount: i64,
    pub note: String,
    pub lines: Vec<InvoiceLine>,
    /// UTC ISO.
    pub created_at: String,
    pub cancelled_at: Option<String>,
    pub cancel_reason: Option<String>,
    /// Số phiếu trả hàng chưa huỷ của hoá đơn.
    pub active_return_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutResult {
    pub invoice: Invoice,
    /// `true` khi `id` đã có: trả hoá đơn cũ, không ghi gì.
    pub replayed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct InvoiceQuery {
    /// Đầu mã hoá đơn (`HD…`) hoặc đầu số điện thoại khách (≥ 3 chữ số).
    pub q: Option<String>,
    /// Ngày tạo (giờ máy) từ, `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày tạo (giờ máy) đến, `YYYY-MM-DD`.
    pub to: Option<String>,
    pub status: Option<InvoiceStatus>,
    pub customer_id: Option<String>,
    pub shift_id: Option<String>,
    pub cashier_id: Option<String>,
    pub cursor: Option<String>,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceSummary {
    pub id: String,
    pub code: String,
    pub status: InvoiceStatus,
    pub customer_name: Option<String>,
    pub cashier_name: Option<String>,
    pub total: i64,
    pub debt_amount: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptLine {
    pub name: String,
    pub unit_name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub line_total: i64,
}

/// Dữ liệu in hoá đơn nhiệt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub store_name: String,
    pub store_address: String,
    pub store_phone: String,
    pub code: String,
    pub created_at: String,
    pub cashier_name: String,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub lines: Vec<ReceiptLine>,
    pub subtotal: i64,
    pub discount: i64,
    pub total: i64,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub change_amount: i64,
    pub debt_amount: i64,
    pub footer: String,
    pub show_barcode: bool,
    /// Chuỗi VietQR (số tiền = tổng hoá đơn, nội dung = mã HD) khi bật `show_transfer_qr` và đã
    /// cài VietQR (S17).
    pub transfer_qr: Option<String>,
    pub cancelled: bool,
    /// Logo cửa hàng (PNG xám base64) khi đã tải lên và bật `show_logo` (T21).
    pub logo: Option<String>,
}

fn has_cost(actor: &Actor) -> bool {
    actor.permissions.contains(&Permission::ProductViewCost)
}

/// Xem hoá đơn: cần `sale.sell` hoặc `sale.return`.
fn require_view(actor: &Actor) -> Result<(), CoreError> {
    if actor.permissions.contains(&Permission::SaleReturn) {
        Ok(())
    } else {
        actor.require(Permission::SaleSell)
    }
}

fn bad(field: &str, reason: &str) -> CoreError {
    CoreError::validation(field, reason)
}

/// Gắn tiền tố `lines[i].` vào field của lỗi dòng; `NOT_FOUND` (không có hàng) thành lỗi field
/// `lines[i].product_id`.
fn line_err(i: usize, e: CoreError) -> CoreError {
    match e {
        CoreError::ValidationFailed { field, reason } => CoreError::ValidationFailed {
            field: format!("lines[{i}].{field}"),
            reason,
        },
        CoreError::NotFound => bad(&format!("lines[{i}].product_id"), "không tìm thấy hàng"),
        other => other,
    }
}

/// Số lượng quy ra đơn vị cơ bản; phải chia hết (K1).
fn base_qty(qty_milli: i64, factor_milli: i64) -> Result<i64, CoreError> {
    let prod = i128::from(qty_milli) * i128::from(factor_milli);
    if prod % 1000 != 0 {
        return Err(bad(
            "qty_milli",
            "số lượng quy ra đơn vị cơ bản phải là số nguyên phần nghìn",
        ));
    }
    i64::try_from(prod / 1000).map_err(|_| bad("qty_milli", "số lượng quá lớn"))
}

/// `(số tiền giảm, phần trăm nếu giảm theo %)` trên `gross`.
fn discount_of(
    d: Option<DiscountInput>,
    gross: i64,
    field: &str,
) -> Result<(i64, Option<u8>), CoreError> {
    match d {
        None => Ok((0, None)),
        Some(DiscountInput::Amount(a)) if (0..=gross).contains(&a) => Ok((a, None)),
        Some(DiscountInput::Amount(_)) => Err(bad(field, "giảm giá phải từ 0 đến thành tiền")),
        Some(DiscountInput::Percent(p)) if p <= 100 => {
            Ok((round_div(i128::from(gross) * i128::from(p), 100), Some(p)))
        }
        Some(DiscountInput::Percent(_)) => Err(bad(field, "phần trăm giảm giá từ 0 đến 100")),
    }
}

/// Số tiền giảm tối đa của `cap`% trên `gross`, làm tròn như giảm theo % (`round_div`): giảm
/// đúng `cap`% thì luôn lọt trần dù phần làm tròn lên.
pub(crate) fn cap_amount(cap: u8, gross: i64) -> i64 {
    round_div(i128::from(gross) * i128::from(cap), 100)
}

/// Trần tổng giảm (dòng + cả đơn) trên các dòng có tiền gốc `grosses`: `cap`% của tổng tiền gốc,
/// hoặc tổng trần từng dòng nếu lớn hơn (giảm đúng `cap`% trên nhiều dòng, mỗi dòng làm tròn
/// lên, vẫn lọt trần).
pub(crate) fn cap_total(cap: u8, grosses: &[i64]) -> i64 {
    let whole = cap_amount(cap, grosses.iter().sum());
    let per_line: i64 = grosses.iter().map(|g| cap_amount(cap, *g)).sum();
    whole.max(per_line)
}

/// Một dòng đã kiểm tra, chưa ghi.
struct Prepared {
    product: SaleProduct,
    unit: SaleUnit,
    qty_milli: i64,
    base_qty_milli: i64,
    list_price: i64,
    unit_price: i64,
    gross: i64,
    discount: i64,
    discount_pct: Option<u8>,
    line_total: i64,
    scale_code: Option<String>,
    price_overridden: bool,
}

/// Kiểm tra một dòng. Field lỗi chưa có tiền tố `lines[i].` (xem [`line_err`]).
fn prepare_line(
    conn: &Connection,
    actor: &Actor,
    l: &CheckoutLine,
    scale: &ScaleSettings,
) -> Result<Prepared, CoreError> {
    let (product, unit) = sale_unit_checked(conn, &l.product_id, Some(&l.unit_id))?;
    if l.qty_milli <= 0 {
        return Err(bad("qty_milli", "số lượng phải lớn hơn 0"));
    }
    let scale_code = l
        .scale_code
        .as_deref()
        .map(normalize_barcode)
        .filter(|s| !s.is_empty());
    // Thành tiền in trên tem cân ghi giá.
    let mut label_amount = None;
    if let Some(code) = &scale_code {
        let sc = match parse_scale(code, scale) {
            None => return Err(bad("scale_code", "không phải mã cân")),
            Some(r) => r.map_err(|_| bad("scale_code", "mã cân sai số kiểm tra"))?,
        };
        let owner = weighed_by_plu(conn, &sc.plu)?.map(|(p, _)| p);
        if owner.as_deref() != Some(product.id.as_str()) || unit.factor_milli != 1000 {
            return Err(bad(
                "scale_code",
                "mã cân không phải của hàng và đơn vị này",
            ));
        }
        let qty = match sc.read {
            ScaleRead::Weight { qty_milli } => qty_milli,
            ScaleRead::Price { amount } => {
                if unit.sale_price == 0 {
                    return Err(bad("scale_code", "hàng cân chưa có giá"));
                }
                label_amount = Some(amount);
                round_div(i128::from(amount) * 1000, i128::from(unit.sale_price)).max(1)
            }
        };
        if qty == 0 || label_amount == Some(0) {
            return Err(bad(
                "scale_code",
                "tem cân không có khối lượng hoặc thành tiền",
            ));
        }
        if qty != l.qty_milli {
            return Err(bad("qty_milli", "số lượng khác với tem cân"));
        }
    }
    let base_qty_milli = base_qty(l.qty_milli, unit.factor_milli)?;

    let list_price = unit.sale_price;
    let unit_price = l.unit_price.unwrap_or(list_price);
    if !(0..=MAX_MONEY).contains(&unit_price) {
        return Err(bad(
            "unit_price",
            "đơn giá phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    let price_overridden = unit_price != list_price;
    if price_overridden {
        if label_amount.is_some() {
            return Err(bad(
                "unit_price",
                "không sửa đơn giá của dòng tem cân ghi giá",
            ));
        }
        actor.require(Permission::ProductEditPrice)?;
    }
    let gross = match label_amount {
        Some(a) => a,
        None => round_div(i128::from(l.qty_milli) * i128::from(unit_price), 1000),
    };
    if gross > MAX_MONEY {
        return Err(bad("qty_milli", "thành tiền vượt giới hạn cho phép"));
    }
    let (discount, discount_pct) = discount_of(l.discount, gross, "discount")?;
    Ok(Prepared {
        product,
        unit,
        qty_milli: l.qty_milli,
        base_qty_milli,
        list_price,
        unit_price,
        gross,
        discount,
        discount_pct,
        line_total: gross - discount,
        scale_code,
        price_overridden,
    })
}

/// Chia `base` cần xuất vào các lô theo FEFO: lô hạn gần trước, rồi số lô; phần không theo lô /
/// không rõ lô đứng cuối. Hàng theo lô khi chặn bán hàng hết hạn thì bỏ lô `expiry < hôm nay`.
/// Thiếu tồn: được bán vượt tồn thì phần thiếu vào "lô không rõ" (`None`); không thì
/// `LOT_EXPIRED` khi chỉ còn lô hết hạn, còn lại `STOCK_INSUFFICIENT`.
fn pick_lots(
    conn: &Connection,
    product: &SaleProduct,
    base: i64,
    block_expired: bool,
    may_oversell: bool,
    today: &str,
) -> Result<Vec<(Option<String>, i64)>, CoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT sl.lot_id, sl.qty_milli, l.expiry_date FROM stock_lots sl \
         LEFT JOIN lots l ON l.id = sl.lot_id \
         WHERE sl.product_id = ?1 AND sl.deleted_at IS NULL AND sl.qty_milli > 0 \
         ORDER BY sl.lot_id IS NULL, l.expiry_date, l.lot_no, sl.id",
    )?;
    let cands: Vec<(Option<String>, i64, Option<String>)> = stmt
        .query_map([&product.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut rest = base;
    let mut expired = 0i64;
    let mut parts: Vec<(Option<String>, i64)> = Vec::new();
    for (lot_id, qty, expiry) in cands {
        if rest == 0 {
            break;
        }
        let is_expired = expiry.as_deref().is_some_and(|e| e < today);
        if product.track_lot && block_expired && lot_id.is_some() && is_expired {
            expired += qty;
            continue;
        }
        let q = qty.min(rest);
        parts.push((lot_id, q));
        rest -= q;
    }
    if rest > 0 {
        if may_oversell {
            match parts.last_mut() {
                Some((None, q)) => *q += rest,
                _ => parts.push((None, rest)),
            }
        } else if rest == base && expired > 0 {
            return Err(CoreError::LotExpired {
                product_id: product.id.clone(),
                product_name: product.name.clone(),
            });
        } else {
            return Err(CoreError::StockInsufficient {
                product_id: product.id.clone(),
                product_name: product.name.clone(),
                available_milli: base - rest,
                requested_milli: base,
            });
        }
    }
    Ok(parts)
}

/// Một phần đã xuất kho của dòng hoá đơn.
struct Issued {
    lot_id: Option<String>,
    qty_milli_base: i64,
    cost: i64,
    ledger_id: String,
}

fn invoice_exists(conn: &Connection, id: &str) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM invoices WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// Thanh toán một hoá đơn; cần `sale.sell` (cùng các quyền giảm giá, sửa giá, bán vượt tồn,
/// ghi nợ khi dùng tới). `id` đã có thì trả hoá đơn cũ với `replayed = true`.
pub fn checkout(db: &mut Db, actor: &Actor, c: Checkout) -> Result<CheckoutResult, CoreError> {
    actor.require(Permission::SaleSell)?;
    if !is_uuid_v7(&c.id) {
        return Err(bad("id", "id hoá đơn phải là UUID v7"));
    }
    if c.lines.is_empty() || c.lines.len() > MAX_LINES {
        return Err(bad("lines", "hoá đơn phải có từ 1 đến 300 dòng"));
    }
    let note = c.note.trim().to_string();
    if note.chars().count() > MAX_NOTE {
        return Err(bad("note", "tối đa 500 ký tự"));
    }
    let replayed = db.write(actor, |ctx| {
        // Trước mọi kiểm tra khác: gửi lại cùng id thì không ghi gì (RF1).
        if invoice_exists(ctx.tx, &c.id)? {
            return Ok(true);
        }
        create_tx(ctx, &c, &note)?;
        Ok(false)
    })?;
    Ok(CheckoutResult {
        invoice: load(db.conn(), &c.id, has_cost(actor))?,
        replayed,
    })
}

fn create_tx(ctx: &WriteCtx, c: &Checkout, note: &str) -> Result<(), CoreError> {
    let actor = ctx.actor;
    let conn: &Connection = ctx.tx;
    let shift_id =
        open_shift_id(conn, &actor.device_id)?.ok_or_else(|| bad("shift", "quầy chưa mở ca"))?;
    let sales = settings::get_conn(conn);
    let inventory = inventory_settings::get_conn(conn);

    let mut lines = Vec::with_capacity(c.lines.len());
    for (i, l) in c.lines.iter().enumerate() {
        lines.push(prepare_line(conn, actor, l, &sales.scale).map_err(|e| line_err(i, e))?);
    }
    let line_discounts: i64 = lines.iter().map(|l| l.discount).sum();
    let subtotal: i64 = lines.iter().map(|l| l.line_total).sum();
    if subtotal > MAX_MONEY {
        return Err(bad("lines", "tổng tiền vượt giới hạn cho phép"));
    }
    let (header_discount, header_pct) = discount_of(c.discount, subtotal, "discount")?;
    let total = subtotal - header_discount;
    if let Some(expected) = c.expected_total
        && expected != total
    {
        return Err(CoreError::PriceChanged {
            expected_total: expected,
            actual_total: total,
        });
    }

    // Giảm giá theo quyền (S5): trần áp cho từng dòng và cho tổng giảm so với tổng tiền gốc.
    let cap = actor.discount_max_pct.unwrap_or(100);
    if line_discounts + header_discount > 0 {
        actor.require(Permission::SaleDiscount)?;
        let denied = || CoreError::PermissionDenied {
            permission: Permission::SaleDiscount.as_str().to_string(),
        };
        let line_over = lines.iter().any(|l| match l.discount_pct {
            Some(p) => p > cap,
            None => l.discount > cap_amount(cap, l.gross),
        });
        let grosses: Vec<i64> = lines.iter().map(|l| l.gross).collect();
        if line_over || line_discounts + header_discount > cap_total(cap, &grosses) {
            return Err(denied());
        }
    }
    let line_totals: Vec<i64> = lines.iter().map(|l| l.line_total).collect();
    let alloc = allocate_discount(&line_totals, header_discount);

    if !(0..=MAX_MONEY).contains(&c.paid_cash) {
        return Err(bad(
            "paid_cash",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    if !(0..=MAX_MONEY).contains(&c.paid_transfer) {
        return Err(bad(
            "paid_transfer",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    if c.paid_transfer > total {
        return Err(bad(
            "paid_transfer",
            "tiền chuyển khoản không được vượt tổng hoá đơn",
        ));
    }
    let paid = c.paid_cash + c.paid_transfer;
    let change = (paid - total).max(0);
    let debt = (total - paid).max(0);

    let customer_id = c
        .customer_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(cid) = customer_id {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM customers WHERE id = ?1 AND deleted_at IS NULL",
                [cid],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(bad("customer_id", "không tìm thấy khách hàng"));
        }
    }
    if debt > 0 {
        if customer_id.is_none() {
            return Err(bad(
                "customer_id",
                "khách trả thiếu: phải chọn khách hàng để ghi nợ",
            ));
        }
        actor.require(Permission::SaleCustomerDebt)?;
    }

    // Xuất kho trước (dòng sổ chỉ tham chiếu id), rồi mới ghi hoá đơn với giá vốn đã biết.
    let may_oversell = sales.allow_sell_beyond_stock
        && actor.permissions.contains(&Permission::SaleSellOutOfStock);
    let today = today_local();
    let line_ids: Vec<String> = lines.iter().map(|_| new_id()).collect();
    let mut issued: Vec<Vec<Issued>> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let parts = pick_lots(
            conn,
            &l.product,
            l.base_qty_milli,
            inventory.block_expired_sale,
            may_oversell,
            &today,
        )?;
        let mut out = Vec::with_capacity(parts.len());
        for (lot_id, q) in parts {
            let posted = ledger::post(
                ctx,
                &Movement {
                    product_id: &l.product.id,
                    lot: lot_id.clone().map_or(LotRef::None, LotRef::Existing),
                    qty_delta_milli: -q,
                    kind: MovementKind::Sale,
                    ref_type: "invoice",
                    ref_id: &c.id,
                    ref_line_id: Some(&line_ids[i]),
                    amount: None,
                },
            )?;
            out.push(Issued {
                lot_id,
                qty_milli_base: q,
                cost: -posted.value_delta,
                ledger_id: posted.ledger_id,
            });
        }
        issued.push(out);
    }

    let code = match take_reserved_code(ctx, &c.id)? {
        Some(code) => code,
        None => next_code(ctx, "HD")?,
    };
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO invoices(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, code, customer_id, shift_id, device_id, cashier_id, subtotal, \
         discount, discount_pct, total, paid_cash, paid_transfer, change_amount, debt_amount, \
         status, note) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
         ?17, ?18, 'completed', ?19)",
        params![
            c.id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            code,
            customer_id,
            shift_id,
            actor.device_id,
            actor.user_id,
            subtotal,
            header_discount,
            header_pct,
            total,
            c.paid_cash,
            c.paid_transfer,
            change,
            debt,
            note
        ],
    )?;
    for (i, l) in lines.iter().enumerate() {
        let cost: i64 = issued[i].iter().map(|p| p.cost).sum();
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO invoice_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, invoice_id, product_id, unit_id, sku, product_name, unit_name, \
             factor_milli, qty_milli, base_qty_milli, list_price, unit_price, discount, \
             discount_pct, line_total, alloc_discount, net_total, cost_value, scale_code, sort) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
             ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
            params![
                line_ids[i],
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                c.id,
                l.product.id,
                l.unit.unit_id,
                l.product.sku,
                l.product.name,
                l.unit.name,
                l.unit.factor_milli,
                l.qty_milli,
                l.base_qty_milli,
                l.list_price,
                l.unit_price,
                l.discount,
                l.discount_pct,
                l.line_total,
                alloc[i],
                l.line_total - alloc[i],
                cost,
                l.scale_code,
                i as i64
            ],
        )?;
        for p in &issued[i] {
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO invoice_line_lots(id, store_id, created_at, updated_at, \
                 row_version, updated_by_device, line_id, lot_id, qty_milli_base, cost_value, \
                 ledger_id) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    new_id(),
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    line_ids[i],
                    p.lot_id,
                    p.qty_milli_base,
                    p.cost,
                    p.ledger_id
                ],
            )?;
        }
    }

    // Tiền mặt ghi số thực nhận (`paid_cash − change`, S19); cả hai phiếu gắn ca của két.
    let partner_type = customer_id.map(|_| "customer");
    let cash_in = c.paid_cash - change;
    for (method, amount) in [
        (PayMethod::Cash, cash_in),
        (PayMethod::Transfer, c.paid_transfer),
    ] {
        if amount > 0 {
            record(
                ctx,
                NewCashEntry {
                    kind: CashKind::Receipt,
                    method,
                    amount,
                    category: "sale",
                    ref_type: Some("invoice"),
                    ref_id: Some(&c.id),
                    partner_type,
                    partner_id: customer_id,
                    shift_id: Some(&shift_id),
                    note: format!("Thu tiền hoá đơn {code}"),
                },
            )?;
        }
    }
    if let (true, Some(cid)) = (debt > 0, customer_id) {
        add_customer_debt(
            ctx,
            cid,
            debt,
            "sale",
            Some("invoice"),
            Some(&c.id),
            &format!("Bán nợ hoá đơn {code}"),
        )?;
    }

    let touched: Vec<serde_json::Value> = lines
        .iter()
        .filter(|l| l.price_overridden || l.discount > 0)
        .map(|l| {
            json!({
                "sku": l.product.sku,
                "list_price": l.list_price,
                "unit_price": l.unit_price,
                "discount": l.discount,
            })
        })
        .collect();
    if !touched.is_empty() || header_discount > 0 {
        audit::record(
            ctx,
            "invoice.discount",
            "invoice",
            &c.id,
            None,
            Some(json!({
                "code": code,
                "cap": cap,
                "header": header_discount,
                "header_pct": header_pct,
                "lines": touched,
            })),
        )?;
    }
    Ok(())
}

/// Đọc đủ một hoá đơn; `with_cost = false` thì bỏ `cost_value` ở dòng và lô.
fn load(conn: &Connection, id: &str, with_cost: bool) -> Result<Invoice, CoreError> {
    let head = conn
        .query_row(
            "SELECT i.id, i.code, i.status, i.customer_id, c.name, c.phone, i.shift_id, \
             i.device_id, i.cashier_id, u.display_name, i.subtotal, i.discount, \
             i.discount_pct, i.total, i.paid_cash, i.paid_transfer, i.change_amount, \
             i.debt_amount, i.note, i.created_at, i.cancelled_at, i.cancel_reason, \
             (SELECT COUNT(*) FROM sale_returns r WHERE r.invoice_id = i.id \
              AND r.status = 'completed' AND r.deleted_at IS NULL) \
             FROM invoices i \
             LEFT JOIN customers c ON c.id = i.customer_id \
             LEFT JOIN users u ON u.id = i.cashier_id \
             WHERE i.id = ?1 AND i.deleted_at IS NULL",
            [id],
            |r| {
                let status: String = r.get(2)?;
                let phone: Option<String> = r.get(5)?;
                Ok((
                    status,
                    Invoice {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: InvoiceStatus::Completed,
                        customer_id: r.get(3)?,
                        customer_name: r.get(4)?,
                        customer_phone: phone.filter(|p| !p.is_empty()),
                        shift_id: r.get(6)?,
                        device_id: r.get(7)?,
                        cashier_id: r.get(8)?,
                        cashier_name: r.get(9)?,
                        subtotal: r.get(10)?,
                        discount: r.get(11)?,
                        discount_pct: r.get(12)?,
                        total: r.get(13)?,
                        paid_cash: r.get(14)?,
                        paid_transfer: r.get(15)?,
                        change_amount: r.get(16)?,
                        debt_amount: r.get(17)?,
                        note: r.get(18)?,
                        lines: Vec::new(),
                        created_at: r.get(19)?,
                        cancelled_at: r.get(20)?,
                        cancel_reason: r.get(21)?,
                        active_return_count: r.get(22)?,
                    },
                ))
            },
        )
        .optional()?;
    let Some((status, mut inv)) = head else {
        return Err(CoreError::NotFound);
    };
    inv.status = InvoiceStatus::parse(&status)?;

    let mut stmt = conn.prepare_cached(
        "SELECT l.id, l.product_id, l.sku, l.product_name, l.unit_id, l.unit_name, \
         l.factor_milli, l.qty_milli, l.base_qty_milli, l.list_price, l.unit_price, l.discount, \
         l.line_total, l.alloc_discount, l.net_total, l.cost_value, l.scale_code, \
         COALESCE((SELECT SUM(rl.qty_milli) FROM sale_return_lines rl \
                   JOIN sale_returns r ON r.id = rl.return_id \
                   WHERE rl.invoice_line_id = l.id AND rl.deleted_at IS NULL \
                   AND r.status = 'completed' AND r.deleted_at IS NULL), 0), \
         COALESCE((SELECT SUM(rl.amount) FROM sale_return_lines rl \
                   JOIN sale_returns r ON r.id = rl.return_id \
                   WHERE rl.invoice_line_id = l.id AND rl.deleted_at IS NULL \
                   AND r.status = 'completed' AND r.deleted_at IS NULL), 0) \
         FROM invoice_lines l WHERE l.invoice_id = ?1 AND l.deleted_at IS NULL \
         ORDER BY l.sort, l.id",
    )?;
    let mut lines: Vec<InvoiceLine> = stmt
        .query_map([id], |r| {
            Ok(InvoiceLine {
                id: r.get(0)?,
                product_id: r.get(1)?,
                sku: r.get(2)?,
                product_name: r.get(3)?,
                unit_id: r.get(4)?,
                unit_name: r.get(5)?,
                factor_milli: r.get(6)?,
                qty_milli: r.get(7)?,
                base_qty_milli: r.get(8)?,
                list_price: r.get(9)?,
                unit_price: r.get(10)?,
                discount: r.get(11)?,
                line_total: r.get(12)?,
                alloc_discount: r.get(13)?,
                net_total: r.get(14)?,
                cost_value: with_cost.then_some(r.get::<_, i64>(15)).transpose()?,
                scale_code: r.get(16)?,
                returned_qty_milli: r.get(17)?,
                returned_amount: r.get(18)?,
                lots: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut lot_stmt = conn.prepare_cached(
        "SELECT ll.lot_id, lt.lot_no, lt.expiry_date, ll.qty_milli_base, ll.cost_value \
         FROM invoice_line_lots ll LEFT JOIN lots lt ON lt.id = ll.lot_id \
         WHERE ll.line_id = ?1 AND ll.deleted_at IS NULL ORDER BY ll.rowid",
    )?;
    for line in &mut lines {
        line.lots = lot_stmt
            .query_map([&line.id], |r| {
                Ok(InvoiceLineLot {
                    lot_id: r.get(0)?,
                    lot_no: r.get(1)?,
                    expiry_date: r.get(2)?,
                    qty_milli_base: r.get(3)?,
                    cost_value: with_cost.then_some(r.get::<_, i64>(4)).transpose()?,
                })
            })?
            .collect::<Result<_, _>>()?;
    }
    inv.lines = lines;
    Ok(inv)
}

/// Chi tiết hoá đơn; cần `sale.sell` hoặc `sale.return`. `cost_value` là `None` khi thiếu
/// `product.view_cost`.
pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Invoice, CoreError> {
    require_view(actor)?;
    load(db.conn(), id, has_cost(actor))
}

/// Danh sách hoá đơn, mới nhất trước, keyset theo `(created_at, id)`; cần `sale.sell` hoặc
/// `sale.return`.
pub fn list(db: &Db, actor: &Actor, q: InvoiceQuery) -> Result<Page<InvoiceSummary>, CoreError> {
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
    // `q`: đầu mã hoá đơn (chỉ giữ chữ và số, in hoa), hoặc đầu số điện thoại khi `q` toàn chữ
    // số (bỏ khoảng trắng, dấu chấm, gạch) và dài từ 3.
    let raw = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let (code_prefix, phone_prefix) = match raw {
        None => (None, None),
        Some(s) => {
            let code: String = s
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_uppercase();
            let phone = s
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '.' | '-' | '+'))
                .then(|| s.chars().filter(char::is_ascii_digit).collect::<String>())
                .filter(|d| d.len() >= 3);
            if code.is_empty() && phone.is_none() {
                return Ok(Page {
                    items: Vec::new(),
                    next_cursor: None,
                });
            }
            (Some(code).filter(|c| !c.is_empty()), phone)
        }
    };
    let filtered = code_prefix.is_some() || phone_prefix.is_some();
    let mut stmt = db.conn().prepare(
        "SELECT i.id, i.code, i.status, c.name, u.display_name, i.total, i.debt_amount, \
         i.created_at \
         FROM invoices i \
         LEFT JOIN customers c ON c.id = i.customer_id \
         LEFT JOIN users u ON u.id = i.cashier_id \
         WHERE i.deleted_at IS NULL \
           AND (?1 = 0 OR i.code LIKE ?2 || '%' OR c.phone_digits LIKE ?3 || '%') \
           AND (?4 IS NULL OR date(i.created_at, 'localtime') >= ?4) \
           AND (?5 IS NULL OR date(i.created_at, 'localtime') <= ?5) \
           AND (?6 IS NULL OR i.status = ?6) \
           AND (?7 IS NULL OR i.customer_id = ?7) \
           AND (?8 IS NULL OR i.shift_id = ?8) \
           AND (?9 IS NULL OR i.cashier_id = ?9) \
           AND (?10 IS NULL OR (i.created_at, i.id) < (?10, ?11)) \
         ORDER BY i.created_at DESC, i.id DESC LIMIT ?12",
    )?;
    let rows: Vec<(InvoiceSummary, String)> = stmt
        .query_map(
            params![
                filtered,
                code_prefix,
                phone_prefix,
                q.from,
                q.to,
                q.status.map(|s| s.as_str()),
                q.customer_id,
                q.shift_id,
                q.cashier_id,
                after_at,
                after_id,
                limit + 1
            ],
            |r| {
                Ok((
                    InvoiceSummary {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: InvoiceStatus::Completed,
                        customer_name: r.get(3)?,
                        cashier_name: r.get(4)?,
                        total: r.get(5)?,
                        debt_amount: r.get(6)?,
                        created_at: r.get(7)?,
                    },
                    r.get(2)?,
                ))
            },
        )?
        .collect::<Result<_, _>>()?;
    let mut items = Vec::with_capacity(rows.len());
    for (mut s, status) in rows {
        s.status = InvoiceStatus::parse(&status)?;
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

fn cancel_audit_json(inv: &Invoice) -> serde_json::Value {
    json!({
        "code": inv.code,
        "status": inv.status.as_str(),
        "customer_id": inv.customer_id,
        "total": inv.total,
        "paid_cash": inv.paid_cash,
        "paid_transfer": inv.paid_transfer,
        "change_amount": inv.change_amount,
        "debt_amount": inv.debt_amount,
        "cancelled_at": inv.cancelled_at,
        "cancel_reason": inv.cancel_reason,
    })
}

/// Huỷ hoá đơn; cần `sale.cancel`, `reason` dài 1..=200 (field `reason`). Hoá đơn còn phiếu trả
/// chưa huỷ thì lỗi field `status` (huỷ các phiếu trả trước). Nhập lại kho đúng các dòng sổ
/// `sale` gốc (cùng lô, cùng giá trị, `restore_out`), lập phiếu chi `sale_cancel` đối ứng từng
/// phiếu thu của hoá đơn (ca đang mở của két, không có thì quỹ cửa hàng), trừ lại nợ khách.
/// Audit `invoice.cancel` gồm trước / sau và lý do.
pub fn cancel(db: &mut Db, actor: &Actor, id: &str, reason: &str) -> Result<Invoice, CoreError> {
    actor.require(Permission::SaleCancel)?;
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 200 {
        return Err(bad("reason", "lý do huỷ dài từ 1 đến 200 ký tự"));
    }
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id, true)?;
        if before.status == InvoiceStatus::Cancelled {
            return Err(bad("status", "hoá đơn đã huỷ"));
        }
        let active: Vec<String> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT code FROM sale_returns WHERE invoice_id = ?1 AND status = 'completed' \
                 AND deleted_at IS NULL ORDER BY created_at, rowid",
            )?;
            stmt.query_map([id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        if !active.is_empty() {
            return Err(bad(
                "status",
                &format!("huỷ phiếu trả {} trước", active.join(", ")),
            ));
        }

        type Original = (String, Option<String>, i64, i64, Option<String>);
        let originals: Vec<Original> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT product_id, lot_id, qty_delta_milli, value_delta, ref_line_id \
                 FROM stock_ledger WHERE ref_type = 'invoice' AND ref_id = ?1 AND kind = 'sale' \
                 AND deleted_at IS NULL ORDER BY created_at DESC, rowid DESC",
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
                    kind: MovementKind::SaleCancel,
                    ref_type: "invoice",
                    ref_id: id,
                    ref_line_id: line_id.as_deref(),
                    amount: Some(-value),
                },
            )?;
        }

        let receipts: Vec<(String, i64, Option<String>, Option<String>)> = {
            let mut stmt = ctx.tx.prepare(
                "SELECT method, amount, partner_type, partner_id FROM cash_entries \
                 WHERE ref_type = 'invoice' AND ref_id = ?1 AND category = 'sale' \
                 AND kind = 'receipt' AND deleted_at IS NULL ORDER BY rowid",
            )?;
            stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<_, _>>()?
        };
        let shift_id = auto_source(ctx)?;
        for (method, amount, partner_type, partner_id) in &receipts {
            let method = PayMethod::parse(method)
                .ok_or_else(|| CoreError::Database(format!("hình thức thanh toán lạ: {method}")))?;
            record(
                ctx,
                NewCashEntry {
                    kind: CashKind::Payment,
                    method,
                    amount: *amount,
                    category: "sale_cancel",
                    ref_type: Some("invoice"),
                    ref_id: Some(id),
                    partner_type: partner_type.as_deref(),
                    partner_id: partner_id.as_deref(),
                    shift_id: shift_id.as_deref(),
                    note: format!("Hoàn tiền huỷ hoá đơn {}", before.code),
                },
            )?;
        }
        if let (true, Some(cid)) = (before.debt_amount > 0, before.customer_id.as_deref()) {
            add_customer_debt(
                ctx,
                cid,
                -before.debt_amount,
                "sale_cancel",
                Some("invoice"),
                Some(id),
                &format!("Huỷ hoá đơn {}", before.code),
            )?;
        }
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE invoices SET status = 'cancelled', cancelled_at = ?1, cancelled_by = ?2, \
             cancel_reason = ?3, updated_at = ?1, row_version = ?4, updated_by_device = ?5 \
             WHERE id = ?6",
            params![
                s.now,
                ctx.actor.user_id,
                reason,
                s.row_version,
                s.device_id,
                id
            ],
        )?;
        let after = load(ctx.tx, id, true)?;
        audit::record(
            ctx,
            "invoice.cancel",
            "invoice",
            id,
            Some(cancel_audit_json(&before)),
            Some(json!({
                "reason": reason,
                "invoice": cancel_audit_json(&after),
            })),
        )
    })?;
    load(db.conn(), id, has_cost(actor))
}

/// Dữ liệu in hoá đơn; cần `sale.sell`.
pub fn receipt(db: &Db, actor: &Actor, id: &str) -> Result<Receipt, CoreError> {
    actor.require(Permission::SaleSell)?;
    let inv = load(db.conn(), id, false)?;
    let store = get_store_info(db);
    let s = settings::get(db);
    let transfer_qr = match &s.vietqr {
        Some(q) if s.receipt.show_transfer_qr && inv.total > 0 => Some(payload(&VietQrInput {
            bank_bin: &q.bank_bin,
            account_no: &q.account_no,
            amount: Some(inv.total),
            content: &inv.code,
        })?),
        _ => None,
    };
    Ok(Receipt {
        store_name: store.name,
        store_address: store.address,
        store_phone: store.phone,
        code: inv.code,
        created_at: inv.created_at,
        cashier_name: inv.cashier_name.unwrap_or_default(),
        customer_name: inv.customer_name,
        customer_phone: inv.customer_phone,
        lines: inv
            .lines
            .into_iter()
            .map(|l| ReceiptLine {
                name: l.product_name,
                unit_name: l.unit_name,
                qty_milli: l.qty_milli,
                unit_price: l.unit_price,
                discount: l.discount,
                line_total: l.line_total,
            })
            .collect(),
        subtotal: inv.subtotal,
        discount: inv.discount,
        total: inv.total,
        paid_cash: inv.paid_cash,
        paid_transfer: inv.paid_transfer,
        change_amount: inv.change_amount,
        debt_amount: inv.debt_amount,
        footer: s.receipt.footer,
        show_barcode: s.receipt.show_barcode,
        transfer_qr,
        cancelled: inv.status == InvoiceStatus::Cancelled,
        logo: store.logo_png.filter(|_| s.receipt.show_logo),
    })
}
