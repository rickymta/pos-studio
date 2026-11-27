//! Sổ quỹ: danh sách phiếu thu / chi theo bộ lọc, tổng thu chi và số dư tiền mặt của quỹ cửa
//! hàng.
//!
//! Quyền: cần `cash.view_all_shifts`; riêng sổ của một ca thuộc chính thiết bị actor thì chỉ
//! cần `cash.shift`.

use rusqlite::{OptionalExtension, params};

use super::{CashKind, PayMethod};
use crate::auth::{Actor, Permission};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::Db;
use crate::error::CoreError;
use crate::inventory::ledger::valid_date;

/// Quỹ cần xem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Fund {
    /// Mọi phiếu (ca và quỹ cửa hàng).
    #[default]
    All,
    /// Chỉ quỹ cửa hàng (`shift_id` NULL).
    Store,
    /// Chỉ phiếu của một ca.
    Shift(String),
}

#[derive(Debug, Clone, Default)]
pub struct CashQuery {
    /// `entry_date` từ (giờ máy), `YYYY-MM-DD`.
    pub from: Option<String>,
    /// `entry_date` đến (giờ máy), `YYYY-MM-DD`.
    pub to: Option<String>,
    pub fund: Fund,
    pub kind: Option<CashKind>,
    pub method: Option<PayMethod>,
    pub category: Option<String>,
    pub cursor: Option<String>,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashBookEntry {
    pub id: String,
    pub code: String,
    pub kind: CashKind,
    pub method: PayMethod,
    pub amount: i64,
    pub category: String,
    pub entry_date: String,
    pub created_at: String,
    /// `None` = quỹ cửa hàng.
    pub shift_id: Option<String>,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    /// Mã chứng từ gốc (phiếu nhập, hoá đơn, mã khách…); với `shift` là tên két + giờ mở ca.
    pub ref_code: Option<String>,
    pub partner_name: Option<String>,
    pub note: String,
    /// `None` với phiếu lập trước M3 (chưa lưu người lập).
    pub created_by_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CashTotals {
    pub receipts_cash: i64,
    pub payments_cash: i64,
    pub receipts_transfer: i64,
    pub payments_transfer: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashBook {
    pub page: Page<CashBookEntry>,
    /// Trên toàn bộ bộ lọc, không theo trang. Với `Fund::All` (không lọc `category`) bỏ phiếu
    /// `fund_transfer`: tiền nộp quỹ lúc chốt ca là một phiếu chi của ca + một phiếu thu của quỹ
    /// cửa hàng, cộng cả hai sẽ đếm trùng (các phiếu vẫn có trong danh sách).
    pub totals: CashTotals,
    /// Số dư tiền mặt của quỹ cửa hàng (mọi thời điểm, không theo bộ lọc). `None` khi người xem
    /// thiếu `cash.view_all_shifts` (chỉ xem sổ ca của két mình).
    pub store_fund_cash_balance: Option<i64>,
}

/// Điều kiện lọc chung cho trang và tổng: `?1..?7`.
const FILTER: &str = "c.deleted_at IS NULL \
     AND (?1 IS NULL OR c.entry_date >= ?1) \
     AND (?2 IS NULL OR c.entry_date <= ?2) \
     AND (?3 = 'all' OR (?3 = 'store' AND c.shift_id IS NULL) \
          OR (?3 = 'shift' AND c.shift_id = ?4)) \
     AND (?5 IS NULL OR c.kind = ?5) \
     AND (?6 IS NULL OR c.method = ?6) \
     AND (?7 IS NULL OR c.category = ?7)";

pub fn book(db: &Db, actor: &Actor, q: CashQuery) -> Result<CashBook, CoreError> {
    let conn = db.conn();
    let own_shift = match &q.fund {
        Fund::Shift(id) => {
            let device: Option<String> = conn
                .query_row(
                    "SELECT device_id FROM shifts WHERE id = ?1 AND deleted_at IS NULL",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            match device {
                Some(d) => d == actor.device_id,
                None => {
                    // Không lộ việc ca có tồn tại hay không cho người thiếu quyền.
                    actor.require(Permission::CashViewAllShifts)?;
                    return Err(CoreError::NotFound);
                }
            }
        }
        _ => false,
    };
    if own_shift {
        if !actor.permissions.contains(&Permission::CashViewAllShifts) {
            actor.require(Permission::CashShift)?;
        }
    } else {
        actor.require(Permission::CashViewAllShifts)?;
    }
    for (field, v) in [("from", &q.from), ("to", &q.to)] {
        if let Some(d) = v
            && !valid_date(d)
        {
            return Err(CoreError::validation(field, "ngày phải dạng YYYY-MM-DD"));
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
    let (fund, shift_id) = match &q.fund {
        Fund::All => ("all", None),
        Fund::Store => ("store", None),
        Fund::Shift(id) => ("shift", Some(id.as_str())),
    };
    let kind = q.kind.map(|k| k.as_str());
    let method = q.method.map(|m| m.as_str());
    let category = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut stmt = conn.prepare(&format!(
        "SELECT c.id, c.code, c.kind, c.method, c.amount, c.category, c.entry_date, \
         c.created_at, c.shift_id, c.ref_type, c.ref_id, \
         CASE c.ref_type \
           WHEN 'purchase_order' THEN (SELECT code FROM purchase_orders WHERE id = c.ref_id) \
           WHEN 'purchase_return' THEN (SELECT code FROM purchase_returns WHERE id = c.ref_id) \
           WHEN 'invoice' THEN (SELECT code FROM invoices WHERE id = c.ref_id) \
           WHEN 'sale_return' THEN (SELECT code FROM sale_returns WHERE id = c.ref_id) \
           WHEN 'customer' THEN (SELECT code FROM customers WHERE id = c.ref_id) \
           WHEN 'shift' THEN (SELECT d.name || ' ' || \
                strftime('%d/%m/%Y %H:%M', s.opened_at, 'localtime') \
                FROM shifts s JOIN devices d ON d.id = s.device_id WHERE s.id = c.ref_id) \
         END, \
         CASE c.partner_type \
           WHEN 'customer' THEN (SELECT name FROM customers WHERE id = c.partner_id) \
           WHEN 'supplier' THEN (SELECT name FROM suppliers WHERE id = c.partner_id) \
         END, \
         c.note, u.display_name \
         FROM cash_entries c LEFT JOIN users u ON u.id = c.created_by \
         WHERE {FILTER} AND (?8 IS NULL OR (c.created_at, c.id) < (?8, ?9)) \
         ORDER BY c.created_at DESC, c.id DESC LIMIT ?10"
    ))?;
    let mut items: Vec<CashBookEntry> = stmt
        .query_map(
            params![
                q.from,
                q.to,
                fund,
                shift_id,
                kind,
                method,
                category,
                after_at,
                after_id,
                limit + 1
            ],
            |r| {
                let kind: String = r.get(2)?;
                let method: String = r.get(3)?;
                Ok(CashBookEntry {
                    id: r.get(0)?,
                    code: r.get(1)?,
                    kind: CashKind::parse(&kind).unwrap_or(CashKind::Receipt),
                    method: PayMethod::parse(&method).unwrap_or(PayMethod::Cash),
                    amount: r.get(4)?,
                    category: r.get(5)?,
                    entry_date: r.get(6)?,
                    created_at: r.get(7)?,
                    shift_id: r.get(8)?,
                    ref_type: r.get(9)?,
                    ref_id: r.get(10)?,
                    ref_code: r.get(11)?,
                    partner_name: r.get(12)?,
                    note: r.get(13)?,
                    created_by_name: r.get(14)?,
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|e| encode_cursor(&e.created_at, &e.id))
    } else {
        None
    };

    let totals = conn.query_row(
        &format!(
            "SELECT \
               COALESCE(SUM(CASE WHEN c.kind = 'receipt' AND c.method = 'cash' THEN c.amount END), 0), \
               COALESCE(SUM(CASE WHEN c.kind = 'payment' AND c.method = 'cash' THEN c.amount END), 0), \
               COALESCE(SUM(CASE WHEN c.kind = 'receipt' AND c.method = 'transfer' THEN c.amount END), 0), \
               COALESCE(SUM(CASE WHEN c.kind = 'payment' AND c.method = 'transfer' THEN c.amount END), 0) \
             FROM cash_entries c WHERE {FILTER} \
               AND NOT (?3 = 'all' AND ?7 IS NULL AND c.category = 'fund_transfer')"
        ),
        params![q.from, q.to, fund, shift_id, kind, method, category],
        |r| {
            Ok(CashTotals {
                receipts_cash: r.get(0)?,
                payments_cash: r.get(1)?,
                receipts_transfer: r.get(2)?,
                payments_transfer: r.get(3)?,
            })
        },
    )?;
    let store_fund_cash_balance = if actor.permissions.contains(&Permission::CashViewAllShifts) {
        Some(store_fund_cash_balance(conn)?)
    } else {
        None
    };
    Ok(CashBook {
        page: Page { items, next_cursor },
        totals,
        store_fund_cash_balance,
    })
}

/// Thu − chi tiền mặt của quỹ cửa hàng (phiếu có `shift_id` NULL).
pub(crate) fn store_fund_cash_balance(conn: &rusqlite::Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(CASE kind WHEN 'receipt' THEN amount ELSE -amount END), 0) \
         FROM cash_entries WHERE shift_id IS NULL AND method = 'cash' AND deleted_at IS NULL",
        [],
        |r| r.get(0),
    )?)
}
