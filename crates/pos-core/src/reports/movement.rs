//! Xuất – nhập – tồn theo kỳ (T7), tính **ngược từ số dư hiện tại** (`product_cost`, luôn bằng
//! tổng sổ kho theo bất biến M2): chỉ quét `stock_ledger` từ đầu kỳ tới nay (chỉ mục
//! `stock_ledger_created_idx`), không quét cả sổ.
//!
//! - `closing = product_cost − Σ sổ (created_at ≥ cuối kỳ)`, `opening = closing − Σ sổ trong kỳ`;
//! - cột theo `kind`: Nhập ← `opening`, `purchase`, `purchase_cancel`; Trả NCC ←
//!   `purchase_return`, `purchase_return_cancel`; Bán ← `sale`, `sale_cancel`; Khách trả ←
//!   `sale_return`, `sale_return_cancel`; Kiểm kho ← `stocktake_adjust`; `cost_adjust` chỉ có giá
//!   trị. Cột xuất (Trả NCC, Bán) là số dương. Huỷ chứng từ ghi vào **ngày huỷ** và trừ vào cột
//!   của chứng từ gốc (T3);
//! - `opening + purchase − purchase_return − sale + sale_return + adjust = closing` (số lượng;
//!   giá trị cộng thêm `cost_adjust`).

use std::collections::HashMap;

use rusqlite::{Connection, params};

use super::range::{DateRange, ReportClock, bounds};
use super::read_tx;
use crate::auth::{Actor, Permission};
use crate::catalog::search::fts_query;
use crate::catalog::{Page, decode_cursor, encode_cursor};
use crate::error::CoreError;
use crate::inventory::stock::{DISPLAY_UNITS_SQL, UnitFactor, display_units};
use crate::text::normalize_barcode;

use super::products::{DEFAULT_PRODUCTS_LIMIT, DELETED_SUFFIX, MAX_PRODUCTS_LIMIT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementQuery {
    pub range: DateRange,
    /// Gồm cả danh mục con.
    pub category_id: Option<String>,
    /// Khớp tên / mã (FTS tiền tố) hoặc đúng mã vạch.
    pub q: Option<String>,
    /// Bỏ hàng mà mọi cột (số lượng và giá trị) bằng 0. Hàng đã xoá mềm luôn bị bỏ khi mọi cột
    /// bằng 0.
    pub only_active: bool,
    /// Cursor của trang trước (theo `(sku, id)`).
    pub cursor: Option<String>,
    /// `0` = tất cả (Excel); âm = mặc định 50; tối đa 500.
    pub limit: i64,
}

/// Số lượng (phần nghìn đơn vị cơ bản) và giá trị (VND, chỉ khi có `product.view_cost`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Qv {
    pub qty_milli: i64,
    pub value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementRow {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub display_units: Vec<UnitFactor>,
    pub opening: Qv,
    pub purchase: Qv,
    pub purchase_return: Qv,
    pub sale: Qv,
    pub sale_return: Qv,
    pub adjust: Qv,
    /// Điều chỉnh giá vốn (chỉ giá trị).
    pub cost_adjust: Option<i64>,
    pub closing: Qv,
}

/// Tổng của mọi hàng khớp bộ lọc (không chỉ trang hiện tại).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovementTotals {
    pub opening: Qv,
    pub purchase: Qv,
    pub purchase_return: Qv,
    pub sale: Qv,
    pub sale_return: Qv,
    pub adjust: Qv,
    pub cost_adjust: Option<i64>,
    pub closing: Qv,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovementReport {
    pub page: Page<MovementRow>,
    pub totals: MovementTotals,
}

/// `(số lượng, giá trị)` cộng dồn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct P(i64, i64);

impl P {
    fn add(&mut self, q: i64, v: i64) {
        self.0 += q;
        self.1 += v;
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Mv {
    purchase: P,
    purchase_return: P,
    sale: P,
    sale_return: P,
    adjust: P,
    cost_adjust: i64,
    /// Tổng phát sinh từ cuối kỳ tới nay.
    after: P,
}

impl Mv {
    /// Tổng phát sinh (có dấu) trong kỳ.
    fn change(&self) -> P {
        P(
            self.purchase.0 - self.purchase_return.0 - self.sale.0
                + self.sale_return.0
                + self.adjust.0,
            self.purchase.1 - self.purchase_return.1 - self.sale.1
                + self.sale_return.1
                + self.adjust.1
                + self.cost_adjust,
        )
    }
}

/// Phát sinh theo hàng từ `lo` tới nay, tách phần trong kỳ (`< hi`) và phần sau kỳ.
fn ledger(conn: &Connection, lo: &str, hi: &str) -> Result<HashMap<String, Mv>, CoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT product_id, kind, \
                SUM(CASE WHEN created_at < ?2 THEN qty_delta_milli ELSE 0 END), \
                SUM(CASE WHEN created_at < ?2 THEN value_delta ELSE 0 END), \
                SUM(CASE WHEN created_at >= ?2 THEN qty_delta_milli ELSE 0 END), \
                SUM(CASE WHEN created_at >= ?2 THEN value_delta ELSE 0 END) \
         FROM stock_ledger WHERE created_at >= ?1 AND deleted_at IS NULL \
         GROUP BY product_id, kind",
    )?;
    let rows = stmt.query_map(params![lo, hi], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
        ))
    })?;
    let mut out: HashMap<String, Mv> = HashMap::new();
    for row in rows {
        let (product_id, kind, q, v, after_q, after_v) = row?;
        let m = out.entry(product_id).or_default();
        m.after.add(after_q, after_v);
        match kind.as_str() {
            "opening" | "purchase" | "purchase_cancel" => m.purchase.add(q, v),
            // Cột xuất là số dương.
            "purchase_return" | "purchase_return_cancel" => m.purchase_return.add(-q, -v),
            "sale" | "sale_cancel" => m.sale.add(-q, -v),
            "sale_return" | "sale_return_cancel" => m.sale_return.add(q, v),
            "stocktake_adjust" => m.adjust.add(q, v),
            "cost_adjust" => m.cost_adjust += v,
            other => {
                return Err(CoreError::Database(format!(
                    "loại phát sinh kho lạ: {other}"
                )));
            }
        }
    }
    Ok(out)
}

fn qv(p: P, with_cost: bool) -> Qv {
    Qv {
        qty_milli: p.0,
        value: with_cost.then_some(p.1),
    }
}

fn add_qv(t: &mut Qv, r: &Qv) {
    t.qty_milli += r.qty_milli;
    t.value = match (t.value, r.value) {
        (Some(a), Some(b)) => Some(a + b),
        _ => None,
    };
}

/// Xuất nhập tồn: cần `product.view`; giá trị (`Qv::value`, `cost_adjust`) chỉ khi có
/// `product.view_cost`.
pub fn movement_report(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &MovementQuery,
) -> Result<MovementReport, CoreError> {
    actor.require(Permission::ProductView)?;
    let with_cost = actor.permissions.contains(&Permission::ProductViewCost);
    let after = q.cursor.as_deref().map(decode_cursor).transpose()?;
    let search = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let fts = search.and_then(fts_query);
    let barcode = search.map(normalize_barcode);
    let category = q
        .category_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let (lo, hi) = bounds(&q.range, clock);
    read_tx(conn, |conn| {
        let moves = ledger(conn, &lo, &hi)?;
        let mut stmt = conn.prepare(
            "SELECT p.id, p.sku, p.name, p.base_unit, p.deleted_at IS NOT NULL, \
                    COALESCE(pc.qty_milli, 0), COALESCE(pc.value, 0) \
             FROM products p \
             LEFT JOIN product_cost pc ON pc.product_id = p.id AND pc.deleted_at IS NULL \
             WHERE (?1 IS NULL OR p.category_id IN ( \
                    WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT c.id FROM categories c \
                        JOIN sub ON c.parent_id = sub.id WHERE c.deleted_at IS NULL) \
                    SELECT id FROM sub)) \
               AND (?4 = 0 \
                    OR (?2 IS NOT NULL AND p.id IN (SELECT product_id FROM product_search \
                        WHERE product_search MATCH ?2)) \
                    OR p.id IN (SELECT product_id FROM product_barcodes \
                        WHERE barcode = ?3 AND deleted_at IS NULL)) \
             ORDER BY p.sku, p.id",
        )?;
        let products = stmt.query_map(params![category, fts, barcode, search.is_some()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
                P(r.get(5)?, r.get(6)?),
            ))
        })?;

        let mut totals = MovementTotals {
            cost_adjust: with_cost.then_some(0),
            ..MovementTotals::default()
        };
        for t in [
            &mut totals.opening,
            &mut totals.purchase,
            &mut totals.purchase_return,
            &mut totals.sale,
            &mut totals.sale_return,
            &mut totals.adjust,
            &mut totals.closing,
        ] {
            t.value = with_cost.then_some(0);
        }
        let limit = match q.limit {
            0 => i64::MAX,
            n if n < 0 => DEFAULT_PRODUCTS_LIMIT,
            n => n.min(MAX_PRODUCTS_LIMIT),
        };
        let mut page: Vec<MovementRow> = Vec::new();
        let mut more = false;
        for p in products {
            let (id, sku, name, base_unit, deleted, current) = p?;
            let m = moves.get(&id).copied().unwrap_or_default();
            let closing = P(current.0 - m.after.0, current.1 - m.after.1);
            let change = m.change();
            let opening = P(closing.0 - change.0, closing.1 - change.1);
            let all_zero = [
                opening,
                m.purchase,
                m.purchase_return,
                m.sale,
                m.sale_return,
                m.adjust,
                closing,
            ]
            .iter()
            .all(|p| *p == P::default())
                && m.cost_adjust == 0;
            if all_zero && (q.only_active || deleted) {
                continue;
            }
            let row = MovementRow {
                name: if deleted {
                    format!("{name}{DELETED_SUFFIX}")
                } else {
                    name
                },
                product_id: id,
                sku,
                base_unit,
                display_units: Vec::new(),
                opening: qv(opening, with_cost),
                purchase: qv(m.purchase, with_cost),
                purchase_return: qv(m.purchase_return, with_cost),
                sale: qv(m.sale, with_cost),
                sale_return: qv(m.sale_return, with_cost),
                adjust: qv(m.adjust, with_cost),
                cost_adjust: with_cost.then_some(m.cost_adjust),
                closing: qv(closing, with_cost),
            };
            add_qv(&mut totals.opening, &row.opening);
            add_qv(&mut totals.purchase, &row.purchase);
            add_qv(&mut totals.purchase_return, &row.purchase_return);
            add_qv(&mut totals.sale, &row.sale);
            add_qv(&mut totals.sale_return, &row.sale_return);
            add_qv(&mut totals.adjust, &row.adjust);
            add_qv(&mut totals.closing, &row.closing);
            if let (Some(t), Some(v)) = (totals.cost_adjust.as_mut(), row.cost_adjust) {
                *t += v;
            }
            let past_cursor = after.as_ref().is_none_or(|(s, i)| {
                (row.sku.as_str(), row.product_id.as_str()) > (s.as_str(), i.as_str())
            });
            if past_cursor {
                if (page.len() as i64) < limit {
                    page.push(row);
                } else {
                    more = true;
                }
            }
        }
        let next_cursor = if more {
            page.last().map(|r| encode_cursor(&r.sku, &r.product_id))
        } else {
            None
        };
        let mut units = conn.prepare_cached(DISPLAY_UNITS_SQL)?;
        for r in &mut page {
            r.display_units = display_units(&mut units, &r.product_id)?;
        }
        Ok(MovementReport {
            page: Page {
                items: page,
                next_cursor,
            },
            totals,
        })
    })
}
