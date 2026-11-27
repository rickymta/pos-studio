use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::LotRef;
use pos_core::stocktake::{self, NewStocktake, StocktakeQuery, StocktakeScan};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{
    CreateStocktakeRequest, ScanStocktakeRequest, SetStocktakeCountRequest, StocktakeDto,
    StocktakePage, StocktakeStatusDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListStocktakesQuery {
    pub status: Option<StocktakeStatusDto>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách phiếu kiểm kho, mới nhất trước; cần `stocktake.count` hoặc `stocktake.balance`.
#[utoipa::path(
    get,
    path = "/api/v1/stocktakes",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListStocktakesQuery),
    responses(
        (status = 200, body = StocktakePage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListStocktakesQuery>,
) -> Result<Json<StocktakePage>, ApiError> {
    let page = state
        .db(move |db| {
            stocktake::list(
                db,
                &actor,
                StocktakeQuery {
                    status: q.status.map(Into::into),
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(page.into()))
}

/// Tạo phiếu kiểm kho; cần `stocktake.count`. Có `category_id` thì tạo sẵn dòng cho mọi
/// (hàng, lô) còn tồn của danh mục (kể cả danh mục con), chưa đếm.
#[utoipa::path(
    post,
    path = "/api/v1/stocktakes",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateStocktakeRequest,
    responses(
        (status = 201, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateStocktakeRequest>,
) -> Result<(StatusCode, Json<StocktakeDto>), ApiError> {
    let item = state
        .db(move |db| {
            stocktake::create(
                db,
                &actor,
                NewStocktake {
                    scope_note: req.scope_note.unwrap_or_default(),
                    category_id: req.category_id,
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Chi tiết phiếu kiểm kho; cần `stocktake.count` hoặc `stocktake.balance`. Tồn hệ thống và chênh
/// lệch của dòng chỉ có khi có `stocktake.balance` (đếm mù).
#[utoipa::path(
    get,
    path = "/api/v1/stocktakes/{id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu kiểm kho")),
    responses(
        (status = 200, body = StocktakeDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let item = state.db(move |db| stocktake::get(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}

fn lot_ref(req: &ScanStocktakeRequest) -> Result<LotRef, CoreError> {
    match (&req.lot_id, &req.expiry_date) {
        (Some(_), Some(_)) => Err(CoreError::validation(
            "lot_id",
            "chỉ truyền lot_id hoặc expiry_date, không truyền cả hai",
        )),
        (Some(id), None) => Ok(LotRef::Existing(id.clone())),
        (None, Some(exp)) => Ok(LotRef::ByExpiry {
            lot_no: req.lot_no.clone(),
            expiry_date: exp.clone(),
        }),
        (None, None) if req.lot_no.as_deref().is_some_and(|n| !n.trim().is_empty()) => Err(
            CoreError::validation("expiry_date", "có lot_no thì phải có expiry_date"),
        ),
        (None, None) => Ok(LotRef::None),
    }
}

/// Quét một mặt hàng vào phiếu: cộng dồn vào dòng (hàng, lô), thêm dòng mới nếu chưa có; chụp
/// thời điểm đếm và tồn hệ thống lúc đó. Mã vạch không tồn tại trả 404. Gửi lại cùng `request_id`
/// thì không cộng thêm và trả phiếu hiện tại. Cần `stocktake.count`.
#[utoipa::path(
    post,
    path = "/api/v1/stocktakes/{id}/scans",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu kiểm kho")),
    request_body = ScanStocktakeRequest,
    responses(
        (status = 200, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn scan(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<ScanStocktakeRequest>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let lot = lot_ref(&req)?;
    let item = state
        .db(move |db| {
            stocktake::scan(
                db,
                &actor,
                &id,
                StocktakeScan {
                    barcode: req.barcode,
                    product_id: req.product_id,
                    unit_id: req.unit_id,
                    lot,
                    qty_milli: req.qty_milli.unwrap_or(1000),
                    request_id: req.request_id,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Đặt số đếm tuyệt đối của một dòng (`null` = chưa đếm); cần `stocktake.count`.
#[utoipa::path(
    patch,
    path = "/api/v1/stocktakes/{id}/lines/{line_id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(
        ("id" = String, Path, description = "ID phiếu kiểm kho"),
        ("line_id" = String, Path, description = "ID dòng"),
    ),
    request_body = SetStocktakeCountRequest,
    responses(
        (status = 200, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn set_count(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path((id, line_id)): Path<(String, String)>,
    ApiJson(req): ApiJson<SetStocktakeCountRequest>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let count = req.counted_qty_milli.ok_or_else(|| {
        CoreError::validation(
            "counted_qty_milli",
            "bắt buộc: số lượng, hoặc null để đánh dấu chưa đếm",
        )
    })?;
    let item = state
        .db(move |db| stocktake::set_count(db, &actor, &id, &line_id, count))
        .await?;
    Ok(Json(item.into()))
}

/// Xoá một dòng khỏi phiếu đang đếm; cần `stocktake.count`.
#[utoipa::path(
    delete,
    path = "/api/v1/stocktakes/{id}/lines/{line_id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(
        ("id" = String, Path, description = "ID phiếu kiểm kho"),
        ("line_id" = String, Path, description = "ID dòng"),
    ),
    responses(
        (status = 200, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn remove_line(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path((id, line_id)): Path<(String, String)>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let item = state
        .db(move |db| stocktake::remove_line(db, &actor, &id, &line_id))
        .await?;
    Ok(Json(item.into()))
}

/// Cân bằng kho theo các dòng đã đếm (điều chỉnh `đếm − tồn lúc đếm`); cần `stocktake.balance`.
/// Tồn hiện tại thấp hơn lượng cần giảm thì trả `VALIDATION_FAILED` ở trường `status`.
#[utoipa::path(
    post,
    path = "/api/v1/stocktakes/{id}/balance",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu kiểm kho")),
    responses(
        (status = 200, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn balance(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let item = state
        .db(move |db| stocktake::balance(db, &actor, &id))
        .await?;
    Ok(Json(item.into()))
}

/// Huỷ phiếu đang đếm (không ghi sổ kho); cần `stocktake.balance`.
#[utoipa::path(
    post,
    path = "/api/v1/stocktakes/{id}/cancel",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu kiểm kho")),
    responses(
        (status = 200, body = StocktakeDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn cancel(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<StocktakeDto>, ApiError> {
    let item = state
        .db(move |db| stocktake::cancel(db, &actor, &id))
        .await?;
    Ok(Json(item.into()))
}
