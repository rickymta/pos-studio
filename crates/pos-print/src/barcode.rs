//! Mã vạch: Code128 bộ B (mã hoá đơn) và EAN-13 / EAN-8. Tem mã vạch được dựng ở giao diện
//! (`src/lib/barcode`, TypeScript thuần); các hàm ở đây công khai để test đối chiếu
//! `tests/barcode_fixtures.rs` so cùng một file `fixtures.json` với bộ mã hoá TS (RF6).

use barcoders::sym::code128::Code128;
use barcoders::sym::ean8::EAN8;
use barcoders::sym::ean13::EAN13;

fn to_bools(modules: Vec<u8>) -> Vec<bool> {
    modules.into_iter().map(|m| m == 1).collect()
}

/// Các module (true = vạch đen) của Code128 bộ B cho `code`, gồm start, checksum, stop và vạch
/// kết thúc. `None` nếu `code` rỗng hoặc có ký tự ngoài ASCII in được.
pub fn code128_modules(code: &str) -> Option<Vec<bool>> {
    if code.is_empty() || !code.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    // `barcoders` chọn bộ ký tự bằng ký tự đầu: `Ɓ` = bộ B.
    let bc = Code128::new(format!("Ɓ{code}")).ok()?;
    Some(to_bools(bc.encode()))
}

/// 95 module của EAN-13 cho đúng 13 chữ số có số kiểm tra đúng; còn lại `None`.
pub fn ean13_modules(code: &str) -> Option<Vec<bool>> {
    if code.len() != 13 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    EAN13::new(code).ok().map(|b| to_bools(b.encode()))
}

/// 67 module của EAN-8 cho đúng 8 chữ số có số kiểm tra đúng; còn lại `None`.
pub fn ean8_modules(code: &str) -> Option<Vec<bool>> {
    if code.len() != 8 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    EAN8::new(code).ok().map(|b| to_bools(b.encode()))
}
