//! Đọc tồn kho: danh sách tồn, tồn theo lô, thẻ kho, lô sắp hết hạn.
//!
//! Mọi hàm cần `product.view`. Các trường tiền (giá trị tồn, giá vốn, giá trị phát sinh)
//! chỉ có khi người xem có `product.view_cost`, ngược lại là `None`.

use chrono::NaiveDate;
use rusqlite::params;

use super::costing::{CostState, unit_cost};
use super::settings;
use crate::auth::{Actor, Permission};
use crate::catalog::search::fts_query;
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::Db;
use crate::error::CoreError;
use crate::text::normalize_barcode;

/// Một đơn vị của sản phẩm kèm hệ số quy đổi (phần nghìn đơn vị cơ bản).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitFactor {
    pub name: String,
    pub factor_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockRow {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub qty_milli: i64,
    pub min_stock_milli: i64,
    pub below_min: bool,
    pub value: Option<i64>,
    /// VND trên 1 đơn vị cơ bản.
    pub unit_cost: Option<i64>,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần.
    pub display_units: Vec<UnitFactor>,
}

#[derive(Debug, Clone, Default)]
pub struct StockQuery {
    pub q: Option<String>,
    /// Gồm cả các danh mục con.
    pub category_id: Option<String>,
    pub below_min_only: bool,
    pub cursor: Option<String>,
    /// `<= 0` nghĩa là mặc định (50); tối đa 200.
    pub limit: i64,
}

/// Danh sách tồn theo `(search_text, id)`. `q` khớp tên / mã (FTS tiền tố) hoặc đúng mã vạch.
/// `below_min` là `min_stock_milli > 0` và tồn nhỏ hơn mức tối thiểu.
pub fn list_stock(db: &Db, actor: &Actor, query: StockQuery) -> Result<Page<StockRow>, CoreError> {
    actor.require(Permission::ProductView)?;
    let with_cost = actor.permissions.contains(&Permission::ProductViewCost);
    let limit = if query.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(query.limit)
    };
    let after = query.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_text, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let q = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    // Không có từ hợp lệ cho FTS thì chỉ còn khớp mã vạch.
    let fts = q.and_then(fts_query);
    let barcode = q.map(normalize_barcode);
    let category = query.category_id.as_deref();

    let conn = db.conn();
    let mut stmt = conn.prepare(
        "SELECT p.id, p.sku, p.name, p.base_unit, p.track_lot, p.min_stock_milli, \
                COALESCE(pc.qty_milli, 0), COALESCE(pc.value, 0), COALESCE(pc.last_unit_cost, 0), \
                p.search_text \
         FROM products p \
         LEFT JOIN product_cost pc ON pc.product_id = p.id AND pc.deleted_at IS NULL \
         WHERE p.deleted_at IS NULL \
           AND (?1 IS NULL OR p.category_id IN ( \
                WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT c.id FROM categories c \
                    JOIN sub ON c.parent_id = sub.id WHERE c.deleted_at IS NULL) \
                SELECT id FROM sub)) \
           AND (?2 = 0 OR (p.min_stock_milli > 0 AND COALESCE(pc.qty_milli, 0) < p.min_stock_milli)) \
           AND (?8 = 0 \
                OR (?3 IS NOT NULL AND p.id IN (SELECT product_id FROM product_search \
                    WHERE product_search MATCH ?3)) \
                OR p.id IN (SELECT product_id FROM product_barcodes \
                    WHERE barcode = ?4 AND deleted_at IS NULL)) \
           AND (?5 IS NULL OR (p.search_text, p.id) > (?5, ?6)) \
         ORDER BY p.search_text, p.id LIMIT ?7",
    )?;
    let mut rows: Vec<(StockRow, String)> = stmt
        .query_map(
            params![
                category,
                query.below_min_only,
                fts,
                barcode,
                after_text,
                after_id,
                limit + 1,
                q.is_some()
            ],
            |r| {
                let qty: i64 = r.get(6)?;
                let value: i64 = r.get(7)?;
                let last: i64 = r.get(8)?;
                let min: i64 = r.get(5)?;
                let cost = unit_cost(CostState {
                    qty_milli: qty,
                    value,
                    last_unit_cost: last,
                });
                Ok((
                    StockRow {
                        product_id: r.get(0)?,
                        sku: r.get(1)?,
                        name: r.get(2)?,
                        base_unit: r.get(3)?,
                        track_lot: r.get(4)?,
                        qty_milli: qty,
                        min_stock_milli: min,
                        below_min: min > 0 && qty < min,
                        value: with_cost.then_some(value),
                        unit_cost: with_cost.then_some(cost),
                        display_units: Vec::new(),
                    },
                    r.get(9)?,
                ))
            },
        )?
        .collect::<Result<_, _>>()?;
    let next_cursor = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last()
            .map(|(r, text)| encode_cursor(text, &r.product_id))
    } else {
        None
    };

    let mut unit_stmt = conn.prepare(DISPLAY_UNITS_SQL)?;
    let mut items = Vec::with_capacity(rows.len());
    for (mut row, _) in rows {
        row.display_units = display_units(&mut unit_stmt, &row.product_id)?;
        items.push(row);
    }
    Ok(Page { items, next_cursor })
}

pub(crate) const DISPLAY_UNITS_SQL: &str = "SELECT name, factor_milli FROM product_units \
     WHERE product_id = ?1 AND deleted_at IS NULL AND (for_sale = 1 OR for_purchase = 1) \
     ORDER BY factor_milli DESC, sort, id";

/// Đơn vị bán hoặc nhập được của một sản phẩm, hệ số giảm dần (câu lệnh `DISPLAY_UNITS_SQL`).
pub(crate) fn display_units(
    stmt: &mut rusqlite::Statement<'_>,
    product_id: &str,
) -> Result<Vec<UnitFactor>, CoreError> {
    Ok(stmt
        .query_map([product_id], |r| {
            Ok(UnitFactor {
                name: r.get(0)?,
                factor_milli: r.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LotStatus {
    Ok,
    /// Còn trong ngưỡng cảnh báo (kể cả hết hạn đúng hôm nay).
    Expiring,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LotStock {
    /// `None` cho phần tồn không theo lô.
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_milli: i64,
    pub status: LotStatus,
    pub days_left: Option<i64>,
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// `(trạng thái, số ngày còn lại)` của một hạn dùng so với `today`.
fn status_of(
    expiry: Option<&str>,
    today: NaiveDate,
    warning_days: i64,
) -> (LotStatus, Option<i64>) {
    let Some(date) = expiry.and_then(|e| NaiveDate::parse_from_str(e, "%Y-%m-%d").ok()) else {
        return (LotStatus::Ok, None);
    };
    let days = (date - today).num_days();
    let status = if days < 0 {
        LotStatus::Expired
    } else if days <= warning_days {
        LotStatus::Expiring
    } else {
        LotStatus::Ok
    };
    (status, Some(days))
}

/// Tồn theo lô của một sản phẩm (chỉ lô có tồn khác 0), hạn dùng gần nhất trước.
pub fn product_lots(db: &Db, actor: &Actor, product_id: &str) -> Result<Vec<LotStock>, CoreError> {
    product_lots_on(db, actor, product_id, today())
}

/// Như [`product_lots`] nhưng "hôm nay" do caller truyền (cho test).
#[doc(hidden)]
pub fn product_lots_on(
    db: &Db,
    actor: &Actor,
    product_id: &str,
    today: NaiveDate,
) -> Result<Vec<LotStock>, CoreError> {
    actor.require(Permission::ProductView)?;
    let exists: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM products WHERE id = ?1 AND deleted_at IS NULL",
        [product_id],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Err(CoreError::NotFound);
    }
    let warning = settings::get(db).expiry_warning_days;
    let mut stmt = db.conn().prepare(
        "SELECT sl.lot_id, l.lot_no, l.expiry_date, sl.qty_milli \
         FROM stock_lots sl LEFT JOIN lots l ON l.id = sl.lot_id \
         WHERE sl.product_id = ?1 AND sl.deleted_at IS NULL AND sl.qty_milli != 0 \
         ORDER BY l.expiry_date IS NULL, l.expiry_date, l.lot_no, sl.id",
    )?;
    let rows = stmt.query_map([product_id], |r| {
        let expiry: Option<String> = r.get(2)?;
        let (status, days_left) = status_of(expiry.as_deref(), today, warning);
        Ok(LotStock {
            lot_id: r.get(0)?,
            lot_no: r.get(1)?,
            expiry_date: expiry,
            qty_milli: r.get(3)?,
            status,
            days_left,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub id: String,
    pub created_at: String,
    pub kind: String,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    /// Mã chứng từ (phiếu nhập, trả NCC, kiểm kho) nếu tra được.
    pub ref_code: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_delta_milli: i64,
    /// Tồn luỹ kế của cả sản phẩm sau phát sinh này.
    pub balance_after_milli: i64,
    pub value_delta: Option<i64>,
}

/// Thẻ kho của một sản phẩm, mới nhất trước; phân trang keyset theo `(created_at, id)`.
pub fn ledger_page(
    db: &Db,
    actor: &Actor,
    product_id: &str,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Page<LedgerEntry>, CoreError> {
    actor.require(Permission::ProductView)?;
    let with_cost = actor.permissions.contains(&Permission::ProductViewCost);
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
    let exists: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM products WHERE id = ?1 AND deleted_at IS NULL",
        [product_id],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Err(CoreError::NotFound);
    }
    // Hàm cửa sổ tính tồn luỹ kế trên toàn bộ sổ của sản phẩm, rồi mới lọc theo cursor.
    let mut stmt = db.conn().prepare(
        "SELECT * FROM ( \
            SELECT e.id, e.created_at, e.kind, e.ref_type, e.ref_id, \
                   COALESCE((SELECT code FROM purchase_orders WHERE id = e.ref_id), \
                            (SELECT code FROM purchase_returns WHERE id = e.ref_id), \
                            (SELECT code FROM stocktakes WHERE id = e.ref_id)), \
                   l.lot_no, l.expiry_date, e.qty_delta_milli, \
                   SUM(e.qty_delta_milli) OVER ( \
                       PARTITION BY e.product_id ORDER BY e.created_at, e.id \
                       ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW), \
                   e.value_delta \
            FROM stock_ledger e LEFT JOIN lots l ON l.id = e.lot_id \
            WHERE e.product_id = ?1 AND e.deleted_at IS NULL \
         ) WHERE (?2 IS NULL OR (created_at, id) < (?2, ?3)) \
         ORDER BY created_at DESC, id DESC LIMIT ?4",
    )?;
    let mut items: Vec<LedgerEntry> = stmt
        .query_map(params![product_id, after_at, after_id, limit + 1], |r| {
            Ok(LedgerEntry {
                id: r.get(0)?,
                created_at: r.get(1)?,
                kind: r.get(2)?,
                ref_type: r.get(3)?,
                ref_id: r.get(4)?,
                ref_code: r.get(5)?,
                lot_no: r.get(6)?,
                expiry_date: r.get(7)?,
                qty_delta_milli: r.get(8)?,
                balance_after_milli: r.get(9)?,
                value_delta: if with_cost { Some(r.get(10)?) } else { None },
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

#[derive(Debug, Clone, Default)]
pub struct ExpiringQuery {
    pub include_expired: bool,
    /// `None` thì dùng ngưỡng trong cài đặt kho.
    pub within_days: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiringLot {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub lot_id: String,
    pub lot_no: Option<String>,
    pub expiry_date: String,
    pub qty_milli: i64,
    pub days_left: i64,
    pub base_unit: String,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần (như `StockRow::display_units`).
    pub display_units: Vec<UnitFactor>,
}

/// Lô còn tồn sắp hết hạn trong `within_days` ngày (và đã hết hạn nếu `include_expired`),
/// hạn gần nhất trước.
pub fn expiring(
    db: &Db,
    actor: &Actor,
    query: ExpiringQuery,
) -> Result<Vec<ExpiringLot>, CoreError> {
    expiring_on(db, actor, query, today())
}

/// Như [`expiring`] nhưng "hôm nay" do caller truyền (cho test).
#[doc(hidden)]
pub fn expiring_on(
    db: &Db,
    actor: &Actor,
    query: ExpiringQuery,
    today: NaiveDate,
) -> Result<Vec<ExpiringLot>, CoreError> {
    actor.require(Permission::ProductView)?;
    let within = match query.within_days {
        Some(n) if !(0..=3650).contains(&n) => {
            return Err(CoreError::validation(
                "within_days",
                "phải từ 0 đến 3650 ngày",
            ));
        }
        Some(n) => n,
        None => settings::get(db).expiry_warning_days,
    };
    let mut out = expiring_lots(db.conn(), within, query.include_expired, today)?;
    let mut unit_stmt = db.conn().prepare(DISPLAY_UNITS_SQL)?;
    for lot in &mut out {
        lot.display_units = display_units(&mut unit_stmt, &lot.product_id)?;
    }
    Ok(out)
}

/// Lô còn tồn có hạn dùng `<= ?1` (và `>= ?2` khi `?2` khác NULL), hạn gần nhất trước.
pub(crate) const EXPIRING_SQL: &str = "SELECT p.id, p.sku, p.name, l.id, l.lot_no, \
       l.expiry_date, sl.qty_milli, p.base_unit \
     FROM stock_lots sl \
     CROSS JOIN lots l ON l.id = sl.lot_id AND l.deleted_at IS NULL \
     JOIN products p ON p.id = sl.product_id AND p.deleted_at IS NULL \
     WHERE sl.lot_id IS NOT NULL AND sl.qty_milli > 0 AND sl.deleted_at IS NULL \
       AND l.expiry_date <= ?1 AND (?2 IS NULL OR l.expiry_date >= ?2) \
     ORDER BY l.expiry_date, p.search_text, l.id";

/// Lô còn tồn có `days_left <= within` (bỏ lô đã hết hạn nếu `!include_expired`), hạn gần nhất
/// trước; `display_units` để trống (caller điền khi cần).
pub(crate) fn expiring_lots(
    conn: &rusqlite::Connection,
    within: i64,
    include_expired: bool,
    today: NaiveDate,
) -> Result<Vec<ExpiringLot>, CoreError> {
    // Hạn dùng `YYYY-MM-DD` so sánh chuỗi được; lọc thêm bằng ngày đã parse ở dưới. Đi từ các lô
    // **còn tồn** (chỉ mục một phần `stock_lots_in_stock_idx`, `CROSS JOIN` giữ thứ tự nối):
    // bảng `lots` giữ cả lô đã bán hết từ nhiều năm, đi từ hạn dùng sẽ quét cả chúng.
    let cutoff = (today + chrono::Duration::days(within))
        .format("%Y-%m-%d")
        .to_string();
    let floor = (!include_expired).then(|| today.format("%Y-%m-%d").to_string());
    let mut stmt = conn.prepare_cached(EXPIRING_SQL)?;
    let rows = stmt.query_map(params![cutoff, floor], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (product_id, sku, name, lot_id, lot_no, expiry_date, qty_milli, base_unit) = row?;
        let Ok(date) = NaiveDate::parse_from_str(&expiry_date, "%Y-%m-%d") else {
            continue;
        };
        let days_left = (date - today).num_days();
        if days_left > within || (days_left < 0 && !include_expired) {
            continue;
        }
        out.push(ExpiringLot {
            product_id,
            sku,
            name,
            lot_id,
            lot_no,
            expiry_date,
            qty_milli,
            days_left,
            base_unit,
            display_units: Vec::new(),
        });
    }
    Ok(out)
}
