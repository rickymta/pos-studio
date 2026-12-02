//! Tổng quan (spec 9.2, trang mặc định của desktop): doanh thu hôm nay / hôm qua và 30 ngày,
//! hàng dưới mức tối thiểu, lô sắp / đã hết hạn, các ca đang mở. Mỗi phần theo quyền của người
//! xem; thiếu quyền thì phần đó là `None` (không phải số 0). Không bao giờ lỗi quyền.

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use rusqlite::{Connection, params};

use super::range::{DateRange, Group, Period, ReportClock, bounds, periods};
use super::sales::scan;
use super::{Acc, SalesFilter, SalesTotals, can_profit, read_tx};
use crate::auth::{Actor, Permission};
use crate::cash::shifts::{self, Shift};
use crate::error::CoreError;
use crate::inventory::costing::{CostState, unit_cost};
use crate::inventory::settings;
use crate::inventory::stock::{
    DISPLAY_UNITS_SQL, EXPIRING_SQL, ExpiringLot, StockRow, display_units, expiring_lots,
};

/// Số ngày của biểu đồ (gồm hôm nay).
pub const OVERVIEW_DAYS: i64 = 30;
/// Số dòng tối đa của mỗi danh sách ngắn.
pub const OVERVIEW_TOP: usize = 10;

/// Hàng dưới mức tồn tối thiểu (`min_stock_milli > 0` và tồn nhỏ hơn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowStock {
    pub count: i64,
    /// Tối đa 10 hàng, thiếu nhiều nhất (theo đơn vị cơ bản) trước.
    pub top: Vec<StockRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiringSummary {
    /// Lô còn tồn đã quá hạn.
    pub expired_count: i64,
    /// Lô còn tồn hết hạn trong `threshold_days` ngày tới (kể cả hôm nay).
    pub expiring_count: i64,
    /// Ngưỡng cảnh báo của cài đặt kho.
    pub threshold_days: i64,
    /// Tối đa 10 lô, hạn gần nhất trước (lô đã hết hạn đứng đầu).
    pub top: Vec<ExpiringLot>,
}

/// Một ngày của biểu đồ 30 ngày. Tính từ đầu chứng từ (`invoices.total`,
/// `sale_returns.total`), không quét dòng, nên không có tiền hàng / giảm giá / giá vốn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewDay {
    pub period: Period,
    pub invoice_count: i64,
    /// Doanh thu (sau mọi giảm giá).
    pub sales: i64,
    pub return_count: i64,
    pub returns: i64,
    /// `sales − returns`.
    pub net: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    /// `report.sales`; `cogs` / `profit` theo `report.profit`.
    pub today: Option<SalesTotals>,
    pub yesterday: Option<SalesTotals>,
    /// `report.sales`. Đủ 30 ngày, kỳ cuối là hôm nay.
    pub last_30_days: Option<Vec<OverviewDay>>,
    /// `product.view` (giá trị / giá vốn của dòng theo `product.view_cost`).
    pub low_stock: Option<LowStock>,
    /// `product.view`.
    pub expiring: Option<ExpiringSummary>,
    /// `cash.view_all_shifts` → mọi két; chỉ `cash.shift` → ca của két này và ca chính người
    /// dùng mở ở két khác (như quyền xem ca).
    pub open_shifts: Option<Vec<Shift>>,
}

/// `min_stock_milli > 0 AND deleted_at IS NULL` khớp chỉ mục một phần `products_min_stock_idx`
/// (không quét mọi hàng).
const LOW_STOCK_SQL: &str = "SELECT p.id, p.sku, p.name, p.base_unit, p.track_lot, \
       p.min_stock_milli, COALESCE(pc.qty_milli, 0), COALESCE(pc.value, 0), \
       COALESCE(pc.last_unit_cost, 0) \
     FROM products p \
     LEFT JOIN product_cost pc ON pc.product_id = p.id AND pc.deleted_at IS NULL \
     WHERE p.min_stock_milli > 0 AND p.deleted_at IS NULL \
       AND COALESCE(pc.qty_milli, 0) < p.min_stock_milli \
     ORDER BY p.min_stock_milli - COALESCE(pc.qty_milli, 0) DESC, p.sku, p.id";

/// `EXPLAIN QUERY PLAN` của truy vấn hàng thiếu và lô sắp hết hạn (cho test chỉ mục).
#[doc(hidden)]
pub fn explain_overview(conn: &Connection) -> Result<Vec<String>, CoreError> {
    let mut out = Vec::new();
    for (sql, args) in [
        (LOW_STOCK_SQL, vec![]),
        (EXPIRING_SQL, vec!["2026-12-31", "2026-11-01"]),
    ] {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3))?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

/// Hàng dưới mức tối thiểu; `top` giữ tối đa `limit` dòng (Excel: mọi dòng).
pub(crate) fn low_stock(
    conn: &Connection,
    with_cost: bool,
    limit: usize,
) -> Result<LowStock, CoreError> {
    let mut stmt = conn.prepare_cached(LOW_STOCK_SQL)?;
    let mut count = 0i64;
    let mut top = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        count += 1;
        if top.len() >= limit {
            continue;
        }
        let qty: i64 = r.get(6)?;
        let value: i64 = r.get(7)?;
        let min: i64 = r.get(5)?;
        let last: i64 = r.get(8)?;
        top.push(StockRow {
            product_id: r.get(0)?,
            sku: r.get(1)?,
            name: r.get(2)?,
            base_unit: r.get(3)?,
            track_lot: r.get(4)?,
            qty_milli: qty,
            min_stock_milli: min,
            below_min: true,
            value: with_cost.then_some(value),
            unit_cost: with_cost.then(|| {
                unit_cost(CostState {
                    qty_milli: qty,
                    value,
                    last_unit_cost: last,
                })
            }),
            display_units: Vec::new(),
        });
    }
    let mut units = conn.prepare_cached(DISPLAY_UNITS_SQL)?;
    for row in &mut top {
        row.display_units = display_units(&mut units, &row.product_id)?;
    }
    Ok(LowStock { count, top })
}

fn expiring(conn: &Connection, clock: &ReportClock) -> Result<ExpiringSummary, CoreError> {
    let threshold_days = settings::get_conn(conn).expiry_warning_days;
    let lots = expiring_lots(conn, threshold_days, true, clock.today)?;
    let expired_count = lots.iter().filter(|l| l.days_left < 0).count() as i64;
    let expiring_count = lots.len() as i64 - expired_count;
    let mut top: Vec<ExpiringLot> = lots.into_iter().take(OVERVIEW_TOP).collect();
    let mut units = conn.prepare_cached(DISPLAY_UNITS_SQL)?;
    for lot in &mut top {
        lot.display_units = display_units(&mut units, &lot.product_id)?;
    }
    Ok(ExpiringSummary {
        expired_count,
        expiring_count,
        threshold_days,
        top,
    })
}

/// Doanh thu / trả hàng theo ngày từ đầu chứng từ `completed` (cùng định nghĩa với báo cáo
/// doanh thu: Σ `invoices.total` = Σ `net_total` của dòng, Σ `sale_returns.total` = Σ `amount`).
fn daily(
    conn: &Connection,
    clock: &ReportClock,
    range: &DateRange,
) -> Result<Vec<OverviewDay>, CoreError> {
    let (lo, hi) = bounds(range, clock);
    let days = periods(range, Group::Day);
    let starts: Vec<String> = days.iter().map(|p| clock.midnight_utc(p.start)).collect();
    // (số chứng từ, tiền) của hoá đơn và phiếu trả theo ngày.
    let mut sums = vec![[0i64; 4]; days.len()];
    for (col, sql) in [
        (
            0,
            "SELECT created_at, total FROM invoices WHERE created_at >= ?1 AND created_at < ?2 \
             AND status = 'completed' AND deleted_at IS NULL",
        ),
        (
            2,
            "SELECT created_at, total FROM sale_returns WHERE created_at >= ?1 \
             AND created_at < ?2 AND status = 'completed' AND deleted_at IS NULL",
        ),
    ] {
        let mut stmt = conn.prepare_cached(sql)?;
        let mut rows = stmt.query(params![lo, hi])?;
        while let Some(r) = rows.next()? {
            let at = r.get_ref(0)?.as_str().unwrap_or_default();
            let i = starts
                .partition_point(|s| s.as_str() <= at)
                .saturating_sub(1);
            sums[i][col] += 1;
            sums[i][col + 1] += r.get::<_, i64>(1)?;
        }
    }
    Ok(days
        .into_iter()
        .zip(sums)
        .map(
            |(period, [invoice_count, sales, return_count, returns])| OverviewDay {
                period,
                invoice_count,
                sales,
                return_count,
                returns,
                net: sales - returns,
            },
        )
        .collect())
}

/// Tổng quan theo quyền của `actor`, mọi phần trong **một** giao dịch đọc. "Hôm nay" là
/// `clock.today` (giờ máy chính).
pub fn overview(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
) -> Result<Overview, CoreError> {
    let has = |p: Permission| actor.permissions.contains(&p);
    read_tx(conn, |conn| {
        let mut out = Overview {
            today: None,
            yesterday: None,
            last_30_days: None,
            low_stock: None,
            expiring: None,
            open_shifts: None,
        };
        if has(Permission::ReportSales) {
            // Hôm nay / hôm qua quét dòng (đủ số liệu, giá vốn); 30 ngày chỉ đọc đầu chứng từ
            // (nhanh hơn ~4 lần, RF4).
            let with_profit = can_profit(actor);
            let yesterday = clock.today - Duration::days(1);
            let two_days = DateRange {
                from: yesterday,
                to: clock.today,
            };
            let rows = scan(conn, clock, &two_days, Group::Day, &SalesFilter::default())?;
            let mut by_key: HashMap<&str, Acc> = HashMap::new();
            for row in &rows {
                by_key.entry(row.key.as_str()).or_default().add(&row.acc);
            }
            let day = |d: NaiveDate| {
                by_key
                    .get(d.format("%Y-%m-%d").to_string().as_str())
                    .copied()
                    .unwrap_or_default()
                    .totals(with_profit)
            };
            out.today = Some(day(clock.today));
            out.yesterday = Some(day(yesterday));
            let range = DateRange {
                from: clock.today - Duration::days(OVERVIEW_DAYS - 1),
                to: clock.today,
            };
            out.last_30_days = Some(daily(conn, clock, &range)?);
        }
        if has(Permission::ProductView) {
            out.low_stock = Some(low_stock(
                conn,
                has(Permission::ProductViewCost),
                OVERVIEW_TOP,
            )?);
            out.expiring = Some(expiring(conn, clock)?);
        }
        if has(Permission::CashViewAllShifts) {
            out.open_shifts = Some(shifts::open_shifts(conn, None)?);
        } else if has(Permission::CashShift) {
            out.open_shifts = Some(shifts::open_shifts(conn, Some(actor))?);
        }
        Ok(out)
    })
}
