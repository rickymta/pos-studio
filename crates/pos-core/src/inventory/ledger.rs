//! Sổ kho: cổng ghi duy nhất vào `stock_ledger`, `stock_lots` và `product_cost`.
//!
//! Mọi phát sinh kho đi qua [`post`]; không module nào khác được `INSERT` vào ba bảng này.
//! Bất biến giữ được nhờ `post` (kiểm tra cả ở bản release, vì `costing` chỉ `debug_assert`):
//! `stock_lots` và `product_cost` luôn bằng `SUM` của sổ theo (sản phẩm, lô) và theo sản phẩm.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};

use super::costing::{CostState, issue, receive, restore_out, reverse_in};
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

/// Giới hạn tiền (VND) như phần còn lại của hệ thống.
const MAX_MONEY: i64 = 1_000_000_000_000;

/// Lô của một phát sinh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LotRef {
    /// Hàng không theo lô.
    None,
    /// Lô đã có (theo id).
    Existing(String),
    /// Tìm lô theo `(sản phẩm, số lô, hạn dùng)`; nhập thì tạo nếu chưa có.
    ByExpiry {
        lot_no: Option<String>,
        /// `YYYY-MM-DD`.
        expiry_date: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementKind {
    Opening,
    Purchase,
    PurchaseReturn,
    PurchaseCancel,
    PurchaseReturnCancel,
    StocktakeAdjust,
    /// Xuất bán. Chỉ `checkout` gọi kind này, sau khi đã tự kiểm tra quyền và cài đặt bán
    /// vượt tồn: xuất với `LotRef::None` được làm tồn âm.
    Sale,
    /// Khách trả hàng: nhập lại đúng giá trị đã xuất (`restore_out`).
    SaleReturn,
    /// Huỷ hoá đơn: nhập lại đúng giá trị đã xuất (`restore_out`).
    SaleCancel,
    /// Huỷ phiếu trả hàng bán: xuất đúng giá trị đã nhập lại (`reverse_in`), không vượt tồn.
    SaleReturnCancel,
}

impl MovementKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MovementKind::Opening => "opening",
            MovementKind::Purchase => "purchase",
            MovementKind::PurchaseReturn => "purchase_return",
            MovementKind::PurchaseCancel => "purchase_cancel",
            MovementKind::PurchaseReturnCancel => "purchase_return_cancel",
            MovementKind::StocktakeAdjust => "stocktake_adjust",
            MovementKind::Sale => "sale",
            MovementKind::SaleReturn => "sale_return",
            MovementKind::SaleCancel => "sale_cancel",
            MovementKind::SaleReturnCancel => "sale_return_cancel",
        }
    }

    /// `true` với 4 kind bán hàng: hàng theo lô được dùng `LotRef::None` ("lô không rõ").
    pub fn is_sale_kind(&self) -> bool {
        matches!(
            self,
            MovementKind::Sale
                | MovementKind::SaleReturn
                | MovementKind::SaleCancel
                | MovementKind::SaleReturnCancel
        )
    }

    /// Kind đảo một lần xuất: nhập lại đúng giá trị gốc, giữ nguyên `last_unit_cost`.
    fn restores_out(&self) -> bool {
        matches!(
            self,
            MovementKind::PurchaseReturnCancel
                | MovementKind::SaleReturn
                | MovementKind::SaleCancel
        )
    }

    /// Kind đảo một lần nhập: xuất kèm đúng giá trị gốc (`amount`).
    fn reverses_in(&self) -> bool {
        matches!(
            self,
            MovementKind::PurchaseCancel | MovementKind::SaleReturnCancel
        )
    }
}

/// Một phát sinh kho. `qty_delta_milli > 0` là nhập, `< 0` là xuất.
#[derive(Debug, Clone)]
pub struct Movement<'a> {
    pub product_id: &'a str,
    pub lot: LotRef,
    pub qty_delta_milli: i64,
    pub kind: MovementKind,
    pub ref_type: &'a str,
    pub ref_id: &'a str,
    pub ref_line_id: Option<&'a str>,
    /// Tổng giá trị nhập (VND): bắt buộc khi nhập. Khi xuất phải là `None`, trừ `PurchaseCancel`
    /// và `SaleReturnCancel` (đảo đúng dòng sổ gốc) có thể mang giá trị gốc cần trừ ra.
    pub amount: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    pub ledger_id: String,
    pub lot_id: Option<String>,
    /// `amount` khi nhập, `-cost` khi xuất.
    pub value_delta: i64,
}

/// `YYYY-MM-DD` hợp lệ và đúng dạng chuẩn (không chấp nhận `2027-1-5`).
pub(crate) fn valid_date(s: &str) -> bool {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok_and(|d| d.format("%Y-%m-%d").to_string() == s)
}

/// Tìm lô theo `(sản phẩm, số lô, hạn)`.
fn find_lot(
    ctx: &WriteCtx,
    product_id: &str,
    lot_no: Option<&str>,
    expiry: &str,
) -> Result<Option<String>, CoreError> {
    Ok(ctx
        .tx
        .query_row(
            "SELECT id FROM lots WHERE product_id = ?1 AND COALESCE(lot_no, '') = ?2 \
             AND expiry_date = ?3 AND deleted_at IS NULL",
            params![product_id, lot_no.unwrap_or(""), expiry],
            |r| r.get(0),
        )
        .optional()?)
}

fn create_lot(
    ctx: &WriteCtx,
    product_id: &str,
    lot_no: Option<&str>,
    expiry: &str,
) -> Result<String, CoreError> {
    let id = new_id();
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO lots(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, product_id, lot_no, expiry_date) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            product_id,
            lot_no,
            expiry
        ],
    )?;
    Ok(id)
}

/// Kết quả giải `LotRef`: lô đã có (`id`) hoặc lô cần tạo sau khi mọi kiểm tra xong.
struct Resolved {
    id: Option<String>,
    /// `(lot_no, expiry_date)` của lô sẽ tạo.
    create: Option<(Option<String>, String)>,
}

/// Giải `LotRef`; chỉ đọc, không ghi gì (việc tạo lô để sau khi mọi kiểm tra đã qua).
fn resolve_lot(
    ctx: &WriteCtx,
    product_id: &str,
    track_lot: bool,
    lot: &LotRef,
    inbound: bool,
    kind: MovementKind,
) -> Result<Resolved, CoreError> {
    let found = |id: Option<String>| Resolved { id, create: None };
    match (track_lot, lot) {
        (false, LotRef::None) => Ok(found(None)),
        // Bán hàng: hàng theo lô có thể đi vào / ra "lô không rõ" (dòng `stock_lots` lot_id NULL).
        (true, LotRef::None) if kind.is_sale_kind() => Ok(found(None)),
        // Kiểm kho chỉnh được "lô không rõ" đã có (do bán vượt tồn), để đưa nó về số đếm thật.
        (true, LotRef::None) if kind == MovementKind::StocktakeAdjust => {
            let exists: Option<i64> = ctx
                .tx
                .query_row(
                    "SELECT 1 FROM stock_lots WHERE product_id = ?1 AND lot_id IS NULL \
                     AND deleted_at IS NULL",
                    [product_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(CoreError::validation("lot", "hàng theo lô phải có lô"));
            }
            Ok(found(None))
        }
        (false, _) => Err(CoreError::validation(
            "lot",
            "hàng không theo lô không được chỉ định lô",
        )),
        (true, LotRef::None) => Err(CoreError::validation("lot", "hàng theo lô phải có lô")),
        (true, LotRef::Existing(id)) => {
            let ok: i64 = ctx.tx.query_row(
                "SELECT COUNT(*) FROM lots WHERE id = ?1 AND product_id = ?2 \
                 AND deleted_at IS NULL",
                params![id, product_id],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(CoreError::validation("lot", "lô không thuộc sản phẩm này"));
            }
            Ok(found(Some(id.clone())))
        }
        (
            true,
            LotRef::ByExpiry {
                lot_no,
                expiry_date,
            },
        ) => {
            if !valid_date(expiry_date) {
                return Err(CoreError::validation(
                    "expiry_date",
                    "hạn dùng phải là ngày hợp lệ dạng YYYY-MM-DD",
                ));
            }
            let lot_no = lot_no.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if lot_no.is_some_and(|n| n.chars().count() > 50) {
                return Err(CoreError::validation("lot_no", "tối đa 50 ký tự"));
            }
            match find_lot(ctx, product_id, lot_no, expiry_date)? {
                Some(id) => Ok(found(Some(id))),
                None if inbound => Ok(Resolved {
                    id: None,
                    create: Some((lot_no.map(str::to_string), expiry_date.clone())),
                }),
                // Xuất từ lô chưa từng có: tồn của lô là 0 nên sẽ báo vượt tồn.
                None => Err(CoreError::validation("qty_milli", "vượt tồn")),
            }
        }
    }
}

/// Ghi một phát sinh kho: dòng `stock_ledger`, cập nhật `stock_lots` và `product_cost`
/// (kèm dòng `cost_adjust` nếu giá vốn phải điều chỉnh).
pub fn post(ctx: &WriteCtx, m: &Movement) -> Result<Posted, CoreError> {
    if m.qty_delta_milli == 0 {
        return Err(CoreError::validation("qty_milli", "số lượng phải khác 0"));
    }
    let inbound = m.qty_delta_milli > 0;
    match (inbound, m.amount) {
        (true, Some(a)) if (0..=MAX_MONEY).contains(&a) => {}
        (true, _) => {
            return Err(CoreError::validation(
                "amount",
                "nhập kho cần giá trị trong khoảng 0..=1.000.000.000.000",
            ));
        }
        (false, None) => {}
        // Bút toán đảo của phiếu nhập: trừ đúng giá trị của dòng sổ gốc.
        (false, Some(a)) if m.kind.reverses_in() && (0..=MAX_MONEY).contains(&a) => {}
        (false, Some(_)) => {
            return Err(CoreError::validation("amount", "xuất kho không có giá trị"));
        }
    }
    let qty = m
        .qty_delta_milli
        .checked_abs()
        .ok_or_else(|| CoreError::validation("qty_milli", "số lượng quá lớn"))?;

    let track_lot: bool = ctx
        .tx
        .query_row(
            "SELECT track_lot FROM products WHERE id = ?1 AND deleted_at IS NULL",
            [m.product_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    let resolved = resolve_lot(ctx, m.product_id, track_lot, &m.lot, inbound, m.kind)?;

    // Tồn của lô (hoặc của sản phẩm với hàng không theo lô).
    let lot_row: Option<(String, i64)> = if resolved.create.is_some() {
        None
    } else {
        ctx.tx
            .query_row(
                "SELECT id, qty_milli FROM stock_lots WHERE product_id = ?1 \
                 AND COALESCE(lot_id, '') = COALESCE(?2, '') AND deleted_at IS NULL",
                params![m.product_id, resolved.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
    };
    let lot_qty = lot_row.as_ref().map_or(0, |(_, q)| *q);
    // Chỉ bán từ "lô không rõ" / hàng không theo lô mới được vượt tồn (checkout đã kiểm tra
    // quyền và cài đặt); phần vượt tính giá vốn theo `last_unit_cost` trong `issue`.
    let may_go_negative = m.kind == MovementKind::Sale && m.lot == LotRef::None;
    if !inbound && !may_go_negative && qty > lot_qty {
        return Err(CoreError::validation("qty_milli", "vượt tồn"));
    }

    let cost_row: Option<(String, CostState)> = ctx
        .tx
        .query_row(
            "SELECT id, qty_milli, value, last_unit_cost FROM product_cost \
             WHERE product_id = ?1 AND deleted_at IS NULL",
            [m.product_id],
            |r| {
                Ok((
                    r.get(0)?,
                    CostState {
                        qty_milli: r.get(1)?,
                        value: r.get(2)?,
                        last_unit_cost: r.get(3)?,
                    },
                ))
            },
        )
        .optional()?;
    let state = cost_row.as_ref().map_or(CostState::default(), |(_, s)| *s);

    let overflow = |field: &str| CoreError::validation(field, "vượt giới hạn cho phép");
    let new_lot_qty = lot_qty
        .checked_add(m.qty_delta_milli)
        .ok_or_else(|| overflow("qty_milli"))?;
    let (new_state, adjust, value_delta) = if inbound {
        let amount = m.amount.unwrap_or(0);
        state
            .qty_milli
            .checked_add(qty)
            .ok_or_else(|| overflow("qty_milli"))?;
        state
            .value
            .checked_add(amount)
            .ok_or_else(|| overflow("amount"))?;
        // `receive` nhân `amount * 1000` bằng i128 nên không tràn.
        // Đảo của một lần xuất (huỷ phiếu trả NCC, khách trả hàng, huỷ hoá đơn) giữ nguyên
        // `last_unit_cost`.
        let (ns, adj) = if m.kind.restores_out() {
            restore_out(state, qty, amount)
        } else {
            receive(state, qty, amount)
        };
        if ns.last_unit_cost > MAX_MONEY {
            return Err(CoreError::validation(
                "amount",
                "đơn giá nhập vượt giới hạn cho phép",
            ));
        }
        (ns, adj, amount)
    } else if let Some(v) = m.amount {
        let (ns, adj) = reverse_in(state, qty, v);
        (ns, adj, -v)
    } else {
        let (ns, cost) = issue(state, qty);
        (ns, 0, -cost)
    };

    // Mọi kiểm tra đã qua: từ đây mới ghi (kể cả tạo lô).
    let lot_id = match &resolved.create {
        Some((lot_no, expiry)) => Some(create_lot(ctx, m.product_id, lot_no.as_deref(), expiry)?),
        None => resolved.id.clone(),
    };
    let s = ctx.stamp();
    let ledger_id = new_id();
    let insert_ledger = |id: &str, qty_delta: i64, value: i64, kind: &str| {
        ctx.tx.execute(
            "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, lot_id, qty_delta_milli, value_delta, kind, \
             ref_type, ref_id, ref_line_id, user_id, device_id) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?5)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                m.product_id,
                lot_id,
                qty_delta,
                value,
                kind,
                m.ref_type,
                m.ref_id,
                m.ref_line_id,
                ctx.actor.user_id
            ],
        )
    };
    insert_ledger(&ledger_id, m.qty_delta_milli, value_delta, m.kind.as_str())?;
    if adjust != 0 {
        insert_ledger(&new_id(), 0, adjust, "cost_adjust")?;
    }

    match lot_row {
        Some((id, _)) => {
            ctx.tx.execute(
                "UPDATE stock_lots SET qty_milli = ?1, updated_at = ?2, row_version = ?3, \
                 updated_by_device = ?4 WHERE id = ?5",
                params![new_lot_qty, s.now, s.row_version, s.device_id, id],
            )?;
        }
        None => {
            ctx.tx.execute(
                "INSERT INTO stock_lots(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, product_id, lot_id, qty_milli) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    new_id(),
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    m.product_id,
                    lot_id,
                    m.qty_delta_milli
                ],
            )?;
        }
    }
    match cost_row {
        Some((id, _)) => {
            ctx.tx.execute(
                "UPDATE product_cost SET qty_milli = ?1, value = ?2, last_unit_cost = ?3, \
                 updated_at = ?4, row_version = ?5, updated_by_device = ?6 WHERE id = ?7",
                params![
                    new_state.qty_milli,
                    new_state.value,
                    new_state.last_unit_cost,
                    s.now,
                    s.row_version,
                    s.device_id,
                    id
                ],
            )?;
        }
        None => {
            ctx.tx.execute(
                "INSERT INTO product_cost(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, product_id, qty_milli, value, last_unit_cost) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    new_id(),
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    m.product_id,
                    new_state.qty_milli,
                    new_state.value,
                    new_state.last_unit_cost
                ],
            )?;
        }
    }
    Ok(Posted {
        ledger_id,
        lot_id,
        value_delta,
    })
}

/// Đảo một dòng `cost_adjust` (qty 0) đã ghi lúc nhập: ghi dòng `cost_adjust` mới cùng hàng, lô và
/// tham chiếu với `value_delta` đối, và cộng giá trị đó vào `product_cost.value`. Dùng khi huỷ
/// phiếu nhập, sau khi đã đảo các dòng nhập gốc. Nếu sau đó `qty >= 0` mà `value < 0`, hoặc
/// `qty == 0` mà `value != 0`, ghi thêm một dòng `cost_adjust` đưa `value` về 0.
pub(crate) fn reverse_cost_adjust(ctx: &WriteCtx, original_row_id: &str) -> Result<(), CoreError> {
    type Row = (
        String,
        Option<String>,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let (product_id, lot_id, value, ref_type, ref_id, ref_line_id): Row = ctx
        .tx
        .query_row(
            "SELECT product_id, lot_id, value_delta, ref_type, ref_id, ref_line_id \
             FROM stock_ledger WHERE id = ?1 AND kind = 'cost_adjust' AND qty_delta_milli = 0 \
             AND deleted_at IS NULL",
            [original_row_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    let (cost_id, qty, cur): (String, i64, i64) = ctx
        .tx
        .query_row(
            "SELECT id, qty_milli, value FROM product_cost WHERE product_id = ?1 \
             AND deleted_at IS NULL",
            [&product_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    let mut new_value = cur
        .checked_sub(value)
        .ok_or_else(|| CoreError::validation("amount", "vượt giới hạn cho phép"))?;
    let s = ctx.stamp();
    let insert = |delta: i64| {
        ctx.tx.execute(
            "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, lot_id, qty_delta_milli, value_delta, kind, \
             ref_type, ref_id, ref_line_id, user_id, device_id) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 0, ?8, 'cost_adjust', ?9, ?10, ?11, ?12, ?5)",
            params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                product_id,
                lot_id,
                delta,
                ref_type,
                ref_id,
                ref_line_id,
                ctx.actor.user_id
            ],
        )
    };
    insert(-value)?;
    if (qty >= 0 && new_value < 0) || (qty == 0 && new_value != 0) {
        insert(-new_value)?;
        new_value = 0;
    }
    ctx.tx.execute(
        "UPDATE product_cost SET value = ?1, updated_at = ?2, row_version = ?3, \
         updated_by_device = ?4 WHERE id = ?5",
        params![new_value, s.now, s.row_version, s.device_id, cost_id],
    )?;
    Ok(())
}

/// Một chỗ số dư lệch khỏi tổng sổ kho. Dòng có `lot_id` hoặc không có giá trị là lệch tồn
/// theo lô; dòng có `expected_value` / `actual_value` là lệch tồn và giá trị theo sản phẩm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceMismatch {
    pub product_id: String,
    pub lot_id: Option<String>,
    pub expected_qty_milli: i64,
    pub actual_qty_milli: i64,
    pub expected_value: Option<i64>,
    pub actual_value: Option<i64>,
}

/// Đối chiếu `stock_lots` và `product_cost` với tổng của `stock_ledger`. Cần `system.settings`. Giá trị (`expected_value`, `actual_value`) chỉ có khi có `product.view_cost`.
pub fn verify_balances(db: &Db, actor: &Actor) -> Result<Vec<BalanceMismatch>, CoreError> {
    actor.require(Permission::SystemSettings)?;
    // Giá trị chỉ trả cho người có quyền xem giá vốn.
    let with_cost = actor.permissions.contains(&Permission::ProductViewCost);
    verify_balances_conn(db.conn(), with_cost)
}

/// Phép đối chiếu của [`verify_balances`] trên một kết nối bất kỳ (kể cả kết nối đọc), không
/// kiểm quyền; `with_cost` = trả giá trị. Dùng chung với kiểm tra toàn vẹn (`system.backup`).
pub(crate) fn verify_balances_conn(
    conn: &Connection,
    with_cost: bool,
) -> Result<Vec<BalanceMismatch>, CoreError> {
    let mut out = Vec::new();

    // Theo (sản phẩm, lô): key lô rỗng là hàng không theo lô.
    let mut lots: BTreeMap<(String, String), (i64, i64)> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT product_id, COALESCE(lot_id, ''), SUM(qty_delta_milli) FROM stock_ledger \
         WHERE deleted_at IS NULL GROUP BY 1, 2",
    )?;
    for r in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?)))? {
        let (p, l, q) = r?;
        lots.entry((p, l)).or_default().0 = q;
    }
    let mut stmt = conn.prepare(
        "SELECT product_id, COALESCE(lot_id, ''), SUM(qty_milli) FROM stock_lots \
         WHERE deleted_at IS NULL GROUP BY 1, 2",
    )?;
    for r in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?)))? {
        let (p, l, q) = r?;
        lots.entry((p, l)).or_default().1 = q;
    }
    for ((product_id, lot), (expected, actual)) in lots {
        if expected != actual {
            out.push(BalanceMismatch {
                product_id,
                lot_id: (!lot.is_empty()).then_some(lot),
                expected_qty_milli: expected,
                actual_qty_milli: actual,
                expected_value: None,
                actual_value: None,
            });
        }
    }

    // Theo sản phẩm: (tồn, giá trị) kỳ vọng và thực tế.
    type Pair = ((i64, i64), (i64, i64));
    let mut products: BTreeMap<String, Pair> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT product_id, SUM(qty_delta_milli), SUM(value_delta) FROM stock_ledger \
         WHERE deleted_at IS NULL GROUP BY 1",
    )?;
    for r in stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })? {
        let (p, q, v) = r?;
        products.entry(p).or_default().0 = (q, v);
    }
    let mut stmt = conn.prepare(
        "SELECT product_id, qty_milli, value FROM product_cost WHERE deleted_at IS NULL",
    )?;
    for r in stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })? {
        let (p, q, v) = r?;
        products.entry(p).or_default().1 = (q, v);
    }
    for (product_id, (expected, actual)) in products {
        if expected != actual {
            out.push(BalanceMismatch {
                product_id,
                lot_id: None,
                expected_qty_milli: expected.0,
                actual_qty_milli: actual.0,
                expected_value: with_cost.then_some(expected.1),
                actual_value: with_cost.then_some(actual.1),
            });
        }
    }
    Ok(out)
}
