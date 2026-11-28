//! Báo cáo (spec 7.8): chỉ đọc, chạy trên kết nối đọc riêng ([`AppState::read`]) để không chặn
//! bán hàng. Khoảng ngày `from` / `to` (`YYYY-MM-DD`, gồm cả hai đầu) là ngày giờ máy chính;
//! không gửi thì là hôm nay. Trường giá vốn / lợi nhuận / giá trị vắng hẳn khỏi JSON khi thiếu
//! quyền.

use axum::Json;
use axum::extract::State;
use axum::response::Response;
use pos_core::reports::debts::{DebtQuery, Party, debt_report};
use pos_core::reports::movement::{MovementQuery, movement_report};
use pos_core::reports::overview::overview;
use pos_core::reports::products::{ProductGroup, ProductSort, ProductsQuery, products_report};
use pos_core::reports::sales::{SalesQuery, sales_report};
use pos_core::reports::shifts::{ShiftReportQuery, shift_report};
use pos_core::reports::xlsx::{debts_xlsx, movement_xlsx, products_xlsx, sales_xlsx, shifts_xlsx};
use pos_core::reports::{DateRange, Group, ReportClock, SalesFilter};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{
    DebtReportDto, MovementReportDto, OverviewDto, ProductsReportDto, SalesReportDto,
    ShiftReportDto, XlsxBytes,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiQuery, Auth};
use crate::routes::imports::{XLSX, xlsx_response};

fn range(from: Option<&str>, to: Option<&str>, clock: &ReportClock) -> Result<DateRange, ApiError> {
    Ok(DateRange::parse(from, to, clock)?)
}

fn filter(
    shift_id: Option<String>,
    cashier_id: Option<String>,
    device_id: Option<String>,
    category_id: Option<String>,
) -> SalesFilter {
    SalesFilter {
        shift_id,
        cashier_id,
        device_id,
        category_id,
    }
}

/// Tổng quan: doanh thu hôm nay / hôm qua / 30 ngày (`report.sales`, lợi nhuận theo
/// `report.profit`), hàng dưới mức tối thiểu và lô sắp hết hạn (`product.view`), ca đang mở
/// (`cash.view_all_shifts`: mọi quầy; `cash.shift`: quầy này). Ai đăng nhập cũng gọi được; phần
/// thiếu quyền vắng khỏi JSON.
#[utoipa::path(
    get,
    path = "/api/v1/reports/overview",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = OverviewDto),
        (status = 401, body = ErrorBody),
    )
)]
pub async fn overview_route(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<OverviewDto>, ApiError> {
    let clock = ReportClock::local_now();
    let o = state
        .read(move |conn| overview(conn, &actor, &clock))
        .await?;
    Ok(Json(o.into()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SalesReportQuery {
    /// Ngày bắt đầu (giờ máy chính), `YYYY-MM-DD`; mặc định hôm nay.
    pub from: Option<String>,
    /// Ngày kết thúc (gồm cả ngày này), `YYYY-MM-DD`; mặc định hôm nay. Tối đa 3 năm.
    pub to: Option<String>,
    /// `day` (mặc định, tối đa 186 ngày), `week` (bắt đầu thứ Hai) hoặc `month`.
    pub group: Option<String>,
    pub shift_id: Option<String>,
    pub cashier_id: Option<String>,
    pub device_id: Option<String>,
    /// Gồm cả danh mục con; khi lọc danh mục thì không có `payments`.
    pub category_id: Option<String>,
}

/// Báo cáo doanh thu theo kỳ, theo thu ngân, theo quầy; cần `report.sales`. `cogs` / `profit`
/// chỉ có khi có `report.profit`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/sales",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(SalesReportQuery),
    responses(
        (status = 200, body = SalesReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn sales(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<SalesReportQuery>,
) -> Result<Json<SalesReportDto>, ApiError> {
    let clock = ReportClock::local_now();
    let query = sales_query(q, &clock)?;
    let r = state
        .read(move |conn| sales_report(conn, &actor, &clock, &query))
        .await?;
    Ok(Json(r.into()))
}

fn sales_query(q: SalesReportQuery, clock: &ReportClock) -> Result<SalesQuery, ApiError> {
    Ok(SalesQuery {
        range: range(q.from.as_deref(), q.to.as_deref(), clock)?,
        group: q
            .group
            .as_deref()
            .map(Group::parse)
            .transpose()?
            .unwrap_or(Group::Day),
        filter: filter(q.shift_id, q.cashier_id, q.device_id, q.category_id),
    })
}

/// Tên file `{loai}_{from}_{to}.xlsx` (ASCII, T11).
fn file_name(kind: &str, r: &DateRange) -> String {
    format!(
        "{kind}_{}_{}.xlsx",
        r.from.format("%Y-%m-%d"),
        r.to.format("%Y-%m-%d")
    )
}

/// Báo cáo doanh thu ra Excel (sheet `TongHop`, `TheoKy`), cùng tham số và quyền với bản JSON;
/// thiếu `report.profit` thì không có cột giá vốn / lợi nhuận / tỉ suất. Tên file
/// `doanh-thu_{from}_{to}.xlsx`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/sales.xlsx",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(SalesReportQuery),
    responses(
        (status = 200, description = "File Excel", content_type = XLSX, body = XlsxBytes),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn sales_xlsx_route(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<SalesReportQuery>,
) -> Result<Response, ApiError> {
    let clock = ReportClock::local_now();
    let query = sales_query(q, &clock)?;
    let name = file_name("doanh-thu", &query.range);
    let bytes = state
        .read(move |conn| sales_xlsx(conn, &actor, &clock, &query))
        .await?;
    Ok(xlsx_response(bytes, &name))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProductsReportQuery {
    /// Ngày bắt đầu (giờ máy chính), `YYYY-MM-DD`; mặc định hôm nay.
    pub from: Option<String>,
    /// Ngày kết thúc (gồm cả ngày này), `YYYY-MM-DD`; mặc định hôm nay.
    pub to: Option<String>,
    /// `product` (mặc định) hoặc `category` (danh mục hiện tại của hàng).
    pub group: Option<String>,
    /// `revenue` (mặc định), `qty` hoặc `profit` (cần `report.profit`).
    pub sort: Option<String>,
    /// Theo hàng: tên / mã / mã vạch; theo danh mục: một phần tên danh mục. Không đổi `totals`.
    pub q: Option<String>,
    pub shift_id: Option<String>,
    pub cashier_id: Option<String>,
    pub device_id: Option<String>,
    pub category_id: Option<String>,
    /// Số dòng, mặc định 50, tối đa 500.
    pub limit: Option<i64>,
}

/// Hàng bán chạy theo hàng hoặc danh mục; cần `report.sales`. `cogs` / `profit` / `margin_bp`
/// chỉ có khi có `report.profit`; `sort=profit` thiếu quyền đó thì 403.
#[utoipa::path(
    get,
    path = "/api/v1/reports/products",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ProductsReportQuery),
    responses(
        (status = 200, body = ProductsReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn products(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ProductsReportQuery>,
) -> Result<Json<ProductsReportDto>, ApiError> {
    let clock = ReportClock::local_now();
    let query = products_query(q, &clock)?;
    let range = query.range;
    let r = state
        .read(move |conn| products_report(conn, &actor, &clock, &query))
        .await?;
    Ok(Json(ProductsReportDto::new(range, r)))
}

fn products_query(q: ProductsReportQuery, clock: &ReportClock) -> Result<ProductsQuery, ApiError> {
    Ok(ProductsQuery {
        range: range(q.from.as_deref(), q.to.as_deref(), clock)?,
        filter: filter(q.shift_id, q.cashier_id, q.device_id, q.category_id),
        group: q
            .group
            .as_deref()
            .map(ProductGroup::parse)
            .transpose()?
            .unwrap_or(ProductGroup::Product),
        sort: q
            .sort
            .as_deref()
            .map(ProductSort::parse)
            .transpose()?
            .unwrap_or(ProductSort::Revenue),
        q: q.q,
        // `0` (tất cả) chỉ dành cho Excel: qua JSON coi như mặc định.
        limit: match q.limit {
            Some(n) if n > 0 => n,
            _ => -1,
        },
    })
}

/// Hàng bán chạy ra Excel (sheet `HangBanChay`, **mọi** dòng: `limit` bị bỏ qua), cùng tham số
/// và quyền với bản JSON. Tên file `hang-ban-chay_{from}_{to}.xlsx`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/products.xlsx",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ProductsReportQuery),
    responses(
        (status = 200, description = "File Excel", content_type = XLSX, body = XlsxBytes),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn products_xlsx_route(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ProductsReportQuery>,
) -> Result<Response, ApiError> {
    let clock = ReportClock::local_now();
    let query = products_query(q, &clock)?;
    let name = file_name("hang-ban-chay", &query.range);
    let bytes = state
        .read(move |conn| products_xlsx(conn, &actor, &clock, &query))
        .await?;
    Ok(xlsx_response(bytes, &name))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MovementReportQuery {
    /// Ngày bắt đầu (giờ máy chính), `YYYY-MM-DD`; mặc định hôm nay.
    pub from: Option<String>,
    /// Ngày kết thúc (gồm cả ngày này), `YYYY-MM-DD`; mặc định hôm nay.
    pub to: Option<String>,
    /// Gồm cả danh mục con.
    pub category_id: Option<String>,
    /// Tên / mã hàng hoặc đúng mã vạch.
    pub q: Option<String>,
    /// Bỏ hàng không có số nào khác 0 (mặc định `true`).
    pub only_active: Option<bool>,
    /// `next_cursor` của trang trước.
    pub cursor: Option<String>,
    /// Số dòng mỗi trang, mặc định 50, tối đa 500.
    pub limit: Option<i64>,
}

/// Xuất – nhập – tồn theo kỳ (tồn đầu, nhập, trả NCC, bán, khách trả, kiểm kho, tồn cuối); cần
/// `product.view`. Giá trị (`value`, `cost_adjust`) chỉ có khi có `product.view_cost`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/stock-movement",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(MovementReportQuery),
    responses(
        (status = 200, body = MovementReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn stock_movement(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<MovementReportQuery>,
) -> Result<Json<MovementReportDto>, ApiError> {
    let clock = ReportClock::local_now();
    let query = movement_query(q, &clock)?;
    let range = query.range;
    let r = state
        .read(move |conn| movement_report(conn, &actor, &clock, &query))
        .await?;
    Ok(Json(MovementReportDto::new(range, r)))
}

fn movement_query(q: MovementReportQuery, clock: &ReportClock) -> Result<MovementQuery, ApiError> {
    Ok(MovementQuery {
        range: range(q.from.as_deref(), q.to.as_deref(), clock)?,
        category_id: q.category_id,
        q: q.q,
        only_active: q.only_active.unwrap_or(true),
        cursor: q.cursor,
        limit: match q.limit {
            Some(n) if n > 0 => n,
            _ => -1,
        },
    })
}

/// Xuất – nhập – tồn ra Excel: sheet `XuatNhapTon` (**mọi** hàng: `cursor` / `limit` bị bỏ
/// qua), `DuoiDinhMuc` và `HanDung` (toàn cửa hàng, tính tới lúc xuất). Cùng quyền với bản JSON;
/// thiếu `product.view_cost` thì không có cột giá trị. Tên file `xuat-nhap-ton_{from}_{to}.xlsx`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/stock-movement.xlsx",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(MovementReportQuery),
    responses(
        (status = 200, description = "File Excel", content_type = XLSX, body = XlsxBytes),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn stock_movement_xlsx(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<MovementReportQuery>,
) -> Result<Response, ApiError> {
    let clock = ReportClock::local_now();
    let query = movement_query(q, &clock)?;
    let name = file_name("xuat-nhap-ton", &query.range);
    let bytes = state
        .read(move |conn| movement_xlsx(conn, &actor, &clock, &query))
        .await?;
    Ok(xlsx_response(bytes, &name))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DebtReportQuery {
    /// `customer` (mặc định) hoặc `supplier`.
    pub party: Option<String>,
    /// Ngày bắt đầu (giờ máy chính), `YYYY-MM-DD`; mặc định hôm nay.
    pub from: Option<String>,
    /// Ngày kết thúc (gồm cả ngày này), `YYYY-MM-DD`; mặc định hôm nay.
    pub to: Option<String>,
    /// Một đoạn của tên / mã / điện thoại.
    pub q: Option<String>,
    /// Bỏ đối tác không có số nào khác 0 (mặc định `true`).
    pub only_nonzero: Option<bool>,
}

/// Công nợ khách hàng / NCC theo kỳ: đầu kỳ, phát sinh tăng / giảm, cuối kỳ. Cần
/// `partner.view`; công nợ NCC cần thêm `product.view_cost` (như lịch sử công nợ NCC).
#[utoipa::path(
    get,
    path = "/api/v1/reports/debts",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(DebtReportQuery),
    responses(
        (status = 200, body = DebtReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn debts(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<DebtReportQuery>,
) -> Result<Json<DebtReportDto>, ApiError> {
    let clock = ReportClock::local_now();
    let query = debt_query(q, &clock)?;
    let r = state
        .read(move |conn| debt_report(conn, &actor, &clock, &query))
        .await?;
    Ok(Json(r.into()))
}

fn debt_query(q: DebtReportQuery, clock: &ReportClock) -> Result<DebtQuery, ApiError> {
    Ok(DebtQuery {
        party: q
            .party
            .as_deref()
            .map(Party::parse)
            .transpose()?
            .unwrap_or(Party::Customer),
        range: range(q.from.as_deref(), q.to.as_deref(), clock)?,
        q: q.q,
        only_nonzero: q.only_nonzero.unwrap_or(true),
    })
}

/// Công nợ ra Excel (sheet `CongNoKhach` / `CongNoNCC`), cùng tham số và quyền với bản JSON.
/// Tên file `cong-no-khach_{from}_{to}.xlsx` / `cong-no-ncc_{from}_{to}.xlsx`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/debts.xlsx",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(DebtReportQuery),
    responses(
        (status = 200, description = "File Excel", content_type = XLSX, body = XlsxBytes),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn debts_xlsx_route(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<DebtReportQuery>,
) -> Result<Response, ApiError> {
    let clock = ReportClock::local_now();
    let query = debt_query(q, &clock)?;
    let name = file_name(
        match query.party {
            Party::Customer => "cong-no-khach",
            Party::Supplier => "cong-no-ncc",
        },
        &query.range,
    );
    let bytes = state
        .read(move |conn| debts_xlsx(conn, &actor, &clock, &query))
        .await?;
    Ok(xlsx_response(bytes, &name))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ShiftReportParams {
    /// Ngày **mở** ca từ (giờ máy chính), `YYYY-MM-DD`; mặc định hôm nay.
    pub from: Option<String>,
    /// Ngày mở ca đến (gồm cả ngày này), `YYYY-MM-DD`; mặc định hôm nay.
    pub to: Option<String>,
    pub device_id: Option<String>,
}

/// Báo cáo ca: ca mở trong khoảng, mới mở trước, kèm doanh thu và tiền mặt phải có / đếm được /
/// chênh lệch; cần `cash.view_all_shifts`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/shifts",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ShiftReportParams),
    responses(
        (status = 200, body = ShiftReportDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn shifts(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ShiftReportParams>,
) -> Result<Json<ShiftReportDto>, ApiError> {
    let clock = ReportClock::local_now();
    let query = shift_query(q, &clock)?;
    let range = query.range;
    let rows = state
        .read(move |conn| shift_report(conn, &actor, &clock, &query))
        .await?;
    Ok(Json(ShiftReportDto::new(range, rows)))
}

fn shift_query(q: ShiftReportParams, clock: &ReportClock) -> Result<ShiftReportQuery, ApiError> {
    Ok(ShiftReportQuery {
        range: range(q.from.as_deref(), q.to.as_deref(), clock)?,
        device_id: q.device_id,
    })
}

/// Báo cáo ca ra Excel (sheet `CaLamViec`), cùng tham số và quyền với bản JSON. Tên file
/// `ca-lam-viec_{from}_{to}.xlsx`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/shifts.xlsx",
    tag = "reports",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(ShiftReportParams),
    responses(
        (status = 200, description = "File Excel", content_type = XLSX, body = XlsxBytes),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn shifts_xlsx_route(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiQuery(q): ApiQuery<ShiftReportParams>,
) -> Result<Response, ApiError> {
    let clock = ReportClock::local_now();
    let query = shift_query(q, &clock)?;
    let name = file_name("ca-lam-viec", &query.range);
    let bytes = state
        .read(move |conn| shifts_xlsx(conn, &actor, &clock, &query))
        .await?;
    Ok(xlsx_response(bytes, &name))
}
