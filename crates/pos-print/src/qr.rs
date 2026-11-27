//! Ma trận QR (VietQR chuyển khoản).

use qrcode::{Color, EcLevel, QrCode};

/// `(số cột, ô đen theo hàng)` của mã QR mức sửa lỗi M, có viền trắng `quiet` ô mỗi phía.
/// `None` nếu dữ liệu quá dài cho QR.
pub(crate) fn qr_modules(data: &str, quiet: usize) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M).ok()?;
    let n = code.width();
    let w = n + 2 * quiet;
    let mut out = vec![false; w * w];
    for (i, c) in code.to_colors().iter().enumerate() {
        if *c == Color::Dark {
            let (x, y) = (i % n + quiet, i / n + quiet);
            out[y * w + x] = true;
        }
    }
    Some((w, out))
}
