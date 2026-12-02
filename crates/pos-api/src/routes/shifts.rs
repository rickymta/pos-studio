//! Ca bán hàng theo két (thiết bị gọi API).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::cash::shifts::{self, CloseShift, OpenShift, ShiftQuery};
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::store::get_store_info;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CloseShiftRequest, OpenShiftRequest, ShiftDto, ShiftPage, ShiftSummaryDto};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListShiftsQuery {
    pub device_id: Option<String>,
    /// Ngày mở ca từ (giờ máy), `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày mở ca đến (giờ máy), `YYYY-MM-DD`.
    pub to: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Ca đang mở của két này (`null` nếu chưa mở ca); cần quyền `cash.shift`.
#[utoipa::path(
    get,
    path = "/api/v1/shifts/current",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Option<ShiftDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn current(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Option<ShiftDto>>, ApiError> {
    let s = state.db(move |db| shifts::current(db, &actor)).await?;
    Ok(Json(s.map(Into::into)))
}

/// Danh sách ca, mới mở trước. Cần `cash.shift`; thiếu `cash.view_all_shifts` thì chỉ thấy ca
/// của két này hoặc ca mình mở.
#[utoipa::path(
    get,
    path = "/api/v1/shifts",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ListShiftsQuery),
    responses(
        (status = 200, body = ShiftPage),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ListShiftsQuery>,
) -> Result<Json<ShiftPage>, ApiError> {
    let page = state
        .db(move |db| {
            shifts::list(
                db,
                &actor,
                ShiftQuery {
                    device_id: q.device_id,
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

/// Mở ca cho két này; cần quyền `cash.shift`. Két đã có ca mở thì lỗi field `shift`.
#[utoipa::path(
    post,
    path = "/api/v1/shifts",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = OpenShiftRequest,
    responses(
        (status = 201, body = ShiftDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn open(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<OpenShiftRequest>,
) -> Result<(StatusCode, Json<ShiftDto>), ApiError> {
    let s = state
        .db(move |db| {
            shifts::open(
                db,
                &actor,
                OpenShift {
                    opening_cash: req.opening_cash,
                    note: req.note.unwrap_or_default(),
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(s.into())))
}

/// Chi tiết một ca. Cần `cash.shift`; ca của két khác (không do mình mở) cần
/// `cash.view_all_shifts`.
#[utoipa::path(
    get,
    path = "/api/v1/shifts/{id}",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID ca")),
    responses(
        (status = 200, body = ShiftDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<ShiftDto>, ApiError> {
    let s = state.db(move |db| shifts::get(db, &actor, &id)).await?;
    Ok(Json(s.into()))
}

/// Tóm tắt chốt ca để in phiếu chốt ca (doanh thu, tiền theo phương thức, phiếu quỹ của ca,
/// thông tin cửa hàng); không có giá vốn. Quyền như `GET /shifts/{id}`: `cash.shift` và ca của
/// két này / ca mình mở, hoặc `cash.view_all_shifts`. Không cần quyền báo cáo.
#[utoipa::path(
    get,
    path = "/api/v1/shifts/{id}/summary",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID ca")),
    responses(
        (status = 200, body = ShiftSummaryDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn summary(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<ShiftSummaryDto>, ApiError> {
    let (s, store) = state
        .db(move |db| {
            let s = shifts::summary(db.conn(), &actor, &id)?;
            Ok((s, get_store_info(db)))
        })
        .await?;
    Ok(Json(ShiftSummaryDto::new(s, store)))
}

/// Chốt ca: tính tiền phải có, chênh lệch và nộp tiền về quỹ cửa hàng. Cần `cash.shift` trên
/// cùng két; ca của két khác cần thêm `cash.view_all_shifts`. Ca đã chốt thì lỗi field `status`.
#[utoipa::path(
    post,
    path = "/api/v1/shifts/{id}/close",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID ca")),
    request_body = CloseShiftRequest,
    responses(
        (status = 200, body = ShiftDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn close(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<CloseShiftRequest>,
) -> Result<Json<ShiftDto>, ApiError> {
    let s = state
        .db(move |db| {
            shifts::close(
                db,
                &actor,
                &id,
                CloseShift {
                    counted_cash: req.counted_cash,
                    handed_to_store_fund: req.handed_to_store_fund,
                    note: req.note.unwrap_or_default(),
                },
            )
        })
        .await?;
    // Sao lưu khi chốt ca (V3): không chờ; dịch vụ gộp nhiều lần chốt gần nhau thành một bản.
    state
        .backups
        .request(pos_core::backup::BackupKind::ShiftClose);
    Ok(Json(s.into()))
}
