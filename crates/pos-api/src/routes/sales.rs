//! Bán hàng: cài đặt bán hàng, tra hàng bán, mã VietQR.

use axum::Json;
use axum::extract::State;
use pos_core::auth::Permission;
use pos_core::error::CoreError;
use pos_core::sales::lookup::{self as sale_lookup, LookupKey};
use pos_core::sales::{settings, vietqr as qr};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{SaleLookupDto, SalesSettingsDto, VietQrDto, VietQrRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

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

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SaleLookupQuery {
    /// Mã vạch hoặc mã cân (dùng `code` hoặc `product_id`, không dùng cả hai).
    pub code: Option<String>,
    /// ID sản phẩm (chọn từ ô tìm kiếm).
    pub product_id: Option<String>,
    /// Đơn vị bán, đi cùng `product_id`; vắng = đơn vị mặc định bán.
    pub unit_id: Option<String>,
}

/// Tra hàng bán theo mã vạch, mã cân, hoặc `product_id` (+ `unit_id`); cần quyền `sale.sell`.
/// Mã vạch thật được ưu tiên hơn mã cân. Hàng ngừng kinh doanh (field `product_id`) và đơn vị
/// không bán (field `unit_id`) bị từ chối; mã lạ trả 404.
#[utoipa::path(
    get,
    path = "/api/v1/sales/lookup",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(SaleLookupQuery),
    responses(
        (status = 200, body = SaleLookupDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn lookup(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<SaleLookupQuery>,
) -> Result<Json<SaleLookupDto>, ApiError> {
    let hit = state
        .db(move |db| {
            let key = match (q.code.as_deref(), q.product_id.as_deref()) {
                (Some(code), None) if q.unit_id.is_none() => LookupKey::Code(code),
                (None, Some(product_id)) => LookupKey::Product {
                    product_id,
                    unit_id: q.unit_id.as_deref(),
                },
                _ => {
                    return Err(CoreError::validation(
                        "code",
                        "cần đúng một trong code hoặc product_id (unit_id chỉ đi cùng product_id)",
                    ));
                }
            };
            sale_lookup::lookup(db, &actor, key)
        })
        .await?;
    Ok(Json(hit.into()))
}

/// Mã VietQR chuyển khoản cho một hoá đơn; cần quyền `sale.sell`. Nội dung chuyển khoản là mã
/// hoá đơn: hoá đơn chưa có thì giữ trước một mã `HD` cho `invoice_id` (gọi lại cùng id ra cùng
/// mã). Chưa cài VietQR trả 400 field `vietqr`.
#[utoipa::path(
    post,
    path = "/api/v1/sales/vietqr",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = VietQrRequest,
    responses(
        (status = 200, body = VietQrDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn vietqr(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<VietQrRequest>,
) -> Result<Json<VietQrDto>, ApiError> {
    let q = state
        .db(move |db| qr::invoice_qr(db, &actor, &req.invoice_id, req.amount))
        .await?;
    Ok(Json(q.into()))
}
