//! Ca bán hàng theo két (thiết bị). Mỗi thiết bị có tối đa một ca mở; nhiều thu ngân dùng
//! chung ca của két (S20).
//!
//! Quyền: mở / chốt / xem ca cần `cash.shift`. Thiếu `cash.view_all_shifts` thì chỉ thấy ca của
//! thiết bị mình hoặc ca mình mở, và chỉ chốt được ca của thiết bị mình.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::{CashKind, MAX_MONEY, NewCashEntry, PayMethod, open_shift_id, record};
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::catalog::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::inventory::ledger::valid_date;
use crate::reports::sales::PaymentBreakdown;
use crate::reports::{SalesTotals, read_tx};

/// Tổng tiền của ca (không tính phiếu nộp quỹ lúc chốt ca).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShiftTotals {
    pub cash_receipts: i64,
    pub cash_payments: i64,
    pub transfer_receipts: i64,
    pub transfer_payments: i64,
    /// Số hoá đơn `completed` của ca.
    pub invoice_count: i64,
    /// `opening_cash + cash_receipts − cash_payments`.
    pub expected_cash: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shift {
    pub id: String,
    pub device_id: String,
    pub device_name: String,
    pub opened_by: Option<String>,
    pub opened_by_name: Option<String>,
    pub opened_at: String,
    pub opening_cash: i64,
    pub closed_by: Option<String>,
    pub closed_by_name: Option<String>,
    pub closed_at: Option<String>,
    /// Chốt lúc đóng ca; `None` khi ca còn mở.
    pub expected_cash: Option<i64>,
    pub counted_cash: Option<i64>,
    /// `counted − expected`, có thể âm.
    pub diff: Option<i64>,
    pub handed_to_store_fund: i64,
    pub note: String,
    pub totals: ShiftTotals,
}

#[derive(Debug, Clone, Default)]
pub struct OpenShift {
    /// Tiền đầu ca trong két, VND `0..=MAX`.
    pub opening_cash: i64,
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct CloseShift {
    /// Tiền đếm được trong két.
    pub counted_cash: i64,
    /// Số tiền nộp về quỹ cửa hàng, `0..=counted_cash`.
    pub handed_to_store_fund: i64,
    /// Trống thì giữ ghi chú lúc mở ca.
    pub note: String,
}

#[derive(Debug, Clone, Default)]
pub struct ShiftQuery {
    pub device_id: Option<String>,
    /// Ngày mở ca (giờ máy) từ, `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày mở ca (giờ máy) đến, `YYYY-MM-DD`.
    pub to: Option<String>,
    pub cursor: Option<String>,
    pub limit: i64,
}

const COLS: &str = "s.id, s.device_id, d.name, s.opened_by, ou.display_name, s.opened_at, \
     s.opening_cash, s.closed_by, cu.display_name, s.closed_at, s.expected_cash, \
     s.counted_cash, s.diff, s.handed_to_store_fund, s.note";

const FROM: &str = "FROM shifts s JOIN devices d ON d.id = s.device_id \
     LEFT JOIN users ou ON ou.id = s.opened_by \
     LEFT JOIN users cu ON cu.id = s.closed_by";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Shift> {
    Ok(Shift {
        id: r.get(0)?,
        device_id: r.get(1)?,
        device_name: r.get(2)?,
        opened_by: r.get(3)?,
        opened_by_name: r.get(4)?,
        opened_at: r.get(5)?,
        opening_cash: r.get(6)?,
        closed_by: r.get(7)?,
        closed_by_name: r.get(8)?,
        closed_at: r.get(9)?,
        expected_cash: r.get(10)?,
        counted_cash: r.get(11)?,
        diff: r.get(12)?,
        handed_to_store_fund: r.get(13)?,
        note: r.get(14)?,
        totals: ShiftTotals::default(),
    })
}

/// Tổng tiền theo phiếu của ca. Phiếu nộp quỹ lúc chốt ca (`fund_transfer`, `ref_type`
/// `shift`) không tính, để `expected_cash` của ca đã chốt vẫn đúng như lúc chốt.
pub(crate) fn totals(
    conn: &Connection,
    shift_id: &str,
    opening_cash: i64,
) -> Result<ShiftTotals, CoreError> {
    let (cash_receipts, cash_payments, transfer_receipts, transfer_payments): (i64, i64, i64, i64) =
        conn.query_row(
            "SELECT \
           COALESCE(SUM(CASE WHEN kind = 'receipt' AND method = 'cash' THEN amount END), 0), \
           COALESCE(SUM(CASE WHEN kind = 'payment' AND method = 'cash' THEN amount END), 0), \
           COALESCE(SUM(CASE WHEN kind = 'receipt' AND method = 'transfer' THEN amount END), 0), \
           COALESCE(SUM(CASE WHEN kind = 'payment' AND method = 'transfer' THEN amount END), 0) \
         FROM cash_entries WHERE shift_id = ?1 AND deleted_at IS NULL \
         AND NOT (category = 'fund_transfer' AND ref_type = 'shift' AND ref_id = ?1)",
            [shift_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
    let invoice_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM invoices WHERE shift_id = ?1 AND status = 'completed' \
         AND deleted_at IS NULL",
        [shift_id],
        |r| r.get(0),
    )?;
    Ok(ShiftTotals {
        cash_receipts,
        cash_payments,
        transfer_receipts,
        transfer_payments,
        invoice_count,
        expected_cash: opening_cash + cash_receipts - cash_payments,
    })
}

fn load(conn: &Connection, id: &str) -> Result<Shift, CoreError> {
    let mut s = conn
        .query_row(
            &format!("SELECT {COLS} {FROM} WHERE s.id = ?1 AND s.deleted_at IS NULL"),
            [id],
            row,
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    s.totals = totals(conn, &s.id, s.opening_cash)?;
    Ok(s)
}

/// Ca mở trong `[lo, hi)` (UTC ISO), mới mở trước, kèm tổng tiền; `device_id` lọc theo két.
pub(crate) fn opened_between(
    conn: &Connection,
    lo: &str,
    hi: &str,
    device_id: Option<&str>,
) -> Result<Vec<Shift>, CoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLS} {FROM} WHERE s.deleted_at IS NULL \
         AND s.opened_at >= ?1 AND s.opened_at < ?2 AND (?3 IS NULL OR s.device_id = ?3) \
         ORDER BY s.opened_at DESC, s.id DESC"
    ))?;
    let mut items: Vec<Shift> = stmt
        .query_map(params![lo, hi, device_id], row)?
        .collect::<Result<_, _>>()?;
    for s in &mut items {
        s.totals = totals(conn, &s.id, s.opening_cash)?;
    }
    Ok(items)
}

/// Ca đang mở theo tên két, kèm tổng tiền: `None` → mọi két; `Some(actor)` → các ca `actor`
/// được xem khi thiếu `cash.view_all_shifts`, như `can_see` (ca của két này, hoặc ca chính người
/// đó mở ở két khác).
pub(crate) fn open_shifts(
    conn: &Connection,
    visible_to: Option<&Actor>,
) -> Result<Vec<Shift>, CoreError> {
    let device_id = visible_to.map(|a| a.device_id.as_str());
    let user_id = visible_to.and_then(|a| a.user_id.as_deref());
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLS} {FROM} WHERE s.deleted_at IS NULL AND s.closed_at IS NULL \
         AND (?1 IS NULL OR s.device_id = ?1 OR (?2 IS NOT NULL AND s.opened_by = ?2)) \
         ORDER BY d.name, s.opened_at, s.id"
    ))?;
    let mut items: Vec<Shift> = stmt
        .query_map(params![device_id, user_id], row)?
        .collect::<Result<_, _>>()?;
    for s in &mut items {
        s.totals = totals(conn, &s.id, s.opening_cash)?;
    }
    Ok(items)
}

fn can_see(actor: &Actor, s: &Shift) -> bool {
    actor.permissions.contains(&Permission::CashViewAllShifts)
        || s.device_id == actor.device_id
        || (s.opened_by.is_some() && s.opened_by == actor.user_id)
}

fn audit_json(s: &Shift) -> serde_json::Value {
    json!({
        "device_id": s.device_id,
        "opened_at": s.opened_at,
        "opening_cash": s.opening_cash,
        "closed_at": s.closed_at,
        "expected_cash": s.expected_cash,
        "counted_cash": s.counted_cash,
        "diff": s.diff,
        "handed_to_store_fund": s.handed_to_store_fund,
        "note": s.note,
    })
}

fn clean_note(note: &str) -> Result<String, CoreError> {
    let note = note.trim();
    if note.chars().count() > 500 {
        return Err(CoreError::validation("note", "tối đa 500 ký tự"));
    }
    Ok(note.to_string())
}

/// Ca đang mở của thiết bị actor; cần `cash.shift`.
pub fn current(db: &Db, actor: &Actor) -> Result<Option<Shift>, CoreError> {
    actor.require(Permission::CashShift)?;
    match open_shift_id(db.conn(), &actor.device_id)? {
        Some(id) => Ok(Some(load(db.conn(), &id)?)),
        None => Ok(None),
    }
}

/// Mở ca cho két (thiết bị) của actor; két đã có ca mở thì lỗi field `shift`.
pub fn open(db: &mut Db, actor: &Actor, input: OpenShift) -> Result<Shift, CoreError> {
    actor.require(Permission::CashShift)?;
    if !(0..=MAX_MONEY).contains(&input.opening_cash) {
        return Err(CoreError::validation(
            "opening_cash",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    let note = clean_note(&input.note)?;
    let id = db.write(actor, |ctx| open_tx(ctx, input.opening_cash, &note))?;
    load(db.conn(), &id)
}

fn open_tx(ctx: &WriteCtx, opening_cash: i64, note: &str) -> Result<String, CoreError> {
    if open_shift_id(ctx.tx, &ctx.actor.device_id)?.is_some() {
        return Err(CoreError::validation("shift", "quầy đã có ca đang mở"));
    }
    let id = new_id();
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO shifts(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, device_id, opened_by, opened_at, opening_cash, note) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?3, ?8, ?9)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            ctx.actor.device_id,
            ctx.actor.user_id,
            opening_cash,
            note
        ],
    )?;
    let after = load(ctx.tx, &id)?;
    audit::record(
        ctx,
        "shift.open",
        "shift",
        &id,
        None,
        Some(audit_json(&after)),
    )?;
    Ok(id)
}

/// Chốt ca: tính tiền phải có, chênh lệch, và nộp `handed_to_store_fund` về quỹ cửa hàng
/// (PC `fund_transfer` của ca + PT `fund_transfer` của quỹ). Người có `cash.shift` trên cùng
/// thiết bị chốt được; khác thiết bị cần `cash.view_all_shifts`.
pub fn close(db: &mut Db, actor: &Actor, id: &str, input: CloseShift) -> Result<Shift, CoreError> {
    actor.require(Permission::CashShift)?;
    if !(0..=MAX_MONEY).contains(&input.counted_cash) {
        return Err(CoreError::validation(
            "counted_cash",
            "số tiền phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    if !(0..=input.counted_cash).contains(&input.handed_to_store_fund) {
        return Err(CoreError::validation(
            "handed_to_store_fund",
            "số tiền nộp quỹ phải từ 0 đến số tiền đếm được",
        ));
    }
    let note = clean_note(&input.note)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        if before.device_id != actor.device_id {
            actor.require(Permission::CashViewAllShifts)?;
        }
        if before.closed_at.is_some() {
            return Err(CoreError::validation("status", "ca đã chốt"));
        }
        let expected = before.totals.expected_cash;
        let diff = input.counted_cash - expected;
        let handed = input.handed_to_store_fund;
        let note = if note.is_empty() {
            before.note.clone()
        } else {
            note.clone()
        };
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE shifts SET closed_by = ?1, closed_at = ?2, expected_cash = ?3, \
             counted_cash = ?4, diff = ?5, handed_to_store_fund = ?6, note = ?7, \
             updated_at = ?2, row_version = ?8, updated_by_device = ?9 WHERE id = ?10",
            params![
                actor.user_id,
                s.now,
                expected,
                input.counted_cash,
                diff,
                handed,
                note,
                s.row_version,
                s.device_id,
                id
            ],
        )?;
        if handed > 0 {
            let label = format!("Nộp tiền ca {} về quỹ cửa hàng", before.device_name);
            for (kind, shift_id) in [(CashKind::Payment, Some(id)), (CashKind::Receipt, None)] {
                record(
                    ctx,
                    NewCashEntry {
                        kind,
                        method: PayMethod::Cash,
                        amount: handed,
                        category: "fund_transfer",
                        ref_type: Some("shift"),
                        ref_id: Some(id),
                        partner_type: None,
                        partner_id: None,
                        shift_id,
                        note: label.clone(),
                    },
                )?;
            }
        }
        let after = load(ctx.tx, id)?;
        audit::record(
            ctx,
            "shift.close",
            "shift",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    load(db.conn(), id)
}

/// Chi tiết một ca (xem quyền đọc ở đầu module).
pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Shift, CoreError> {
    get_conn(db.conn(), actor, id)
}

fn get_conn(conn: &Connection, actor: &Actor, id: &str) -> Result<Shift, CoreError> {
    if !actor.permissions.contains(&Permission::CashViewAllShifts) {
        actor.require(Permission::CashShift)?;
    }
    let s = load(conn, id)?;
    if !can_see(actor, &s) {
        return Err(CoreError::PermissionDenied {
            permission: Permission::CashViewAllShifts.as_str().to_string(),
        });
    }
    Ok(s)
}

/// Phiếu quỹ của ca gộp theo `(loại, phương thức, nhóm)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashLine {
    pub kind: CashKind,
    pub method: PayMethod,
    /// `sale`, `sale_return`, `customer_payment`, `other_payment`, ... (xem [`NewCashEntry`]).
    pub category: String,
    pub count: i64,
    pub amount: i64,
}

/// Tóm tắt chốt ca (T20): doanh thu, tiền theo phương thức, phiếu quỹ của ca. Không có giá vốn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShiftSummary {
    pub shift: Shift,
    /// Hoá đơn theo `invoices.shift_id`, phiếu trả theo `sale_returns.shift_id`; `cogs` /
    /// `profit` luôn `None`.
    pub sales: SalesTotals,
    pub payments: PaymentBreakdown,
    /// Phiếu quỹ theo `cash_entries.shift_id` (không tính phiếu nộp quỹ lúc chốt ca, như
    /// `totals`), theo `(kind, method, category)`.
    pub cash_lines: Vec<CashLine>,
}

/// Tóm tắt một ca để in phiếu chốt ca. Quyền đọc như [`get`] (`cash.shift` + ca của két mình /
/// mình mở, hoặc `cash.view_all_shifts`); không cần quyền báo cáo. Chạy trong một giao dịch đọc.
pub fn summary(conn: &Connection, actor: &Actor, id: &str) -> Result<ShiftSummary, CoreError> {
    read_tx(conn, |conn| {
        let shift = get_conn(conn, actor, id)?;
        let (invoice_count, gross, discount, sales): (i64, i64, i64, i64) = conn.query_row(
            "SELECT COUNT(DISTINCT i.id), COALESCE(SUM(l.line_total + l.discount), 0), \
                    COALESCE(SUM(l.discount + l.alloc_discount), 0), \
                    COALESCE(SUM(l.net_total), 0) \
             FROM invoices i JOIN invoice_lines l ON l.invoice_id = i.id \
             WHERE i.shift_id = ?1 AND i.status = 'completed' AND i.deleted_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let (cash, transfer, debt): (i64, i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(paid_cash - change_amount), 0), \
                    COALESCE(SUM(paid_transfer), 0), COALESCE(SUM(debt_amount), 0) \
             FROM invoices WHERE shift_id = ?1 AND status = 'completed' AND deleted_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (return_count, returns, refund_cash, refund_transfer, refund_debt): (
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(total), 0), COALESCE(SUM(refund_cash), 0), \
                    COALESCE(SUM(refund_transfer), 0), COALESCE(SUM(refund_debt), 0) \
             FROM sale_returns WHERE shift_id = ?1 AND status = 'completed' \
             AND deleted_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        let mut stmt = conn.prepare_cached(
            "SELECT kind, method, category, COUNT(*), COALESCE(SUM(amount), 0) \
             FROM cash_entries WHERE shift_id = ?1 AND deleted_at IS NULL \
             AND NOT (category = 'fund_transfer' AND ref_type = 'shift' AND ref_id = ?1) \
             GROUP BY kind, method, category ORDER BY kind, method, category",
        )?;
        let cash_lines = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .map(|row| {
                let (kind, method, category, count, amount) = row?;
                let bad = || CoreError::Database(format!("phiếu quỹ lạ: {kind} / {method}"));
                Ok(CashLine {
                    kind: CashKind::parse(&kind).ok_or_else(bad)?,
                    method: PayMethod::parse(&method).ok_or_else(bad)?,
                    category,
                    count,
                    amount,
                })
            })
            .collect::<Result<Vec<_>, CoreError>>()?;
        Ok(ShiftSummary {
            shift,
            sales: SalesTotals {
                invoice_count,
                gross,
                discount,
                sales,
                return_count,
                returns,
                net: sales - returns,
                cogs: None,
                profit: None,
            },
            payments: PaymentBreakdown {
                cash,
                transfer,
                debt,
                refund_cash,
                refund_transfer,
                refund_debt,
            },
            cash_lines,
        })
    })
}

/// Danh sách ca mới mở trước, phân trang bằng cursor `(opened_at, id)`.
pub fn list(db: &Db, actor: &Actor, q: ShiftQuery) -> Result<Page<Shift>, CoreError> {
    let all = actor.permissions.contains(&Permission::CashViewAllShifts);
    if !all {
        actor.require(Permission::CashShift)?;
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
    let (mine_device, mine_user) = if all {
        (None, None)
    } else {
        (Some(actor.device_id.as_str()), actor.user_id.as_deref())
    };
    let conn = db.conn();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} {FROM} WHERE s.deleted_at IS NULL \
         AND (?1 IS NULL OR s.device_id = ?1) \
         AND (?2 IS NULL OR date(s.opened_at, 'localtime') >= ?2) \
         AND (?3 IS NULL OR date(s.opened_at, 'localtime') <= ?3) \
         AND (?4 IS NULL OR s.device_id = ?4 OR s.opened_by = ?5) \
         AND (?6 IS NULL OR (s.opened_at, s.id) < (?6, ?7)) \
         ORDER BY s.opened_at DESC, s.id DESC LIMIT ?8"
    ))?;
    let mut items: Vec<Shift> = stmt
        .query_map(
            params![
                q.device_id,
                q.from,
                q.to,
                mine_device,
                mine_user,
                after_at,
                after_id,
                limit + 1
            ],
            row,
        )?
        .collect::<Result<_, _>>()?;
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|s| encode_cursor(&s.opened_at, &s.id))
    } else {
        None
    };
    for s in &mut items {
        s.totals = totals(conn, &s.id, s.opening_cash)?;
    }
    Ok(Page { items, next_cursor })
}
