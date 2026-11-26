//! Chuẩn hoá chuỗi để tìm kiếm và để lưu / tra mã vạch.

use unicode_normalization::UnicodeNormalization;

/// Bỏ dấu tiếng Việt (tách NFD, bỏ dấu kết hợp, `đ/Đ` thành `d`), chữ thường, gộp khoảng trắng.
pub fn normalize_search(s: &str) -> String {
    let stripped: String = s
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .flat_map(|c| match c {
            'đ' | 'Đ' => 'd'.to_lowercase().collect::<Vec<_>>(),
            c => c.to_lowercase().collect::<Vec<_>>(),
        })
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cắt khoảng trắng hai đầu; chuỗi đúng 12 chữ số (UPC-A) thì thêm `0` đầu thành EAN-13.
/// Áp dụng cả khi lưu lẫn khi tra.
pub fn normalize_barcode(s: &str) -> String {
    let s = s.trim();
    if s.len() == 12 && s.bytes().all(|b| b.is_ascii_digit()) {
        format!("0{s}")
    } else {
        s.to_string()
    }
}
