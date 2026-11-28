//! Báo cáo ca làm việc: ca mở trong khoảng ngày (theo ngày **mở** ca giờ máy, như B4), kèm
//! doanh thu và tiền mặt dự kiến / đếm được / chênh lệch của từng ca.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::range::{DateRange, ReportClock, bounds};
use super::read_tx;
use crate::auth::{Actor, Permission};
use crate::cash::shifts::{self, Shift};
use crate::error::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShiftReportQuery {
    pub range: DateRange,
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShiftReportRow {
    /// Ca kèm tổng tiền (`totals`) như `GET /shifts/{id}`.
    pub shift: Shift,
    /// Σ tổng hoá đơn `completed` của ca.
    pub sales: i64,
    /// Σ tổng phiếu trả `completed` của ca.
    pub returns: i64,
    /// `sales − returns`.
    pub net: i64,
}

/// Báo cáo ca, mới mở trước: cần `cash.view_all_shifts`.
pub fn shift_report(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &ShiftReportQuery,
) -> Result<Vec<ShiftReportRow>, CoreError> {
    actor.require(Permission::CashViewAllShifts)?;
    let (lo, hi) = bounds(&q.range, clock);
    let device = q
        .device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    read_tx(conn, |conn| {
        let list = shifts::opened_between(conn, &lo, &hi, device)?;
        let sums = |sql: &str| -> Result<HashMap<String, i64>, CoreError> {
            let mut stmt = conn.prepare_cached(sql)?;
            let rows = stmt.query_map(params![lo, hi, device], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        let in_range = "SELECT id FROM shifts WHERE opened_at >= ?1 AND opened_at < ?2 \
             AND deleted_at IS NULL AND (?3 IS NULL OR device_id = ?3)";
        let sales = sums(&format!(
            "SELECT shift_id, SUM(total) FROM invoices WHERE shift_id IN ({in_range}) \
             AND status = 'completed' AND deleted_at IS NULL GROUP BY shift_id"
        ))?;
        let returns = sums(&format!(
            "SELECT shift_id, SUM(total) FROM sale_returns WHERE shift_id IN ({in_range}) \
             AND status = 'completed' AND deleted_at IS NULL GROUP BY shift_id"
        ))?;
        Ok(list
            .into_iter()
            .map(|shift| {
                let sales = sales.get(&shift.id).copied().unwrap_or(0);
                let returns = returns.get(&shift.id).copied().unwrap_or(0);
                ShiftReportRow {
                    shift,
                    sales,
                    returns,
                    net: sales - returns,
                }
            })
            .collect())
    })
}
