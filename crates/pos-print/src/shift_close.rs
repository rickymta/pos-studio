//! Phiếu chốt ca in nhiệt: dữ liệu đúng JSON của `ShiftSummaryDto`
//! (`GET /api/v1/shifts/{id}/summary`) và bố cục trang in.

use chrono::{DateTime, Local};
use image::GrayImage;
use serde::{Deserialize, Serialize};

use crate::labels::{self, cash_category_label};
use crate::layout::{Align, Canvas};
use crate::receipt::{MARGIN, Paper, Styles, local_time, money};

/// Tổng phiếu quỹ của ca (giống `ShiftTotalsDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftCloseTotals {
    pub cash_receipts: i64,
    pub cash_payments: i64,
    pub transfer_receipts: i64,
    pub transfer_payments: i64,
    pub invoice_count: i64,
    /// `opening_cash + cash_receipts − cash_payments`.
    pub expected_cash: i64,
}

/// Thông tin ca (giống `ShiftDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftCloseInfo {
    pub id: String,
    pub device_id: String,
    pub device_name: String,
    pub opened_by: Option<String>,
    pub opened_by_name: Option<String>,
    /// UTC ISO.
    pub opened_at: String,
    pub opening_cash: i64,
    pub closed_by: Option<String>,
    pub closed_by_name: Option<String>,
    /// `None` khi ca còn mở.
    pub closed_at: Option<String>,
    pub expected_cash: Option<i64>,
    pub counted_cash: Option<i64>,
    /// `counted_cash − expected_cash`, có thể âm.
    pub diff: Option<i64>,
    pub handed_to_store_fund: i64,
    pub note: String,
    pub totals: ShiftCloseTotals,
}

/// Doanh thu của ca (giống `SalesTotalsDto`; tóm tắt chốt ca không có giá vốn).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftCloseSales {
    pub invoice_count: i64,
    pub gross: i64,
    pub discount: i64,
    pub sales: i64,
    pub return_count: i64,
    pub returns: i64,
    pub net: i64,
}

/// Tiền theo phương thức (giống `PaymentBreakdownDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftClosePayments {
    pub cash: i64,
    pub transfer: i64,
    pub debt: i64,
    pub refund_cash: i64,
    pub refund_transfer: i64,
    pub refund_debt: i64,
}

/// Phiếu quỹ gộp theo loại / phương thức / danh mục (giống `CashLineDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftCloseCashLine {
    /// `receipt` (thu) hoặc `payment` (chi).
    pub kind: String,
    /// `cash` hoặc `transfer`.
    pub method: String,
    pub category: String,
    pub count: i64,
    pub amount: i64,
}

/// Dữ liệu in phiếu chốt ca; các trường giống hệt `ShiftSummaryDto`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftCloseData {
    pub shift: ShiftCloseInfo,
    pub sales: ShiftCloseSales,
    pub payments: ShiftClosePayments,
    pub cash_lines: Vec<ShiftCloseCashLine>,
    pub store_name: String,
    pub store_address: String,
    pub store_phone: String,
}

impl ShiftCloseData {
    /// Ca đã chốt (có giờ chốt).
    pub fn closed(&self) -> bool {
        self.shift.closed_at.is_some()
    }
}

/// Khoản trừ (số dương in kèm dấu trừ): `-1.500`; bằng 0 thì `0` (không in `-0`), như phiếu A4.
fn neg(v: i64) -> String {
    if v == 0 { money(0) } else { money(-v) }
}

/// Số tiền có dấu: `+1.000`, `-500`, `0`.
fn signed(v: i64) -> String {
    if v > 0 {
        format!("+{}", money(v))
    } else {
        money(v)
    }
}

/// Dựng phiếu chốt ca thành ảnh 1-bit rộng `paper.dots()` chấm. Giờ in theo giờ máy.
///
/// Thứ tự: cửa hàng; "PHIẾU CHỐT CA" (ca chưa chốt thêm "TẠM TÍNH"); quầy, người / giờ mở và
/// chốt, giờ in; doanh thu; thanh toán; thu chi trong ca theo danh mục; tiền mặt tại quầy (đầu ca,
/// thu, chi, phải có, đếm được, chênh lệch có dấu, nộp quỹ); ghi chú; chỗ ký.
pub fn render_shift_close(d: &ShiftCloseData, paper: Paper) -> GrayImage {
    render_at(d, paper, Local::now())
}

fn render_at(d: &ShiftCloseData, paper: Paper, now: DateTime<Local>) -> GrayImage {
    let st = Styles::for_paper(paper);
    let s = &d.shift;
    let mut c = Canvas::new(paper.dots(), MARGIN);
    c.gap(8);
    c.text(st.title, &d.store_name, Align::Center);
    if !d.store_address.trim().is_empty() {
        c.text(st.small, &d.store_address, Align::Center);
    }
    if !d.store_phone.trim().is_empty() {
        c.text(
            st.small,
            &format!("{}: {}", labels::PHONE, d.store_phone),
            Align::Center,
        );
    }
    c.gap(8);
    c.text(st.bold, labels::SHIFT_TITLE, Align::Center);
    if !d.closed() {
        c.text(st.big, labels::SHIFT_PROVISIONAL, Align::Center);
    }
    c.gap(4);
    let who = |name: &Option<String>| name.clone().unwrap_or_default();
    c.text(
        st.body,
        &format!("{}: {}", labels::SHIFT_DEVICE, s.device_name),
        Align::Left,
    );
    c.text(
        st.body,
        format!(
            "{}: {} {}",
            labels::SHIFT_OPENED,
            local_time(&s.opened_at),
            who(&s.opened_by_name)
        )
        .trim_end(),
        Align::Left,
    );
    if let Some(closed_at) = &s.closed_at {
        c.text(
            st.body,
            format!(
                "{}: {} {}",
                labels::SHIFT_CLOSED,
                local_time(closed_at),
                who(&s.closed_by_name)
            )
            .trim_end(),
            Align::Left,
        );
    }
    c.text(
        st.small,
        &format!(
            "{}: {}",
            labels::SHIFT_PRINTED,
            now.format("%d/%m/%Y %H:%M")
        ),
        Align::Left,
    );
    c.rule(14);

    let x = (c.inner_width() * 0.05).round();
    let sales = &d.sales;
    c.text(st.bold, labels::SHIFT_SALES, Align::Left);
    c.pair(
        st.body,
        x,
        labels::SHIFT_INVOICES,
        &money(sales.invoice_count),
    );
    c.pair(st.body, x, labels::SHIFT_GROSS, &money(sales.gross));
    if sales.discount != 0 {
        c.pair(st.body, x, labels::SHIFT_DISCOUNT, &neg(sales.discount));
    }
    c.pair(st.body, x, labels::SHIFT_REVENUE, &money(sales.sales));
    if sales.return_count != 0 || sales.returns != 0 {
        c.pair(
            st.body,
            x,
            &format!("{} ({})", labels::SHIFT_RETURNS, sales.return_count),
            &neg(sales.returns),
        );
    }
    c.pair(st.bold, x, labels::SHIFT_NET, &money(sales.net));
    c.rule(14);

    let p = &d.payments;
    c.text(st.bold, labels::SHIFT_PAYMENTS, Align::Left);
    c.pair(st.body, x, labels::SHIFT_PAY_CASH, &money(p.cash));
    c.pair(st.body, x, labels::SHIFT_PAY_TRANSFER, &money(p.transfer));
    c.pair(st.body, x, labels::SHIFT_PAY_DEBT, &money(p.debt));
    for (label, v) in [
        (labels::SHIFT_REFUND_CASH, p.refund_cash),
        (labels::SHIFT_REFUND_TRANSFER, p.refund_transfer),
        (labels::SHIFT_REFUND_DEBT, p.refund_debt),
    ] {
        if v != 0 {
            c.pair(st.body, x, label, &neg(v));
        }
    }
    c.rule(14);

    c.text(st.bold, labels::SHIFT_CASH_BOOK, Align::Left);
    if d.cash_lines.is_empty() {
        c.text(st.small, labels::SHIFT_NO_CASH_LINES, Align::Left);
    }
    for l in &d.cash_lines {
        let payment = l.kind == "payment";
        let kind = if payment {
            labels::SHIFT_PAYMENT
        } else {
            labels::SHIFT_RECEIPT
        };
        let method = match l.method.as_str() {
            "cash" => labels::SHIFT_METHOD_CASH,
            "transfer" => labels::SHIFT_METHOD_TRANSFER,
            other => other,
        };
        let left = format!(
            "{kind} · {} · {method} ({})",
            cash_category_label(&l.category),
            l.count
        );
        let right = if payment {
            neg(l.amount)
        } else {
            money(l.amount)
        };
        c.pair(st.body, x, &left, &right);
    }
    c.rule(14);

    let t = &s.totals;
    c.text(st.bold, labels::SHIFT_DRAWER, Align::Left);
    c.pair(st.body, x, labels::SHIFT_OPENING, &money(s.opening_cash));
    c.pair(st.body, x, labels::SHIFT_CASH_IN, &money(t.cash_receipts));
    c.pair(st.body, x, labels::SHIFT_CASH_OUT, &neg(t.cash_payments));
    c.pair(
        st.bold,
        x,
        labels::SHIFT_EXPECTED,
        &money(s.expected_cash.unwrap_or(t.expected_cash)),
    );
    if let Some(counted) = s.counted_cash {
        c.pair(st.body, x, labels::SHIFT_COUNTED, &money(counted));
    }
    if let Some(diff) = s.diff {
        c.pair(st.bold, x, labels::SHIFT_DIFF, &signed(diff));
    }
    if d.closed() {
        c.pair(
            st.body,
            x,
            labels::SHIFT_HANDOVER,
            &money(s.handed_to_store_fund),
        );
    }
    let note = s.note.trim();
    if !note.is_empty() {
        c.gap(4);
        c.text(
            st.small,
            &format!("{}: {note}", labels::SHIFT_NOTE),
            Align::Left,
        );
    }

    c.gap(16);
    c.pair(
        st.small,
        0.0,
        labels::SHIFT_SIGN_CASHIER,
        labels::SHIFT_SIGN_RECEIVER,
    );
    c.gap(72);
    c.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_amounts() {
        assert_eq!(signed(0), "0");
        assert_eq!(signed(1_500), "+1.500");
        assert_eq!(signed(-20_000), "-20.000");
        assert_eq!(neg(0), "0");
        assert_eq!(neg(50_000), "-50.000");
    }
}
