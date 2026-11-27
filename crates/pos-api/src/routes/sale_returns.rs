//! Trả hàng bán: tạo (idempotent theo `id` client), danh sách, chi tiết, huỷ.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::sales::returns::{self, SaleReturnQuery};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CreateSaleReturnRequest, SaleReturnDto, SaleReturnPage};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListSaleReturnsQuery {
    pub invoice_id: Option<String>,
    /// Ngày tạo từ (giờ máy), `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày tạo đến (giờ máy), `YYYY-MM-DD`.
    pub to: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách phiếu trả hàng bán, mới nhất trước; cần quyền `sale.return` hoặc `sale.sell`.
#[utoipa::path(
    get,
    path = "/api/v1/sale-returns",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListSaleReturnsQuery),
    responses(
        (status = 200, body = SaleReturnPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListSaleReturnsQuery>,
) -> Result<Json<SaleReturnPage>, ApiError> {
    let page = state
        .db(move |db| {
            returns::list(
                db,
                &actor,
                SaleReturnQuery {
                    invoice_id: q.invoice_id,
                    from: q.from,
                    to: q.to,
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Tạo phiếu trả hàng bán (hoàn thành ngay); cần quyền `sale.return`. Hàng nhập lại đúng các lô
/// đã xuất của dòng hoá đơn với giá vốn gốc; số trả không vượt số đã mua trừ đã trả. Tiền hoàn
/// đi từ ca đang mở của quầy, không có ca thì từ quỹ cửa hàng; `debt` trừ vào công nợ khách.
///
/// Idempotent theo `id`: gặp `id` đã có thì trả 200 với phiếu cũ (`replayed: true`) mà không
/// kiểm tra hay ghi gì.
#[utoipa::path(
    post,
    path = "/api/v1/sale-returns",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateSaleReturnRequest,
    responses(
        (status = 201, body = SaleReturnDto),
        (status = 200, description = "Gửi lại `id` đã có: phiếu cũ, `replayed: true`", body = SaleReturnDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateSaleReturnRequest>,
) -> Result<(StatusCode, Json<SaleReturnDto>), ApiError> {
    let input = req.into();
    let r = state
        .db(move |db| returns::create(db, &actor, input))
        .await?;
    let status = if r.1 {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(r.into())))
}

/// Chi tiết phiếu trả hàng bán; cần quyền `sale.return` hoặc `sale.sell`. `cost_value` bị bỏ
/// hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/sale-returns/{id}",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu trả hàng")),
    responses(
        (status = 200, body = SaleReturnDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<SaleReturnDto>, ApiError> {
    let r = state.db(move |db| returns::get(db, &actor, &id)).await?;
    Ok(Json(r.into()))
}

/// Huỷ phiếu trả hàng bán: xuất lại đúng phần đã nhập (không vượt tồn, nếu không lỗi trường
/// `status`), thu lại tiền đã hoàn hoặc cộng lại công nợ. Cần quyền `sale.cancel`.
#[utoipa::path(
    post,
    path = "/api/v1/sale-returns/{id}/cancel",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu trả hàng")),
    responses(
        (status = 200, body = SaleReturnDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn cancel(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<SaleReturnDto>, ApiError> {
    let r = state.db(move |db| returns::cancel(db, &actor, &id)).await?;
    Ok(Json(r.into()))
}
