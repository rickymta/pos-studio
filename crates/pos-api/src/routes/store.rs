use axum::Json;
use axum::extract::State;
use axum::extract::multipart::{Multipart, MultipartRejection};
use pos_core::auth::Permission;
use pos_core::error::CoreError;
use pos_core::store::{
    StoreInfoPatch, clear_logo, get_store_info, prepare_logo, save_logo, update_store_info,
};

use crate::AppState;
use crate::dto::{StoreInfoDto, UpdateStoreRequest, UploadImageRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};
use crate::routes::images::multipart_error;

/// Thông tin cửa hàng; mọi người dùng đã đăng nhập đều xem được.
#[utoipa::path(
    get,
    path = "/api/v1/settings/store",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses((status = 200, body = StoreInfoDto), (status = 401, body = ErrorBody))
)]
pub async fn get(
    State(state): State<AppState>,
    _auth: Auth,
) -> Result<Json<StoreInfoDto>, ApiError> {
    let info = state.db(|db| Ok(get_store_info(db))).await?;
    Ok(Json(info.into()))
}

/// Sửa thông tin cửa hàng; cần quyền `system.settings`.
#[utoipa::path(
    patch,
    path = "/api/v1/settings/store",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = UpdateStoreRequest,
    responses(
        (status = 200, body = StoreInfoDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<UpdateStoreRequest>,
) -> Result<Json<StoreInfoDto>, ApiError> {
    let info = state
        .db(move |db| {
            update_store_info(
                db,
                &actor,
                StoreInfoPatch {
                    name: req.name,
                    address: req.address,
                    phone: req.phone,
                },
            )
        })
        .await?;
    Ok(Json(info.into()))
}

/// Tải logo in trên hoá đơn (multipart, field `file`: JPEG / PNG / WebP ≤ 10 MB); máy chính phủ
/// nền trắng, đổi xám, thu vừa 576 × 200 và lưu PNG (≤ 64 KB) trong cài đặt `store.logo`.
/// Cần quyền `system.settings`.
#[utoipa::path(
    put,
    path = "/api/v1/store/logo",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body(content = UploadImageRequest, content_type = "multipart/form-data"),
    responses(
        (status = 200, body = StoreInfoDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 413, body = ErrorBody),
    )
)]
pub async fn upload_logo(
    State(state): State<AppState>,
    Auth(actor): Auth,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Json<StoreInfoDto>, ApiError> {
    // Kiểm quyền trước khi đọc thân yêu cầu (không nhận cả file ảnh của người không có quyền).
    actor.require(Permission::SystemSettings)?;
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
    // Giải mã / nén NGOÀI khoá DB như ảnh hàng hoá.
    let logo = tokio::task::spawn_blocking(move || prepare_logo(&bytes))
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))??;
    let info = state.db(move |db| save_logo(db, &actor, logo)).await?;
    Ok(Json(info.into()))
}

/// Bỏ logo trên hoá đơn; cần quyền `system.settings`.
#[utoipa::path(
    delete,
    path = "/api/v1/store/logo",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = StoreInfoDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn delete_logo(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<StoreInfoDto>, ApiError> {
    let info = state.db(move |db| clear_logo(db, &actor)).await?;
    Ok(Json(info.into()))
}
