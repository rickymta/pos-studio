use axum::Json;
use axum::extract::State;
use pos_core::store::{StoreInfoPatch, get_store_info, update_store_info};

use crate::AppState;
use crate::dto::{StoreInfoDto, UpdateStoreRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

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
