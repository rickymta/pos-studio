//! Hoá đơn bán hàng: thanh toán (idempotent theo `id` client), danh sách, chi tiết, huỷ, dữ liệu
//! in.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::error::CoreError;
use pos_core::sales::invoices::{self, InvoiceQuery, InvoiceStatus};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CancelInvoiceRequest, CheckoutRequest, InvoiceDto, InvoicePage, ReceiptDto};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListInvoicesQuery {
    /// Đầu mã hoá đơn (`HD…`) hoặc đầu số điện thoại khách (≥ 3 chữ số).
    pub q: Option<String>,
    /// Ngày tạo từ (giờ máy), `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày tạo đến (giờ máy), `YYYY-MM-DD`.
    pub to: Option<String>,
    /// `completed` hoặc `cancelled`.
    pub status: Option<String>,
    pub customer_id: Option<String>,
    pub shift_id: Option<String>,
    pub cashier_id: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Thanh toán hoá đơn. Cần quyền `sale.sell`; giảm giá cần `sale.discount` (trong mức trần của
/// vai trò), sửa đơn giá cần `product.edit_price`, ghi nợ cần `sale.customer_debt`, bán vượt
/// tồn cần cài đặt cho phép và quyền `sale.sell_out_of_stock`. Quầy phải đang mở ca.
///
/// Idempotent theo `id`: gặp `id` đã có thì trả 200 với hoá đơn cũ (`replayed: true`) mà không
/// kiểm tra hay ghi gì. Không đủ tồn → 409 `STOCK_INSUFFICIENT`; chỉ còn lô hết hạn → 409
/// `LOT_EXPIRED`.
#[utoipa::path(
    post,
    path = "/api/v1/invoices",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CheckoutRequest,
    responses(
        (status = 201, body = InvoiceDto),
        (status = 200, description = "Gửi lại `id` đã có: hoá đơn cũ, `replayed: true`", body = InvoiceDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CheckoutRequest>,
) -> Result<(StatusCode, Json<InvoiceDto>), ApiError> {
    let input = req.into_core()?;
    let r = state
        .db(move |db| invoices::checkout(db, &actor, input))
        .await?;
    let status = if r.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(r.into())))
}

/// Danh sách hoá đơn, mới nhất trước; cần quyền `sale.sell` hoặc `sale.return`.
#[utoipa::path(
    get,
    path = "/api/v1/invoices",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListInvoicesQuery),
    responses(
        (status = 200, body = InvoicePage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListInvoicesQuery>,
) -> Result<Json<InvoicePage>, ApiError> {
    let status = match q.status.as_deref() {
        None | Some("") => None,
        Some("completed") => Some(InvoiceStatus::Completed),
        Some("cancelled") => Some(InvoiceStatus::Cancelled),
        Some(_) => {
            return Err(CoreError::validation("status", "phải là completed hoặc cancelled").into());
        }
    };
    let page = state
        .db(move |db| {
            invoices::list(
                db,
                &actor,
                InvoiceQuery {
                    q: q.q,
                    from: q.from,
                    to: q.to,
                    status,
                    customer_id: q.customer_id,
                    shift_id: q.shift_id,
                    cashier_id: q.cashier_id,
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Chi tiết hoá đơn; cần quyền `sale.sell` hoặc `sale.return`. `cost_value` (dòng và lô) bị
/// bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/invoices/{id}",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID hoá đơn")),
    responses(
        (status = 200, body = InvoiceDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<InvoiceDto>, ApiError> {
    let inv = state.db(move |db| invoices::get(db, &actor, &id)).await?;
    Ok(Json(inv.into()))
}

/// Huỷ hoá đơn: nhập lại kho đúng phần đã xuất, lập phiếu chi đối ứng các phiếu thu, trừ lại
/// công nợ khách. Cần quyền `sale.cancel`; `reason` dài 1..=200 ký tự. Hoá đơn còn phiếu trả
/// chưa huỷ thì lỗi trường `status` (phải huỷ phiếu trả trước).
#[utoipa::path(
    post,
    path = "/api/v1/invoices/{id}/cancel",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID hoá đơn")),
    request_body = CancelInvoiceRequest,
    responses(
        (status = 200, body = InvoiceDto),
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
    ApiJson(req): ApiJson<CancelInvoiceRequest>,
) -> Result<Json<InvoiceDto>, ApiError> {
    let inv = state
        .db(move |db| invoices::cancel(db, &actor, &id, &req.reason))
        .await?;
    Ok(Json(inv.into()))
}

/// Dữ liệu in hoá đơn nhiệt (thông tin cửa hàng, dòng hàng, tiền, chân trang, QR chuyển khoản
/// tuỳ cài đặt); cần quyền `sale.sell`.
#[utoipa::path(
    get,
    path = "/api/v1/invoices/{id}/receipt",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID hoá đơn")),
    responses(
        (status = 200, body = ReceiptDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn receipt(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<ReceiptDto>, ApiError> {
    let r = state
        .db(move |db| invoices::receipt(db, &actor, &id))
        .await?;
    Ok(Json(r.into()))
}
