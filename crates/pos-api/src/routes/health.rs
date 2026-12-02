use axum::Json;
use axum::extract::State;
use pos_core::auth::setup::is_setup_done;
use pos_core::store::get_store_info;

use crate::dto::HealthResponse;
use crate::error::ApiError;
use crate::{API_VERSION, AppState};

/// Kiểm tra máy chủ còn sống; không cần header nào.
#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "health",
    security(()),
    responses((status = 200, body = HealthResponse))
)]
pub async fn health(State(state): State<AppState>) -> Result<Json<HealthResponse>, ApiError> {
    // Bỏ qua cổng: vẫn trả lời lúc bảo trì / bị thay (hợp đồng không có 503 ở đây).
    let out = state
        .db_ungated(|db| {
            let done = is_setup_done(db);
            Ok(HealthResponse {
                api_version: API_VERSION.to_string(),
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                setup_required: !done,
                store_name: done.then(|| get_store_info(db).name),
                store_id: db.store_id(),
            })
        })
        .await?;
    Ok(Json(out))
}
