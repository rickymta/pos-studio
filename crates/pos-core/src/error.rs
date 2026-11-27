//! Lỗi nghiệp vụ với mã ổn định và thông báo tiếng Việt.

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("Dữ liệu không hợp lệ ({field}): {reason}")]
    ValidationFailed { field: String, reason: String },
    #[error("Không tìm thấy dữ liệu.")]
    NotFound,
    #[error("Bạn chưa đăng nhập.")]
    Unauthenticated,
    #[error("Thiết bị này đã bị thu hồi quyền truy cập.")]
    DeviceRevoked,
    #[error("Tên đăng nhập hoặc mật khẩu không đúng.")]
    InvalidCredentials,
    #[error("Đăng nhập sai quá nhiều lần. Thử lại sau {retry_after_secs} giây.")]
    LoginLocked { retry_after_secs: i64 },
    #[error("Bạn không có quyền thực hiện thao tác này ({permission}).")]
    PermissionDenied { permission: String },
    #[error("Cửa hàng chưa được thiết lập.")]
    SetupRequired,
    #[error("Cửa hàng đã được thiết lập rồi.")]
    SetupAlreadyDone,
    #[error("Mã vạch {barcode} đã dùng cho hàng \"{product_name}\".")]
    DuplicateBarcode {
        barcode: String,
        product_id: String,
        product_name: String,
    },
    #[error("Mã hàng đã tồn tại.")]
    DuplicateSku,
    #[error("Mã cân (PLU) đã tồn tại.")]
    DuplicateScalePlu,
    #[error("Danh mục còn hàng hoá hoặc danh mục con, không thể xoá.")]
    CategoryNotEmpty,
    #[error("Vai trò dựng sẵn không được sửa hoặc xoá.")]
    BuiltinRoleLocked,
    #[error("Phải còn ít nhất một chủ cửa hàng đang hoạt động.")]
    LastOwner,
    #[error("Ảnh không hợp lệ.")]
    ImageInvalid,
    #[error("Ảnh quá lớn (tối đa 10 MB).")]
    ImageTooLarge,
    /// Bán vượt tồn khi không được phép (spec mục 8). Số lượng theo phần nghìn đơn vị cơ bản.
    #[error(
        "Hàng \"{product_name}\" không đủ tồn (còn {}, cần {}).",
        fmt_milli(.available_milli),
        fmt_milli(.requested_milli)
    )]
    StockInsufficient {
        product_id: String,
        product_name: String,
        available_milli: i64,
        requested_milli: i64,
    },
    /// Hàng chỉ còn lô đã hết hạn trong khi cài đặt chặn bán hàng hết hạn (spec mục 8).
    #[error("Hàng \"{product_name}\" chỉ còn lô đã hết hạn.")]
    LotExpired {
        product_id: String,
        product_name: String,
    },
    /// Giá bán đã đổi so với lúc quầy tính tiền (`expected_total` của thanh toán khác tổng máy
    /// chính tính lại). Không ghi gì; quầy cập nhật giá rồi thanh toán lại.
    #[error(
        "Giá hàng đã thay đổi: quầy tính {} nhưng máy chính tính {}. Kiểm tra lại giá rồi thanh toán lại.",
        fmt_vnd(.expected_total),
        fmt_vnd(.actual_total)
    )]
    PriceChanged {
        expected_total: i64,
        actual_total: i64,
    },
    #[error("Dữ liệu được tạo bởi phiên bản mới hơn, hãy cập nhật ứng dụng")]
    SchemaTooNew { found: i64, supported: i64 },
    #[error("Lỗi cơ sở dữ liệu: {0}")]
    Database(String),
}

impl CoreError {
    /// Mã lỗi ổn định trả về cho client.
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::ValidationFailed { .. } => "VALIDATION_FAILED",
            CoreError::NotFound => "NOT_FOUND",
            CoreError::Unauthenticated => "UNAUTHENTICATED",
            CoreError::DeviceRevoked => "DEVICE_REVOKED",
            CoreError::InvalidCredentials => "INVALID_CREDENTIALS",
            CoreError::LoginLocked { .. } => "LOGIN_LOCKED",
            CoreError::PermissionDenied { .. } => "PERMISSION_DENIED",
            CoreError::SetupRequired => "SETUP_REQUIRED",
            CoreError::SetupAlreadyDone => "SETUP_ALREADY_DONE",
            CoreError::DuplicateBarcode { .. } => "DUPLICATE_BARCODE",
            CoreError::DuplicateSku => "DUPLICATE_SKU",
            CoreError::DuplicateScalePlu => "DUPLICATE_SCALE_PLU",
            CoreError::CategoryNotEmpty => "CATEGORY_NOT_EMPTY",
            CoreError::BuiltinRoleLocked => "BUILTIN_ROLE_LOCKED",
            CoreError::LastOwner => "LAST_OWNER",
            CoreError::ImageInvalid => "IMAGE_INVALID",
            CoreError::ImageTooLarge => "IMAGE_TOO_LARGE",
            CoreError::StockInsufficient { .. } => "STOCK_INSUFFICIENT",
            CoreError::LotExpired { .. } => "LOT_EXPIRED",
            CoreError::PriceChanged { .. } => "PRICE_CHANGED",
            CoreError::SchemaTooNew { .. } => "SCHEMA_TOO_NEW",
            CoreError::Database(_) => "DATABASE",
        }
    }

    /// Thông báo tiếng Việt cho người dùng.
    pub fn message(&self) -> String {
        self.to_string()
    }

    pub fn validation(field: &str, reason: &str) -> CoreError {
        CoreError::ValidationFailed {
            field: field.to_string(),
            reason: reason.to_string(),
        }
    }
}

/// Số lượng phần nghìn ra chuỗi kiểu Việt Nam, bỏ số 0 thừa: `7000` → `7`, `1500` → `1,5`,
/// `-250` → `-0,25`.
fn fmt_milli(milli: &i64) -> String {
    let milli = *milli;
    let sign = if milli < 0 { "-" } else { "" };
    let abs = milli.unsigned_abs();
    let (int, frac) = (abs / 1000, abs % 1000);
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        let frac = format!("{frac:03}");
        format!("{sign}{int},{}", frac.trim_end_matches('0'))
    }
}

/// Tiền VND kiểu Việt Nam: `1234567` → `1.234.567đ`.
fn fmt_vnd(v: &i64) -> String {
    let sign = if *v < 0 { "-" } else { "" };
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    format!("{sign}{out}đ")
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        CoreError::Database(e.to_string())
    }
}
