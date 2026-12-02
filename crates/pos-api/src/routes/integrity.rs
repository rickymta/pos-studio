//! Kiểm tra toàn vẹn (spec 11.1, V6): chạy trên kết nối đọc riêng ([`AppState::read`]) nên không
//! chặn quầy; "Dựng lại số dư từ sổ" ghi qua kết nối chính (có `change_log`, sự kiện, audit).
//! Cần `system.backup`.

use axum::Json;
use axum::extract::State;
use pos_core::integrity;
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{IntegrityReportDto, RepairReportDto};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiQuery, Auth};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct IntegrityQuery {
    /// `true` (mặc định): `PRAGMA quick_check`, nhanh; `false`: `PRAGMA integrity_check` đầy đủ
    /// (có thể mất vài chục giây với dữ liệu nhiều năm).
    pub quick: Option<bool>,
}

/// Kiểm tra toàn vẹn: SQLite, khoá ngoại, số dư kho với sổ kho, công nợ khách / NCC với sổ, chỉ
/// mục tìm hàng, số chứng từ. Giá trị kho chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/integrity",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(IntegrityQuery),
    responses(
        (status = 200, body = IntegrityReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn check(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<IntegrityQuery>,
) -> Result<Json<IntegrityReportDto>, ApiError> {
    let quick = q.quick.unwrap_or(true);
    let report = state
        .read(move |conn| integrity::check(conn, &actor, quick))
        .await?;
    Ok(Json(report.into()))
}

/// Dựng lại số dư từ sổ: tồn kho theo sổ kho, công nợ theo sổ công nợ, chỉ mục tìm hàng, nâng
/// dãy số chứng từ đang tụt. Không lệch gì thì không ghi gì. Lỗi SQLite / khoá ngoại không tự sửa
/// (cần khôi phục bản sao lưu).
#[utoipa::path(
    post,
    path = "/api/v1/integrity/repair",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = RepairReportDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn repair(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<RepairReportDto>, ApiError> {
    let report = state.db(move |db| integrity::repair(db, &actor)).await?;
    Ok(Json(report.into()))
}
