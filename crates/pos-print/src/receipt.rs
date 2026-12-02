//! Dữ liệu hoá đơn và bố cục trang in.

use chrono::{DateTime, Local};
use image::GrayImage;
use serde::{Deserialize, Serialize};

use crate::barcode::code128_modules;
use crate::font::Style;
use crate::labels;
use crate::layout::{Align, Canvas};
use crate::logo::logo_bitmap;
use crate::qr::qr_modules;

/// Khổ giấy in nhiệt (203 dpi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    Mm58,
    Mm80,
}

impl Paper {
    /// Số chấm một dòng: 384 (58 mm) hoặc 576 (80 mm).
    pub fn dots(self) -> u32 {
        match self {
            Paper::Mm58 => 384,
            Paper::Mm80 => 576,
        }
    }

    /// Bề rộng tối đa của logo: 0,8 × khổ giấy (307 / 460 chấm).
    pub(crate) fn logo_max_width(self) -> u32 {
        self.dots() * 4 / 5
    }

    /// Cỡ chữ thường (chấm).
    pub(crate) fn body_px(self) -> f32 {
        match self {
            Paper::Mm58 => 22.0,
            Paper::Mm80 => 26.0,
        }
    }

    /// Cạnh một ô QR (chấm).
    fn qr_module(self) -> u32 {
        match self {
            Paper::Mm58 => 4,
            Paper::Mm80 => 6,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Paper::Mm58 => "58 mm (384 chấm)",
            Paper::Mm80 => "80 mm (576 chấm)",
        }
    }
}

/// Một dòng hàng trên hoá đơn (giống `ReceiptLineDto`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptLine {
    pub name: String,
    pub unit_name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    /// Tiền giảm của dòng.
    pub discount: i64,
    /// Thành tiền sau giảm giá dòng.
    pub line_total: i64,
}

/// Dữ liệu in hoá đơn; các trường giống hệt `ReceiptDto` của `GET /invoices/{id}/receipt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptData {
    pub store_name: String,
    pub store_address: String,
    pub store_phone: String,
    pub code: String,
    /// UTC ISO; in theo giờ máy.
    pub created_at: String,
    pub cashier_name: String,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub lines: Vec<ReceiptLine>,
    pub subtotal: i64,
    pub discount: i64,
    pub total: i64,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub change_amount: i64,
    pub debt_amount: i64,
    pub footer: String,
    pub show_barcode: bool,
    /// Chuỗi VietQR; có thì in mã QR chuyển khoản.
    pub transfer_qr: Option<String>,
    pub cancelled: bool,
    /// Logo cửa hàng (PNG base64); có thì in giữa, trên tên cửa hàng. Hỏng thì bỏ qua.
    #[serde(default)]
    pub logo: Option<String>,
}

/// `1234567` → `1.234.567`.
pub(crate) fn money(v: i64) -> String {
    let digits = v.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if v < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// `2000` → `2`, `375` → `0,375`, `1500` → `1,5`.
pub(crate) fn qty(qty_milli: i64) -> String {
    let sign = if qty_milli < 0 { "-" } else { "" };
    let q = qty_milli.unsigned_abs();
    let (int, frac) = (q / 1000, q % 1000);
    if frac == 0 {
        return format!("{sign}{}", money(int as i64));
    }
    let frac = format!("{frac:03}");
    format!("{sign}{},{}", money(int as i64), frac.trim_end_matches('0'))
}

/// Dấu thời gian UTC ISO → `dd/mm/yyyy HH:MM` theo giờ máy; đọc không được thì in nguyên văn.
pub(crate) fn local_time(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso)
        .map(|t| t.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_else(|_| iso.to_string())
}

pub(crate) struct Styles {
    pub body: Style,
    pub bold: Style,
    pub small: Style,
    pub title: Style,
    pub big: Style,
}

impl Styles {
    pub(crate) fn for_paper(paper: Paper) -> Styles {
        let px = paper.body_px();
        Styles {
            body: Style { px, bold: false },
            bold: Style { px, bold: true },
            small: Style {
                px: (px * 0.85).round(),
                bold: false,
            },
            title: Style {
                px: (px * 1.3).round(),
                bold: true,
            },
            big: Style {
                px: (px * 1.6).round(),
                bold: true,
            },
        }
    }
}

pub(crate) const MARGIN: u32 = 8;

/// Code128 (module 2 chấm, thu về 1 chấm nếu quá rộng, cao 60 chấm) căn giữa, kèm mã bên dưới.
fn barcode(c: &mut Canvas, st: &Styles, code: &str) {
    let Some(modules) = code128_modules(code) else {
        return;
    };
    let inner = c.inner_width() as usize;
    let Some(module) = [2u32, 1]
        .into_iter()
        .find(|m| modules.len() * *m as usize <= inner)
    else {
        return;
    };
    c.gap(10);
    c.matrix(modules.len(), &modules, module, 60);
    c.text(st.small, code, Align::Center);
}

/// QR (module 4 / 6 chấm theo khổ, thu nhỏ nếu không vừa) căn giữa, có chú thích phía trên.
fn qr(c: &mut Canvas, st: &Styles, data: &str, module: u32, caption: &str) {
    let Some((cols, dark)) = qr_modules(data, 2) else {
        return;
    };
    let inner = c.inner_width() as usize;
    let Some(module) = (1..=module).rev().find(|m| cols * *m as usize <= inner) else {
        return;
    };
    c.gap(10);
    c.text(st.small, caption, Align::Center);
    c.matrix(cols, &dark, module, module);
}

/// Dựng hoá đơn thành ảnh 1-bit (chỉ hai mức 0 / 255) rộng `paper.dots()` chấm.
///
/// Thứ tự: logo (nếu có, rộng ≤ 0,8 khổ giấy, hoà sắc), tên cửa hàng (đậm, ×1,3, căn giữa), địa
/// chỉ, điện thoại, tiêu đề, "ĐÃ HUỶ" nếu đã huỷ, số / ngày / thu ngân / khách; từng dòng hàng
/// (tên xuống dòng theo bề rộng, rồi "SL đơn vị × đơn giá" bên trái và thành tiền bên phải);
/// phần tổng; mã vạch Code128 của mã hoá đơn; QR chuyển khoản; lời chào cuối. Chữ được chuẩn hoá
/// NFC trước khi vẽ.
pub fn render(r: &ReceiptData, paper: Paper) -> GrayImage {
    let st = Styles::for_paper(paper);
    let mut c = Canvas::new(paper.dots(), MARGIN);
    c.gap(8);
    if let Some(logo) = r
        .logo
        .as_deref()
        .and_then(|b64| logo_bitmap(b64, paper.logo_max_width()))
    {
        c.image(&logo);
        c.gap(6);
    }
    c.text(st.title, &r.store_name, Align::Center);
    if !r.store_address.trim().is_empty() {
        c.text(st.small, &r.store_address, Align::Center);
    }
    if !r.store_phone.trim().is_empty() {
        c.text(
            st.small,
            &format!("{}: {}", labels::PHONE, r.store_phone),
            Align::Center,
        );
    }
    c.gap(8);
    c.text(st.bold, labels::TITLE, Align::Center);
    if r.cancelled {
        c.text(st.big, labels::CANCELLED, Align::Center);
    }
    c.gap(4);
    c.text(
        st.body,
        &format!("{}: {}", labels::CODE, r.code),
        Align::Left,
    );
    c.text(
        st.body,
        &format!("{}: {}", labels::DATE, local_time(&r.created_at)),
        Align::Left,
    );
    c.text(
        st.body,
        &format!("{}: {}", labels::CASHIER, r.cashier_name),
        Align::Left,
    );
    if let Some(name) = r.customer_name.as_deref().filter(|n| !n.trim().is_empty()) {
        c.text(
            st.body,
            &format!("{}: {name}", labels::CUSTOMER),
            Align::Left,
        );
    }
    if let Some(phone) = r.customer_phone.as_deref().filter(|p| !p.trim().is_empty()) {
        c.text(st.body, &format!("{}: {phone}", labels::PHONE), Align::Left);
    }
    c.rule(14);

    for l in &r.lines {
        c.text(st.bold, &l.name, Align::Left);
        let qty_price = format!(
            "{} {} × {}",
            qty(l.qty_milli),
            l.unit_name,
            money(l.unit_price)
        );
        c.pair(st.body, 0.0, &qty_price, &money(l.line_total));
        if l.discount != 0 {
            c.text(
                st.small,
                &format!("  {}: -{}", labels::LINE_DISCOUNT, money(l.discount)),
                Align::Left,
            );
        }
        c.gap(4);
    }
    c.rule(14);

    let x = (c.inner_width() * 0.2).round();
    c.pair(st.body, x, labels::SUBTOTAL, &money(r.subtotal));
    if r.discount != 0 {
        c.pair(
            st.body,
            x,
            labels::DISCOUNT,
            &format!("-{}", money(r.discount)),
        );
    }
    c.pair(st.bold, x, labels::TOTAL, &money(r.total));
    if r.paid_cash != 0 {
        c.pair(st.body, x, labels::PAID_CASH, &money(r.paid_cash));
    }
    if r.paid_transfer != 0 {
        c.pair(st.body, x, labels::PAID_TRANSFER, &money(r.paid_transfer));
    }
    if r.change_amount != 0 {
        c.pair(st.body, x, labels::CHANGE, &money(r.change_amount));
    }
    if r.debt_amount != 0 {
        c.pair(st.bold, x, labels::DEBT, &money(r.debt_amount));
    }

    if r.show_barcode {
        barcode(&mut c, &st, &r.code);
    }
    if let Some(data) = r.transfer_qr.as_deref().filter(|d| !d.is_empty()) {
        qr(&mut c, &st, data, paper.qr_module(), labels::QR_CAPTION);
    }

    c.gap(12);
    let footer = r.footer.trim();
    if footer.is_empty() {
        c.text(st.body, labels::THANKS, Align::Center);
    } else {
        for part in footer.lines() {
            c.text(st.body, part, Align::Center);
        }
    }
    c.gap(8);
    c.finish()
}

/// Trang in thử: khổ giấy, dòng chữ tiếng Việt đủ dấu, mã vạch và QR mẫu.
pub fn render_test_page(paper: Paper) -> GrayImage {
    let st = Styles::for_paper(paper);
    let mut c = Canvas::new(paper.dots(), MARGIN);
    c.gap(8);
    c.text(st.title, "POS Studio", Align::Center);
    c.text(st.big, labels::TEST_TITLE, Align::Center);
    c.rule(14);
    c.text(
        st.body,
        &format!("{}: {}", labels::TEST_PAPER, paper.label()),
        Align::Left,
    );
    c.text(st.body, labels::TEST_TEXT, Align::Left);
    c.text(st.bold, labels::TEST_TEXT, Align::Left);
    barcode(&mut c, &st, "TEST-0123");
    qr(&mut c, &st, "POS Studio", paper.qr_module(), "QR");
    c.gap(12);
    c.text(st.body, labels::TEST_OK, Align::Center);
    c.gap(8);
    c.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_qty_format() {
        assert_eq!(money(0), "0");
        assert_eq!(money(999), "999");
        assert_eq!(money(1_000), "1.000");
        assert_eq!(money(1_234_567), "1.234.567");
        assert_eq!(money(-30_000), "-30.000");
        assert_eq!(qty(2_000), "2");
        assert_eq!(qty(375), "0,375");
        assert_eq!(qty(1_500), "1,5");
        assert_eq!(qty(12_345_000), "12.345");
    }
}
