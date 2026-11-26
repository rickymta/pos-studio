use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::catalog::products;
use pos_core::catalog::search::{self, ProductQuery};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{BarcodeHitDto, ProductDto, ProductPage, ProductRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
pub struct ListProductsQuery {
    /// Tìm theo tên, mã hàng, thương hiệu (không dấu, theo tiền tố) hoặc mã vạch chính xác.
    pub q: Option<String>,
    pub industry_id: Option<String>,
    /// Gồm cả các danh mục con.
    pub category_id: Option<String>,
    pub active: Option<bool>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách / tìm kiếm sản phẩm; cần quyền `product.view`.
#[utoipa::path(
    get,
    path = "/api/v1/products",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListProductsQuery),
    responses(
        (status = 200, body = ProductPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListProductsQuery>,
) -> Result<Json<ProductPage>, ApiError> {
    let page = state
        .db(move |db| {
            search::search_products(
                db,
                &actor,
                ProductQuery {
                    q: q.q,
                    industry_id: q.industry_id,
                    category_id: q.category_id,
                    active: q.active,
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Tạo sản phẩm cùng đơn vị tính và mã vạch; cần quyền `product.edit`.
#[utoipa::path(
    post,
    path = "/api/v1/products",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = ProductRequest,
    responses(
        (status = 201, body = ProductDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 409, description = "DUPLICATE_BARCODE, DUPLICATE_SKU hoặc DUPLICATE_SCALE_PLU", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<ProductRequest>,
) -> Result<(StatusCode, Json<ProductDto>), ApiError> {
    let dto = state
        .db(move |db| {
            let input = req.into_input(&actor, None);
            let p = products::create(db, &actor, input)?;
            Ok(ProductDto::from_product(p, &actor))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(dto)))
}

/// Chi tiết sản phẩm; cần quyền `product.view` (giá nhập chỉ có khi có `product.view_cost`).
#[utoipa::path(
    get,
    path = "/api/v1/products/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID sản phẩm")),
    responses(
        (status = 200, body = ProductDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<ProductDto>, ApiError> {
    let dto = state
        .db(move |db| {
            let p = products::get(db, &actor, &id)?;
            Ok(ProductDto::from_product(p, &actor))
        })
        .await?;
    Ok(Json(dto))
}

/// Thay toàn bộ sản phẩm; cần `product.edit`, đổi giá bán cần thêm `product.edit_price`.
#[utoipa::path(
    put,
    path = "/api/v1/products/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID sản phẩm")),
    request_body = ProductRequest,
    responses(
        (status = 200, body = ProductDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, description = "DUPLICATE_BARCODE, DUPLICATE_SKU hoặc DUPLICATE_SCALE_PLU", body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<ProductRequest>,
) -> Result<Json<ProductDto>, ApiError> {
    let dto = state
        .db(move |db| {
            // Giá nhập vắng trong thân thì giữ giá trị hiện có của đơn vị.
            let existing = products::get(db, &actor, &id)?;
            let input = req.into_input(&actor, Some(&existing));
            let p = products::update(db, &actor, &id, input)?;
            Ok(ProductDto::from_product(p, &actor))
        })
        .await?;
    Ok(Json(dto))
}

/// Xoá mềm sản phẩm cùng đơn vị và mã vạch; cần quyền `product.delete`.
#[utoipa::path(
    delete,
    path = "/api/v1/products/{id}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID sản phẩm")),
    responses(
        (status = 204, description = "Đã xoá"),
        (status = 401, body = ErrorBody),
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
        .db(move |db| products::delete(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tra mã vạch (UPC-A và EAN-13 cùng tìm ra một hàng); không thấy thì 404 `NOT_FOUND`.
#[utoipa::path(
    get,
    path = "/api/v1/barcodes/{code}",
    tag = "catalog",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("code" = String, Path, description = "Mã vạch")),
    responses(
        (status = 200, body = BarcodeHitDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn barcode(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(code): Path<String>,
) -> Result<Json<BarcodeHitDto>, ApiError> {
    let hit = state
        .db(move |db| search::lookup_barcode(db, &actor, &code))
        .await?;
    hit.map(|h| Json(h.into())).ok_or_else(ApiError::not_found)
}
