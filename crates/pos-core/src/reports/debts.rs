//! Công nợ khách hàng / nhà cung cấp theo kỳ (T8), tính **ngược từ số dư hiện tại**
//! (`debt_balance`, luôn bằng tổng sổ công nợ): chỉ quét sổ từ đầu kỳ tới nay (chỉ mục
//! `*_debt_ledger_created_idx`).
//!
//! - `closing = debt_balance − Σ delta (created_at ≥ cuối kỳ)`, `opening = closing − Σ delta
//!   trong kỳ`;
//! - `increase = Σ delta > 0`, `decrease = −Σ delta < 0` trong kỳ (tách theo dấu từng bút toán,
//!   nên huỷ chứng từ hiện ở cả hai cột);
//! - `opening + increase − decrease = closing`.

use std::collections::HashMap;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::range::{DateRange, ReportClock, bounds};
use super::read_tx;
use crate::auth::{Actor, Permission};
use crate::error::CoreError;
use crate::text::normalize_search;

/// Đối tác của báo cáo công nợ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Party {
    Customer,
    Supplier,
}

impl Party {
    pub fn as_str(&self) -> &'static str {
        match self {
            Party::Customer => "customer",
            Party::Supplier => "supplier",
        }
    }

    /// `customer` / `supplier`; khác thì lỗi field `party`.
    pub fn parse(s: &str) -> Result<Party, CoreError> {
        match s.trim() {
            "customer" => Ok(Party::Customer),
            "supplier" => Ok(Party::Supplier),
            _ => Err(CoreError::validation(
                "party",
                "chọn khách hàng (customer) hoặc nhà cung cấp (supplier)",
            )),
        }
    }

    fn tables(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Party::Customer => ("customers", "customer_debt_ledger", "customer_id"),
            Party::Supplier => ("suppliers", "supplier_debt_ledger", "supplier_id"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtQuery {
    pub party: Party,
    pub range: DateRange,
    /// Khớp một đoạn của tên / mã / điện thoại (bỏ dấu).
    pub q: Option<String>,
    /// Bỏ đối tác mà cả bốn số bằng 0.
    pub only_nonzero: bool,
}

/// Một khách hàng / NCC. `> 0` là bên kia nợ (khách nợ cửa hàng; cửa hàng nợ NCC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtRow {
    pub id: String,
    pub code: String,
    /// Đối tác đã xoá mềm có hậu tố "(đã xoá)".
    pub name: String,
    pub phone: String,
    pub opening: i64,
    pub increase: i64,
    pub decrease: i64,
    pub closing: i64,
    /// Bút toán công nợ gần nhất trước cuối kỳ (UTC ISO); `None` nếu chưa có.
    pub last_activity_at: Option<String>,
}

/// Tổng của mọi dòng của báo cáo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DebtTotals {
    pub opening: i64,
    pub increase: i64,
    pub decrease: i64,
    pub closing: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtReport {
    pub party: Party,
    pub range: DateRange,
    /// `closing` giảm dần, rồi theo mã.
    pub rows: Vec<DebtRow>,
    pub totals: DebtTotals,
}

/// Phát sinh từ đầu kỳ tới nay của một đối tác.
#[derive(Debug, Clone, Copy, Default)]
struct Mv {
    increase: i64,
    decrease: i64,
    after: i64,
}

/// Báo cáo công nợ: cần `partner.view`; công nợ NCC cần thêm `product.view_cost` (như lịch sử
/// công nợ NCC và `SupplierDto.debt_balance`, M2-R3). Gồm cả đối tác đã xoá mềm khi còn số
/// khác 0.
pub fn debt_report(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &DebtQuery,
) -> Result<DebtReport, CoreError> {
    actor.require(Permission::PartnerView)?;
    if q.party == Party::Supplier {
        actor.require(Permission::ProductViewCost)?;
    }
    let (lo, hi) = bounds(&q.range, clock);
    let needle =
        q.q.as_deref()
            .map(normalize_search)
            .filter(|s| !s.is_empty());
    let (partners, ledger, key) = q.party.tables();
    read_tx(conn, |conn| {
        let mut moves: HashMap<String, Mv> = HashMap::new();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {key}, \
                    COALESCE(SUM(CASE WHEN created_at < ?2 AND delta > 0 THEN delta END), 0), \
                    COALESCE(SUM(CASE WHEN created_at < ?2 AND delta < 0 THEN -delta END), 0), \
                    COALESCE(SUM(CASE WHEN created_at >= ?2 THEN delta END), 0) \
             FROM {ledger} WHERE created_at >= ?1 AND deleted_at IS NULL GROUP BY {key}"
        ))?;
        let rows = stmt.query_map(params![lo, hi], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Mv {
                    increase: r.get(1)?,
                    decrease: r.get(2)?,
                    after: r.get(3)?,
                },
            ))
        })?;
        for row in rows {
            let (id, m) = row?;
            moves.insert(id, m);
        }
        let mut last: HashMap<String, String> = HashMap::new();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {key}, MAX(created_at) FROM {ledger} \
             WHERE created_at < ?1 AND deleted_at IS NULL GROUP BY {key}"
        ))?;
        let rows = stmt.query_map([&hi], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        for row in rows {
            let (id, at) = row?;
            last.insert(id, at);
        }

        let mut stmt = conn.prepare_cached(&format!(
            "SELECT id, code, name, phone, debt_balance, deleted_at IS NOT NULL FROM {partners} \
             WHERE (?1 IS NULL OR instr(search_text, ?1) > 0)"
        ))?;
        let partners = stmt.query_map([&needle], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        let mut totals = DebtTotals::default();
        for p in partners {
            let (id, code, name, phone, balance, deleted) = p?;
            let m = moves.get(&id).copied().unwrap_or_default();
            let closing = balance - m.after;
            let opening = closing - m.increase + m.decrease;
            let all_zero = opening == 0 && m.increase == 0 && m.decrease == 0 && closing == 0;
            if all_zero && (q.only_nonzero || deleted) {
                continue;
            }
            totals.opening += opening;
            totals.increase += m.increase;
            totals.decrease += m.decrease;
            totals.closing += closing;
            out.push(DebtRow {
                last_activity_at: last.remove(&id),
                id,
                code,
                name: if deleted {
                    format!("{name}{}", super::products::DELETED_SUFFIX)
                } else {
                    name
                },
                phone,
                opening,
                increase: m.increase,
                decrease: m.decrease,
                closing,
            });
        }
        out.sort_by(|a, b| {
            b.closing
                .cmp(&a.closing)
                .then_with(|| a.code.cmp(&b.code))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(DebtReport {
            party: q.party,
            range: q.range,
            rows: out,
            totals,
        })
    })
}
