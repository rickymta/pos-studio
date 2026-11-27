//! Tra hàng bán theo mã vạch, mã cân hoặc id sản phẩm cho màn bán hàng.
//!
//! Khác `catalog::search::lookup_barcode` (phục vụ phiếu nhập, nhận cả đơn vị chỉ dùng để nhập):
//! ở đây hàng ngừng kinh doanh và đơn vị không bán bị từ chối. Mã vạch thật luôn thắng phân tích
//! mã cân (S9). Mỗi lần tra chạy tối đa 4 câu lệnh có chỉ mục, cộng 1–2 dòng `settings`.

use rusqlite::{Connection, OptionalExtension, params};

use super::scale::{ScaleRead, parse_scale};
use super::settings;
use crate::auth::{Actor, Permission};
use crate::cash::today_local;
use crate::db::Db;
use crate::error::CoreError;
use crate::inventory::costing::round_div;
use crate::inventory::settings as inventory_settings;
use crate::text::normalize_barcode;

/// Một đơn vị bán của hàng.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleUnit {
    pub unit_id: String,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub is_default_sale: bool,
}

/// Phần đọc từ tem cân khi tra bằng mã cân.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaleLine {
    /// Mã cân đã chuẩn hoá.
    pub code: String,
    /// Số lượng theo đơn vị cơ bản × 1000.
    pub qty_milli: i64,
    /// Thành tiền in trên tem (chỉ khi tem ghi giá).
    pub amount: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleLookup {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    /// Đơn vị tìm thấy (theo mã vạch, đơn vị cơ bản của hàng cân, hoặc đơn vị mặc định bán).
    pub unit: SaleUnit,
    /// Mọi đơn vị dùng để bán, theo `sort`.
    pub units: Vec<SaleUnit>,
    /// Tổng tồn (đơn vị cơ bản × 1000), có thể âm khi đã bán vượt tồn.
    pub stock_qty_milli: i64,
    /// Tồn bán được: trừ lô hết hạn khi cài đặt chặn bán hàng hết hạn.
    pub sellable_qty_milli: i64,
    /// Tồn của các lô đã hết hạn (`expiry_date < hôm nay`).
    pub expired_qty_milli: i64,
    pub primary_image_id: Option<String>,
    pub scale: Option<ScaleLine>,
}

pub enum LookupKey<'a> {
    /// Mã vạch hoặc mã cân.
    Code(&'a str),
    /// `unit_id = None` là đơn vị mặc định bán.
    Product {
        product_id: &'a str,
        unit_id: Option<&'a str>,
    },
}

/// Thông tin hàng dùng khi bán (đã qua kiểm tra còn kinh doanh).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SaleProduct {
    pub id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    pub primary_image_id: Option<String>,
}

/// Hàng và đơn vị bán của nó, sau khi kiểm tra:
/// - không có hàng → `NOT_FOUND`;
/// - hàng ngừng kinh doanh → field `product_id`;
/// - đơn vị không thuộc hàng → field `unit_id`;
/// - đơn vị có `for_sale = 0` → field `unit_id`.
///
/// `unit_id = None` lấy đơn vị mặc định bán. Dùng lại ở checkout.
pub(crate) fn sale_unit_checked(
    conn: &Connection,
    product_id: &str,
    unit_id: Option<&str>,
) -> Result<(SaleProduct, SaleUnit), CoreError> {
    type Row = (SaleProduct, bool, Option<(SaleUnit, bool)>);
    let row: Option<Row> = conn
        .query_row(
            "SELECT p.id, p.sku, p.name, p.base_unit, p.track_lot, p.is_weighed, \
             (SELECT i.id FROM product_images i WHERE i.product_id = p.id \
              AND i.deleted_at IS NULL ORDER BY i.sort, i.id LIMIT 1), p.active, \
             u.id, u.name, u.factor_milli, u.sale_price, u.is_default_sale, u.for_sale \
             FROM products p \
             LEFT JOIN product_units u ON u.product_id = p.id AND u.deleted_at IS NULL \
               AND (CASE WHEN ?2 IS NULL THEN u.is_default_sale = 1 ELSE u.id = ?2 END) \
             WHERE p.id = ?1 AND p.deleted_at IS NULL LIMIT 1",
            params![product_id, unit_id],
            |r| {
                let product = SaleProduct {
                    id: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    base_unit: r.get(3)?,
                    track_lot: r.get(4)?,
                    is_weighed: r.get(5)?,
                    primary_image_id: r.get(6)?,
                };
                let unit = match r.get::<_, Option<String>>(8)? {
                    Some(id) => Some((
                        SaleUnit {
                            unit_id: id,
                            name: r.get(9)?,
                            factor_milli: r.get(10)?,
                            sale_price: r.get(11)?,
                            is_default_sale: r.get(12)?,
                        },
                        r.get(13)?,
                    )),
                    None => None,
                };
                Ok((product, r.get(7)?, unit))
            },
        )
        .optional()?;
    let Some((product, active, unit)) = row else {
        return Err(CoreError::NotFound);
    };
    if !active {
        return Err(CoreError::validation(
            "product_id",
            "hàng đã ngừng kinh doanh",
        ));
    }
    match unit {
        None => Err(CoreError::validation("unit_id", "hàng không có đơn vị này")),
        Some((_, false)) => Err(CoreError::validation(
            "unit_id",
            "đơn vị này không dùng để bán",
        )),
        Some((unit, true)) => Ok((product, unit)),
    }
}

/// Các PLU lưu trong `products.scale_plu` (4–6 chữ số) khớp `plu` sau khi bỏ số 0 đầu, để tra
/// bằng chỉ mục `products_scale_plu_uq` thay vì so `ltrim`.
fn plu_candidates(plu: &str) -> Vec<String> {
    let stripped = plu.trim_start_matches('0');
    (4..=6)
        .filter(|&n| stripped.len() <= n)
        .map(|n| format!("{stripped:0>n$}"))
        .collect()
}

/// `(product_id, unit_id của đơn vị hệ số 1000)` của hàng cân có PLU khớp.
pub(crate) fn weighed_by_plu(
    conn: &Connection,
    plu: &str,
) -> Result<Option<(String, String)>, CoreError> {
    let c = plu_candidates(plu);
    let get = |i: usize| c.get(i).map(String::as_str);
    let hit = conn
        .query_row(
            "SELECT p.id, u.id FROM products p \
             JOIN product_units u ON u.product_id = p.id AND u.factor_milli = 1000 \
               AND u.deleted_at IS NULL \
             WHERE p.scale_plu IN (?1, ?2, ?3) AND p.is_weighed = 1 AND p.deleted_at IS NULL \
             LIMIT 1",
            params![get(0), get(1), get(2)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(hit)
}

/// Tra hàng bán; cần `sale.sell`.
///
/// `Code`: mã vạch khớp chính xác (sau `normalize_barcode`) thắng; không có thì thử mã cân
/// (`NOT_FOUND` nếu cũng không phải mã cân). `Product`: theo id, đơn vị cho trước hoặc mặc định.
pub fn lookup(db: &Db, actor: &Actor, key: LookupKey) -> Result<SaleLookup, CoreError> {
    actor.require(Permission::SaleSell)?;
    let conn = db.conn();
    let (product, unit, scale) = match key {
        LookupKey::Product {
            product_id,
            unit_id,
        } => {
            let (p, u) = sale_unit_checked(conn, product_id, unit_id)?;
            (p, u, None)
        }
        LookupKey::Code(raw) => {
            let code = normalize_barcode(raw);
            let hit: Option<(String, String)> = conn
                .query_row(
                    "SELECT product_id, unit_id FROM product_barcodes \
                     WHERE barcode = ?1 AND deleted_at IS NULL",
                    [&code],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((product_id, unit_id)) = hit {
                let (p, u) = sale_unit_checked(conn, &product_id, Some(&unit_id))?;
                (p, u, None)
            } else {
                let sc = match parse_scale(&code, &settings::get_conn(conn).scale) {
                    None => return Err(CoreError::NotFound),
                    Some(r) => r?,
                };
                let Some((product_id, unit_id)) = weighed_by_plu(conn, &sc.plu)? else {
                    return Err(CoreError::validation(
                        "code",
                        &format!("không có hàng cân mã {}", sc.plu),
                    ));
                };
                let (p, u) = sale_unit_checked(conn, &product_id, Some(&unit_id))?;
                let (qty_milli, amount) = match sc.read {
                    ScaleRead::Weight { qty_milli } => (qty_milli, None),
                    ScaleRead::Price { amount } => {
                        if u.sale_price == 0 {
                            return Err(CoreError::validation("code", "hàng cân chưa có giá"));
                        }
                        let qty = round_div(i128::from(amount) * 1000, i128::from(u.sale_price));
                        (qty.max(1), Some(amount))
                    }
                };
                if qty_milli == 0 || amount == Some(0) {
                    return Err(CoreError::validation(
                        "code",
                        "tem cân không có khối lượng hoặc thành tiền",
                    ));
                }
                (
                    p,
                    u,
                    Some(ScaleLine {
                        code,
                        qty_milli,
                        amount,
                    }),
                )
            }
        }
    };

    let units: Vec<SaleUnit> = {
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, factor_milli, sale_price, is_default_sale FROM product_units \
             WHERE product_id = ?1 AND for_sale = 1 AND deleted_at IS NULL ORDER BY sort, id",
        )?;
        stmt.query_map([&product.id], |r| {
            Ok(SaleUnit {
                unit_id: r.get(0)?,
                name: r.get(1)?,
                factor_milli: r.get(2)?,
                sale_price: r.get(3)?,
                is_default_sale: r.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?
    };

    let (stock_qty_milli, expired_qty_milli): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(sl.qty_milli), 0), \
         COALESCE(SUM(CASE WHEN l.expiry_date < ?2 AND sl.qty_milli > 0 \
                      THEN sl.qty_milli ELSE 0 END), 0) \
         FROM stock_lots sl LEFT JOIN lots l ON l.id = sl.lot_id \
         WHERE sl.product_id = ?1 AND sl.deleted_at IS NULL",
        params![product.id, today_local()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let blocked = inventory_settings::get(db).block_expired_sale;
    let sellable_qty_milli = stock_qty_milli - if blocked { expired_qty_milli } else { 0 };

    Ok(SaleLookup {
        product_id: product.id,
        sku: product.sku,
        name: product.name,
        base_unit: product.base_unit,
        track_lot: product.track_lot,
        is_weighed: product.is_weighed,
        unit,
        units,
        stock_qty_milli,
        sellable_qty_milli,
        expired_qty_milli,
        primary_image_id: product.primary_image_id,
        scale,
    })
}
