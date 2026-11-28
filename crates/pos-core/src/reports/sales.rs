//! Báo cáo doanh thu / lợi nhuận theo kỳ, theo thu ngân, theo quầy (T2, T3, T4).
//!
//! Tính từ **dòng** để lọc được theo danh mục: hoá đơn `completed` trong khoảng theo
//! `invoices.created_at`, phiếu trả `completed` trong khoảng theo `sale_returns.created_at`
//! (ngày trả, không phải ngày của hoá đơn gốc). Chứng từ đã huỷ bị loại hẳn. Dòng hoá đơn và
//! dòng phiếu trả không bao giờ bị sửa / xoá mềm nên không lọc `deleted_at` của dòng (để nối
//! bằng chỉ mục phủ `invoice_lines_report_idx`).

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use super::range::{DateRange, Group, Period, ReportClock, bounds, period_sql, periods};
use super::{Acc, SalesFilter, SalesTotals, can_profit, category_cond, read_tx};
use crate::auth::{Actor, Permission};
use crate::error::CoreError;

/// Tên hiện cho thu ngân / quầy không xác định.
pub const UNKNOWN_PARTY: &str = "Không rõ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesQuery {
    pub range: DateRange,
    pub group: Group,
    pub filter: SalesFilter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodRow {
    pub period: Period,
    pub totals: SalesTotals,
}

/// Tiền theo phương thức thanh toán. `cash = Σ (paid_cash − change_amount)` (tiền thực nhận).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaymentBreakdown {
    pub cash: i64,
    pub transfer: i64,
    pub debt: i64,
    pub refund_cash: i64,
    pub refund_transfer: i64,
    pub refund_debt: i64,
}

/// Một thu ngân hoặc một quầy. `id = None`: chứng từ không ghi người / quầy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyRow {
    pub id: Option<String>,
    pub name: String,
    pub totals: SalesTotals,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesReport {
    pub range: DateRange,
    pub group: Group,
    pub totals: SalesTotals,
    /// Đủ mọi kỳ trong khoảng (kỳ trống có số 0).
    pub series: Vec<PeriodRow>,
    /// `None` khi lọc theo danh mục (tiền thanh toán gắn với cả hoá đơn, T4).
    pub payments: Option<PaymentBreakdown>,
    /// Doanh thu thuần giảm dần.
    pub by_cashier: Vec<PartyRow>,
    pub by_device: Vec<PartyRow>,
}

/// Một nhóm `(kỳ, thu ngân, quầy)` của lần quét.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScanRow {
    pub key: String,
    pub cashier_id: Option<String>,
    pub device_id: Option<String>,
    pub acc: Acc,
}

fn invoice_sql(group: Group, clock: &ReportClock) -> String {
    format!(
        "SELECT {k}, i.cashier_id, i.device_id, COUNT(DISTINCT i.id), \
                SUM(l.line_total + l.discount), SUM(l.discount + l.alloc_discount), \
                SUM(l.net_total), SUM(l.cost_value) \
         FROM invoices i JOIN invoice_lines l ON l.invoice_id = i.id \
         WHERE i.created_at >= ?1 AND i.created_at < ?2 \
           AND i.status = 'completed' AND i.deleted_at IS NULL \
           AND (?3 IS NULL OR i.shift_id = ?3) AND (?4 IS NULL OR i.cashier_id = ?4) \
           AND (?5 IS NULL OR i.device_id = ?5) AND {cat} \
         GROUP BY 1, 2, 3",
        k = period_sql(group, clock, "i.created_at"),
        cat = category_cond("l.product_id", 6),
    )
}

fn return_sql(group: Group, clock: &ReportClock) -> String {
    format!(
        "SELECT {k}, r.created_by, r.device_id, COUNT(DISTINCT r.id), \
                SUM(rl.amount), SUM(rl.cost_value) \
         FROM sale_returns r JOIN sale_return_lines rl ON rl.return_id = r.id \
         WHERE r.created_at >= ?1 AND r.created_at < ?2 \
           AND r.status = 'completed' AND r.deleted_at IS NULL \
           AND (?3 IS NULL OR r.shift_id = ?3) AND (?4 IS NULL OR r.created_by = ?4) \
           AND (?5 IS NULL OR r.device_id = ?5) AND {cat} \
         GROUP BY 1, 2, 3",
        k = period_sql(group, clock, "r.created_at"),
        cat = category_cond("rl.product_id", 6),
    )
}

/// Quét một lần hoá đơn và phiếu trả trong khoảng, gom theo `(kỳ, thu ngân, quầy)`.
pub(crate) fn scan(
    conn: &Connection,
    clock: &ReportClock,
    range: &DateRange,
    group: Group,
    filter: &SalesFilter,
) -> Result<Vec<ScanRow>, CoreError> {
    let (lo, hi) = bounds(range, clock);
    let f = filter.cleaned();
    let args = params![lo, hi, f.shift_id, f.cashier_id, f.device_id, f.category_id];
    let mut out: Vec<ScanRow> = Vec::new();
    let mut stmt = conn.prepare_cached(&invoice_sql(group, clock))?;
    let rows = stmt.query_map(args, |r| {
        Ok(ScanRow {
            key: r.get(0)?,
            cashier_id: r.get(1)?,
            device_id: r.get(2)?,
            acc: Acc {
                invoice_count: r.get(3)?,
                gross: r.get(4)?,
                discount: r.get(5)?,
                sales: r.get(6)?,
                sale_cost: r.get(7)?,
                ..Acc::default()
            },
        })
    })?;
    for row in rows {
        out.push(row?);
    }
    let mut stmt = conn.prepare_cached(&return_sql(group, clock))?;
    let rows = stmt.query_map(args, |r| {
        Ok(ScanRow {
            key: r.get(0)?,
            cashier_id: r.get(1)?,
            device_id: r.get(2)?,
            acc: Acc {
                return_count: r.get(3)?,
                returns: r.get(4)?,
                return_cost: r.get(5)?,
                ..Acc::default()
            },
        })
    })?;
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Tiền theo phương thức thanh toán của hoá đơn / phiếu trả trong khoảng (không lọc danh mục).
pub(crate) fn payments(
    conn: &Connection,
    clock: &ReportClock,
    range: &DateRange,
    filter: &SalesFilter,
) -> Result<PaymentBreakdown, CoreError> {
    let (lo, hi) = bounds(range, clock);
    let f = filter.cleaned();
    let args = params![lo, hi, f.shift_id, f.cashier_id, f.device_id];
    let (cash, transfer, debt) = conn.query_row(
        "SELECT COALESCE(SUM(i.paid_cash - i.change_amount), 0), \
                COALESCE(SUM(i.paid_transfer), 0), COALESCE(SUM(i.debt_amount), 0) \
         FROM invoices i \
         WHERE i.created_at >= ?1 AND i.created_at < ?2 \
           AND i.status = 'completed' AND i.deleted_at IS NULL \
           AND (?3 IS NULL OR i.shift_id = ?3) AND (?4 IS NULL OR i.cashier_id = ?4) \
           AND (?5 IS NULL OR i.device_id = ?5)",
        args,
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (refund_cash, refund_transfer, refund_debt) = conn.query_row(
        "SELECT COALESCE(SUM(r.refund_cash), 0), COALESCE(SUM(r.refund_transfer), 0), \
                COALESCE(SUM(r.refund_debt), 0) \
         FROM sale_returns r \
         WHERE r.created_at >= ?1 AND r.created_at < ?2 \
           AND r.status = 'completed' AND r.deleted_at IS NULL \
           AND (?3 IS NULL OR r.shift_id = ?3) AND (?4 IS NULL OR r.created_by = ?4) \
           AND (?5 IS NULL OR r.device_id = ?5)",
        args,
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(PaymentBreakdown {
        cash,
        transfer,
        debt,
        refund_cash,
        refund_transfer,
        refund_debt,
    })
}

fn name_of(conn: &Connection, sql: &str, id: Option<&str>) -> Result<String, CoreError> {
    let Some(id) = id else {
        return Ok(UNKNOWN_PARTY.to_string());
    };
    let name: Option<String> = conn.query_row(sql, [id], |r| r.get(0)).optional()?;
    Ok(name.unwrap_or_else(|| UNKNOWN_PARTY.to_string()))
}

fn parties(
    conn: &Connection,
    sql: &str,
    accs: BTreeMap<Option<String>, Acc>,
    with_profit: bool,
) -> Result<Vec<PartyRow>, CoreError> {
    let mut out = Vec::with_capacity(accs.len());
    for (id, acc) in accs {
        out.push(PartyRow {
            name: name_of(conn, sql, id.as_deref())?,
            id,
            totals: acc.totals(with_profit),
        });
    }
    out.sort_by(|a, b| {
        b.totals
            .net
            .cmp(&a.totals.net)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

/// Báo cáo doanh thu: cần `report.sales`; `cogs` / `profit` chỉ khi có `report.profit`.
/// Nhóm theo ngày chỉ cho khoảng tới 186 ngày (field `group`).
pub fn sales_report(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &SalesQuery,
) -> Result<SalesReport, CoreError> {
    actor.require(Permission::ReportSales)?;
    q.group.check(&q.range)?;
    let with_profit = can_profit(actor);
    read_tx(conn, |conn| {
        let rows = scan(conn, clock, &q.range, q.group, &q.filter)?;
        let mut total = Acc::default();
        let mut by_key: HashMap<&str, Acc> = HashMap::new();
        let mut by_cashier: BTreeMap<Option<String>, Acc> = BTreeMap::new();
        let mut by_device: BTreeMap<Option<String>, Acc> = BTreeMap::new();
        for row in &rows {
            total.add(&row.acc);
            by_key.entry(row.key.as_str()).or_default().add(&row.acc);
            by_cashier
                .entry(row.cashier_id.clone())
                .or_default()
                .add(&row.acc);
            by_device
                .entry(row.device_id.clone())
                .or_default()
                .add(&row.acc);
        }
        let series = periods(&q.range, q.group)
            .into_iter()
            .map(|p| PeriodRow {
                totals: by_key
                    .get(p.key.as_str())
                    .copied()
                    .unwrap_or_default()
                    .totals(with_profit),
                period: p,
            })
            .collect();
        let payments = if q.filter.cleaned().category_id.is_some() {
            None
        } else {
            Some(payments(conn, clock, &q.range, &q.filter)?)
        };
        Ok(SalesReport {
            range: q.range,
            group: q.group,
            totals: total.totals(with_profit),
            series,
            payments,
            by_cashier: parties(
                conn,
                "SELECT display_name FROM users WHERE id = ?1",
                by_cashier,
                with_profit,
            )?,
            by_device: parties(
                conn,
                "SELECT name FROM devices WHERE id = ?1",
                by_device,
                with_profit,
            )?,
        })
    })
}

/// `EXPLAIN QUERY PLAN` của hai truy vấn quét chính (cho test chỉ mục).
#[doc(hidden)]
pub fn explain_sales(
    conn: &Connection,
    clock: &ReportClock,
    q: &SalesQuery,
) -> Result<Vec<String>, CoreError> {
    let (lo, hi) = bounds(&q.range, clock);
    let f = q.filter.cleaned();
    let mut out = Vec::new();
    for sql in [invoice_sql(q.group, clock), return_sql(q.group, clock)] {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let rows = stmt.query_map(
            params![lo, hi, f.shift_id, f.cashier_id, f.device_id, f.category_id],
            |r| r.get::<_, String>(3),
        )?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}
