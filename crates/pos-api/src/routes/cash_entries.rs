//! Sổ quỹ và phiếu thu / chi lập tay.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use pos_core::cash::book::{self, CashQuery, Fund};
use pos_core::cash::{self, CashKind, ManualCashEntry, PayMethod};
use pos_core::catalog::DEFAULT_PAGE_LIMIT;
use pos_core::error::CoreError;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{CashBookDto, CashEntryDto, ManualCashEntryRequest, PayMethodDto};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CashBookQuery {
    /// Ngày phiếu từ (giờ máy), `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Ngày phiếu đến (giờ máy), `YYYY-MM-DD`.
    pub to: Option<String>,
    /// `all` (mặc định), `store` (quỹ cửa hàng) hoặc `shift` (một ca, cần `shift_id`).
    pub fund: Option<String>,
    /// ID ca khi `fund=shift`.
    pub shift_id: Option<String>,
    /// `receipt` hoặc `payment`.
    pub kind: Option<String>,
    pub method: Option<PayMethodDto>,
    pub category: Option<String>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 200.
    pub limit: Option<i64>,
}

fn parse_kind(field: &str, v: &str) -> Result<CashKind, CoreError> {
    CashKind::parse(v).ok_or_else(|| CoreError::validation(field, "phải là receipt hoặc payment"))
}

fn parse_fund(fund: Option<&str>, shift_id: Option<String>) -> Result<Fund, CoreError> {
    match (fund, shift_id) {
        (None | Some("all"), None) => Ok(Fund::All),
        (Some("store"), None) => Ok(Fund::Store),
        (None | Some("shift"), Some(id)) => Ok(Fund::Shift(id)),
        (Some("shift"), None) => Err(CoreError::validation("shift_id", "không được để trống")),
        (Some("all" | "store"), Some(_)) => {
            Err(CoreError::validation("shift_id", "chỉ dùng khi fund=shift"))
        }
        (Some(_), _) => Err(CoreError::validation(
            "fund",
            "phải là all, store hoặc shift",
        )),
    }
}

/// Sổ quỹ: phiếu thu / chi theo bộ lọc (mới nhất trước), tổng thu chi trên cả bộ lọc và số dư
/// tiền mặt của quỹ cửa hàng. Cần `cash.view_all_shifts`; sổ của một ca thuộc két này chỉ cần
/// `cash.shift`.
#[utoipa::path(
    get,
    path = "/api/v1/cash-entries",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(CashBookQuery),
    responses(
        (status = 200, body = CashBookDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<CashBookQuery>,
) -> Result<Json<CashBookDto>, ApiError> {
    let fund = parse_fund(q.fund.as_deref(), q.shift_id)?;
    let kind = q
        .kind
        .as_deref()
        .map(|k| parse_kind("kind", k))
        .transpose()?;
    let b = state
        .db(move |db| {
            book::book(
                db,
                &actor,
                CashQuery {
                    from: q.from,
                    to: q.to,
                    fund,
                    kind,
                    method: q.method.map(PayMethod::from),
                    category: q.category,
                    cursor: q.cursor,
                    limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                },
            )
        })
        .await?;
    Ok(Json(b.into()))
}

/// Lập phiếu thu / chi tay (`other_receipt` / `other_payment`); cần quyền `cash.entry`.
/// `source: shift` mà két chưa mở ca thì lỗi field `source`. Phiếu tay không huỷ được.
///
/// Idempotent theo `id` client: gặp `id` đã có thì trả 200 với phiếu cũ (`replayed: true`) mà
/// không kiểm tra hay ghi gì.
#[utoipa::path(
    post,
    path = "/api/v1/cash-entries",
    tag = "cash",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = ManualCashEntryRequest,
    responses(
        (status = 201, body = CashEntryDto),
        (status = 200, description = "Gửi lại `id` đã có: phiếu cũ, `replayed: true`", body = CashEntryDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<ManualCashEntryRequest>,
) -> Result<(StatusCode, Json<CashEntryDto>), ApiError> {
    let kind = parse_kind("kind", &req.kind)?;
    let e = state
        .db(move |db| {
            cash::create_manual(
                db,
                &actor,
                ManualCashEntry {
                    id: req.id,
                    kind,
                    method: req.method.into(),
                    amount: req.amount,
                    source: req.source.into(),
                    partner_type: req.partner_type,
                    partner_id: req.partner_id,
                    note: req.note,
                },
            )
        })
        .await?;
    let status = if e.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(e.into())))
}
