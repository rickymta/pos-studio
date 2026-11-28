//! Dữ liệu in tem mã vạch (spec 10). Mã hoá vạch và trình bày tem nằm ở giao diện (T16).

use axum::Json;
use axum::extract::State;
use pos_core::catalog::barcodes;

use crate::AppState;
use crate::dto::{LabelItemDto, UnitIdsRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

/// Dữ liệu tem của các đơn vị tính theo **đúng thứ tự gửi** (id lạ / đã xoá bị bỏ qua, tối đa
/// 500): tên hàng, đơn vị, giá bán, mã vạch đầu tiên (`null` khi chưa có). Cần `product.view`.
#[utoipa::path(
    post,
    path = "/api/v1/labels/items",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = UnitIdsRequest,
    responses(
        (status = 200, body = Vec<LabelItemDto>),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn items(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<UnitIdsRequest>,
) -> Result<Json<Vec<LabelItemDto>>, ApiError> {
    let items = state
        .db(move |db| barcodes::label_items(db, &actor, &req.unit_ids))
        .await?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}
