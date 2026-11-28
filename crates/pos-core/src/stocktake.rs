//! Kiểm kho (đếm mù). Đếm cần `stocktake.count`; cân bằng và huỷ cần `stocktake.balance`.
//! Xem phiếu (get/list) cần một trong hai quyền. Tồn hệ thống và chênh lệch chỉ hiện với người có
//! `stocktake.balance` (đếm mù): người chỉ có `stocktake.count` nhận `None`.
//!
//! Mỗi dòng ứng với một (hàng, lô). Mỗi lần quét hoặc đặt số đếm chụp lại `counted_at` và tồn hệ
//! thống của (hàng, lô) lúc đó; cân bằng điều chỉnh theo `đếm − tồn lúc đếm`, nên hàng bán hoặc
//! nhập sau thời điểm đếm không bị tính nhầm. Mọi ghi kho đi qua `ledger::post`.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::catalog::search::lookup_barcode;
use crate::catalog::{
    DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor, soft_delete,
};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{new_id, now_utc};
use crate::inventory::costing::{CostState, round_div, unit_cost};
use crate::inventory::ledger::{self, LotRef, Movement, MovementKind, valid_date};
use crate::requests::{self, Claim};

const CODE_PREFIX: &str = "KK";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StocktakeStatus {
    Counting,
    Balanced,
    Cancelled,
}

impl StocktakeStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            StocktakeStatus::Counting => "counting",
            StocktakeStatus::Balanced => "balanced",
            StocktakeStatus::Cancelled => "cancelled",
        }
    }

    fn parse(s: &str) -> Result<StocktakeStatus, CoreError> {
        match s {
            "counting" => Ok(StocktakeStatus::Counting),
            "balanced" => Ok(StocktakeStatus::Balanced),
            "cancelled" => Ok(StocktakeStatus::Cancelled),
            other => Err(CoreError::Database(format!(
                "trạng thái kiểm kho lạ: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StocktakeLine {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    /// Theo đơn vị cơ bản; `None` = chưa đếm.
    pub counted_qty_milli: Option<i64>,
    pub counted_at: Option<String>,
    /// Tồn hệ thống lúc đếm; chỉ có khi người xem có `stocktake.balance` và dòng đã đếm.
    pub system_qty_milli: Option<i64>,
    /// `đếm − tồn lúc đếm`; cùng điều kiện với `system_qty_milli`.
    pub diff_milli: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stocktake {
    pub id: String,
    pub code: String,
    pub status: StocktakeStatus,
    pub scope_note: String,
    pub category_id: Option<String>,
    pub lines: Vec<StocktakeLine>,
    pub created_by_name: Option<String>,
    pub created_at: String,
    pub balanced_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StocktakeSummary {
    pub id: String,
    pub code: String,
    pub status: StocktakeStatus,
    /// Ghi chú phạm vi (điện thoại hiện trong danh sách phiếu đang kiểm).
    pub scope_note: String,
    pub line_count: i64,
    pub counted_count: i64,
    pub created_at: String,
    pub balanced_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewStocktake {
    pub scope_note: String,
    /// Có thì tạo sẵn dòng cho mọi (hàng, lô) còn tồn của danh mục này và danh mục con.
    pub category_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StocktakeScan {
    /// Mã vạch; có thì quyết định hàng và đơn vị.
    pub barcode: Option<String>,
    /// Dùng khi không có mã vạch.
    pub product_id: Option<String>,
    /// Đơn vị của `qty_milli` khi không có mã vạch; bỏ trống thì đơn vị cơ bản.
    pub unit_id: Option<String>,
    pub lot: LotRef,
    /// Theo đơn vị quét, phải > 0.
    pub qty_milli: i64,
    /// UUID do client sinh để gửi lại an toàn (A10): gửi lại cùng id thì không cộng thêm.
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct StocktakeQuery {
    pub status: Option<StocktakeStatus>,
    pub cursor: Option<String>,
    /// `<= 0` nghĩa là mặc định (50); tối đa 200.
    pub limit: i64,
}

fn bad(field: &str, reason: &str) -> CoreError {
    CoreError::validation(field, reason)
}

fn can_balance(actor: &Actor) -> bool {
    actor.permissions.contains(&Permission::StocktakeBalance)
}

/// Xem phiếu: cần `stocktake.count` hoặc `stocktake.balance`.
fn require_view(actor: &Actor) -> Result<(), CoreError> {
    if actor.permissions.contains(&Permission::StocktakeCount) {
        Ok(())
    } else {
        actor.require(Permission::StocktakeBalance)
    }
}

// ===== Đọc =====

/// Đọc đầy đủ (tồn hệ thống và chênh lệch có giá trị); `redact` bỏ theo quyền người xem.
fn load(conn: &Connection, id: &str) -> Result<Stocktake, CoreError> {
    let (mut st, status): (Stocktake, String) = conn
        .query_row(
            "SELECT s.id, s.code, s.status, s.scope_note, s.category_id, u.display_name, \
             s.created_at, s.balanced_at \
             FROM stocktakes s LEFT JOIN users u ON u.id = s.created_by \
             WHERE s.id = ?1 AND s.deleted_at IS NULL",
            [id],
            |r| {
                Ok((
                    Stocktake {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: StocktakeStatus::Counting,
                        scope_note: r.get(3)?,
                        category_id: r.get(4)?,
                        lines: Vec::new(),
                        created_by_name: r.get(5)?,
                        created_at: r.get(6)?,
                        balanced_at: r.get(7)?,
                    },
                    r.get(2)?,
                ))
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    st.status = StocktakeStatus::parse(&status)?;
    let mut stmt = conn.prepare(
        "SELECT sl.id, sl.product_id, p.sku, p.name, p.base_unit, p.track_lot, sl.lot_id, \
         COALESCE(l.lot_no, sl.lot_no), COALESCE(l.expiry_date, sl.expiry_date), \
         sl.counted_qty_milli, sl.counted_at, sl.system_qty_at_count_milli \
         FROM stocktake_lines sl \
         JOIN products p ON p.id = sl.product_id \
         LEFT JOIN lots l ON l.id = sl.lot_id \
         WHERE sl.stocktake_id = ?1 AND sl.deleted_at IS NULL \
         ORDER BY p.name, COALESCE(l.expiry_date, sl.expiry_date, ''), sl.id",
    )?;
    st.lines = stmt
        .query_map([id], |r| {
            let counted: Option<i64> = r.get(9)?;
            let system: Option<i64> = r.get(11)?;
            Ok(StocktakeLine {
                id: r.get(0)?,
                product_id: r.get(1)?,
                sku: r.get(2)?,
                name: r.get(3)?,
                base_unit: r.get(4)?,
                track_lot: r.get(5)?,
                lot_id: r.get(6)?,
                lot_no: r.get(7)?,
                expiry_date: r.get(8)?,
                counted_qty_milli: counted,
                counted_at: r.get(10)?,
                system_qty_milli: counted.map(|_| system.unwrap_or(0)),
                diff_milli: counted.map(|c| c - system.unwrap_or(0)),
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(st)
}

/// Đếm mù: bỏ tồn hệ thống và chênh lệch nếu người xem thiếu `stocktake.balance`.
fn redact(mut st: Stocktake, actor: &Actor) -> Stocktake {
    if !can_balance(actor) {
        for l in &mut st.lines {
            l.system_qty_milli = None;
            l.diff_milli = None;
        }
    }
    st
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Stocktake, CoreError> {
    require_view(actor)?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn list(
    db: &Db,
    actor: &Actor,
    query: StocktakeQuery,
) -> Result<Page<StocktakeSummary>, CoreError> {
    require_view(actor)?;
    let limit = if query.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(query.limit)
    };
    let after = query.cursor.as_deref().map(decode_cursor).transpose()?;
    let (after_at, after_id) = match &after {
        Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
        None => (None, None),
    };
    let mut stmt = db.conn().prepare(
        "SELECT s.id, s.code, s.status, \
         (SELECT COUNT(*) FROM stocktake_lines l \
          WHERE l.stocktake_id = s.id AND l.deleted_at IS NULL), \
         (SELECT COUNT(*) FROM stocktake_lines l \
          WHERE l.stocktake_id = s.id AND l.deleted_at IS NULL \
            AND l.counted_qty_milli IS NOT NULL), \
         s.created_at, s.balanced_at, s.scope_note \
         FROM stocktakes s \
         WHERE s.deleted_at IS NULL \
           AND (?1 IS NULL OR s.status = ?1) \
           AND (?2 IS NULL OR (s.created_at, s.id) < (?2, ?3)) \
         ORDER BY s.created_at DESC, s.id DESC LIMIT ?4",
    )?;
    let rows: Vec<(StocktakeSummary, String)> = stmt
        .query_map(
            params![
                query.status.map(|s| s.as_str()),
                after_at,
                after_id,
                limit + 1
            ],
            |r| {
                Ok((
                    StocktakeSummary {
                        id: r.get(0)?,
                        code: r.get(1)?,
                        status: StocktakeStatus::Counting,
                        scope_note: r.get(7)?,
                        line_count: r.get(3)?,
                        counted_count: r.get(4)?,
                        created_at: r.get(5)?,
                        balanced_at: r.get(6)?,
                    },
                    r.get::<_, String>(2)?,
                ))
            },
        )?
        .collect::<Result<_, _>>()?;
    let mut items = Vec::with_capacity(rows.len());
    for (mut s, status) in rows {
        s.status = StocktakeStatus::parse(&status)?;
        items.push(s);
    }
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        items.last().map(|s| encode_cursor(&s.created_at, &s.id))
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}

// ===== Trợ giúp =====

fn require_counting(st: &Stocktake) -> Result<(), CoreError> {
    if st.status == StocktakeStatus::Counting {
        Ok(())
    } else {
        Err(bad(
            "status",
            "phiếu kiểm kho không còn ở trạng thái đang đếm",
        ))
    }
}

/// Như [`require_counting`] nhưng chỉ đọc trạng thái (trước khi giữ `request_id`).
fn require_counting_status(conn: &Connection, id: &str) -> Result<(), CoreError> {
    let status: String = conn
        .query_row(
            "SELECT status FROM stocktakes WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;
    if StocktakeStatus::parse(&status)? == StocktakeStatus::Counting {
        Ok(())
    } else {
        Err(bad(
            "status",
            "phiếu kiểm kho không còn ở trạng thái đang đếm",
        ))
    }
}

/// Tồn hiện tại của (hàng, lô); `lot_id = None` là hàng không theo lô.
fn stock_qty(conn: &Connection, product_id: &str, lot_id: Option<&str>) -> Result<i64, CoreError> {
    Ok(conn
        .query_row(
            "SELECT qty_milli FROM stock_lots WHERE product_id = ?1 \
             AND COALESCE(lot_id, '') = COALESCE(?2, '') AND deleted_at IS NULL",
            params![product_id, lot_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

fn cost_state(conn: &Connection, product_id: &str) -> Result<CostState, CoreError> {
    Ok(conn
        .query_row(
            "SELECT qty_milli, value, last_unit_cost FROM product_cost \
             WHERE product_id = ?1 AND deleted_at IS NULL",
            [product_id],
            |r| {
                Ok(CostState {
                    qty_milli: r.get(0)?,
                    value: r.get(1)?,
                    last_unit_cost: r.get(2)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

/// Số lượng theo đơn vị quét → đơn vị cơ bản; phải > 0 và chia hết (không lẻ phần nghìn).
fn base_qty(qty_milli: i64, factor_milli: i64) -> Result<i64, CoreError> {
    if qty_milli <= 0 {
        return Err(bad("qty_milli", "số lượng phải lớn hơn 0"));
    }
    let prod = qty_milli as i128 * factor_milli as i128;
    if prod % 1000 != 0 {
        return Err(bad(
            "qty_milli",
            "số lượng quy ra đơn vị cơ bản phải là số nguyên phần nghìn",
        ));
    }
    i64::try_from(prod / 1000).map_err(|_| bad("qty_milli", "số lượng quá lớn"))
}

/// Lô của một dòng: lô đã có (`lot_id`) hoặc lô chưa có (`lot_no` + `expiry_date`, tạo lúc cân bằng).
struct LineLot {
    lot_id: Option<String>,
    lot_no: Option<String>,
    expiry_date: Option<String>,
}

fn resolve_line_lot(
    conn: &Connection,
    product_id: &str,
    track_lot: bool,
    lot: &LotRef,
) -> Result<LineLot, CoreError> {
    let none = LineLot {
        lot_id: None,
        lot_no: None,
        expiry_date: None,
    };
    match (track_lot, lot) {
        (false, LotRef::None) => Ok(none),
        (false, LotRef::Existing(_)) => {
            Err(bad("lot_id", "hàng không theo lô không được chỉ định lô"))
        }
        (false, LotRef::ByExpiry { .. }) => {
            Err(bad("expiry_date", "hàng không theo lô không có hạn dùng"))
        }
        (true, LotRef::None) => Err(bad("lot_id", "hàng theo lô phải có lô")),
        (true, LotRef::Existing(id)) => {
            let ok: i64 = conn.query_row(
                "SELECT COUNT(*) FROM lots WHERE id = ?1 AND product_id = ?2 \
                 AND deleted_at IS NULL",
                params![id, product_id],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(bad("lot_id", "lô không thuộc sản phẩm này"));
            }
            Ok(LineLot {
                lot_id: Some(id.clone()),
                ..none
            })
        }
        (
            true,
            LotRef::ByExpiry {
                lot_no,
                expiry_date,
            },
        ) => {
            if !valid_date(expiry_date) {
                return Err(bad(
                    "expiry_date",
                    "hạn dùng phải là ngày hợp lệ dạng YYYY-MM-DD",
                ));
            }
            let lot_no = lot_no
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if lot_no.as_deref().is_some_and(|n| n.chars().count() > 50) {
                return Err(bad("lot_no", "tối đa 50 ký tự"));
            }
            let found: Option<String> = conn
                .query_row(
                    "SELECT id FROM lots WHERE product_id = ?1 AND COALESCE(lot_no, '') = ?2 \
                     AND expiry_date = ?3 AND deleted_at IS NULL",
                    params![product_id, lot_no.as_deref().unwrap_or(""), expiry_date],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(match found {
                Some(id) => LineLot {
                    lot_id: Some(id),
                    ..none
                },
                None => LineLot {
                    lot_id: None,
                    lot_no,
                    expiry_date: Some(expiry_date.clone()),
                },
            })
        }
    }
}

fn audit_json(st: &Stocktake) -> serde_json::Value {
    json!({
        "code": st.code,
        "status": st.status.as_str(),
        "lines": st.lines.len(),
    })
}

fn set_status(ctx: &WriteCtx, id: &str, status: StocktakeStatus) -> Result<(), CoreError> {
    let s = ctx.stamp();
    let balanced = status == StocktakeStatus::Balanced;
    ctx.tx.execute(
        "UPDATE stocktakes SET status = ?1, \
         balanced_at = CASE WHEN ?2 THEN ?3 ELSE balanced_at END, \
         updated_at = ?3, row_version = ?4, updated_by_device = ?5 WHERE id = ?6",
        params![
            status.as_str(),
            balanced,
            s.now,
            s.row_version,
            s.device_id,
            id
        ],
    )?;
    Ok(())
}

fn insert_line(
    ctx: &WriteCtx,
    stocktake_id: &str,
    product_id: &str,
    lot: &LineLot,
    counted: Option<(i64, i64)>,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO stocktake_lines(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, stocktake_id, product_id, lot_id, lot_no, expiry_date, \
         counted_qty_milli, counted_at, system_qty_at_count_milli) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            stocktake_id,
            product_id,
            lot.lot_id,
            lot.lot_no,
            lot.expiry_date,
            counted.map(|(c, _)| c),
            counted.map(|_| s.now.clone()),
            counted.map(|(_, sys)| sys),
        ],
    )?;
    Ok(())
}

/// Ghi số đếm của một dòng cùng thời điểm đếm và tồn hệ thống lúc đó (`None` = chưa đếm).
fn write_count(
    ctx: &WriteCtx,
    line_id: &str,
    counted: Option<(i64, i64)>,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE stocktake_lines SET counted_qty_milli = ?1, counted_at = ?2, \
         system_qty_at_count_milli = ?3, updated_at = ?4, row_version = ?5, \
         updated_by_device = ?6 WHERE id = ?7",
        params![
            counted.map(|(c, _)| c),
            counted.map(|_| s.now.clone()),
            counted.map(|(_, sys)| sys),
            s.now,
            s.row_version,
            s.device_id,
            line_id
        ],
    )?;
    Ok(())
}

/// Dòng "lô chờ" (chưa có `lot_id`, chỉ có số lô và hạn) mà lô đó nay đã tồn tại (vd. do một phiếu
/// nhập tạo ra): gắn dòng vào lô đó; nếu phiếu đã có dòng của lô này thì gộp số đếm và tồn hệ
/// thống lúc đếm của hai dòng vào một, xoá dòng chờ. Chỉ chạy với phiếu đang đếm.
fn reconcile_pending(ctx: &WriteCtx, id: &str) -> Result<(), CoreError> {
    let status: Option<String> = ctx
        .tx
        .query_row(
            "SELECT status FROM stocktakes WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if status.as_deref() != Some("counting") {
        return Ok(());
    }
    struct Row {
        id: String,
        product_id: String,
        lot_id: Option<String>,
        lot_no: Option<String>,
        expiry_date: Option<String>,
        counted: Option<i64>,
        counted_at: Option<String>,
        system: Option<i64>,
    }
    let rows: Vec<Row> = {
        let mut stmt = ctx.tx.prepare(
            "SELECT id, product_id, lot_id, lot_no, expiry_date, counted_qty_milli, counted_at, \
             system_qty_at_count_milli FROM stocktake_lines \
             WHERE stocktake_id = ?1 AND deleted_at IS NULL ORDER BY id",
        )?;
        stmt.query_map([id], |r| {
            Ok(Row {
                id: r.get(0)?,
                product_id: r.get(1)?,
                lot_id: r.get(2)?,
                lot_no: r.get(3)?,
                expiry_date: r.get(4)?,
                counted: r.get(5)?,
                counted_at: r.get(6)?,
                system: r.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?
    };
    for p in rows
        .iter()
        .filter(|r| r.lot_id.is_none() && r.expiry_date.is_some())
    {
        let found: Option<String> = ctx
            .tx
            .query_row(
                "SELECT id FROM lots WHERE product_id = ?1 AND COALESCE(lot_no, '') = ?2 \
                 AND expiry_date = ?3 AND deleted_at IS NULL",
                params![
                    p.product_id,
                    p.lot_no.as_deref().unwrap_or(""),
                    p.expiry_date
                ],
                |r| r.get(0),
            )
            .optional()?;
        let Some(lot_id) = found else { continue };
        let target = rows
            .iter()
            .find(|t| t.product_id == p.product_id && t.lot_id.as_deref() == Some(&lot_id));
        let s = ctx.stamp();
        match target {
            None => {
                ctx.tx.execute(
                    "UPDATE stocktake_lines SET lot_id = ?1, lot_no = NULL, expiry_date = NULL, \
                     updated_at = ?2, row_version = ?3, updated_by_device = ?4 WHERE id = ?5",
                    params![lot_id, s.now, s.row_version, s.device_id, p.id],
                )?;
            }
            Some(t) => {
                let counted = match (t.counted, p.counted) {
                    (None, None) => None,
                    (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
                };
                let system = counted.map(|_| t.system.unwrap_or(0) + p.system.unwrap_or(0));
                let counted_at = match (&t.counted_at, &p.counted_at) {
                    (Some(a), Some(b)) => Some(a.max(b).clone()),
                    (a, b) => a.clone().or(b.clone()),
                };
                soft_delete(ctx, "stocktake_lines", &p.id)?;
                ctx.tx.execute(
                    "UPDATE stocktake_lines SET counted_qty_milli = ?1, counted_at = ?2, \
                     system_qty_at_count_milli = ?3, updated_at = ?4, row_version = ?5, \
                     updated_by_device = ?6 WHERE id = ?7",
                    params![
                        counted,
                        counted_at,
                        system,
                        s.now,
                        s.row_version,
                        s.device_id,
                        t.id
                    ],
                )?;
            }
        }
    }
    Ok(())
}

// ===== Đếm =====

pub fn create(db: &mut Db, actor: &Actor, input: NewStocktake) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeCount)?;
    let note = input.scope_note.trim().to_string();
    if note.chars().count() > 500 {
        return Err(bad("scope_note", "ghi chú tối đa 500 ký tự"));
    }
    let id = new_id();
    db.write(actor, |ctx| {
        if let Some(cat) = &input.category_id {
            let ok: i64 = ctx.tx.query_row(
                "SELECT COUNT(*) FROM categories WHERE id = ?1 AND deleted_at IS NULL",
                [cat],
                |r| r.get(0),
            )?;
            if ok == 0 {
                return Err(bad("category_id", "danh mục không tồn tại"));
            }
        }
        let code = next_code(ctx, CODE_PREFIX)?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO stocktakes(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, status, category_id, scope_note, created_by) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 'counting', ?7, ?8, ?9)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                code,
                input.category_id,
                note,
                ctx.actor.user_id
            ],
        )?;
        if let Some(cat) = &input.category_id {
            let mut stmt = ctx.tx.prepare(
                "SELECT sl.product_id, sl.lot_id FROM stock_lots sl \
                 JOIN products p ON p.id = sl.product_id AND p.deleted_at IS NULL \
                 WHERE sl.deleted_at IS NULL AND sl.qty_milli <> 0 \
                   AND p.category_id IN ( \
                     WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT c.id FROM categories c \
                         JOIN sub ON c.parent_id = sub.id WHERE c.deleted_at IS NULL) \
                     SELECT id FROM sub) \
                 ORDER BY p.name, sl.id",
            )?;
            let rows: Vec<(String, Option<String>)> = stmt
                .query_map([cat], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            for (product_id, lot_id) in rows {
                let lot = LineLot {
                    lot_id,
                    lot_no: None,
                    expiry_date: None,
                };
                insert_line(ctx, &id, &product_id, &lot, None)?;
            }
        }
        let after = load(ctx.tx, &id)?;
        audit::record(
            ctx,
            "stocktake.create",
            "stocktake",
            &id,
            None,
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), &id)?, actor))
}

/// Quét một mặt hàng: cộng dồn số đếm vào dòng (hàng, lô), thêm dòng mới nếu chưa có. Gửi lại
/// cùng `request_id` thì không ghi gì và trả phiếu hiện tại (phiếu đã cân bằng / huỷ vẫn báo lỗi).
pub fn scan(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    input: StocktakeScan,
) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeCount)?;
    let barcode = input
        .barcode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let hit = match barcode {
        Some(b) => Some(lookup_barcode(db, actor, b)?.ok_or(CoreError::NotFound)?),
        None => None,
    };
    db.write(actor, |ctx| {
        require_counting_status(ctx.tx, id)?;
        let request = requests::claim(
            ctx.tx,
            input.request_id.as_deref(),
            requests::STOCKTAKE_SCAN,
            id,
            &now_utc(),
        )?;
        if request == Claim::Replayed {
            return Ok(());
        }
        reconcile_pending(ctx, id)?;
        let st = load(ctx.tx, id)?;
        require_counting(&st)?;

        let product_id = match (&hit, &input.product_id) {
            (Some(h), Some(p)) if &h.product_id != p => {
                return Err(bad("product_id", "không khớp với mã vạch"));
            }
            (Some(h), _) => h.product_id.clone(),
            (None, Some(p)) => p.clone(),
            (None, None) => return Err(bad("barcode", "cần mã vạch hoặc hàng")),
        };
        let track_lot: bool = ctx
            .tx
            .query_row(
                "SELECT track_lot FROM products WHERE id = ?1 AND deleted_at IS NULL",
                [&product_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CoreError::NotFound)?;
        let factor_milli: i64 = match (&hit, &input.unit_id) {
            (Some(h), _) => h.factor_milli,
            (None, Some(u)) => ctx
                .tx
                .query_row(
                    "SELECT factor_milli FROM product_units \
                     WHERE id = ?1 AND product_id = ?2 AND deleted_at IS NULL",
                    params![u, product_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| bad("unit_id", "đơn vị không thuộc hàng này"))?,
            (None, None) => 1000,
        };
        let base = base_qty(input.qty_milli, factor_milli)?;
        let lot = resolve_line_lot(ctx.tx, &product_id, track_lot, &input.lot)?;
        // Lô chưa tồn tại: tồn hệ thống là 0.
        let system = if track_lot && lot.lot_id.is_none() {
            0
        } else {
            stock_qty(ctx.tx, &product_id, lot.lot_id.as_deref())?
        };

        let existing = st.lines.iter().find(|l| {
            l.product_id == product_id
                && l.lot_id == lot.lot_id
                && (lot.lot_id.is_some()
                    || (l.lot_no == lot.lot_no && l.expiry_date == lot.expiry_date))
        });
        match existing {
            Some(l) => {
                let counted = l
                    .counted_qty_milli
                    .unwrap_or(0)
                    .checked_add(base)
                    .ok_or_else(|| bad("qty_milli", "số lượng quá lớn"))?;
                write_count(ctx, &l.id, Some((counted, system)))
            }
            None => insert_line(ctx, id, &product_id, &lot, Some((base, system))),
        }
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

/// Đặt số đếm tuyệt đối (theo đơn vị cơ bản) của một dòng; `None` = đánh dấu chưa đếm.
pub fn set_count(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    line_id: &str,
    qty_milli: Option<i64>,
) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeCount)?;
    if qty_milli.is_some_and(|q| q < 0) {
        return Err(bad("counted_qty_milli", "số lượng không được âm"));
    }
    db.write(actor, |ctx| {
        reconcile_pending(ctx, id)?;
        let st = load(ctx.tx, id)?;
        require_counting(&st)?;
        let line = st
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .ok_or(CoreError::NotFound)?;
        let counted = match qty_milli {
            Some(q) => {
                // Lô chờ (chưa có, chỉ có số lô + hạn): tồn hệ thống là 0. "Lô không rõ" của hàng
                // theo lô (không lô, không hạn) là dòng `stock_lots` lot_id NULL: lấy tồn thật.
                let system =
                    if line.track_lot && line.lot_id.is_none() && line.expiry_date.is_some() {
                        0
                    } else {
                        stock_qty(ctx.tx, &line.product_id, line.lot_id.as_deref())?
                    };
                Some((q, system))
            }
            None => None,
        };
        write_count(ctx, &line.id, counted)
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn remove_line(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    line_id: &str,
) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeCount)?;
    db.write(actor, |ctx| {
        let st = load(ctx.tx, id)?;
        require_counting(&st)?;
        let line = st
            .lines
            .iter()
            .find(|l| l.id == line_id)
            .ok_or(CoreError::NotFound)?;
        soft_delete(ctx, "stocktake_lines", &line.id)
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

// ===== Cân bằng / huỷ =====

/// Cân bằng: với mỗi dòng đã đếm, `diff = đếm − tồn lúc đếm`; `diff > 0` nhập theo giá vốn hiện
/// tại, `diff < 0` xuất theo giá vốn bình quân. Dòng chưa đếm bị bỏ qua. Nếu tồn hiện tại của một
/// (hàng, lô) không đủ cho lượng cần giảm (do bán sau lúc đếm) thì cả phiếu thất bại.
pub fn balance(db: &mut Db, actor: &Actor, id: &str) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeBalance)?;
    db.write(actor, |ctx| {
        reconcile_pending(ctx, id)?;
        let before = load(ctx.tx, id)?;
        require_counting(&before)?;

        // Tính mọi chênh lệch trước khi ghi; giá vốn đơn vị lấy một lần từ trạng thái hiện tại.
        let mut unit_costs: BTreeMap<&str, i64> = BTreeMap::new();
        let mut decreases: BTreeMap<(&str, Option<&str>), i64> = BTreeMap::new();
        let mut outbound: Vec<(&StocktakeLine, i64)> = Vec::new();
        let mut inbound: Vec<(&StocktakeLine, i64, i64)> = Vec::new();
        for l in &before.lines {
            let (Some(counted), system) = (l.counted_qty_milli, l.system_qty_milli.unwrap_or(0))
            else {
                continue;
            };
            let diff = counted - system;
            if diff < 0 {
                // Cộng dồn lượng giảm theo (hàng, lô) rồi mới so với tồn hiện tại.
                let need = decreases
                    .entry((l.product_id.as_str(), l.lot_id.as_deref()))
                    .or_insert(0);
                *need += -diff;
                let current = stock_qty(ctx.tx, &l.product_id, l.lot_id.as_deref())?;
                if current < *need {
                    return Err(bad(
                        "status",
                        &format!(
                            "tồn hiện tại của \"{}\" đã thấp hơn số cần giảm, hãy đếm lại",
                            l.name
                        ),
                    ));
                }
                outbound.push((l, diff));
            } else if diff > 0 {
                let uc = match unit_costs.get(l.product_id.as_str()) {
                    Some(v) => *v,
                    None => {
                        let v = unit_cost(cost_state(ctx.tx, &l.product_id)?);
                        unit_costs.insert(&l.product_id, v);
                        v
                    }
                };
                inbound.push((l, diff, round_div(uc as i128 * diff as i128, 1000)));
            }
        }

        let movement =
            |l: &'_ StocktakeLine, qty: i64, amount: Option<i64>| -> Result<(), CoreError> {
                let lot = match (&l.lot_id, &l.expiry_date) {
                    (Some(lid), _) => LotRef::Existing(lid.clone()),
                    (None, Some(exp)) => LotRef::ByExpiry {
                        lot_no: l.lot_no.clone(),
                        expiry_date: exp.clone(),
                    },
                    (None, None) => LotRef::None,
                };
                ledger::post(
                    ctx,
                    &Movement {
                        product_id: &l.product_id,
                        lot,
                        qty_delta_milli: qty,
                        kind: MovementKind::StocktakeAdjust,
                        ref_type: "stocktake",
                        ref_id: &before.id,
                        ref_line_id: Some(&l.id),
                        amount,
                    },
                )
                .map(|_| ())
            };
        // Xuất trước nhập để mọi lần kiểm tra tồn ở trên vẫn đúng.
        for (l, diff) in &outbound {
            movement(l, *diff, None)?;
        }
        for (l, diff, amount) in &inbound {
            movement(l, *diff, Some(*amount))?;
        }

        let total: i64 = outbound.iter().map(|(_, d)| *d).sum::<i64>()
            + inbound.iter().map(|(_, d, _)| *d).sum::<i64>();
        set_status(ctx, id, StocktakeStatus::Balanced)?;
        let after = load(ctx.tx, id)?;
        let mut after_json = audit_json(&after);
        after_json["lines_adjusted"] = json!(outbound.len() + inbound.len());
        after_json["total_diff_milli"] = json!(total);
        audit::record(
            ctx,
            "stocktake.balance",
            "stocktake",
            id,
            Some(audit_json(&before)),
            Some(after_json),
        )
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}

pub fn cancel(db: &mut Db, actor: &Actor, id: &str) -> Result<Stocktake, CoreError> {
    actor.require(Permission::StocktakeBalance)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        require_counting(&before)?;
        set_status(ctx, id, StocktakeStatus::Cancelled)?;
        let after = load(ctx.tx, id)?;
        audit::record(
            ctx,
            "stocktake.cancel",
            "stocktake",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )
    })?;
    Ok(redact(load(db.conn(), id)?, actor))
}
