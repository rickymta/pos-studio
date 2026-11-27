//! Mã cân EAN-13 in trên tem của cân điện tử (thuần, không đụng DB).
//!
//! Bố cục: `[tiền tố 2][PLU plu_len][giá trị 10 − plu_len][số kiểm tra 1]`. Phần giá trị là khối
//! lượng (kg, `value_decimals` chữ số thập phân) hoặc thành tiền tuỳ [`ScaleSettings`].

use super::settings::{ScaleSettings, ScaleValueKind};
use crate::error::CoreError;
use crate::inventory::costing::round_div;

/// Số kiểm tra EAN-13 của 12 chữ số đầu; `None` nếu không đúng 12 chữ số.
pub fn ean13_check_digit(first12: &str) -> Option<u8> {
    if first12.len() != 12 || !first12.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = first12
        .bytes()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 0 { d } else { d * 3 }
        })
        .sum();
    Some(((10 - sum % 10) % 10) as u8)
}

/// Phần giá trị đọc được trên tem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleRead {
    /// Khối lượng theo đơn vị cơ bản × 1000 (gam khi đơn vị là kg).
    Weight { qty_milli: i64 },
    /// Thành tiền (VND).
    Price { amount: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaleCode {
    /// PLU đúng như trên tem (giữ số 0 đầu).
    pub plu: String,
    pub read: ScaleRead,
}

/// Phân tích mã cân.
///
/// - `None`: không phải mã cân (không đủ 13 chữ số, sai tiền tố, hoặc mã cân đang tắt);
/// - `Some(Err)`: đúng dạng mã cân nhưng sai số kiểm tra (lỗi field `code`);
/// - `Some(Ok)`: PLU và giá trị.
pub fn parse_scale(code: &str, s: &ScaleSettings) -> Option<Result<ScaleCode, CoreError>> {
    if !s.enabled || code.len() != 13 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !s.prefixes.iter().any(|p| code.starts_with(p.as_str())) {
        return None;
    }
    let plu_len = usize::from(s.plu_len);
    if !(1..10).contains(&plu_len) || s.value_decimals > 3 {
        return None;
    }
    if ean13_check_digit(&code[..12]) != Some(code.as_bytes()[12] - b'0') {
        return Some(Err(CoreError::validation("code", "mã cân sai số kiểm tra")));
    }
    let plu = code[2..2 + plu_len].to_string();
    // Tối đa 9 chữ số nên luôn vừa i64.
    let value: i64 = code[2 + plu_len..12].parse().ok()?;
    let read = match s.value_kind {
        ScaleValueKind::Weight => ScaleRead::Weight {
            qty_milli: value * 10_i64.pow(3 - u32::from(s.value_decimals)),
        },
        ScaleValueKind::Price => ScaleRead::Price {
            amount: round_div(i128::from(value), 10_i128.pow(u32::from(s.value_decimals))),
        },
    };
    Some(Ok(ScaleCode { plu, read }))
}
