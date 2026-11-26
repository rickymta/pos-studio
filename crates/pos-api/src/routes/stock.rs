use axum::Json;
use axum::extract::{Path, State};
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::inventory::ledger;
use pos_core::inventory::settings;
use pos_core::inventory::stock::{self, ExpiringQuery, StockQuery};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{
    BalanceMismatchDto, ExpiringLotDto, InventorySettingsDto, LedgerPage, LotStockDto, StockPage,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListStockQuery {
    /// Tìm theo tên, mã hàng hoặc mã vạch.
    pub q: Option<String>,
    /// Lọc theo danh mục (gồm danh mục con).
    pub category_id: Option<String>,
    /// Chỉ hàng dưới mức tồn tối thiểu.
    pub below_min_only: Option<bool>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách tồn kho; cần quyền `product.view`. Giá trị tồn và giá vốn chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/stock",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListStockQuery),
    responses(
        (status = 200, body = StockPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListStockQuery>,
) -> Result<Json<StockPage>, ApiError> {
    let page = state
        .db(move |db| {
            stock::list_stock(
                db,
                &actor,
                StockQuery {
                    q: q.q,
                    category_id: q.category_id,
                    below_min_only: q.below_min_only.unwrap_or(false),
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Tồn theo lô của một sản phẩm (chỉ lô còn tồn, hạn gần nhất trước); cần quyền `product.view`.
#[utoipa::path(
    get,
    path = "/api/v1/stock/{product_id}/lots",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("product_id" = String, Path, description = "ID sản phẩm")),
    responses(
        (status = 200, body = Vec<LotStockDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn lots(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(product_id): Path<String>,
) -> Result<Json<Vec<LotStockDto>>, ApiError> {
    let items = state
        .db(move |db| stock::product_lots(db, &actor, &product_id))
        .await?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LedgerQuery {
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Thẻ kho của một sản phẩm, mới nhất trước; cần quyền `product.view`.
/// `value_delta` chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/stock/{product_id}/ledger",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("product_id" = String, Path, description = "ID sản phẩm"), LedgerQuery),
    responses(
        (status = 200, body = LedgerPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn ledger_page(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(product_id): Path<String>,
    ApiQuery(q): ApiQuery<LedgerQuery>,
) -> Result<Json<LedgerPage>, ApiError> {
    let page = state
        .db(move |db| {
            stock::ledger_page(
                db,
                &actor,
                &product_id,
                q.cursor.as_deref(),
                q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
            )
        })
        .await?;
    Ok(Json(page.into()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExpiringParams {
    /// Gồm cả lô đã hết hạn.
    pub include_expired: Option<bool>,
    /// Số ngày tới; bỏ trống thì dùng ngưỡng trong cài đặt kho.
    pub within_days: Option<i64>,
}

/// Lô còn tồn sắp hết hạn, hạn gần nhất trước; cần quyền `product.view`.
#[utoipa::path(
    get,
    path = "/api/v1/stock/expiring",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ExpiringParams),
    responses(
        (status = 200, body = Vec<ExpiringLotDto>),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn expiring(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ExpiringParams>,
) -> Result<Json<Vec<ExpiringLotDto>>, ApiError> {
    let items = state
        .db(move |db| {
            stock::expiring(
                db,
                &actor,
                ExpiringQuery {
                    include_expired: q.include_expired.unwrap_or(false),
                    within_days: q.within_days,
                },
            )
        })
        .await?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}

/// Đối chiếu số dư kho với sổ kho; trả danh sách chỗ lệch (rỗng nếu khớp). Cần quyền `system.settings`.
/// Chỗ lệch theo lô không bao giờ có giá trị; chỗ lệch theo sản phẩm chỉ có giá trị khi người xem có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/stock/verify",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Vec<BalanceMismatchDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn verify(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Vec<BalanceMismatchDto>>, ApiError> {
    let items = state
        .db(move |db| ledger::verify_balances(db, &actor))
        .await?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}

/// Cài đặt kho; mọi người dùng đã đăng nhập đều xem được.
#[utoipa::path(
    get,
    path = "/api/v1/settings/inventory",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses((status = 200, body = InventorySettingsDto), (status = 401, body = ErrorBody))
)]
pub async fn get_settings(
    State(state): State<AppState>,
    _auth: Auth,
) -> Result<Json<InventorySettingsDto>, ApiError> {
    let s = state.db(|db| Ok(settings::get(db))).await?;
    Ok(Json(s.into()))
}

/// Cập nhật cài đặt kho; cần quyền `system.settings`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/inventory",
    tag = "settings",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = InventorySettingsDto,
    responses(
        (status = 200, body = InventorySettingsDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn put_settings(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<InventorySettingsDto>,
) -> Result<Json<InventorySettingsDto>, ApiError> {
    let s = state
        .db(move |db| settings::update(db, &actor, req.into()))
        .await?;
    Ok(Json(s.into()))
}
