use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::catalog::suppliers::{self, NewSupplier, SupplierPatch};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CreateSupplierRequest, SupplierDto, SupplierPage, UpdateSupplierRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListSuppliersQuery {
    /// Tìm theo tên, mã hoặc số điện thoại.
    pub q: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách nhà cung cấp theo mã tăng dần, phân trang bằng cursor; cần quyền `partner.view`.
#[utoipa::path(
    get,
    path = "/api/v1/suppliers",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListSuppliersQuery),
    responses(
        (status = 200, body = SupplierPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListSuppliersQuery>,
) -> Result<Json<SupplierPage>, ApiError> {
    let page = state
        .db(move |db| {
            suppliers::list(
                db,
                &actor,
                q.q.as_deref(),
                q.cursor.as_deref(),
                q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Chi tiết một nhà cung cấp; cần quyền `partner.view`.
#[utoipa::path(
    get,
    path = "/api/v1/suppliers/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID nhà cung cấp")),
    responses(
        (status = 200, body = SupplierDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<SupplierDto>, ApiError> {
    let item = state.db(move |db| suppliers::get(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}

/// Tạo nhà cung cấp; `code` để trống thì tự sinh. Cần quyền `partner.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/suppliers",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateSupplierRequest,
    responses(
        (status = 201, body = SupplierDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateSupplierRequest>,
) -> Result<(StatusCode, Json<SupplierDto>), ApiError> {
    let item = state
        .db(move |db| {
            suppliers::create(
                db,
                &actor,
                NewSupplier {
                    code: req.code,
                    name: req.name,
                    phone: req.phone,
                    address: req.address,
                    tax_code: req.tax_code,
                    note: req.note,
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Sửa nhà cung cấp; cần quyền `partner.edit`.
#[utoipa::path(
    patch,
    path = "/api/v1/suppliers/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID nhà cung cấp")),
    request_body = UpdateSupplierRequest,
    responses(
        (status = 200, body = SupplierDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateSupplierRequest>,
) -> Result<Json<SupplierDto>, ApiError> {
    let item = state
        .db(move |db| {
            suppliers::update(
                db,
                &actor,
                &id,
                SupplierPatch {
                    name: req.name,
                    phone: req.phone,
                    address: req.address,
                    tax_code: req.tax_code,
                    note: req.note,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Xoá mềm nhà cung cấp; cần quyền `partner.edit`.
#[utoipa::path(
    delete,
    path = "/api/v1/suppliers/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID nhà cung cấp")),
    responses(
        (status = 204, description = "Đã xoá"),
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
        .db(move |db| suppliers::delete(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
