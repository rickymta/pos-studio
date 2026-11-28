//! Lùi thời điểm của một chứng từ đã ghi (dữ liệu bán hàng mẫu, fixture test báo cáo).
//!
//! Mọi chứng từ ghi `created_at = Utc::now()`, nên dữ liệu mẫu nhiều ngày và fixture báo cáo
//! phải tạo chứng từ "bây giờ" rồi lùi về đúng giờ. Không dùng trong nghiệp vụ.

use chrono::{DateTime, Local, Utc};
use rusqlite::{Connection, params};

use crate::error::CoreError;

/// Loại chứng từ cần lùi giờ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doc {
    /// `id` hoá đơn.
    Invoice,
    /// `id` phiếu trả hàng bán.
    SaleReturn,
    PurchaseOrder,
    PurchaseReturn,
    Stocktake,
    /// `id` phiếu thu (`cash_entries`) của lần thu nợ khách.
    CustomerPayment,
    /// `id` phiếu chi (`cash_entries`) của lần trả nợ NCC.
    SupplierPayment,
    Shift,
    /// `ref_id` (lô nhập) của một lần nhập Excel: bút toán tồn đầu kỳ, nợ đầu kỳ khách / NCC,
    /// cùng lô / tồn theo lô / giá vốn của các hàng có tồn đầu kỳ trong lần nhập đó.
    Import,
}

/// `(bảng, điều kiện theo ?1 = id, cột thời gian thêm)` của mọi dòng thuộc chứng từ.
fn targets(doc: Doc) -> &'static [(&'static str, &'static str, &'static [&'static str])] {
    match doc {
        Doc::Invoice => &[
            ("invoices", "id = ?1", &["cancelled_at"]),
            ("invoice_lines", "invoice_id = ?1", &[]),
            (
                "invoice_line_lots",
                "line_id IN (SELECT id FROM invoice_lines WHERE invoice_id = ?1)",
                &[],
            ),
            ("stock_ledger", "ref_type = 'invoice' AND ref_id = ?1", &[]),
            ("cash_entries", "ref_type = 'invoice' AND ref_id = ?1", &[]),
            (
                "customer_debt_ledger",
                "ref_type = 'invoice' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::SaleReturn => &[
            ("sale_returns", "id = ?1", &["cancelled_at"]),
            ("sale_return_lines", "return_id = ?1", &[]),
            (
                "stock_ledger",
                "ref_type = 'sale_return' AND ref_id = ?1",
                &[],
            ),
            (
                "cash_entries",
                "ref_type = 'sale_return' AND ref_id = ?1",
                &[],
            ),
            (
                "customer_debt_ledger",
                "ref_type = 'sale_return' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::PurchaseOrder => &[
            ("purchase_orders", "id = ?1", &["completed_at"]),
            ("purchase_order_lines", "order_id = ?1", &[]),
            (
                "stock_ledger",
                "ref_type = 'purchase_order' AND ref_id = ?1",
                &[],
            ),
            (
                "cash_entries",
                "ref_type = 'purchase_order' AND ref_id = ?1",
                &[],
            ),
            (
                "supplier_debt_ledger",
                "ref_type = 'purchase_order' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::PurchaseReturn => &[
            ("purchase_returns", "id = ?1", &[]),
            ("purchase_return_lines", "return_id = ?1", &[]),
            (
                "stock_ledger",
                "ref_type = 'purchase_return' AND ref_id = ?1",
                &[],
            ),
            (
                "cash_entries",
                "ref_type = 'purchase_return' AND ref_id = ?1",
                &[],
            ),
            (
                "supplier_debt_ledger",
                "ref_type = 'purchase_return' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::Stocktake => &[
            ("stocktakes", "id = ?1", &["balanced_at"]),
            ("stocktake_lines", "stocktake_id = ?1", &["counted_at"]),
            (
                "stock_ledger",
                "ref_type = 'stocktake' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::CustomerPayment => &[
            ("cash_entries", "id = ?1", &[]),
            (
                "customer_debt_ledger",
                "ref_type = 'cash_entry' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::SupplierPayment => &[
            ("cash_entries", "id = ?1", &[]),
            (
                "supplier_debt_ledger",
                "ref_type = 'cash_entry' AND ref_id = ?1",
                &[],
            ),
        ],
        Doc::Shift => &[
            ("shifts", "id = ?1", &["opened_at", "closed_at"]),
            ("cash_entries", "ref_type = 'shift' AND ref_id = ?1", &[]),
        ],
        Doc::Import => &[
            (
                "lots",
                "id IN (SELECT lot_id FROM stock_ledger WHERE ref_type = 'import' AND ref_id = ?1)",
                &[],
            ),
            (
                "stock_lots",
                "product_id IN (SELECT product_id FROM stock_ledger                  WHERE ref_type = 'import' AND ref_id = ?1)",
                &[],
            ),
            (
                "product_cost",
                "product_id IN (SELECT product_id FROM stock_ledger                  WHERE ref_type = 'import' AND ref_id = ?1)",
                &[],
            ),
            ("stock_ledger", "ref_type = 'import' AND ref_id = ?1", &[]),
            (
                "customer_debt_ledger",
                "ref_type = 'import' AND ref_id = ?1",
                &[],
            ),
            (
                "supplier_debt_ledger",
                "ref_type = 'import' AND ref_id = ?1",
                &[],
            ),
        ],
    }
}

/// Đưa mọi mốc thời gian **muộn hơn** `at_utc` (UTC ISO mili-giây `…Z`) của chứng từ và các dòng
/// liên quan (dòng, lô của dòng, `stock_ledger` / `cash_entries` / `*_debt_ledger` theo
/// tham chiếu) về `at_utc`; mốc sớm hơn giữ nguyên. Vì vậy gọi theo đúng thứ tự thời gian, sau
/// mỗi thao tác trên chứng từ: tạo hoá đơn rồi lùi về giờ bán, huỷ rồi lùi về giờ huỷ (các dòng
/// của lần bán đã sớm hơn nên đứng yên). `cash_entries.entry_date` của dòng được lùi lấy ngày
/// giờ máy của `at_utc`. `row_version` không đổi (trigger `change_log` vẫn ghi lần sửa).
pub(crate) fn backdate(
    conn: &Connection,
    doc: Doc,
    id: &str,
    at_utc: &str,
) -> Result<(), CoreError> {
    let at: DateTime<Utc> = DateTime::parse_from_rfc3339(at_utc)
        .map_err(|_| CoreError::validation("at", "thời điểm phải là UTC ISO"))?
        .with_timezone(&Utc);
    let at_s = at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let local_date = at.with_timezone(&Local).format("%Y-%m-%d").to_string();
    for (table, cond, extra) in targets(doc) {
        let mut sets = vec![
            "created_at = MIN(created_at, ?2)".to_string(),
            "updated_at = MIN(updated_at, ?2)".to_string(),
        ];
        sets.extend(extra.iter().map(|c| format!("{c} = MIN({c}, ?2)")));
        if *table == "cash_entries" {
            sets.push("entry_date = CASE WHEN created_at > ?2 THEN ?3 ELSE entry_date END".into());
        }
        let sql = format!("UPDATE {table} SET {} WHERE {cond}", sets.join(", "));
        if *table == "cash_entries" {
            conn.execute(&sql, params![id, at_s, local_date])?;
        } else {
            conn.execute(&sql, params![id, at_s])?;
        }
    }
    Ok(())
}
