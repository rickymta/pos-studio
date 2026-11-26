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

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        CoreError::Database(e.to_string())
    }
}
