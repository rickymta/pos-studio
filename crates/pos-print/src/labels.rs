//! Nhãn chữ in trên hoá đơn (S11): nằm ở đây, không ở `src/locales/vi.ts` của giao diện.

pub const TITLE: &str = "HOÁ ĐƠN BÁN HÀNG";
pub const CANCELLED: &str = "ĐÃ HUỶ";
pub const CODE: &str = "Số";
pub const DATE: &str = "Ngày";
pub const CASHIER: &str = "Thu ngân";
pub const CUSTOMER: &str = "Khách hàng";
pub const PHONE: &str = "Điện thoại";
pub const LINE_DISCOUNT: &str = "Giảm giá";
pub const SUBTOTAL: &str = "Tổng tiền hàng";
pub const DISCOUNT: &str = "Giảm giá hoá đơn";
pub const TOTAL: &str = "Tổng thanh toán";
pub const PAID_CASH: &str = "Tiền mặt";
pub const PAID_TRANSFER: &str = "Chuyển khoản";
pub const CHANGE: &str = "Tiền thừa trả khách";
pub const DEBT: &str = "Ghi nợ";
pub const QR_CAPTION: &str = "Quét mã để chuyển khoản";
/// Lời chào cuối khi cửa hàng chưa đặt `footer`.
pub const THANKS: &str = "Cảm ơn quý khách, hẹn gặp lại!";

pub const TEST_TITLE: &str = "IN THỬ";
pub const TEST_PAPER: &str = "Khổ giấy";
pub const TEST_TEXT: &str = "Tiếng Việt: Thuở ấy, mỗi chữ đều đúng dấu — ắằẳẵặ ấầẩẫậ đ ơ ư ỡ ữ ự ỹ";
pub const TEST_OK: &str = "Máy in hoạt động bình thường.";

// ----- Phiếu chốt ca -----

pub const SHIFT_TITLE: &str = "PHIẾU CHỐT CA";
/// Ca chưa chốt: số liệu tạm tính tới lúc in.
pub const SHIFT_PROVISIONAL: &str = "TẠM TÍNH";
pub const SHIFT_DEVICE: &str = "Quầy";
pub const SHIFT_OPENED: &str = "Mở ca";
pub const SHIFT_CLOSED: &str = "Chốt ca";
pub const SHIFT_PRINTED: &str = "In lúc";
pub const SHIFT_SALES: &str = "DOANH THU";
pub const SHIFT_INVOICES: &str = "Số hoá đơn";
pub const SHIFT_GROSS: &str = "Tiền hàng";
pub const SHIFT_DISCOUNT: &str = "Giảm giá";
pub const SHIFT_REVENUE: &str = "Doanh thu";
pub const SHIFT_RETURNS: &str = "Trả hàng";
pub const SHIFT_NET: &str = "Doanh thu thuần";
pub const SHIFT_PAYMENTS: &str = "THANH TOÁN";
pub const SHIFT_PAY_CASH: &str = "Tiền mặt";
pub const SHIFT_PAY_TRANSFER: &str = "Chuyển khoản";
pub const SHIFT_PAY_DEBT: &str = "Ghi nợ";
pub const SHIFT_REFUND_CASH: &str = "Hoàn tiền mặt";
pub const SHIFT_REFUND_TRANSFER: &str = "Hoàn chuyển khoản";
pub const SHIFT_REFUND_DEBT: &str = "Trả hàng trừ nợ";
pub const SHIFT_CASH_BOOK: &str = "THU CHI TRONG CA";
pub const SHIFT_RECEIPT: &str = "Thu";
pub const SHIFT_PAYMENT: &str = "Chi";
pub const SHIFT_METHOD_CASH: &str = "TM";
pub const SHIFT_METHOD_TRANSFER: &str = "CK";
pub const SHIFT_NO_CASH_LINES: &str = "Không có phiếu thu chi";
pub const SHIFT_DRAWER: &str = "TIỀN MẶT TẠI QUẦY";
pub const SHIFT_OPENING: &str = "Tiền đầu ca";
pub const SHIFT_CASH_IN: &str = "Thu tiền mặt";
pub const SHIFT_CASH_OUT: &str = "Chi tiền mặt";
pub const SHIFT_EXPECTED: &str = "Tiền phải có";
pub const SHIFT_COUNTED: &str = "Tiền đếm được";
pub const SHIFT_DIFF: &str = "Chênh lệch";
pub const SHIFT_HANDOVER: &str = "Nộp về quỹ cửa hàng";
pub const SHIFT_NOTE: &str = "Ghi chú";
pub const SHIFT_SIGN_CASHIER: &str = "Thu ngân";
pub const SHIFT_SIGN_RECEIVER: &str = "Người nhận";

/// Tên danh mục phiếu quỹ (giống `cashCategory` của giao diện); mã lạ thì in nguyên mã.
pub fn cash_category_label(code: &str) -> &str {
    match code {
        "sale" => "Bán hàng",
        "sale_cancel" => "Huỷ hoá đơn",
        "sale_return" => "Trả hàng",
        "sale_return_cancel" => "Huỷ phiếu trả",
        "customer_payment" => "Thu nợ khách",
        "purchase" => "Nhập hàng",
        "purchase_return" => "Trả hàng NCC",
        "supplier_payment" => "Trả nợ NCC",
        "fund_transfer" => "Nộp quỹ cuối ca",
        "other_receipt" => "Thu khác",
        "other_payment" => "Chi khác",
        other => other,
    }
}
