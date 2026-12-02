use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::purchasing::supplier_debt::{self, SupplierPayment};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CashEntryDto, DebtPage, SupplierPaymentRequest};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DebtQuery {
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

/// Trả nợ NCC: ghi phiếu chi và bút toán công nợ. Cần quyền `partner.debt`. Được phép trả vượt
/// nợ (số dư âm: NCC nợ lại cửa hàng).
///
/// Idempotent theo `id` client: gặp `id` đã có thì trả 200 với phiếu cũ (`replayed: true`) mà
/// không kiểm tra hay ghi gì.
#[utoipa::path(
    post,
    path = "/api/v1/suppliers/{id}/payments",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID nhà cung cấp")),
    request_body = SupplierPaymentRequest,
    responses(
        (status = 201, body = CashEntryDto),
        (status = 200, description = "Gửi lại `id` đã có: phiếu cũ, `replayed: true`", body = CashEntryDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn pay(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<SupplierPaymentRequest>,
) -> Result<(StatusCode, Json<CashEntryDto>), ApiError> {
    let entry = state
        .db(move |db| {
            supplier_debt::pay(
                db,
                &actor,
                &id,
                SupplierPayment {
                    id: req.id,
                    amount: req.amount,
                    method: req.method.into(),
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

/// Lịch sử công nợ NCC, mới nhất trước, kèm số dư sau mỗi bút toán. Cần quyền `partner.view` và
/// `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/suppliers/{id}/debt",
    tag = "inventory",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID nhà cung cấp"), DebtQuery),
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
            supplier_debt::history(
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
