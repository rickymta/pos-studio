use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::industries;

use crate::AppState;
use crate::dto::{CreateIndustryRequest, IndustryDto, UpdateIndustryRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

/// Danh sách ngành hàng; cần quyền `product.view`.
#[utoipa::path(
    get,
    path = "/api/v1/industries",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Vec<IndustryDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Vec<IndustryDto>>, ApiError> {
    let list = state.db(move |db| industries::list(db, &actor)).await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

/// Tạo ngành hàng; cần quyền `product.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/industries",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateIndustryRequest,
    responses(
        (status = 201, body = IndustryDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateIndustryRequest>,
) -> Result<(StatusCode, Json<IndustryDto>), ApiError> {
    let item = state
        .db(move |db| industries::create(db, &actor, &req.name, req.sort))
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Sửa tên hoặc thứ tự ngành hàng; cần quyền `product.edit`.
#[utoipa::path(
    patch,
    path = "/api/v1/industries/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID ngành hàng")),
    request_body = UpdateIndustryRequest,
    responses(
        (status = 200, body = IndustryDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateIndustryRequest>,
) -> Result<Json<IndustryDto>, ApiError> {
    let item = state
        .db(move |db| industries::update(db, &actor, &id, req.name.as_deref(), req.sort))
        .await?;
    Ok(Json(item.into()))
}

/// Xoá mềm ngành hàng; còn danh mục thì `CATEGORY_NOT_EMPTY`.
#[utoipa::path(
    delete,
    path = "/api/v1/industries/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID ngành hàng")),
    responses(
        (status = 204, description = "Đã xoá"),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, description = "CATEGORY_NOT_EMPTY", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .db(move |db| industries::delete(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
