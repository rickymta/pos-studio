use axum::Json;
use axum::extract::State;
use pos_core::auth::setup::{SetupInput, setup_store};

use crate::AppState;
use crate::dto::{SetupRequest, SetupResponse};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, VersionOnly};

/// Thiết lập cửa hàng lần đầu: tạo chủ cửa hàng và thiết bị chính.
#[utoipa::path(
    post,
    path = "/api/v1/setup",
    tag = "setup",
    security(("api_version" = [])),
    request_body = SetupRequest,
    responses(
        (status = 200, body = SetupResponse),
        (status = 400, body = ErrorBody),
        (status = 409, description = "SETUP_ALREADY_DONE hoặc API_VERSION_MISMATCH", body = ErrorBody),
    )
)]
pub async fn setup(
    State(state): State<AppState>,
    _v: VersionOnly,
    ApiJson(req): ApiJson<SetupRequest>,
) -> Result<Json<SetupResponse>, ApiError> {
    let out = state
        .db(move |db| {
            setup_store(
                db,
                SetupInput {
                    store_name: req.store_name,
                    owner_username: req.owner_username,
                    owner_display_name: req.owner_display_name,
                    owner_password: req.owner_password,
                    device_name: req.device_name,
                },
            )
        })
        .await?;
    Ok(Json(out.into()))
}
