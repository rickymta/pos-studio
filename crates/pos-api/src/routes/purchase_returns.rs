use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::purchasing::returns::{self, NewPurchaseReturn, NewReturnLine, ReturnQuery};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CreatePurchaseReturnRequest, PurchaseReturnDto, PurchaseReturnPage};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListReturnsQuery {
    pub supplier_id: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách phiếu trả hàng NCC, mới nhất trước; cần quyền `purchase.return` hoặc
/// `purchase.complete`. `total` chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/purchase-returns",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListReturnsQuery),
    responses(
        (status = 200, body = PurchaseReturnPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListReturnsQuery>,
) -> Result<Json<PurchaseReturnPage>, ApiError> {
    let page = state
        .db(move |db| {
            returns::list(
                db,
                &actor,
                ReturnQuery {
                    supplier_id: q.supplier_id,
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Tạo phiếu trả hàng NCC (hoàn thành ngay): xuất kho theo giá vốn bình quân, rồi trừ công nợ
/// hoặc ghi phiếu thu. Cần quyền `purchase.return`. Hàng theo lô phải có `lot_id`; trả theo
/// phiếu nhập thì không vượt số đã nhập trừ đã trả (`VALIDATION_FAILED`, trường `qty_milli`).
#[utoipa::path(
    post,
    path = "/api/v1/purchase-returns",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreatePurchaseReturnRequest,
    responses(
        (status = 201, body = PurchaseReturnDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreatePurchaseReturnRequest>,
) -> Result<(StatusCode, Json<PurchaseReturnDto>), ApiError> {
    let item = state
        .db(move |db| {
            returns::create(
                db,
                &actor,
                NewPurchaseReturn {
                    supplier_id: req.supplier_id,
                    purchase_order_id: req.purchase_order_id,
                    refund_method: req.refund_method.into(),
                    note: req.note.unwrap_or_default(),
                    lines: req
                        .lines
                        .into_iter()
                        .map(|l| NewReturnLine {
                            product_id: l.product_id,
                            unit_id: l.unit_id,
                            lot_id: l.lot_id,
                            qty_milli: l.qty_milli,
                            unit_price: l.unit_price,
                        })
                        .collect(),
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Chi tiết phiếu trả hàng NCC; cần quyền `purchase.return` hoặc `purchase.complete`.
#[utoipa::path(
    get,
    path = "/api/v1/purchase-returns/{id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu trả hàng")),
    responses(
        (status = 200, body = PurchaseReturnDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<PurchaseReturnDto>, ApiError> {
    let item = state.db(move |db| returns::get(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}

/// Huỷ phiếu trả hàng: nhập lại kho đúng phần giá trị đã xuất, đảo công nợ hoặc ghi phiếu chi
/// ngược. Cần quyền `purchase.complete`.
#[utoipa::path(
    post,
    path = "/api/v1/purchase-returns/{id}/cancel",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu trả hàng")),
    responses(
        (status = 200, body = PurchaseReturnDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn cancel(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<PurchaseReturnDto>, ApiError> {
    let item = state.db(move |db| returns::cancel(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}
