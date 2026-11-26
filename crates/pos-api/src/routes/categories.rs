use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::categories::{self, CategoryPatch, NewCategory};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CategoryDto, CreateCategoryRequest, UpdateCategoryRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListCategoriesQuery {
    /// Chỉ lấy danh mục của ngành hàng này.
    pub industry_id: Option<String>,
}

/// Danh sách danh mục (phẳng, dựng cây bằng `parent_id`); cần quyền `product.view`.
#[utoipa::path(
    get,
    path = "/api/v1/categories",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListCategoriesQuery),
    responses(
        (status = 200, body = Vec<CategoryDto>),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListCategoriesQuery>,
) -> Result<Json<Vec<CategoryDto>>, ApiError> {
    let list = state
        .db(move |db| categories::list(db, &actor, q.industry_id.as_deref()))
        .await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

/// Tạo danh mục; cha phải cùng ngành hàng. Cần quyền `product.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/categories",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateCategoryRequest,
    responses(
        (status = 201, body = CategoryDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateCategoryRequest>,
) -> Result<(StatusCode, Json<CategoryDto>), ApiError> {
    let item = state
        .db(move |db| {
            categories::create(
                db,
                &actor,
                NewCategory {
                    industry_id: req.industry_id,
                    parent_id: req.parent_id,
                    name: req.name,
                    sort: req.sort,
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Sửa tên, danh mục cha hoặc thứ tự; không được tạo vòng. Cần quyền `product.edit`.
#[utoipa::path(
    patch,
    path = "/api/v1/categories/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID danh mục")),
    request_body = UpdateCategoryRequest,
    responses(
        (status = 200, body = CategoryDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateCategoryRequest>,
) -> Result<Json<CategoryDto>, ApiError> {
    let item = state
        .db(move |db| {
            categories::update(
                db,
                &actor,
                &id,
                CategoryPatch {
                    name: req.name,
                    parent_id: req.parent_id,
                    sort: req.sort,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Xoá mềm danh mục; còn danh mục con hoặc sản phẩm thì `CATEGORY_NOT_EMPTY`.
#[utoipa::path(
    delete,
    path = "/api/v1/categories/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID danh mục")),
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
        .db(move |db| categories::delete(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
