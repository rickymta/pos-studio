//! Mã vạch Code128 (bộ ký tự B) của mã hoá đơn.

use barcoders::sym::code128::Code128;

/// Các module (true = vạch đen) của Code128 bộ B cho `code`, gồm start, checksum, stop và vạch
/// kết thúc. `None` nếu `code` rỗng hoặc có ký tự ngoài ASCII in được.
pub(crate) fn code128_modules(code: &str) -> Option<Vec<bool>> {
    if code.is_empty() || !code.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    // `barcoders` chọn bộ ký tự bằng ký tự đầu: `Ɓ` = bộ B.
    let bc = Code128::new(format!("Ɓ{code}")).ok()?;
    Some(bc.encode().into_iter().map(|m| m == 1).collect())
}
