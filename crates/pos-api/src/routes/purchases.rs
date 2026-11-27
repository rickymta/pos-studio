use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::purchasing::orders::{
    self, NewPurchase, NewPurchaseLine, PurchaseHeaderPatch, PurchaseLinePatch, PurchaseQuery,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{
    AddPurchaseLineRequest, CreatePurchaseRequest, PurchaseDto, PurchasePage, PurchaseStatusDto,
    ScanPurchaseRequest, UpdatePurchaseLineRequest, UpdatePurchaseRequest,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListPurchasesQuery {
    pub status: Option<PurchaseStatusDto>,
    pub supplier_id: Option<String>,
    /// Tìm theo mã phiếu (khớp một phần).
    pub q: Option<String>,
    /// Từ ngày tạo, `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Đến ngày tạo, `YYYY-MM-DD`.
    pub to: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Danh sách phiếu nhập, mới nhất trước; cần quyền `purchase.create` hoặc `purchase.complete`.
/// `total` chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/purchases",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListPurchasesQuery),
    responses(
        (status = 200, body = PurchasePage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListPurchasesQuery>,
) -> Result<Json<PurchasePage>, ApiError> {
    let page = state
        .db(move |db| {
            orders::list(
                db,
                &actor,
                PurchaseQuery {
                    status: q.status.map(Into::into),
                    supplier_id: q.supplier_id,
                    q: q.q,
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

/// Tạo phiếu nhập nháp; cần quyền `purchase.create`.
#[utoipa::path(
    post,
    path = "/api/v1/purchases",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreatePurchaseRequest,
    responses(
        (status = 201, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreatePurchaseRequest>,
) -> Result<(StatusCode, Json<PurchaseDto>), ApiError> {
    let item = state
        .db(move |db| {
            orders::create_draft(
                db,
                &actor,
                NewPurchase {
                    supplier_id: req.supplier_id,
                    note: req.note.unwrap_or_default(),
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

/// Chi tiết phiếu nhập; cần quyền `purchase.create` hoặc `purchase.complete`.
/// Các trường tiền chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/purchases/{id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    responses(
        (status = 200, body = PurchaseDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state.db(move |db| orders::get(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}

/// Sửa phần đầu phiếu nháp (NCC, chiết khấu, đã trả, ghi chú); cần quyền `purchase.create`.
/// Phiếu không còn là nháp trả `VALIDATION_FAILED` ở trường `status`.
#[utoipa::path(
    patch,
    path = "/api/v1/purchases/{id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    request_body = UpdatePurchaseRequest,
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdatePurchaseRequest>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| {
            orders::update_header(
                db,
                &actor,
                &id,
                PurchaseHeaderPatch {
                    supplier_id: req.supplier_id,
                    discount: req.discount,
                    paid: req.paid,
                    paid_method: req.paid_method.map(Into::into),
                    note: req.note,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Thêm một dòng vào phiếu nháp; cần quyền `purchase.create` (đặt giá khác giá nhập gần nhất
/// cần thêm `purchase.edit_cost`). `merge` cộng vào dòng giống hệt thay vì thêm dòng; gửi lại cùng
/// `request_id` thì không ghi gì. Trả cả phiếu.
#[utoipa::path(
    post,
    path = "/api/v1/purchases/{id}/lines",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    request_body = AddPurchaseLineRequest,
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn add_line(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<AddPurchaseLineRequest>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| {
            orders::add_line(
                db,
                &actor,
                &id,
                NewPurchaseLine {
                    product_id: req.product_id,
                    unit_id: req.unit_id,
                    qty_milli: req.qty_milli,
                    unit_price: req.unit_price,
                    discount: req.discount.unwrap_or(0),
                    lot_no: req.lot_no,
                    expiry_date: req.expiry_date,
                    request_id: req.request_id,
                    merge: req.merge,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Quét mã vạch vào phiếu nháp: cộng dồn vào dòng cùng (hàng, đơn vị) chưa có lô / hạn, không thì
/// thêm dòng mới. Mã không tồn tại trả 404. Gửi lại cùng `request_id` thì không cộng thêm. Cần
/// quyền `purchase.create`. Trả cả phiếu.
#[utoipa::path(
    post,
    path = "/api/v1/purchases/{id}/scans",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    request_body = ScanPurchaseRequest,
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn scan(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<ScanPurchaseRequest>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| {
            orders::add_scan(
                db,
                &actor,
                &id,
                &req.barcode,
                req.qty_milli,
                req.request_id.as_deref(),
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Sửa một dòng của phiếu nháp; cần quyền `purchase.create`. Trả cả phiếu.
#[utoipa::path(
    patch,
    path = "/api/v1/purchases/{id}/lines/{line_id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(
        ("id" = String, Path, description = "ID phiếu nhập"),
        ("line_id" = String, Path, description = "ID dòng"),
    ),
    request_body = UpdatePurchaseLineRequest,
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn update_line(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path((id, line_id)): Path<(String, String)>,
    ApiJson(req): ApiJson<UpdatePurchaseLineRequest>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| {
            orders::update_line(
                db,
                &actor,
                &id,
                &line_id,
                PurchaseLinePatch {
                    unit_id: req.unit_id,
                    qty_milli: req.qty_milli,
                    unit_price: req.unit_price,
                    discount: req.discount,
                    lot_no: req.lot_no,
                    expiry_date: req.expiry_date,
                },
            )
        })
        .await?;
    Ok(Json(item.into()))
}

/// Xoá một dòng khỏi phiếu nháp; cần quyền `purchase.create`. Trả cả phiếu.
#[utoipa::path(
    delete,
    path = "/api/v1/purchases/{id}/lines/{line_id}",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(
        ("id" = String, Path, description = "ID phiếu nhập"),
        ("line_id" = String, Path, description = "ID dòng"),
    ),
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn remove_line(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path((id, line_id)): Path<(String, String)>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| orders::remove_line(db, &actor, &id, &line_id))
        .await?;
    Ok(Json(item.into()))
}

/// Hoàn thành phiếu: ghi sổ kho, công nợ NCC và sổ quỹ. Cần `purchase.complete` và
/// `product.view_cost`.
#[utoipa::path(
    post,
    path = "/api/v1/purchases/{id}/complete",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn complete(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state
        .db(move |db| orders::complete(db, &actor, &id))
        .await?;
    Ok(Json(item.into()))
}

/// Huỷ phiếu. Nháp huỷ không ghi sổ; phiếu đã hoàn thành chỉ huỷ được khi chưa có phiếu trả NCC
/// và tồn đủ để đảo, khi đó đảo sổ kho, công nợ và hoàn tiền. Cần quyền `purchase.complete`.
#[utoipa::path(
    post,
    path = "/api/v1/purchases/{id}/cancel",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID phiếu nhập")),
    responses(
        (status = 200, body = PurchaseDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn cancel(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<PurchaseDto>, ApiError> {
    let item = state.db(move |db| orders::cancel(db, &actor, &id)).await?;
    Ok(Json(item.into()))
}
