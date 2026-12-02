use axum::Json;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::request::Parts;
use pos_core::auth::devices;
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::error::CoreError;

use crate::dto::{SetupRequest, SetupResponse, SetupRestoreRequest, SetupRestoreResponse};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, VersionOnly};
use crate::{AppState, now_ms};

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
    require_loopback(&parts)?;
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

fn require_loopback(parts: &Parts) -> Result<(), ApiError> {
    let local = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| c.0.ip().to_canonical().is_loopback());
    if local {
        Ok(())
    } else {
        Err(CoreError::PermissionDenied {
            permission: "setup.local_only".to_string(),
        }
        .into())
    }
}

/// Khôi phục bản sao lưu lên máy **chưa thiết lập** (máy mới thay máy chính hỏng, V5): chỉ từ
/// chính máy này (loopback), không cần phiên. Kỷ nguyên máy chính = của bản + 1; máy chính của
/// bản được cấp token mới (trả về một lần như thiết lập). Đã thiết lập → 409
/// `SETUP_ALREADY_DONE`. Còn dò thấy máy chính của cùng cửa hàng đang chạy (mDNS trên vỏ) → 409
/// `MAIN_STILL_RUNNING` (khôi phục sẽ tạo máy chính kỷ nguyên mới và làm máy cũ tự tắt).
#[utoipa::path(
    post,
    path = "/api/v1/setup/restore",
    tag = "setup",
    security(("api_version" = [])),
    request_body = SetupRestoreRequest,
    responses(
        (status = 200, body = SetupRestoreResponse),
        (status = 400, description = "VALIDATION_FAILED: field path / file", body = ErrorBody),
        (status = 403, description = "PERMISSION_DENIED (setup.local_only): chỉ khôi phục từ chính máy chủ", body = ErrorBody),
        (status = 409, description = "SETUP_ALREADY_DONE, SCHEMA_TOO_NEW, MAIN_STILL_RUNNING (máy chính cùng cửa hàng còn chạy, details.url) hoặc API_VERSION_MISMATCH", body = ErrorBody),
        (status = 500, description = "RESTORE_FAILED: lỗi giữa chừng, máy vẫn ở trạng thái chưa thiết lập", body = ErrorBody),
    )
)]
pub async fn restore(
    State(state): State<AppState>,
    _v: VersionOnly,
    parts: Parts,
    ApiJson(req): ApiJson<SetupRestoreRequest>,
) -> Result<Json<SetupRestoreResponse>, ApiError> {
    require_loopback(&parts)?;
    let archive = crate::routes::backups::posbak_path(&req.path, "path")?;
    let report = crate::restore::restore_at_setup(&state, archive).await?;
    let (store_id, device_id, device_token) = state
        .db(|db| {
            let store_id = db.store_id().ok_or(CoreError::SetupRequired)?;
            let (device_id, token) = devices::reissue_main_token(db, now_ms())?;
            Ok((store_id, device_id, token))
        })
        .await?;
    Ok(Json(SetupRestoreResponse {
        store_id,
        device_id,
        device_token,
        restore: report.into(),
    }))
}
