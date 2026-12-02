//! In hoá đơn nhiệt cho POS Studio, không phụ thuộc Tauri hay `pos-core`.
//!
//! - [`render`] dựng hoá đơn ([`ReceiptData`], đúng các trường của `ReceiptDto` ở API) thành
//!   ảnh 1-bit rộng 384 chấm (58 mm) hoặc 576 chấm (80 mm), 203 dpi;
//! - [`escpos_raster`] mã hoá ảnh thành lệnh ESC/POS `GS v 0`;
//! - [`send`] gửi byte tới máy in qua TCP 9100 hoặc máy in của hệ điều hành.
//!
//! Các hàm [`print_receipt`], [`print_test`], [`open_cash_drawer`], [`receipt_preview`] gói
//! các bước trên để lệnh Tauri chỉ việc gọi; [`print_shift_close`] / [`shift_close_preview`]
//! làm tương tự cho phiếu chốt ca ([`ShiftCloseData`], đúng JSON của `ShiftSummaryDto`).
//! Logo cửa hàng ([`ReceiptData::logo`], PNG base64) được hoà sắc Floyd–Steinberg lúc in.
//!
//! # Font
//!
//! Chữ vẽ bằng **DejaVu Sans Condensed** (Regular + Bold) lấy từ crate `dejavu` 2.37 trên
//! crates.io (crate MIT/Apache-2.0; font theo giấy phép Bitstream Vera + Arev, phần thay đổi
//! của DejaVu là public domain — cho phép nhúng và phân phối lại, chỉ cấm bán riêng font và
//! đổi tên khi sửa font). Font phủ đủ tiếng Việt (Latin Extended Additional); test
//! `vietnamese_pangram_has_glyphs` kiểm tra từng ký tự. Kế hoạch M3 (S13) định dùng Be Vietnam
//! Pro, nhưng dự án chỉ lấy tài sản bên ngoài qua cargo/pnpm nên đổi sang DejaVu; muốn đổi
//! font chỉ cần sửa `font.rs`.
//!
//! # In qua hệ điều hành
//!
//! - Windows: crate `printers` 2.3 (`winspool`: `OpenPrinterW` → `StartDocPrinterW` với
//!   datatype `RAW` → `WritePrinter`), nên byte ESC/POS tới máy in nguyên vẹn. Lưu ý: crate
//!   không kiểm tra kết quả `WritePrinter`, nên lỗi ghi giữa chừng không được báo.
//! - macOS / Linux: `lp -d <tên> -o raw` (CUPS), byte truyền qua stdin.

mod barcode;
mod escpos;
mod font;
pub mod labels;
mod layout;
mod logo;
mod qr;
mod receipt;
mod shift_close;
mod transport;

use std::io::Cursor;

use base64::Engine;
use image::GrayImage;

pub use barcode::{code128_modules, ean8_modules, ean13_modules};
pub use escpos::{DRAWER_KICK, drawer_job, escpos_raster, print_job};
pub use font::{font_has_glyph, render_text_line};
pub use receipt::{Paper, ReceiptData, ReceiptLine, render, render_test_page};
pub use shift_close::{
    ShiftCloseCashLine, ShiftCloseData, ShiftCloseInfo, ShiftClosePayments, ShiftCloseSales,
    ShiftCloseTotals, render_shift_close,
};
pub use transport::{PrintError, Target, list_system_printers, send};

/// Loại máy in trong cấu hình thiết bị.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrinterKind {
    None,
    Network,
    System,
}

/// Phần cấu hình máy in mà lệnh in cần; JSON giống `PrinterConfigDto` của API (các trường
/// khác như `auto_print` bị bỏ qua).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PrinterSetup {
    pub kind: PrinterKind,
    /// `host:port` (mặc định cổng 9100) khi `kind = network`.
    #[serde(default)]
    pub address: String,
    /// Tên máy in của hệ điều hành khi `kind = system`.
    #[serde(default)]
    pub system_name: String,
    pub paper: Paper,
    /// Số bản in, 1..=3 (ngoài khoảng thì kẹp lại).
    #[serde(default = "one")]
    pub copies: u8,
}

fn one() -> u8 {
    1
}

impl PrinterSetup {
    /// Đích gửi lệnh in; chưa chọn máy in thì `PRINTER_NOT_FOUND`.
    pub fn target(&self) -> Result<Target, PrintError> {
        match self.kind {
            PrinterKind::None => Err(PrintError::NotFound("chưa cấu hình máy in".into())),
            PrinterKind::Network => Ok(Target::Network(self.address.trim().to_string())),
            PrinterKind::System => Ok(Target::System(self.system_name.trim().to_string())),
        }
    }
}

/// In `setup.copies` bản hoá đơn trong một lệnh; ngăn kéo (nếu `open_drawer`) chỉ mở ở bản đầu.
pub fn print_receipt(
    r: &ReceiptData,
    setup: &PrinterSetup,
    open_drawer: bool,
) -> Result<(), PrintError> {
    let target = setup.target()?;
    let img = render(r, setup.paper);
    send(&target, &print_job(&img, setup.copies, open_drawer))
}

/// In một trang thử (tên máy in, khổ giấy, chữ tiếng Việt, mã vạch, QR).
pub fn print_test(setup: &PrinterSetup) -> Result<(), PrintError> {
    let target = setup.target()?;
    let img = render_test_page(setup.paper);
    send(&target, &print_job(&img, 1, false))
}

/// Chỉ mở ngăn kéo đựng tiền (gửi xung qua máy in).
pub fn open_cash_drawer(setup: &PrinterSetup) -> Result<(), PrintError> {
    send(&setup.target()?, &drawer_job())
}

/// In một bản phiếu chốt ca (không mở ngăn kéo).
pub fn print_shift_close(d: &ShiftCloseData, setup: &PrinterSetup) -> Result<(), PrintError> {
    let target = setup.target()?;
    let img = render_shift_close(d, setup.paper);
    send(&target, &print_job(&img, 1, false))
}

/// Ảnh xem trước của phiếu chốt ca: PNG mã hoá base64.
pub fn shift_close_preview(d: &ShiftCloseData, paper: Paper) -> Result<String, PrintError> {
    png_base64(&render_shift_close(d, paper))
}

/// Ảnh xem trước của hoá đơn: PNG mã hoá base64.
pub fn receipt_preview(r: &ReceiptData, paper: Paper) -> Result<String, PrintError> {
    png_base64(&render(r, paper))
}

/// PNG của ảnh, mã hoá base64 chuẩn (có padding).
pub fn png_base64(img: &GrayImage) -> Result<String, PrintError> {
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| PrintError::Failed(e.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
}
