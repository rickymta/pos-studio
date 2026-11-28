//! Hàng bán chạy: theo hàng hoặc theo danh mục, sắp theo số lượng / doanh thu / lợi nhuận.
//!
//! Cùng định nghĩa số liệu và bộ lọc với báo cáo doanh thu ([`super::sales`]): Σ các dòng (không
//! giới hạn) = tổng của báo cáo doanh thu cùng khoảng, cùng lọc. Số lượng theo **đơn vị cơ
//! bản** (`base_qty_milli`). Tên hàng / danh mục lấy theo hiện tại (không theo tên chụp lúc bán).

use std::collections::{HashMap, HashSet};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::range::{DateRange, Group, ReportClock, bounds};
use super::sales::scan;
use super::{Acc, SalesFilter, SalesTotals, can_profit, category_cond, read_tx};
use crate::auth::{Actor, Permission};
use crate::catalog::search::fts_query;
use crate::error::CoreError;
use crate::inventory::costing::round_div;
use crate::inventory::stock::{DISPLAY_UNITS_SQL, UnitFactor, display_units};
use crate::text::{normalize_barcode, normalize_search};

/// Tên dòng gom các hàng không có danh mục.
pub const UNCATEGORIZED: &str = "Chưa phân loại";
/// Hậu tố tên của hàng đã xoá mềm.
pub const DELETED_SUFFIX: &str = " (đã xoá)";
/// Số dòng mặc định và tối đa (`limit = 0` là tất cả, chỉ dùng cho Excel).
pub const DEFAULT_PRODUCTS_LIMIT: i64 = 50;
pub const MAX_PRODUCTS_LIMIT: i64 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductGroup {
    Product,
    /// Theo danh mục **hiện tại** của hàng; danh mục con là một dòng riêng (không gộp lên cha).
    Category,
}

impl ProductGroup {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProductGroup::Product => "product",
            ProductGroup::Category => "category",
        }
    }

    /// `product` / `category`; khác thì lỗi field `group`.
    pub fn parse(s: &str) -> Result<ProductGroup, CoreError> {
        match s.trim() {
            "product" => Ok(ProductGroup::Product),
            "category" => Ok(ProductGroup::Category),
            _ => Err(CoreError::validation(
                "group",
                "nhóm theo hàng (product) hoặc danh mục (category)",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductSort {
    /// Số lượng bán thuần (đã trừ trả) giảm dần.
    Qty,
    /// Doanh thu thuần giảm dần.
    Revenue,
    /// Lợi nhuận gộp giảm dần; cần `report.profit`.
    Profit,
}

impl ProductSort {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProductSort::Qty => "qty",
            ProductSort::Revenue => "revenue",
            ProductSort::Profit => "profit",
        }
    }

    /// `qty` / `revenue` / `profit`; khác thì lỗi field `sort`.
    pub fn parse(s: &str) -> Result<ProductSort, CoreError> {
        match s.trim() {
            "qty" => Ok(ProductSort::Qty),
            "revenue" => Ok(ProductSort::Revenue),
            "profit" => Ok(ProductSort::Profit),
            _ => Err(CoreError::validation(
                "sort",
                "sắp theo số lượng (qty), doanh thu (revenue) hoặc lợi nhuận (profit)",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductsQuery {
    pub range: DateRange,
    pub filter: SalesFilter,
    pub group: ProductGroup,
    pub sort: ProductSort,
    /// Theo hàng: khớp tên / mã (FTS tiền tố) hoặc đúng mã vạch; theo danh mục: một phần tên
    /// danh mục. Chỉ thu hẹp các dòng, không đổi `totals`.
    pub q: Option<String>,
    /// `0` = tất cả (Excel); âm = mặc định 50; tối đa 500.
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductRow {
    /// Id hàng, hoặc id danh mục (`None` = "Chưa phân loại").
    pub id: Option<String>,
    /// Chỉ có khi nhóm theo hàng.
    pub sku: Option<String>,
    pub name: String,
    pub base_unit: Option<String>,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần (nhóm theo hàng).
    pub display_units: Vec<UnitFactor>,
    /// Phần nghìn đơn vị cơ bản.
    pub sold_milli: i64,
    pub returned_milli: i64,
    pub net_milli: i64,
    pub sales: i64,
    pub returns: i64,
    pub net: i64,
    /// Ba trường sau chỉ khi có `report.profit`.
    pub cogs: Option<i64>,
    pub profit: Option<i64>,
    /// Lợi nhuận / doanh thu thuần × 10.000 (phần vạn); `None` khi thuần = 0.
    pub margin_bp: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductsReport {
    pub rows: Vec<ProductRow>,
    /// Số dòng trước khi cắt theo `limit`.
    pub total_rows: i64,
    /// Tổng theo bộ lọc (như báo cáo doanh thu), không phụ thuộc `q` và `limit`.
    pub totals: SalesTotals,
}

/// Cộng dồn theo một hàng.
#[derive(Debug, Clone, Copy, Default)]
struct PAcc {
    sold: i64,
    sales: i64,
    sale_cost: i64,
    returned: i64,
    returns: i64,
    return_cost: i64,
}

impl PAcc {
    fn add(&mut self, o: &PAcc) {
        self.sold += o.sold;
        self.sales += o.sales;
        self.sale_cost += o.sale_cost;
        self.returned += o.returned;
        self.returns += o.returns;
        self.return_cost += o.return_cost;
    }
}

/// `PAcc` của hàng `id`; chỉ cấp phát khoá khi gặp hàng lần đầu.
fn entry<'a>(out: &'a mut HashMap<String, PAcc>, id: &str) -> &'a mut PAcc {
    if !out.contains_key(id) {
        out.insert(id.to_string(), PAcc::default());
    }
    out.get_mut(id).expect("vừa thêm")
}

/// Cộng dồn theo hàng khi duyệt từng dòng (không `GROUP BY`: tránh sắp xếp mọi dòng).
fn by_product(
    conn: &Connection,
    clock: &ReportClock,
    range: &DateRange,
    filter: &SalesFilter,
) -> Result<HashMap<String, PAcc>, CoreError> {
    let (lo, hi) = bounds(range, clock);
    let f = filter.cleaned();
    let args = params![lo, hi, f.shift_id, f.cashier_id, f.device_id, f.category_id];
    let mut out: HashMap<String, PAcc> = HashMap::new();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT l.product_id, l.base_qty_milli, l.net_total, l.cost_value \
         FROM invoices i JOIN invoice_lines l ON l.invoice_id = i.id \
         WHERE i.created_at >= ?1 AND i.created_at < ?2 \
           AND i.status = 'completed' AND i.deleted_at IS NULL \
           AND (?3 IS NULL OR i.shift_id = ?3) AND (?4 IS NULL OR i.cashier_id = ?4) \
           AND (?5 IS NULL OR i.device_id = ?5) AND {}",
        category_cond("l.product_id", 6)
    ))?;
    let mut rows = stmt.query(args)?;
    while let Some(r) = rows.next()? {
        let ValueRef::Text(id) = r.get_ref(0)? else {
            continue;
        };
        let a = entry(&mut out, std::str::from_utf8(id).unwrap_or_default());
        a.sold += r.get::<_, i64>(1)?;
        a.sales += r.get::<_, i64>(2)?;
        a.sale_cost += r.get::<_, i64>(3)?;
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT rl.product_id, rl.base_qty_milli, rl.amount, rl.cost_value \
         FROM sale_returns r JOIN sale_return_lines rl ON rl.return_id = r.id \
         WHERE r.created_at >= ?1 AND r.created_at < ?2 \
           AND r.status = 'completed' AND r.deleted_at IS NULL \
           AND (?3 IS NULL OR r.shift_id = ?3) AND (?4 IS NULL OR r.created_by = ?4) \
           AND (?5 IS NULL OR r.device_id = ?5) AND {}",
        category_cond("rl.product_id", 6)
    ))?;
    let mut rows = stmt.query(args)?;
    while let Some(r) = rows.next()? {
        let ValueRef::Text(id) = r.get_ref(0)? else {
            continue;
        };
        let a = entry(&mut out, std::str::from_utf8(id).unwrap_or_default());
        a.returned += r.get::<_, i64>(1)?;
        a.returns += r.get::<_, i64>(2)?;
        a.return_cost += r.get::<_, i64>(3)?;
    }
    Ok(out)
}

/// Id các hàng khớp `q` (FTS tiền tố trên tên / mã, hoặc đúng mã vạch).
fn matching_products(conn: &Connection, q: &str) -> Result<HashSet<String>, CoreError> {
    let mut out = HashSet::new();
    if let Some(fts) = fts_query(q) {
        let mut stmt =
            conn.prepare("SELECT product_id FROM product_search WHERE product_search MATCH ?1")?;
        for id in stmt.query_map([fts], |r| r.get::<_, String>(0))? {
            out.insert(id?);
        }
    }
    let mut stmt = conn.prepare(
        "SELECT product_id FROM product_barcodes WHERE barcode = ?1 AND deleted_at IS NULL",
    )?;
    for id in stmt.query_map([normalize_barcode(q)], |r| r.get::<_, String>(0))? {
        out.insert(id?);
    }
    Ok(out)
}

fn row_of(
    id: Option<String>,
    sku: Option<String>,
    name: String,
    base_unit: Option<String>,
    a: &PAcc,
    with_profit: bool,
) -> ProductRow {
    let net = a.sales - a.returns;
    let cogs = a.sale_cost - a.return_cost;
    let profit = net - cogs;
    ProductRow {
        id,
        sku,
        name,
        base_unit,
        display_units: Vec::new(),
        sold_milli: a.sold,
        returned_milli: a.returned,
        net_milli: a.sold - a.returned,
        sales: a.sales,
        returns: a.returns,
        net,
        cogs: with_profit.then_some(cogs),
        profit: with_profit.then_some(profit),
        margin_bp: (with_profit && net != 0)
            .then(|| round_div(i128::from(profit) * 10_000, i128::from(net))),
    }
}

/// Số dòng của trang: `0` = tất cả, âm = mặc định, tối đa [`MAX_PRODUCTS_LIMIT`].
fn page_limit(limit: i64, total: usize) -> usize {
    match limit {
        0 => total,
        n if n < 0 => DEFAULT_PRODUCTS_LIMIT as usize,
        n => n.min(MAX_PRODUCTS_LIMIT) as usize,
    }
}

/// Hàng bán chạy: cần `report.sales`; `sort = profit` cần thêm `report.profit`. Trường giá vốn /
/// lợi nhuận / tỉ suất chỉ khi có `report.profit`.
pub fn products_report(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &ProductsQuery,
) -> Result<ProductsReport, CoreError> {
    actor.require(Permission::ReportSales)?;
    if q.sort == ProductSort::Profit {
        actor.require(Permission::ReportProfit)?;
    }
    let with_profit = can_profit(actor);
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    read_tx(conn, |conn| {
        let accs = by_product(conn, clock, &q.range, &q.filter)?;
        let sort_key = |a: &PAcc| match q.sort {
            ProductSort::Qty => a.sold - a.returned,
            ProductSort::Revenue => a.sales - a.returns,
            ProductSort::Profit => (a.sales - a.returns) - (a.sale_cost - a.return_cost),
        };
        let (mut rows, total_rows): (Vec<ProductRow>, usize) = match q.group {
            ProductGroup::Product => {
                let only = search.map(|s| matching_products(conn, s)).transpose()?;
                let mut cands: Vec<(&String, &PAcc)> = accs
                    .iter()
                    .filter(|(id, _)| only.as_ref().is_none_or(|set| set.contains(*id)))
                    .collect();
                let total_rows = cands.len();
                // Chỉ tra thông tin hàng cho các dòng có thể vào trang: `limit` dòng đầu theo
                // khoá sắp xếp, cộng các dòng bằng khoá của dòng cuối (thứ tự hoà theo tên).
                let limit = page_limit(q.limit, total_rows);
                cands.sort_unstable_by_key(|(_, a)| std::cmp::Reverse(sort_key(a)));
                if limit < cands.len() {
                    let cut = sort_key(cands[limit.max(1) - 1].1);
                    let keep = cands.partition_point(|(_, a)| sort_key(a) >= cut);
                    cands.truncate(keep.max(limit));
                }
                let mut info = conn.prepare_cached(
                    "SELECT sku, name, base_unit, deleted_at IS NOT NULL FROM products \
                     WHERE id = ?1",
                )?;
                let mut rows = Vec::with_capacity(cands.len());
                for (id, a) in cands {
                    let (sku, name, base, deleted): (String, String, String, bool) =
                        info.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                    let name = if deleted {
                        format!("{name}{DELETED_SUFFIX}")
                    } else {
                        name
                    };
                    rows.push(row_of(
                        Some(id.clone()),
                        Some(sku),
                        name,
                        Some(base),
                        a,
                        with_profit,
                    ));
                }
                (rows, total_rows)
            }
            ProductGroup::Category => {
                // Một lượt qua bảng hàng (thay vì tra từng hàng) để biết danh mục.
                let mut rest: HashMap<&str, &PAcc> =
                    accs.iter().map(|(k, v)| (k.as_str(), v)).collect();
                let mut cats: HashMap<Option<String>, PAcc> = HashMap::new();
                let mut stmt = conn.prepare_cached(
                    "SELECT id, category_id FROM products WHERE category_id IS NOT NULL",
                )?;
                let mut products = stmt.query([])?;
                while let Some(r) = products.next()? {
                    let ValueRef::Text(id) = r.get_ref(0)? else {
                        continue;
                    };
                    if let Some(a) = rest.remove(std::str::from_utf8(id).unwrap_or_default()) {
                        cats.entry(Some(r.get(1)?)).or_default().add(a);
                    }
                }
                for a in rest.values() {
                    cats.entry(None).or_default().add(a);
                }
                let needle = search.map(normalize_search);
                let mut name_of =
                    conn.prepare_cached("SELECT name FROM categories WHERE id = ?1")?;
                let mut rows = Vec::with_capacity(cats.len());
                for (id, a) in cats {
                    let name = match &id {
                        Some(cid) => name_of
                            .query_row([cid], |r| r.get::<_, String>(0))
                            .optional()?
                            .unwrap_or_else(|| UNCATEGORIZED.to_string()),
                        None => UNCATEGORIZED.to_string(),
                    };
                    if needle
                        .as_deref()
                        .is_some_and(|n| !normalize_search(&name).contains(n))
                    {
                        continue;
                    }
                    rows.push(row_of(id, None, name, None, &a, with_profit));
                }
                let n = rows.len();
                (rows, n)
            }
        };
        rows.sort_by(|a, b| {
            let key = |r: &ProductRow| match q.sort {
                ProductSort::Qty => r.net_milli,
                ProductSort::Revenue => r.net,
                ProductSort::Profit => r.profit.unwrap_or(0),
            };
            key(b)
                .cmp(&key(a))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        rows.truncate(page_limit(q.limit, total_rows));
        if q.group == ProductGroup::Product {
            let mut units = conn.prepare_cached(DISPLAY_UNITS_SQL)?;
            for r in &mut rows {
                if let Some(id) = &r.id {
                    r.display_units = display_units(&mut units, id)?;
                }
            }
        }

        let mut total = Acc::default();
        for row in scan(conn, clock, &q.range, Group::Month, &q.filter)? {
            total.add(&row.acc);
        }
        Ok(ProductsReport {
            rows,
            total_rows: total_rows as i64,
            totals: total.totals(with_profit),
        })
    })
}
