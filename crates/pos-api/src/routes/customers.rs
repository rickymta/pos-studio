//! Khách hàng và công nợ khách.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::catalog::customers::{self, CustomerPatch, CustomerQuery, NewCustomer};
use pos_core::sales::customer_debt::{self, CustomerPayment};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{
    CashEntryDto, CreateCustomerRequest, CustomerDto, CustomerPage, CustomerPaymentRequest,
    DebtPage, UpdateCustomerRequest,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};
use crate::routes::supplier_debt::DebtQuery;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListCustomersQuery {
    /// Toàn chữ số (từ 3 số) thì tìm theo đầu số điện thoại; còn lại tìm theo tên, mã, số điện
    /// thoại (không dấu).
    pub q: Option<String>,
    /// `true` thì chỉ lấy khách có công nợ khác 0.
    pub with_debt_only: Option<bool>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách khách hàng theo mã tăng dần, phân trang bằng cursor; cần quyền `partner.view`
/// (kể cả công nợ).
#[utoipa::path(
    get,
    path = "/api/v1/customers",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListCustomersQuery),
    responses(
        (status = 200, body = CustomerPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListCustomersQuery>,
) -> Result<Json<CustomerPage>, ApiError> {
    let page = state
        .db(move |db| {
            customers::list(
                db,
                &actor,
                CustomerQuery {
                    q: q.q,
                    with_debt_only: q.with_debt_only.unwrap_or(false),
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Chi tiết một khách hàng; cần quyền `partner.view`.
#[utoipa::path(
    get,
    path = "/api/v1/customers/{id}",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID khách hàng")),
    responses(
        (status = 200, body = CustomerDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<CustomerDto>, ApiError> {
    let item = state.db(move |db| customers::get(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}

/// Tạo khách hàng; `code` để trống thì tự sinh. Cần quyền `partner.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/customers",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateCustomerRequest,
    responses(
        (status = 201, body = CustomerDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateCustomerRequest>,
) -> Result<(StatusCode, Json<CustomerDto>), ApiError> {
    let item = state
        .db(move |db| {
            customers::create(
                db,
                &actor,
                NewCustomer {
                    code: req.code,
                    name: req.name,
                    phone: req.phone,
                    address: req.address,
                    note: req.note,
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Sửa khách hàng; cần quyền `partner.edit`.
#[utoipa::path(
    patch,
    path = "/api/v1/customers/{id}",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID khách hàng")),
    request_body = UpdateCustomerRequest,
    responses(
        (status = 200, body = CustomerDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateCustomerRequest>,
) -> Result<Json<CustomerDto>, ApiError> {
    let item = state
        .db(move |db| {
            customers::update(
                db,
                &actor,
                &id,
                CustomerPatch {
                    name: req.name,
                    phone: req.phone,
                    address: req.address,
                    note: req.note,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Xoá mềm khách hàng; cần quyền `partner.edit`. Khách còn công nợ thì lỗi field
/// `debt_balance`; đã có hoá đơn hoặc phiếu trả hàng chưa huỷ thì lỗi field `id`.
#[utoipa::path(
    delete,
    path = "/api/v1/customers/{id}",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID khách hàng")),
    responses(
        (status = 204, description = "Đã xoá"),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .db(move |db| customers::delete(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Thu nợ khách: ghi phiếu thu `customer_payment` (vào ca của két hoặc quỹ cửa hàng) và bút toán
/// công nợ. Cần quyền `partner.debt`. Được thu vượt nợ.
///
/// Idempotent theo `id` client: gặp `id` đã có thì trả 200 với phiếu cũ (`replayed: true`) mà
/// không kiểm tra hay ghi gì.
#[utoipa::path(
    post,
    path = "/api/v1/customers/{id}/payments",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID khách hàng")),
    request_body = CustomerPaymentRequest,
    responses(
        (status = 201, body = CashEntryDto),
        (status = 200, description = "Gửi lại `id` đã có: phiếu cũ, `replayed: true`", body = CashEntryDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn collect(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<CustomerPaymentRequest>,
) -> Result<(StatusCode, Json<CashEntryDto>), ApiError> {
    let entry = state
        .db(move |db| {
            customer_debt::collect(
                db,
                &actor,
                &id,
                CustomerPayment {
                    id: req.id,
                    amount: req.amount,
                    method: req.method.into(),
                    source: req.source.into(),
                    note: req.note.unwrap_or_default(),
                },
            )
        })
        .await?;
    let status = if entry.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(entry.into())))
}

/// Lịch sử công nợ khách, mới nhất trước, kèm số dư sau mỗi bút toán. Cần quyền `partner.view`.
#[utoipa::path(
    get,
    path = "/api/v1/customers/{id}/debt",
    tag = "sales",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID khách hàng"), DebtQuery),
    responses(
        (status = 200, body = DebtPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn history(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiQuery(q): ApiQuery<DebtQuery>,
) -> Result<Json<DebtPage>, ApiError> {
    let page = state
        .db(move |db| {
            customer_debt::history(
                db,
                &actor,
                &id,
                q.cursor.as_deref(),
                q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
            )
        })
        .await?;
    Ok(Json(page.into()))
}
