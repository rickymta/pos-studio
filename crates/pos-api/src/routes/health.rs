use axum::Json;
use axum::extract::State;
use pos_core::auth::setup::is_setup_done;
use pos_core::store::{get_store_info, main_epoch};

use crate::dto::{HealthResponse, HealthStatusDto};
use crate::error::ApiError;
use crate::{API_VERSION, AppState, GateState};

/// Kiểm tra máy chủ còn sống; không cần header nào. Có kỷ nguyên máy chính (`main_epoch`,
/// `main_device_id`) để máy khác / client nhận ra máy chính cũ, và `status = superseded` khi máy
/// này đã bị máy chính mới thay.
#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "health",
    security(()),
    responses((status = 200, body = HealthResponse))
)]
pub async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    // Bỏ qua cổng: vẫn trả lời lúc bảo trì / bị thay (hợp đồng không có 503 ở đây).
    let status = match state.gate.state() {
        GateState::Superseded => HealthStatusDto::Superseded,
        GateState::Open | GateState::Maintenance => HealthStatusDto::Ok,
    };
    let out = state
        .db_ungated(move |db| {
            let done = is_setup_done(db);
            let epoch = done.then(|| main_epoch(db.conn()));
            Ok(HealthResponse {
                api_version: API_VERSION.to_string(),
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                setup_required: !done,
                store_name: done.then(|| get_store_info(db).name),
                store_id: db.store_id(),
                main_epoch: epoch.as_ref().map(|e| e.epoch),
                main_device_id: epoch.and_then(|e| e.device_id),
                status,
            })
        })
        .await?;
    Ok(Json(out))
}
