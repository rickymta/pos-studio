//! Bán hàng: cài đặt bán hàng (các task sau thêm tra hàng bán).

use axum::Json;
use axum::extract::State;
use pos_core::auth::Permission;
use pos_core::sales::settings;

use crate::AppState;
use crate::dto::SalesSettingsDto;
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

/// Cài đặt bán hàng (mã cân, VietQR, hoá đơn in, bán vượt tồn). Cần quyền `sale.sell` (màn bán
/// hàng cần mã cân và tài khoản VietQR) hoặc `system.settings`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/sales",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = SalesSettingsDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn get_settings(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<SalesSettingsDto>, ApiError> {
    if !actor.permissions.contains(&Permission::SystemSettings) {
        actor.require(Permission::SaleSell)?;
    }
    let s = state.db(|db| Ok(settings::get(db))).await?;
    Ok(Json(s.into()))
}

/// Cập nhật cài đặt bán hàng; cần quyền `system.settings`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/sales",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = SalesSettingsDto,
    responses(
        (status = 200, body = SalesSettingsDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn put_settings(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<SalesSettingsDto>,
) -> Result<Json<SalesSettingsDto>, ApiError> {
    let s = state
        .db(move |db| settings::update(db, &actor, req.into()))
        .await?;
    Ok(Json(s.into()))
}
