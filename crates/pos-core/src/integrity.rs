//! Kiểm tra toàn vẹn (spec 11.1, M7): `PRAGMA integrity_check` / `quick_check`, khoá ngoại,
//! số dư kho với sổ kho, công nợ khách / NCC với sổ, chỉ mục tìm hàng, số chứng từ; và "Dựng lại
//! số dư từ sổ" (V6).
//!
//! [`check`] chỉ đọc, chạy trên một `&Connection` bất kỳ (tầng API dùng kết nối đọc `ReadDb` nên
//! không chặn quầy), trong **một** giao dịch đọc để các phép đối chiếu cùng một trạng thái.
//! [`repair`] chỉ sửa **số dư cache** theo **sổ** (sổ là nguồn sự thật, spec 6.2) qua
//! `Db::write` (có `change_log`, sự kiện, audit, bản sao nhận); số chứng từ chỉ tăng. Lỗi
//! `integrity_check` / khoá ngoại không tự sửa (cần khôi phục bản sao lưu).

use std::collections::BTreeMap;
use std::time::Instant;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::inventory::ledger::{BalanceMismatch, verify_balances_conn};

/// Số mẫu vi phạm khoá ngoại tối đa trong báo cáo.
const MAX_FK_SAMPLES: usize = 100;

/// Nguồn số chứng từ: `(tiền tố, bảng, cột mã)`. Chỉ mã dạng `<tiền tố><≥ 6 chữ số>` được tính
/// (mã nhập tay kiểu `ABC` không liên quan dãy số).
pub const SEQUENCE_SOURCES: &[(&str, &str, &str)] = &[
    ("HD", "invoices", "code"),
    ("TH", "sale_returns", "code"),
    ("PN", "purchase_orders", "code"),
    ("TN", "purchase_returns", "code"),
    ("KK", "stocktakes", "code"),
    ("PT", "cash_entries", "code"),
    ("PC", "cash_entries", "code"),
    ("SP", "products", "sku"),
    ("KH", "customers", "code"),
    ("NCC", "suppliers", "code"),
];

/// Dãy mã danh mục: lúc cấp tự bỏ qua mã đã có (mã nhập tay / nhập Excel trùng dãy, vd. dữ liệu
/// mẫu nhập sẵn `SP000001…` mà không tăng dãy), nên dãy tụt lại **không** gây trùng mã. Kiểm tra
/// toàn vẹn và "Dựng lại" bỏ qua các dãy này; chỉ [`rebuild_doc_sequences`] (dùng khi nâng máy
/// dự phòng) vẫn nâng chúng.
const SKIPS_TAKEN: &[&str] = &["SP", "KH", "NCC"];

/// Dãy mà số tụt lại sẽ cấp trùng mã chứng từ (hoá đơn, phiếu…).
fn strict_sources() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    SEQUENCE_SOURCES
        .iter()
        .filter(|(p, _, _)| !SKIPS_TAKEN.contains(p))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FkIssue {
    pub table: String,
    pub rowid: Option<i64>,
    pub parent: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FkSummary {
    pub total: i64,
    /// Tối đa 100 mẫu.
    pub samples: Vec<FkIssue>,
}

/// Số dư kho lệch sổ: dòng có `lot_id` hoặc không có giá trị là lệch theo (hàng, lô) ở
/// `stock_lots`; dòng có giá trị là lệch theo hàng ở `product_cost`. Giá trị chỉ có khi actor có
/// `product.view_cost`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StockIssue {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expected_qty_milli: i64,
    pub actual_qty_milli: i64,
    pub expected_value: Option<i64>,
    pub actual_value: Option<i64>,
}

/// Công nợ lệch sổ: `expected` = Σ sổ, `actual` = `debt_balance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DebtIssue {
    pub id: String,
    pub code: String,
    pub name: String,
    pub expected: i64,
    pub actual: i64,
}

/// Chỉ mục tìm hàng (FTS) lệch: số hàng chưa xoá và số dòng trong chỉ mục.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchIssue {
    pub products: i64,
    pub indexed: i64,
}

/// Dãy số chứng từ tụt lại: số kế tiếp sẽ cấp (`next_value`) không lớn hơn mã lớn nhất đã dùng.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeqIssue {
    pub prefix: String,
    pub next_value: i64,
    pub max_used: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntegrityReport {
    /// UTC, ISO 8601 mili-giây.
    pub checked_at: String,
    pub duration_ms: i64,
    pub quick: bool,
    /// Kết quả `quick_check` / `integrity_check`; `["ok"]` khi tốt.
    pub sqlite: Vec<String>,
    pub foreign_keys: FkSummary,
    pub stock: Vec<StockIssue>,
    pub customer_debt: Vec<DebtIssue>,
    pub supplier_debt: Vec<DebtIssue>,
    pub search_index: Option<SearchIssue>,
    pub sequences: Vec<SeqIssue>,
    pub ok: bool,
}

/// Kết quả "Dựng lại số dư từ sổ".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RepairReport {
    /// Số dòng `stock_lots` đã sửa hoặc thêm.
    pub stock_rows: usize,
    /// Số dòng `product_cost` đã sửa hoặc thêm.
    pub cost_rows: usize,
    pub customers: usize,
    pub suppliers: usize,
    pub search_rebuilt: bool,
    /// `(tiền tố, số cũ, số mới)` của dãy số đã nâng.
    pub sequences: Vec<(String, i64, i64)>,
}

/// Kiểm tra toàn vẹn; cần `system.backup`. `quick` → `PRAGMA quick_check` (nhanh, không kiểm
/// nội dung chỉ mục), không thì `PRAGMA integrity_check`. Chạy được trên kết nối chỉ đọc.
pub fn check(conn: &Connection, actor: &Actor, quick: bool) -> Result<IntegrityReport, CoreError> {
    actor.require(Permission::SystemBackup)?;
    let started = Instant::now();
    let checked_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    // Một giao dịch đọc: sổ và số dư đọc cùng một trạng thái dù quầy đang ghi (WAL).
    let tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    let sqlite = pragma_check(conn, quick)?;
    let foreign_keys = foreign_key_check(conn)?;
    let with_cost = actor.permissions.contains(&Permission::ProductViewCost);
    let stock = stock_issues(conn, verify_balances_conn(conn, with_cost)?)?;
    let customer_debt = debt_issues(conn, "customers", "customer_debt_ledger", "customer_id")?;
    let supplier_debt = debt_issues(conn, "suppliers", "supplier_debt_ledger", "supplier_id")?;
    let search_index = search_issue(conn)?;
    let sequences = sequence_issues(conn)?;
    drop(tx);
    let ok = sqlite == ["ok"]
        && foreign_keys.total == 0
        && stock.is_empty()
        && customer_debt.is_empty()
        && supplier_debt.is_empty()
        && search_index.is_none()
        && sequences.is_empty();
    Ok(IntegrityReport {
        checked_at,
        duration_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
        quick,
        sqlite,
        foreign_keys,
        stock,
        customer_debt,
        supplier_debt,
        search_index,
        sequences,
        ok,
    })
}

fn pragma_check(conn: &Connection, quick: bool) -> Result<Vec<String>, CoreError> {
    let sql = if quick {
        "PRAGMA quick_check"
    } else {
        "PRAGMA integrity_check"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn foreign_key_check(conn: &Connection) -> Result<FkSummary, CoreError> {
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let mut rows = stmt.query([])?;
    let mut out = FkSummary::default();
    while let Some(r) = rows.next()? {
        out.total += 1;
        if out.samples.len() < MAX_FK_SAMPLES {
            out.samples.push(FkIssue {
                table: r.get(0)?,
                rowid: r.get(1)?,
                parent: r.get(2)?,
            });
        }
    }
    Ok(out)
}

fn stock_issues(
    conn: &Connection,
    mismatches: Vec<BalanceMismatch>,
) -> Result<Vec<StockIssue>, CoreError> {
    let mut product = conn.prepare_cached("SELECT sku, name FROM products WHERE id = ?1")?;
    let mut lot = conn.prepare_cached("SELECT lot_no FROM lots WHERE id = ?1")?;
    let mut out = Vec::with_capacity(mismatches.len());
    for m in mismatches {
        let (sku, name) = product
            .query_row([&m.product_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?
            .unwrap_or_default();
        let lot_no = match &m.lot_id {
            Some(id) => lot
                .query_row([id], |r| r.get::<_, Option<String>>(0))
                .optional()?
                .flatten(),
            None => None,
        };
        out.push(StockIssue {
            product_id: m.product_id,
            sku,
            name,
            lot_id: m.lot_id,
            lot_no,
            expected_qty_milli: m.expected_qty_milli,
            actual_qty_milli: m.actual_qty_milli,
            expected_value: m.expected_value,
            actual_value: m.actual_value,
        });
    }
    Ok(out)
}

/// `(id, code, name, Σ sổ, debt_balance)` của các đối tác (kể cả đã xoá) có số dư lệch sổ.
fn debt_issues(
    conn: &Connection,
    table: &str,
    ledger: &str,
    fk: &str,
) -> Result<Vec<DebtIssue>, CoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT t.id, t.code, t.name, COALESCE(l.total, 0), t.debt_balance FROM {table} t \
         LEFT JOIN (SELECT {fk} AS pid, SUM(delta) AS total FROM {ledger} \
                    WHERE deleted_at IS NULL GROUP BY {fk}) l ON l.pid = t.id \
         WHERE COALESCE(l.total, 0) <> t.debt_balance ORDER BY t.code, t.id"
    ))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DebtIssue {
                id: r.get(0)?,
                code: r.get(1)?,
                name: r.get(2)?,
                expected: r.get(3)?,
                actual: r.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn search_issue(conn: &Connection) -> Result<Option<SearchIssue>, CoreError> {
    let products: i64 = conn.query_row(
        "SELECT COUNT(*) FROM products WHERE deleted_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    let indexed: i64 = conn.query_row("SELECT COUNT(*) FROM product_search", [], |r| r.get(0))?;
    // Dòng chỉ mục khớp đúng một hàng chưa xoá với cùng nội dung tìm.
    let matching: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT s.product_id) FROM product_search s \
         JOIN products p ON p.id = s.product_id AND p.deleted_at IS NULL \
         WHERE s.search_text = p.search_text",
        [],
        |r| r.get(0),
    )?;
    Ok((products != indexed || matching != products).then_some(SearchIssue { products, indexed }))
}

/// Mã lớn nhất đã dùng dạng `<prefix><≥ 6 chữ số>` (kể cả dòng đã xoá).
fn max_used(
    conn: &Connection,
    prefix: &str,
    table: &str,
    col: &str,
) -> Result<Option<i64>, CoreError> {
    let n = prefix.len() + 1;
    Ok(conn.query_row(
        &format!(
            "SELECT MAX(CAST(substr({col}, {n}) AS INTEGER)) FROM {table} \
             WHERE {col} GLOB ?1 AND substr({col}, {n}) NOT GLOB '*[^0-9]*'"
        ),
        [format!("{prefix}[0-9][0-9][0-9][0-9][0-9][0-9]*")],
        |r| r.get::<_, Option<i64>>(0),
    )?)
}

/// `next_value` của dãy; thiếu dòng = 1 (lần cấp kế tiếp ra số 1).
fn next_value(conn: &Connection, prefix: &str) -> Result<i64, CoreError> {
    Ok(conn
        .query_row(
            "SELECT next_value FROM doc_sequences WHERE prefix = ?1",
            [prefix],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(1))
}

fn sequence_issues(conn: &Connection) -> Result<Vec<SeqIssue>, CoreError> {
    let mut out = Vec::new();
    for (prefix, table, col) in strict_sources() {
        let Some(max) = max_used(conn, prefix, table, col)? else {
            continue;
        };
        let next = next_value(conn, prefix)?;
        if next <= max {
            out.push(SeqIssue {
                prefix: (*prefix).to_string(),
                next_value: next,
                max_used: max,
            });
        }
    }
    Ok(out)
}

/// Nâng dãy số chứng từ lên **ít nhất** `mã lớn nhất đã dùng + 1 + gap` (chỉ tăng, không bao giờ
/// giảm). `gap` > 0 khi nâng máy dự phòng (V11: mã đã in ở máy chính cũ nhưng chưa kịp sao không
/// bị cấp lại). Trả các dãy đã đổi `(tiền tố, số cũ, số mới)`. `doc_sequences` là bảng cục bộ.
/// Nâng mọi dãy trong [`SEQUENCE_SOURCES`], kể cả dãy mã danh mục.
pub fn rebuild_doc_sequences(
    conn: &Connection,
    gap: i64,
) -> Result<Vec<(String, i64, i64)>, CoreError> {
    raise_sequences(conn, SEQUENCE_SOURCES.iter(), gap)
}

fn raise_sequences<'a>(
    conn: &Connection,
    sources: impl Iterator<Item = &'a (&'static str, &'static str, &'static str)>,
    gap: i64,
) -> Result<Vec<(String, i64, i64)>, CoreError> {
    let gap = gap.max(0);
    let mut out = Vec::new();
    for (prefix, table, col) in sources {
        let Some(max) = max_used(conn, prefix, table, col)? else {
            continue;
        };
        let current = next_value(conn, prefix)?;
        let target = max.saturating_add(1).saturating_add(gap);
        if target > current {
            conn.execute(
                "INSERT INTO doc_sequences(prefix, next_value) VALUES (?1, ?2) \
                 ON CONFLICT(prefix) DO UPDATE SET next_value = excluded.next_value",
                params![prefix, target],
            )?;
            out.push(((*prefix).to_string(), current, target));
        }
    }
    Ok(out)
}

/// Dựng lại chỉ mục tìm hàng (FTS `product_search`, bảng cục bộ): xoá hết rồi nạp lại từ hàng
/// chưa xoá.
pub fn rebuild_product_search(conn: &Connection) -> Result<(), CoreError> {
    conn.execute("DELETE FROM product_search", [])?;
    conn.execute(
        "INSERT INTO product_search(product_id, search_text) \
         SELECT id, search_text FROM products WHERE deleted_at IS NULL",
        [],
    )?;
    Ok(())
}

/// Dựng lại số dư từ sổ; cần `system.backup`. Trong **một** `Db::write`: `stock_lots` (tồn theo
/// hàng, lô), `product_cost` (tồn, giá trị; giữ `last_unit_cost`), `customers.debt_balance`,
/// `suppliers.debt_balance` theo sổ — chỉ `UPDATE` dòng lệch (stamp mới → `change_log`), thiếu
/// dòng thì `INSERT`; rồi dựng lại chỉ mục tìm (khi lệch) và nâng dãy số chứng từ đang tụt.
/// Có sửa thì ghi audit `integrity.repair`; không có gì lệch thì không ghi gì.
pub fn repair(db: &mut Db, actor: &Actor) -> Result<RepairReport, CoreError> {
    actor.require(Permission::SystemBackup)?;
    db.write(actor, |ctx| {
        let conn: &Connection = ctx.tx;
        let mut report = RepairReport {
            stock_rows: repair_stock_lots(ctx)?,
            cost_rows: repair_product_cost(ctx)?,
            customers: repair_debt(ctx, "customers", "customer_debt_ledger", "customer_id")?,
            suppliers: repair_debt(ctx, "suppliers", "supplier_debt_ledger", "supplier_id")?,
            ..RepairReport::default()
        };
        if search_issue(conn)?.is_some() {
            rebuild_product_search(conn)?;
            report.search_rebuilt = true;
        }
        // Chỉ dãy chứng từ (như kiểm tra): dãy mã danh mục tụt lại không phải lỗi.
        report.sequences = raise_sequences(conn, strict_sources(), 0)?;
        let changed = report.stock_rows
            + report.cost_rows
            + report.customers
            + report.suppliers
            + report.sequences.len()
            + usize::from(report.search_rebuilt);
        if changed > 0 {
            audit::record(
                ctx,
                "integrity.repair",
                "store",
                &ctx.store_id,
                None,
                Some(json!({
                    "stock_rows": report.stock_rows,
                    "cost_rows": report.cost_rows,
                    "customers": report.customers,
                    "suppliers": report.suppliers,
                    "search_rebuilt": report.search_rebuilt,
                    "sequences": report.sequences,
                })),
            )?;
        }
        Ok(report)
    })
}

/// Tồn theo (hàng, lô) từ sổ; khoá lô rỗng = hàng không theo lô.
fn ledger_by_lot(conn: &Connection) -> Result<BTreeMap<(String, String), i64>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT product_id, COALESCE(lot_id, ''), SUM(qty_delta_milli) FROM stock_ledger \
         WHERE deleted_at IS NULL GROUP BY 1, 2",
    )?;
    let rows = stmt
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn repair_stock_lots(ctx: &WriteCtx) -> Result<usize, CoreError> {
    let conn: &Connection = ctx.tx;
    let mut expected = ledger_by_lot(conn)?;
    // Dòng hiện có (chưa xoá); cùng (hàng, lô) mà có nhiều dòng thì dòng đầu giữ số dư, các dòng
    // sau về 0 (chỉ mục UNIQUE ngăn trường hợp này, nhưng sửa vẫn phải hội tụ).
    let actual: Vec<(String, String, String, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT id, product_id, COALESCE(lot_id, ''), qty_milli FROM stock_lots \
             WHERE deleted_at IS NULL ORDER BY id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?
    };
    let mut fixed = 0;
    for (id, product_id, lot, qty) in actual {
        let want = expected.remove(&(product_id, lot)).unwrap_or(0);
        if want != qty {
            let s = ctx.stamp();
            conn.execute(
                "UPDATE stock_lots SET qty_milli = ?1, updated_at = ?2, row_version = ?3, \
                 updated_by_device = ?4 WHERE id = ?5",
                params![want, s.now, s.row_version, s.device_id, id],
            )?;
            fixed += 1;
        }
    }
    for ((product_id, lot), qty) in expected {
        if qty == 0 {
            continue;
        }
        let s = ctx.stamp();
        conn.execute(
            "INSERT INTO stock_lots(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, lot_id, qty_milli) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                product_id,
                (!lot.is_empty()).then_some(lot),
                qty
            ],
        )?;
        fixed += 1;
    }
    Ok(fixed)
}

fn repair_product_cost(ctx: &WriteCtx) -> Result<usize, CoreError> {
    let conn: &Connection = ctx.tx;
    let mut expected: BTreeMap<String, (i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT product_id, SUM(qty_delta_milli), SUM(value_delta) FROM stock_ledger \
             WHERE deleted_at IS NULL GROUP BY 1",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<Result<_, _>>()?
    };
    let actual: Vec<(String, String, i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT id, product_id, qty_milli, value FROM product_cost \
             WHERE deleted_at IS NULL ORDER BY id",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?
    };
    let mut fixed = 0;
    for (id, product_id, qty, value) in actual {
        let want = expected.remove(&product_id).unwrap_or((0, 0));
        if want != (qty, value) {
            let s = ctx.stamp();
            conn.execute(
                "UPDATE product_cost SET qty_milli = ?1, value = ?2, updated_at = ?3, \
                 row_version = ?4, updated_by_device = ?5 WHERE id = ?6",
                params![want.0, want.1, s.now, s.row_version, s.device_id, id],
            )?;
            fixed += 1;
        }
    }
    for (product_id, (qty, value)) in expected {
        if (qty, value) == (0, 0) {
            continue;
        }
        let s = ctx.stamp();
        conn.execute(
            "INSERT INTO product_cost(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_milli, value, last_unit_cost) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
            params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                product_id,
                qty,
                value
            ],
        )?;
        fixed += 1;
    }
    Ok(fixed)
}

fn repair_debt(ctx: &WriteCtx, table: &str, ledger: &str, fk: &str) -> Result<usize, CoreError> {
    let conn: &Connection = ctx.tx;
    let issues = debt_issues(conn, table, ledger, fk)?;
    for d in &issues {
        let s = ctx.stamp();
        conn.execute(
            &format!(
                "UPDATE {table} SET debt_balance = ?1, updated_at = ?2, row_version = ?3, \
                 updated_by_device = ?4 WHERE id = ?5"
            ),
            params![d.expected, s.now, s.row_version, s.device_id, d.id],
        )?;
    }
    Ok(issues.len())
}
