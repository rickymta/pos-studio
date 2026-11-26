//! Giá vốn bình quân gia quyền (spec 7.1): hàm thuần, không đụng CSDL.
//!
//! Mỗi sản phẩm lưu tổng tồn (`qty_milli`, theo đơn vị cơ bản) và tổng giá trị
//! (`value`, VND). Không lưu giá vốn đơn vị dạng số lẻ nên không trôi số do làm tròn.
//!
//! Bất biến: `Σ amount nhập + Σ adjust = Σ cost xuất + value cuối`; `value >= 0`
//! khi `qty_milli >= 0`; `value == 0` khi `qty_milli == 0`.

/// Trạng thái giá vốn của một sản phẩm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CostState {
    /// Tổng tồn, phần nghìn đơn vị cơ bản (có thể âm khi bán vượt tồn).
    pub qty_milli: i64,
    /// Tổng giá trị tồn (VND); âm chỉ khi `qty_milli` âm.
    pub value: i64,
    /// Giá nhập gần nhất, VND trên **1 đơn vị cơ bản**.
    pub last_unit_cost: i64,
}

/// Chia làm tròn nửa ra xa số 0, tính bằng `i128`. `den` khác 0.
pub fn round_div(num: i128, den: i128) -> i64 {
    debug_assert!(den != 0, "chia cho 0");
    let negative = (num < 0) != (den < 0);
    let (n, d) = (num.unsigned_abs(), den.unsigned_abs());
    let q = (2 * n + d) / (2 * d);
    let q = i128::try_from(q).unwrap_or(i128::MAX);
    let q = if negative { -q } else { q };
    i64::try_from(q).unwrap_or(if negative { i64::MIN } else { i64::MAX })
}

/// Nhập `qty_milli > 0` với tổng giá trị `amount >= 0`.
/// Trả về trạng thái mới và khoản `cost_adjust` (0 nếu không cần); khi khác 0,
/// caller ghi thêm một dòng sổ `cost_adjust` với `qty 0` và `value_delta = adjust`.
pub fn receive(s: CostState, qty_milli: i64, amount: i64) -> (CostState, i64) {
    debug_assert!(qty_milli > 0 && amount >= 0);
    let qty = s.qty_milli + qty_milli;
    let mut value = s.value + amount;
    let last_unit_cost = round_div(amount as i128 * 1000, qty_milli as i128);
    let mut adjust = 0;
    if qty >= 0 && value < 0 {
        adjust = -value;
        value = 0;
    }
    if qty == 0 {
        adjust += -value;
        value = 0;
    }
    (
        CostState {
            qty_milli: qty,
            value,
            last_unit_cost,
        },
        adjust,
    )
}

/// Xuất `qty_milli > 0`. Trả về trạng thái mới và giá vốn của phần xuất.
/// Phần vượt tồn tính theo `last_unit_cost`; `value` âm chỉ khi tồn âm.
pub fn issue(s: CostState, qty_milli: i64) -> (CostState, i64) {
    debug_assert!(qty_milli > 0);
    let cost = if s.qty_milli > 0 && s.qty_milli >= qty_milli {
        round_div(s.value as i128 * qty_milli as i128, s.qty_milli as i128)
    } else {
        let on_hand = s.qty_milli.max(0);
        let in_stock = if on_hand > 0 { s.value } else { 0 };
        in_stock
            + round_div(
                s.last_unit_cost as i128 * (qty_milli - on_hand) as i128,
                1000,
            )
    };
    (
        CostState {
            qty_milli: s.qty_milli - qty_milli,
            value: s.value - cost,
            last_unit_cost: s.last_unit_cost,
        },
        cost,
    )
}

/// Đảo một lần nhập: trừ đúng `qty_milli > 0` và `amount >= 0` (giá trị của dòng sổ gốc), không
/// theo giá bình quân hiện tại. Chuẩn hoá như [`receive`]: nếu `qty >= 0` mà `value < 0`, hoặc
/// `qty == 0`, trả khoản `cost_adjust` đưa `value` về 0. `last_unit_cost` giữ nguyên.
pub fn reverse_in(s: CostState, qty_milli: i64, amount: i64) -> (CostState, i64) {
    debug_assert!(qty_milli > 0 && amount >= 0);
    let qty = s.qty_milli - qty_milli;
    let mut value = s.value - amount;
    let mut adjust = 0;
    if qty >= 0 && value < 0 {
        adjust = -value;
        value = 0;
    }
    if qty == 0 {
        adjust += -value;
        value = 0;
    }
    (
        CostState {
            qty_milli: qty,
            value,
            last_unit_cost: s.last_unit_cost,
        },
        adjust,
    )
}

/// Đảo một lần xuất (huỷ phiếu trả NCC): cộng lại đúng `qty_milli > 0` và `amount >= 0` (giá
/// trị đã xuất), giữ nguyên `last_unit_cost` (không phải giá nhập mới). Chuẩn hoá như
/// [`receive`]: nếu `qty >= 0` mà `value < 0`, hoặc `qty == 0` mà `value != 0`, trả khoản
/// `cost_adjust` đưa `value` về 0.
pub fn restore_out(s: CostState, qty_milli: i64, amount: i64) -> (CostState, i64) {
    debug_assert!(qty_milli > 0 && amount >= 0);
    let qty = s.qty_milli + qty_milli;
    let mut value = s.value + amount;
    let mut adjust = 0;
    if qty >= 0 && value < 0 {
        adjust = -value;
        value = 0;
    }
    if qty == 0 {
        adjust += -value;
        value = 0;
    }
    (
        CostState {
            qty_milli: qty,
            value,
            last_unit_cost: s.last_unit_cost,
        },
        adjust,
    )
}

/// Giá vốn VND trên 1 đơn vị cơ bản: `value / qty` khi còn tồn, ngược lại giá nhập gần nhất.
pub fn unit_cost(s: CostState) -> i64 {
    if s.qty_milli > 0 {
        round_div(s.value as i128 * 1000, s.qty_milli as i128)
    } else {
        s.last_unit_cost
    }
}
