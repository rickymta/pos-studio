use axum::Json;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::request::Parts;
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::error::CoreError;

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
        (status = 403, description = "PERMISSION_DENIED (setup.local_only): chỉ thiết lập từ chính máy chủ", body = ErrorBody),
        (status = 409, description = "SETUP_ALREADY_DONE hoặc API_VERSION_MISMATCH", body = ErrorBody),
    )
)]
pub async fn setup(
    State(state): State<AppState>,
    _v: VersionOnly,
    parts: Parts,
    ApiJson(req): ApiJson<SetupRequest>,
) -> Result<Json<SetupResponse>, ApiError> {
    // Thiết lập chỉ được làm từ chính máy chủ (loopback). Thiếu thông tin kết nối thì từ chối.
    let local = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| c.0.ip().is_loopback());
    if !local {
        return Err(CoreError::PermissionDenied {
            permission: "setup.local_only".to_string(),
        }
        .into());
    }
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
