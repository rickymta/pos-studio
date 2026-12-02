//! Lỗi của tầng API: ánh xạ `CoreError` sang HTTP và định dạng `{code, message, details?}`.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pos_core::error::CoreError;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::API_VERSION;

/// Mã lỗi riêng của tầng API (không có trong `CoreError`).
pub const API_VERSION_MISMATCH: &str = "API_VERSION_MISMATCH";
/// Server đang tắt (503, mọi route); client thử lại sau.
pub const SERVER_SHUTTING_DOWN: &str = "SERVER_SHUTTING_DOWN";
/// Token thiết bị không còn khớp thiết bị nào (401): đã ghép lại sang máy khác, hoặc DB của máy
/// chính đã thay. Khác `UNAUTHENTICATED` (phiên sai) vì quầy phải bỏ token và ghép nối lại.
pub const DEVICE_UNKNOWN: &str = "DEVICE_UNKNOWN";
/// Thao tác có đường dẫn trên máy chính (thư mục sao lưu, khôi phục) chỉ làm được từ chính
/// thiết bị máy chính (403), để quầy trong LAN không bắt máy chính đọc / ghi file tuỳ ý (V4).
pub const MAIN_DEVICE_REQUIRED: &str = "MAIN_DEVICE_REQUIRED";
/// Máy chính đang khôi phục dữ liệu (503); client thử lại sau, rồi đăng nhập lại.
pub const SERVER_MAINTENANCE: &str = "SERVER_MAINTENANCE";
/// Máy này không còn là máy chính (503): đã có máy dự phòng được nâng thay (V12).
pub const MAIN_SUPERSEDED: &str = "MAIN_SUPERSEDED";
/// Khôi phục lỗi giữa chừng (500): dữ liệu cũ đã được đưa về, server chạy tiếp.
pub const RESTORE_FAILED: &str = "RESTORE_FAILED";
/// Máy chính của cửa hàng vẫn đang chạy (khôi phục lúc thiết lập / nâng máy dự phòng bị từ chối).
pub const MAIN_STILL_RUNNING: &str = "MAIN_STILL_RUNNING";

/// Thân phản hồi lỗi chung của mọi endpoint.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    /// Mã lỗi ổn định, ví dụ `PERMISSION_DENIED`. Ngoài các mã nghiệp vụ, mọi route có thể trả
    /// `API_VERSION_MISMATCH` (409, `details.server`, `details.server_app_version`) và
    /// `SERVER_SHUTTING_DOWN` (503, máy chính đang tắt; thử lại sau); route cần thiết bị có thể
    /// trả `DEVICE_UNKNOWN` (401, token thiết bị không khớp thiết bị nào: ghép nối lại).
    pub code: String,
    /// Thông báo tiếng Việt cho người dùng.
    pub message: String,
    /// Thông tin thêm tuỳ mã lỗi (ví dụ `retry_after_secs`, `field`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

/// Lỗi API; bọc `Box` để `Result<_, ApiError>` nhỏ gọn.
#[derive(Debug)]
pub struct ApiError(Box<Parts>);

#[derive(Debug)]
struct Parts {
    status: StatusCode,
    code: String,
    message: String,
    details: Option<Value>,
    retry_after_secs: Option<i64>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &str, message: &str) -> ApiError {
        ApiError(Box::new(Parts {
            status,
            code: code.to_string(),
            message: message.to_string(),
            details: None,
            retry_after_secs: None,
        }))
    }

    pub fn version_mismatch() -> ApiError {
        let mut e = ApiError::new(
            StatusCode::CONFLICT,
            API_VERSION_MISMATCH,
            "Phiên bản ứng dụng không khớp với máy chính. Hãy cập nhật ứng dụng.",
        );
        // `server` giữ cho client cũ; `server_app_version` để màn "không tương thích" nói rõ
        // cần cập nhật thiết bị này hay máy chính trước (N13).
        e.0.details = Some(json!({
            "server": API_VERSION,
            "server_app_version": env!("CARGO_PKG_VERSION"),
        }));
        e
    }

    pub fn shutting_down() -> ApiError {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            SERVER_SHUTTING_DOWN,
            "Máy chính đang tắt. Vui lòng thử lại sau.",
        )
    }

    pub fn maintenance() -> ApiError {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            SERVER_MAINTENANCE,
            "Máy chính đang khôi phục dữ liệu. Vui lòng thử lại sau ít phút.",
        )
    }

    pub fn superseded() -> ApiError {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            MAIN_SUPERSEDED,
            "Máy này không còn là máy chính của cửa hàng.",
        )
    }

    pub fn restore_failed(reason: &str) -> ApiError {
        eprintln!("[pos-api] khôi phục lỗi: {reason}");
        let mut e = ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            RESTORE_FAILED,
            "Không khôi phục được bản sao lưu. Dữ liệu hiện tại được giữ nguyên.",
        );
        e.0.details = Some(json!({ "reason": reason }));
        e
    }

    /// Mã lỗi ổn định (`SERVER_MAINTENANCE`, `PERMISSION_DENIED`, ...).
    pub fn code(&self) -> &str {
        &self.0.code
    }

    /// 409: máy chính của cửa hàng ở `url` vẫn trả lời; khôi phục lên máy mới lúc này sẽ tạo hai
    /// máy chính (máy cũ tự tắt vì kỷ nguyên mới cao hơn).
    pub fn main_still_running(url: &str) -> ApiError {
        let mut e = ApiError::new(
            StatusCode::CONFLICT,
            MAIN_STILL_RUNNING,
            &format!(
                "Máy chính của cửa hàng ở {url} vẫn đang chạy. Chỉ khôi phục lên máy mới khi máy \
                 chính cũ đã hỏng hoặc đã tắt; nếu muốn dùng máy này, hãy ghép nối nó làm quầy phụ."
            ),
        );
        e.0.details = Some(json!({ "url": url }));
        e
    }

    pub fn main_device_required() -> ApiError {
        ApiError::new(
            StatusCode::FORBIDDEN,
            MAIN_DEVICE_REQUIRED,
            "Việc này chỉ làm được trên máy chính.",
        )
    }

    pub fn device_unknown() -> ApiError {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            DEVICE_UNKNOWN,
            "Máy chính không nhận ra thiết bị này. Hãy ghép nối lại.",
        )
    }

    /// `UNAUTHENTICATED` của bước tìm thiết bị theo token thành `DEVICE_UNKNOWN`.
    pub fn unknown_device_if_unauthenticated(e: ApiError) -> ApiError {
        if e.0.code == CoreError::Unauthenticated.code() {
            ApiError::device_unknown()
        } else {
            e
        }
    }

    pub fn not_found() -> ApiError {
        ApiError::from(CoreError::NotFound)
    }

    pub fn bad_body(reason: &str) -> ApiError {
        ApiError::from(CoreError::validation("body", reason))
    }

    /// Lỗi không lường trước (panic trong tác vụ nền, …): log nội bộ, trả thông báo chung.
    pub fn internal(context: &str) -> ApiError {
        eprintln!("[pos-api] lỗi nội bộ: {context}");
        ApiError::from(CoreError::Database(String::new()))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.0.code, self.0.message)
    }
}

impl std::error::Error for ApiError {}

fn status_of(e: &CoreError) -> StatusCode {
    match e {
        CoreError::ValidationFailed { .. } | CoreError::ImageInvalid => StatusCode::BAD_REQUEST,
        CoreError::Unauthenticated | CoreError::DeviceRevoked | CoreError::InvalidCredentials => {
            StatusCode::UNAUTHORIZED
        }
        CoreError::PermissionDenied { .. } => StatusCode::FORBIDDEN,
        CoreError::NotFound => StatusCode::NOT_FOUND,
        CoreError::SetupRequired
        | CoreError::SetupAlreadyDone
        | CoreError::DuplicateBarcode { .. }
        | CoreError::DuplicateSku
        | CoreError::DuplicateScalePlu
        | CoreError::CategoryNotEmpty
        | CoreError::BuiltinRoleLocked
        | CoreError::LastOwner
        | CoreError::StockInsufficient { .. }
        | CoreError::LotExpired { .. }
        | CoreError::PriceChanged { .. }
        // Chỉ tới được HTTP khi khôi phục bản sao lưu của phiên bản ứng dụng mới hơn.
        | CoreError::SchemaTooNew { .. } => StatusCode::CONFLICT,
        CoreError::ImageTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        CoreError::LoginLocked { .. } => StatusCode::TOO_MANY_REQUESTS,
        CoreError::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> ApiError {
        let status = status_of(&e);
        let (message, details, retry_after_secs) = match &e {
            // Không bao giờ trả chi tiết SQL ra ngoài: log rồi thay bằng thông báo chung.
            CoreError::Database(inner) => {
                if !inner.is_empty() {
                    eprintln!("[pos-api] lỗi cơ sở dữ liệu: {inner}");
                }
                ("Lỗi hệ thống. Vui lòng thử lại.".to_string(), None, None)
            }
            CoreError::ValidationFailed { field, reason } => (
                e.message(),
                Some(json!({"field": field, "reason": reason})),
                None,
            ),
            CoreError::PermissionDenied { permission } => {
                (e.message(), Some(json!({"permission": permission})), None)
            }
            CoreError::LoginLocked { retry_after_secs } => (
                e.message(),
                Some(json!({"retry_after_secs": retry_after_secs})),
                Some(*retry_after_secs),
            ),
            CoreError::DuplicateBarcode {
                barcode,
                product_id,
                product_name,
            } => (
                e.message(),
                Some(json!({
                    "barcode": barcode,
                    "product_id": product_id,
                    "product_name": product_name
                })),
                None,
            ),
            CoreError::StockInsufficient {
                product_id,
                product_name,
                available_milli,
                requested_milli,
            } => (
                e.message(),
                Some(json!({
                    "product_id": product_id,
                    "product_name": product_name,
                    "available_milli": available_milli,
                    "requested_milli": requested_milli
                })),
                None,
            ),
            CoreError::LotExpired {
                product_id,
                product_name,
            } => (
                e.message(),
                Some(json!({"product_id": product_id, "product_name": product_name})),
                None,
            ),
            CoreError::PriceChanged {
                expected_total,
                actual_total,
            } => (
                e.message(),
                Some(json!({"expected_total": expected_total, "actual_total": actual_total})),
                None,
            ),
            _ => (e.message(), None, None),
        };
        ApiError(Box::new(Parts {
            status,
            code: e.code().to_string(),
            message,
            details,
            retry_after_secs,
        }))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let p = self.0;
        let body = ErrorBody {
            code: p.code,
            message: p.message,
            details: p.details,
        };
        let mut resp = (p.status, Json(body)).into_response();
        if let Some(secs) = p.retry_after_secs
            && let Ok(v) = HeaderValue::from_str(&secs.max(0).to_string())
        {
            resp.headers_mut().insert(header::RETRY_AFTER, v);
        }
        resp
    }
}
