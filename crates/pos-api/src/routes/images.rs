use axum::Json;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pos_core::auth::Permission;
use pos_core::catalog::images::{self, ImageSize};
use pos_core::error::CoreError;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{ImageBytes, ProductImageDto, ReorderImagesRequest, UploadImageRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

/// Giới hạn thân request của route tải ảnh: 10 MB + 64 KB cho phần bao multipart.
pub const UPLOAD_BODY_LIMIT: usize = images::MAX_UPLOAD_BYTES + 64 * 1024;

pub(crate) fn multipart_error(e: &MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        CoreError::ImageTooLarge.into()
    } else {
        ApiError::bad_body("dữ liệu multipart không hợp lệ")
    }
}

/// Tải ảnh lên (multipart, field `file`); thêm vào cuối danh sách ảnh. Cần quyền `product.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/products/{id}/images",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID sản phẩm")),
    request_body(content = UploadImageRequest, content_type = "multipart/form-data"),
    responses(
        (status = 201, body = ProductImageDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 413, body = ErrorBody),
    )
)]
pub async fn upload(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<(StatusCode, Json<ProductImageDto>), ApiError> {
    let mut multipart =
        multipart.map_err(|_| ApiError::bad_body("yêu cầu phải là multipart/form-data"))?;
    let mut file = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| multipart_error(&e))?
    {
        if field.name() == Some("file") {
            file = Some(field.bytes().await.map_err(|e| multipart_error(&e))?);
            break;
        }
    }
    let bytes = file.ok_or_else(|| CoreError::validation("file", "thiếu file ảnh"))?;
    // Kiểm quyền trước (không cần DB), rồi giải mã NGOÀI khoá DB để không chặn các request khác.
    actor.require(Permission::ProductEdit)?;
    let prepared = tokio::task::spawn_blocking(move || images::prepare(&bytes))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))??;
    let images_dir = state.data_dir.join("images");
    let image = state
        .db(move |db| images::add_image(db, &actor, &images_dir, &id, prepared))
        .await?;
    Ok((StatusCode::CREATED, Json(image.into())))
}

/// Xoá ảnh của sản phẩm; nếu là ảnh đại diện thì ảnh kế tiếp lên thay. Cần quyền `product.edit`.
#[utoipa::path(
    delete,
    path = "/api/v1/products/{id}/images/{image_id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(
        ("id" = String, Path, description = "ID sản phẩm"),
        ("image_id" = String, Path, description = "ID ảnh"),
    ),
    responses(
        (status = 204, description = "Đã xoá"),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path((id, image_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let images_dir = state.data_dir.join("images");
    state
        .db(move |db| images::delete_image(db, &actor, &images_dir, &id, &image_id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Đặt thứ tự ảnh; ảnh đứng đầu là ảnh đại diện. Cần quyền `product.edit`.
#[utoipa::path(
    put,
    path = "/api/v1/products/{id}/images/order",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID sản phẩm")),
    request_body = ReorderImagesRequest,
    responses(
        (status = 200, body = Vec<ProductImageDto>),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn reorder(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<ReorderImagesRequest>,
) -> Result<Json<Vec<ProductImageDto>>, ApiError> {
    let list = state
        .db(move |db| images::reorder(db, &actor, &id, req.ids))
        .await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

#[derive(Debug, Clone, Copy, Default, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SizeParam {
    #[default]
    Full,
    Thumb,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetImageQuery {
    /// `full` (mặc định, cạnh dài ≤ 1024 px) hoặc `thumb` (≤ 256 px).
    pub size: Option<SizeParam>,
}

/// Ảnh JPEG của sản phẩm. Công khai: không cần header phiên bản, thiết bị hay phiên.
#[utoipa::path(
    get,
    path = "/api/v1/images/{image_id}",
    tag = "catalog",
    security(()),
    params(
        ("image_id" = String, Path, description = "ID ảnh"),
        GetImageQuery,
    ),
    responses(
        (status = 200, description = "Ảnh JPEG", content_type = "image/jpeg", body = ImageBytes),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Path(image_id): Path<String>,
    ApiQuery(q): ApiQuery<GetImageQuery>,
) -> Result<Response, ApiError> {
    let size = match q.size.unwrap_or_default() {
        SizeParam::Full => ImageSize::Full,
        SizeParam::Thumb => ImageSize::Thumb,
    };
    let images_dir = state.data_dir.join("images");
    let id = image_id.clone();
    // Id phải có trong DB (chưa xoá): đồng thời chặn path traversal vì không ghép id lạ vào đường dẫn.
    if !state.db(move |db| images::exists(db, &id)).await? {
        return Err(ApiError::not_found());
    }
    let path = images::image_path(&images_dir, &image_id, size);
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?
        .map_err(|_| ApiError::not_found())?;
    let mut resp = bytes.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    Ok(resp)
}
