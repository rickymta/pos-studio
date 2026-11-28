//! Báo cáo (spec 7.8): hàm **chỉ đọc** nhận `&Connection`, chạy được trên kết nối chính lẫn
//! kết nối đọc riêng. Mỗi báo cáo chạy trong một giao dịch đọc để các phần cùng một ảnh chụp
//! dữ liệu.
//!
//! Quyền: `report.sales` cho doanh thu / hàng bán chạy; mọi trường giá vốn hàng bán / lợi nhuận
//! chỉ có khi có `report.profit` (thiếu thì trường là `None`, không phải 0).

pub mod debts;
pub mod movement;
pub mod overview;
pub mod products;
pub mod range;
pub mod sales;
pub mod shifts;
pub mod xlsx;

use rusqlite::Connection;

use crate::auth::{Actor, Permission};
use crate::error::CoreError;

pub use range::{DateRange, Group, Period, ReportClock, bounds};

/// Lọc chung của báo cáo bán (T4): ca / thu ngân / quầy áp cho **chính chứng từ** (phiếu trả
/// theo `shift_id` / `created_by` / `device_id` của phiếu trả); danh mục tính theo dòng, gồm cả
/// danh mục con, theo danh mục hiện tại của hàng.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SalesFilter {
    pub shift_id: Option<String>,
    pub cashier_id: Option<String>,
    pub device_id: Option<String>,
    pub category_id: Option<String>,
}

impl SalesFilter {
    /// Bỏ khoảng trắng; chuỗi rỗng coi như không lọc.
    pub(crate) fn cleaned(&self) -> SalesFilter {
        let c = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        SalesFilter {
            shift_id: c(&self.shift_id),
            cashier_id: c(&self.cashier_id),
            device_id: c(&self.device_id),
            category_id: c(&self.category_id),
        }
    }
}

/// Tổng doanh thu của một nhóm chứng từ (T2). Tiền là VND.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SalesTotals {
    /// Số hoá đơn `completed` (lọc danh mục: hoá đơn có ít nhất một dòng thuộc danh mục).
    pub invoice_count: i64,
    /// Tiền hàng = Σ (`line_total` + giảm dòng).
    pub gross: i64,
    /// Giảm giá = Σ (giảm dòng + giảm cả đơn phân bổ).
    pub discount: i64,
    /// Doanh thu = Σ `net_total`.
    pub sales: i64,
    pub return_count: i64,
    /// Trả hàng = Σ `sale_return_lines.amount`, theo ngày trả.
    pub returns: i64,
    /// Doanh thu thuần = `sales − returns`.
    pub net: i64,
    /// Giá vốn = Σ `cost_value` dòng bán − Σ `cost_value` dòng trả; chỉ khi có `report.profit`.
    pub cogs: Option<i64>,
    /// `net − cogs`; chỉ khi có `report.profit`.
    pub profit: Option<i64>,
}

/// Bộ cộng dồn của [`SalesTotals`] (luôn giữ giá vốn, bỏ đi lúc trả kết quả nếu thiếu quyền).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Acc {
    pub invoice_count: i64,
    pub gross: i64,
    pub discount: i64,
    pub sales: i64,
    pub sale_cost: i64,
    pub return_count: i64,
    pub returns: i64,
    pub return_cost: i64,
}

impl Acc {
    pub(crate) fn add(&mut self, o: &Acc) {
        self.invoice_count += o.invoice_count;
        self.gross += o.gross;
        self.discount += o.discount;
        self.sales += o.sales;
        self.sale_cost += o.sale_cost;
        self.return_count += o.return_count;
        self.returns += o.returns;
        self.return_cost += o.return_cost;
    }

    pub(crate) fn totals(&self, with_profit: bool) -> SalesTotals {
        let net = self.sales - self.returns;
        let cogs = self.sale_cost - self.return_cost;
        SalesTotals {
            invoice_count: self.invoice_count,
            gross: self.gross,
            discount: self.discount,
            sales: self.sales,
            return_count: self.return_count,
            returns: self.returns,
            net,
            cogs: with_profit.then_some(cogs),
            profit: with_profit.then_some(net - cogs),
        }
    }
}

/// `true` khi actor xem được giá vốn hàng bán / lợi nhuận (`report.profit`, T6).
pub(crate) fn can_profit(actor: &Actor) -> bool {
    actor.permissions.contains(&Permission::ReportProfit)
}

/// Chạy `f` trong một giao dịch đọc (một ảnh chụp dữ liệu). Kết nối đang ở trong giao dịch
/// (vd. báo cáo gộp gọi lại báo cáo khác) thì chạy thẳng trong giao dịch đó.
pub(crate) fn read_tx<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    if !conn.is_autocommit() {
        return f(conn);
    }
    let tx = conn.unchecked_transaction()?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}

/// Điều kiện SQL "hàng `{col}` thuộc danh mục `?{param}` hoặc danh mục con" (đúng khi tham số
/// là NULL).
pub(crate) fn category_cond(col: &str, param: usize) -> String {
    format!(
        "(?{param} IS NULL OR {col} IN (SELECT p.id FROM products p WHERE p.category_id IN ( \
           WITH RECURSIVE sub(id) AS (SELECT ?{param} UNION ALL SELECT c.id FROM categories c \
             JOIN sub ON c.parent_id = sub.id WHERE c.deleted_at IS NULL) \
           SELECT id FROM sub)))"
    )
}
