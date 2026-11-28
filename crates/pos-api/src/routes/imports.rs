//! Nhập / xuất Excel: file mẫu, kiểm tra, nhập, dữ liệu mẫu, xuất hàng hoá.

use axum::Json;
use axum::extract::State;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Local;
use pos_core::auth::{Actor, Permission};
use pos_core::error::CoreError;
use pos_core::import::{self, ParsedWorkbook};

use crate::AppState;
use crate::dto::{ImportFileRequest, ImportReportDto, XlsxBytes};
use crate::error::{ApiError, ErrorBody};
use crate::extract::Auth;

/// Giới hạn thân request của các route tải file: 10 MB + 64 KB cho phần bao multipart.
pub const IMPORT_BODY_LIMIT: usize = import::MAX_FILE_BYTES + 64 * 1024;

pub(crate) const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn multipart_error(e: &MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "FILE_TOO_LARGE",
            "File quá lớn (tối đa 10 MB).",
        )
    } else {
        ApiError::bad_body("dữ liệu multipart không hợp lệ")
    }
}

/// Đọc field `file` của một request multipart.
async fn read_file(multipart: Result<Multipart, MultipartRejection>) -> Result<Vec<u8>, ApiError> {
    let mut multipart =
        multipart.map_err(|_| ApiError::bad_body("yêu cầu phải là multipart/form-data"))?;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| multipart_error(&e))?
    {
        if field.name() == Some("file") {
            let bytes = field.bytes().await.map_err(|e| multipart_error(&e))?;
            return Ok(bytes.to_vec());
        }
    }
    Err(CoreError::validation("file", "thiếu file Excel").into())
}

/// Kiểm quyền, đọc file và phân tích xlsx NGOÀI khoá DB (file 10 MB không được chặn bán hàng).
async fn parse_upload(
    actor: &Actor,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<ParsedWorkbook, ApiError> {
    actor.require(Permission::ProductImport)?;
    let bytes = read_file(multipart).await?;
    tokio::task::spawn_blocking(move || import::parse(&bytes))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?
        .map_err(ApiError::from)
}

/// Trả file `.xlsx` tải về: `filename` là tên ASCII (header `Content-Disposition` đơn giản),
/// `Cache-Control: no-store`.
pub(crate) fn xlsx_response(bytes: Vec<u8>, filename: &str) -> Response {
    let mut resp = bytes.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(XLSX));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

/// Tải file mẫu nhập hàng hoá (.xlsx). Cần quyền `product.import`.
#[utoipa::path(
    get,
    path = "/api/v1/imports/template.xlsx",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, description = "File Excel mẫu", content_type = XLSX, body = XlsxBytes),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn template(Auth(actor): Auth) -> Result<Response, ApiError> {
    actor.require(Permission::ProductImport)?;
    Ok(xlsx_response(
        import::template_xlsx(),
        "mau-nhap-hang-hoa.xlsx",
    ))
}

/// Kiểm tra file Excel (multipart, field `file`) mà không ghi gì; báo lỗi theo sheet / dòng /
/// cột. Cần quyền `product.import`; file có tồn đầu kỳ cần thêm `stocktake.balance`, có nợ đầu
/// kỳ cần thêm `partner.debt`.
#[utoipa::path(
    post,
    path = "/api/v1/imports/preview",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body(content = ImportFileRequest, content_type = "multipart/form-data"),
    responses(
        (status = 200, body = ImportReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 413, body = ErrorBody),
    )
)]
pub async fn preview(
    State(state): State<AppState>,
    Auth(actor): Auth,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Json<ImportReportDto>, ApiError> {
    let parsed = parse_upload(&actor, multipart).await?;
    let report = state
        .db(move |db| import::preview(db, &actor, &parsed))
        .await?;
    Ok(Json(report.into()))
}

/// Nhập file Excel (multipart, field `file`). Có lỗi ở bất kỳ dòng nào thì trả `ok = false`
/// và không ghi gì; không lỗi thì ghi tất cả trong một giao dịch.
#[utoipa::path(
    post,
    path = "/api/v1/imports/commit",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body(content = ImportFileRequest, content_type = "multipart/form-data"),
    responses(
        (status = 200, body = ImportReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 413, body = ErrorBody),
    )
)]
pub async fn commit(
    State(state): State<AppState>,
    Auth(actor): Auth,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Json<ImportReportDto>, ApiError> {
    let parsed = parse_upload(&actor, multipart).await?;
    let report = state
        .db(move |db| import::commit(db, &actor, &parsed))
        .await?;
    Ok(Json(report.into()))
}

/// Tải file dữ liệu mẫu (.xlsx, theo đúng mẫu nhập; hạn dùng tính từ hôm nay). Cần quyền
/// `product.import`.
#[utoipa::path(
    get,
    path = "/api/v1/imports/sample.xlsx",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, description = "File Excel dữ liệu mẫu", content_type = XLSX, body = XlsxBytes),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn sample_file(Auth(actor): Auth) -> Result<Response, ApiError> {
    actor.require(Permission::ProductImport)?;
    let today = Local::now().date_naive();
    let bytes = tokio::task::spawn_blocking(move || import::sample_xlsx(today))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    Ok(xlsx_response(bytes, "du-lieu-mau.xlsx"))
}

/// Nạp dữ liệu mẫu bằng bộ nhập Excel. Chỉ chủ cửa hàng; cửa hàng đã có hàng hoá thì trả
/// `VALIDATION_FAILED` field `catalog`. Không tạo tài khoản người dùng.
#[utoipa::path(
    post,
    path = "/api/v1/imports/sample",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = ImportReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn load_sample(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<ImportReportDto>, ApiError> {
    let today = Local::now().date_naive();
    let report = state
        .db(move |db| import::load_sample(db, &actor, today))
        .await?;
    Ok(Json(report.into()))
}

/// Xuất hàng hoá ra Excel theo đúng mẫu nhập. Cần quyền `product.view`; cột `Giá nhập` để
/// trống khi thiếu `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/exports/products.xlsx",
    tag = "import",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, description = "File Excel hàng hoá", content_type = XLSX, body = XlsxBytes),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn export_products(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Response, ApiError> {
    let bytes = state
        .db(move |db| import::export_products_xlsx(db, &actor))
        .await?;
    let name = format!("hang-hoa-{}.xlsx", Local::now().format("%Y-%m-%d"));
    Ok(xlsx_response(bytes, &name))
}
