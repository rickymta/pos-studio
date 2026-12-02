//! API HTTP (axum) của POS Studio: bọc `pos-core`, sinh hợp đồng OpenAPI.

pub mod backup_worker;
pub mod discovery;
pub mod dto;
pub mod error;
pub mod extract;
pub mod guard;
pub mod http_lite;
pub mod hub;
pub mod pairing_qr;
pub mod promote;
pub mod proof;
pub mod replica;
pub mod restore;
pub mod routes;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, HeaderValue, Method, header};
use axum::routing::{get, patch, post, put};
use pos_core::auth::devices;
use pos_core::db::{Connection, Db, ReadDb};
use pos_core::error::CoreError;
use tokio::sync::oneshot;
use tower_http::cors::{AllowOrigin, CorsLayer};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::backup_worker::BackupService;
pub use crate::backup_worker::SafetyConfig;
use crate::error::ApiError;
pub use crate::guard::{GuardMode, ServeError};
use crate::hub::{EventHub, HubConfig};

/// Phiên bản giao thức API; client gửi qua header `X-Pos-Api-Version`.
pub const API_VERSION: &str = "1";

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Trạng thái phục vụ của server (ngoài `closing`): mở, đang bảo trì (khôi phục, V5) hoặc đã
/// bị máy chính mới thay (V12, [`guard`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateState {
    Open,
    /// Request mới nhận 503 `SERVER_MAINTENANCE`.
    Maintenance,
    /// Request mới nhận 503 `MAIN_SUPERSEDED`.
    Superseded,
}

/// Cổng của [`AppState::db`] / [`AppState::read`] (`AtomicU8`).
#[derive(Debug, Default)]
pub struct ServerGate(AtomicU8);

impl ServerGate {
    const OPEN: u8 = 0;
    const MAINTENANCE: u8 = 1;
    const SUPERSEDED: u8 = 2;

    pub fn state(&self) -> GateState {
        match self.0.load(Ordering::SeqCst) {
            Self::MAINTENANCE => GateState::Maintenance,
            Self::SUPERSEDED => GateState::Superseded,
            _ => GateState::Open,
        }
    }

    pub fn set(&self, state: GateState) {
        let v = match state {
            GateState::Open => Self::OPEN,
            GateState::Maintenance => Self::MAINTENANCE,
            GateState::Superseded => Self::SUPERSEDED,
        };
        self.0.store(v, Ordering::SeqCst);
    }

    /// `Open` → `Maintenance`; `false` khi cổng không mở (đang khôi phục khác / bị thay).
    pub fn begin_maintenance(&self) -> bool {
        self.0
            .compare_exchange(
                Self::OPEN,
                Self::MAINTENANCE,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_ok()
    }

    /// `Maintenance` → `Open` (không mở lại nếu trong lúc đó máy đã bị thay).
    pub fn end_maintenance(&self) {
        let _ = self.0.compare_exchange(
            Self::MAINTENANCE,
            Self::OPEN,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    /// Lỗi 503 cho request mới, `None` khi cổng mở.
    pub fn error(&self) -> Option<ApiError> {
        match self.state() {
            GateState::Open => None,
            GateState::Maintenance => Some(ApiError::maintenance()),
            GateState::Superseded => Some(ApiError::superseded()),
        }
    }
}

/// Cờ tắt + cổng, mang vào luồng chặn để kiểm lại sau khi lấy khoá.
struct Guards {
    closing: Arc<AtomicBool>,
    gate: Arc<ServerGate>,
}

impl Guards {
    /// Request chờ khoá trong lúc server bắt đầu tắt (hoặc bắt đầu bảo trì) không chạm DB nữa.
    fn blocked_after_lock(&self, closed: bool, gated: bool) -> Option<ApiError> {
        if closed || self.closing.load(Ordering::SeqCst) {
            return Some(ApiError::shutting_down());
        }
        if gated { self.gate.error() } else { None }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Db>>,
    pub data_dir: PathBuf,
    /// Bật khi server đang tắt: request mới vào [`AppState::db`] nhận 503 `SERVER_SHUTTING_DOWN`.
    pub closing: Arc<AtomicBool>,
    /// Hub sự kiện WebSocket.
    pub hub: Arc<EventHub>,
    /// Cổng server đang lắng nghe (`None` khi router chạy không qua [`serve`], vd. test).
    pub port: Option<u16>,
    /// Bí mật ngẫu nhiên của tiến trình: khoá giả của `POST /devices/prove` khi thiết bị không có.
    pub proof_secret: Arc<str>,
    /// Origin CORS thêm ngoài danh sách cố định (chỉ `pos-server --dev-cors-origin`, A21).
    pub dev_cors_origins: Vec<String>,
    /// Kết nối chỉ đọc riêng cho báo cáo (T10), khoá riêng với [`AppState::db`]. `None` (DB
    /// trong bộ nhớ của test) thì [`AppState::read`] dùng kết nối chính.
    pub reader: Option<Arc<Mutex<ReadDb>>>,
    /// File CSDL (`<data_dir>/pos.db`); `None` với CSDL trong bộ nhớ của test.
    pub db_path: Option<PathBuf>,
    /// Dịch vụ sao lưu (một lần một bản, lịch hằng ngày, khi chốt ca).
    pub backups: Arc<BackupService>,
    /// Cổng bảo trì / bị thay ([`ServerGate`]).
    pub gate: Arc<ServerGate>,
    /// Các luồng bản sao tới máy dự phòng đang mở.
    pub replica: Arc<replica::ReplicaHub>,
    /// Lỗi giả / điểm dừng của khôi phục (chỉ test đặt).
    #[doc(hidden)]
    pub restore_faults: restore::RestoreFaults,
    /// Nguồn dò máy chính khác ([`GuardMode`], từ `SafetyConfig::guard`): khôi phục lúc thiết lập
    /// dùng để từ chối khi máy chính cũ của cửa hàng còn chạy.
    pub guard_mode: GuardMode,
    /// Thời gian chờ một lần dò.
    pub guard_timeout: std::time::Duration,
}

impl AppState {
    pub fn new(db: Db, data_dir: PathBuf) -> AppState {
        AppState::with_hub(db, data_dir, HubConfig::default())
    }

    /// Như [`AppState::new`] với thông số hub cho trước (test rút ngắn heartbeat, ...).
    pub fn with_hub(db: Db, data_dir: PathBuf, hub: HubConfig) -> AppState {
        let db = Arc::new(Mutex::new(db));
        let backups = Arc::new(BackupService::new(
            Arc::clone(&db),
            data_dir.clone(),
            None,
            &SafetyConfig::default(),
        ));
        AppState {
            db,
            data_dir,
            closing: Arc::new(AtomicBool::new(false)),
            hub: Arc::new(EventHub::with_config(hub)),
            port: None,
            proof_secret: pos_core::auth::token::new_token().into(),
            dev_cors_origins: Vec::new(),
            reader: None,
            db_path: None,
            backups,
            gate: Arc::new(ServerGate::default()),
            replica: Arc::new(replica::ReplicaHub::default()),
            restore_faults: restore::RestoreFaults::default(),
            guard_mode: GuardMode::Off,
            guard_timeout: SafetyConfig::default().guard_timeout,
        }
    }

    /// Lỗi cho request mới: server đang tắt → `SERVER_SHUTTING_DOWN`, cổng đóng → 503 của cổng.
    fn blocked(&self, gated: bool) -> Option<ApiError> {
        self.guards().blocked_after_lock(false, gated)
    }

    /// Gắn kết nối đọc riêng cho báo cáo ([`AppState::read`]).
    pub fn with_reader(mut self, reader: ReadDb) -> AppState {
        self.reader = Some(Arc::new(Mutex::new(reader)));
        self
    }

    /// Chạy `f` (chỉ đọc) trên luồng chặn. Có [`AppState::reader`] thì khoá kết nối đọc, **không**
    /// đụng khoá ghi của [`AppState::db`] (quầy vẫn bán được trong lúc báo cáo nặng chạy); không
    /// có thì khoá `db` và chạy trên kết nối chính. Server đang tắt / cổng đóng thì 503 như
    /// [`AppState::db`]. Không lấy sự kiện (không ghi gì).
    pub async fn read<T, F>(&self, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, CoreError> + Send + 'static,
    {
        if let Some(e) = self.blocked(true) {
            return Err(e);
        }
        let this = self.guards();
        let joined = match &self.reader {
            Some(reader) => {
                let reader = Arc::clone(reader);
                tokio::task::spawn_blocking(move || {
                    let guard = reader.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(e) = this.blocked_after_lock(guard.is_closed(), true) {
                        return Err(e);
                    }
                    Ok(f(guard.conn()))
                })
                .await
            }
            None => {
                let db = Arc::clone(&self.db);
                tokio::task::spawn_blocking(move || {
                    let guard = db.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(e) = this.blocked_after_lock(guard.is_closed(), true) {
                        return Err(e);
                    }
                    Ok(f(guard.conn()))
                })
                .await
            }
        };
        match joined {
            Ok(Ok(result)) => result.map_err(ApiError::from),
            Ok(Err(e)) => Err(e),
            Err(e) => Err(ApiError::internal(&e.to_string())),
        }
    }

    fn guards(&self) -> Guards {
        Guards {
            closing: Arc::clone(&self.closing),
            gate: Arc::clone(&self.gate),
        }
    }

    /// Chạy `f` trên luồng chặn với quyền độc quyền trên DB (SQLite đồng bộ).
    /// Server đang tắt (hoặc DB đã đóng) thì trả 503 `SERVER_SHUTTING_DOWN`; cổng đóng thì 503
    /// `SERVER_MAINTENANCE` / `MAIN_SUPERSEDED` ([`ServerGate`]); không gọi `f`.
    /// Sự kiện miền của các lần ghi trong `f` (hộp thư của `Db`) được lấy ngay trong lúc giữ
    /// khoá rồi phát lên hub sau khi nhả khoá, kể cả khi `f` lỗi sau một lần ghi đã commit.
    pub async fn db<T, F>(&self, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Db) -> Result<T, CoreError> + Send + 'static,
    {
        self.run_db(true, f).await
    }

    /// Như [`AppState::db`] nhưng bỏ qua cổng (chỉ `GET /health`: luôn trả lời khi tiến trình
    /// còn chạy, kể cả lúc bảo trì / bị thay).
    pub(crate) async fn db_ungated<T, F>(&self, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Db) -> Result<T, CoreError> + Send + 'static,
    {
        self.run_db(false, f).await
    }

    async fn run_db<T, F>(&self, gated: bool, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Db) -> Result<T, CoreError> + Send + 'static,
    {
        if let Some(e) = self.blocked(gated) {
            return Err(e);
        }
        let db = Arc::clone(&self.db);
        let this = self.guards();
        let joined = tokio::task::spawn_blocking(move || {
            // Mutex bị nhiễm độc chỉ khi một lần ghi đã panic; transaction đã rollback nên dùng tiếp được.
            let mut guard = db.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = this.blocked_after_lock(guard.is_closed(), gated) {
                return Err(e);
            }
            let result = f(&mut guard);
            let events = guard.take_events();
            let overflowed = guard.take_overflowed();
            Ok((result, events, overflowed))
        })
        .await;
        match joined {
            Ok(Ok((result, events, overflowed))) => {
                self.hub.publish(events, overflowed);
                result.map_err(ApiError::from)
            }
            Ok(Err(e)) => Err(e),
            Err(e) => Err(ApiError::internal(&e.to_string())),
        }
    }
}

/// Chạy việc nặng CPU (argon2) trên luồng chặn **không** lấy khoá DB, để các request khác
/// vẫn dùng được DB trong lúc đó.
pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))
}

/// Pha kiểm tra mật khẩu / PIN của đăng nhập, tách riêng để test gọi được.
#[doc(hidden)]
pub mod auth_flow {
    use pos_core::auth::session::{Credential, LoginChallenge, login_verify};

    use crate::error::ApiError;

    /// Chạy argon2 (`login_verify`) trên luồng chặn, không giữ khoá DB.
    pub async fn verify(ch: LoginChallenge, cred: Credential) -> Result<bool, ApiError> {
        crate::blocking(move || login_verify(&ch, &cred)).await
    }
}

/// Mili-giây Unix hiện tại.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct SecuritySchemes;

impl Modify for SecuritySchemes {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "api_version",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "X-Pos-Api-Version",
                "Phiên bản API của client, hiện là \"1\".",
            ))),
        );
        components.add_security_scheme(
            "device",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "X-Device-Token",
                "Token thiết bị nhận được khi thiết lập hoặc ghép nối.",
            ))),
        );
        components.add_security_scheme(
            "session",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}

/// Phản hồi lỗi chung thêm vào mọi operation (V19), để hợp đồng đủ mà không phải khai báo tay
/// ở hơn 100 route: có bảo mật thiết bị / phiên → 401; có header phiên bản → 409; mọi
/// operation trừ `GET /health` → 503; đăng nhập → 429 kèm header `Retry-After`. Phản hồi đã
/// khai báo ở route giữ nguyên mô tả (chỉ điền khi mô tả rỗng).
struct CommonResponses;

const HEALTH_PATH: &str = "/api/v1/health";
const LOGIN_PATH: &str = "/api/v1/auth/login";

impl CommonResponses {
    /// Tên các lược đồ bảo mật của operation (`device`, `session`, `api_version`).
    fn schemes(op: &utoipa::openapi::path::Operation) -> Vec<String> {
        let Some(reqs) = &op.security else {
            return Vec::new();
        };
        reqs.iter()
            .filter_map(|r| serde_json::to_value(r).ok())
            .filter_map(|v| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()))
            .flatten()
            .collect()
    }

    fn error_response(description: &str) -> utoipa::openapi::Response {
        use utoipa::openapi::{ContentBuilder, Ref, ResponseBuilder};
        ResponseBuilder::new()
            .description(description)
            .content(
                "application/json",
                ContentBuilder::new()
                    .schema(Some(Ref::from_schema_name("ErrorBody")))
                    .build(),
            )
            .build()
    }

    /// Thêm phản hồi `code` nếu chưa có; đã có mà mô tả rỗng thì điền mô tả.
    fn ensure(op: &mut utoipa::openapi::path::Operation, code: &str, description: &str) {
        use utoipa::openapi::RefOr;
        match op.responses.responses.get_mut(code) {
            None => {
                op.responses.responses.insert(
                    code.to_string(),
                    RefOr::T(Self::error_response(description)),
                );
            }
            Some(RefOr::T(r)) if r.description.trim().is_empty() => {
                r.description = description.to_string();
            }
            Some(_) => {}
        }
    }
}

impl Modify for CommonResponses {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::RefOr;
        use utoipa::openapi::{Object, Type};
        for (path, item) in openapi.paths.paths.iter_mut() {
            let ops = [
                &mut item.get,
                &mut item.put,
                &mut item.post,
                &mut item.delete,
                &mut item.options,
                &mut item.head,
                &mut item.patch,
                &mut item.trace,
            ];
            for op in ops.into_iter().flatten() {
                let schemes = Self::schemes(op);
                if schemes.iter().any(|s| s == "device" || s == "session") {
                    Self::ensure(
                        op,
                        "401",
                        "UNAUTHENTICATED (thiếu / sai phiên), DEVICE_UNKNOWN (token thiết bị không                          khớp thiết bị nào: ghép nối lại), DEVICE_REVOKED",
                    );
                }
                if schemes.iter().any(|s| s == "api_version") {
                    Self::ensure(
                        op,
                        "409",
                        "API_VERSION_MISMATCH (header X-Pos-Api-Version thiếu / sai) hoặc xung                          đột nghiệp vụ của route",
                    );
                }
                if path != HEALTH_PATH {
                    Self::ensure(
                        op,
                        "503",
                        "SERVER_SHUTTING_DOWN (máy chính đang tắt), SERVER_MAINTENANCE (đang khôi phục), MAIN_SUPERSEDED (máy này không còn là máy chính)",
                    );
                }
                if path == LOGIN_PATH {
                    Self::ensure(op, "429", "LOGIN_LOCKED; có header Retry-After");
                    if let Some(RefOr::T(r)) = op.responses.responses.get_mut("429") {
                        r.headers
                            .entry("Retry-After".to_string())
                            .or_insert_with(|| {
                                let mut h = utoipa::openapi::header::Header::new(
                                    Object::with_type(Type::Integer),
                                );
                                h.description = Some(
                                    "Số giây phải chờ trước khi thử đăng nhập lại".to_string(),
                                );
                                h
                            });
                    }
                }
            }
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "POS Studio API",
        version = "1",
        description = "API của máy chính POS Studio. Mọi request (trừ /health) phải gửi header X-Pos-Api-Version: 1 (sai thì 409 API_VERSION_MISMATCH); nên gửi kèm X-Pos-App-Version (bản ứng dụng client). Khi máy chính đang tắt, mọi route có thể trả 503 SERVER_SHUTTING_DOWN. Token thiết bị không khớp thiết bị nào (đã ghép lại sang máy khác, DB máy chính đã thay) thì 401 DEVICE_UNKNOWN: client bỏ token và ghép nối lại."
    ),
    paths(
        routes::health::health,
        routes::setup::setup,
        routes::auth::login,
        routes::auth::logout,
        routes::auth::me,
        routes::backups::overview,
        routes::backups::update_settings,
        routes::backups::create,
        routes::backups::restore,
        routes::setup::restore,
        routes::integrity::check,
        routes::integrity::repair,
        routes::replica::status,
        routes::replica::designate,
        routes::replica::undesignate,
        routes::replica::stream,
        routes::devices::create_pairing_code,
        routes::devices::cancel_pairing,
        routes::devices::pair,
        routes::devices::prove,
        routes::devices::list,
        routes::devices::rename,
        routes::devices::revoke,
        routes::events::events,
        routes::users::list,
        routes::users::create,
        routes::users::update,
        routes::users::set_password,
        routes::users::set_pin,
        routes::roles::list,
        routes::roles::create,
        routes::roles::update,
        routes::roles::delete,
        routes::roles::permissions,
        routes::store::get,
        routes::store::update,
        routes::store::upload_logo,
        routes::store::delete_logo,
        routes::industries::list,
        routes::industries::create,
        routes::industries::update,
        routes::industries::delete,
        routes::categories::list,
        routes::categories::create,
        routes::categories::update,
        routes::categories::delete,
        routes::suppliers::list,
        routes::suppliers::get,
        routes::suppliers::create,
        routes::suppliers::update,
        routes::suppliers::delete,
        routes::customers::list,
        routes::customers::get,
        routes::customers::create,
        routes::customers::update,
        routes::customers::delete,
        routes::customers::collect,
        routes::customers::history,
        routes::products::list,
        routes::products::create,
        routes::products::get,
        routes::products::update,
        routes::products::delete,
        routes::products::barcode,
        routes::products::next_internal_barcode,
        routes::products::assign_internal_barcodes,
        routes::labels::items,
        routes::images::upload,
        routes::images::delete,
        routes::images::reorder,
        routes::images::get,
        routes::stock::list,
        routes::stock::lots,
        routes::stock::ledger_page,
        routes::stock::expiring,
        routes::stock::verify,
        routes::stock::get_settings,
        routes::stock::put_settings,
        routes::sales::get_settings,
        routes::sales::put_settings,
        routes::sales::get_printer,
        routes::sales::put_printer,
        routes::sales::lookup,
        routes::sales::vietqr,
        routes::invoices::create,
        routes::invoices::list,
        routes::invoices::get,
        routes::invoices::receipt,
        routes::invoices::cancel,
        routes::sale_returns::list,
        routes::sale_returns::create,
        routes::sale_returns::get,
        routes::sale_returns::cancel,
        routes::purchases::list,
        routes::purchases::create,
        routes::purchases::get,
        routes::purchases::update,
        routes::purchases::add_line,
        routes::purchases::scan,
        routes::purchases::update_line,
        routes::purchases::remove_line,
        routes::purchases::complete,
        routes::purchases::cancel,
        routes::purchase_returns::list,
        routes::purchase_returns::create,
        routes::purchase_returns::get,
        routes::purchase_returns::cancel,
        routes::stocktakes::list,
        routes::stocktakes::create,
        routes::stocktakes::get,
        routes::stocktakes::scan,
        routes::stocktakes::set_count,
        routes::stocktakes::remove_line,
        routes::stocktakes::balance,
        routes::stocktakes::cancel,
        routes::supplier_debt::pay,
        routes::supplier_debt::history,
        routes::shifts::current,
        routes::shifts::list,
        routes::shifts::open,
        routes::shifts::get,
        routes::shifts::close,
        routes::shifts::summary,
        routes::reports::overview_route,
        routes::reports::sales,
        routes::reports::products,
        routes::reports::stock_movement,
        routes::reports::debts,
        routes::reports::shifts,
        routes::reports::sales_xlsx_route,
        routes::reports::products_xlsx_route,
        routes::reports::stock_movement_xlsx,
        routes::reports::debts_xlsx_route,
        routes::reports::shifts_xlsx_route,
        routes::cash_entries::list,
        routes::cash_entries::create,
        routes::imports::template,
        routes::imports::preview,
        routes::imports::commit,
        routes::imports::sample_file,
        routes::imports::load_sample,
        routes::imports::export_products,
    ),
    components(schemas(
        error::ErrorBody,
        dto::HealthResponse,
        dto::HealthStatusDto,
        dto::SetupRequest,
        dto::SetupResponse,
        dto::LoginRequest,
        dto::LoginResponse,
        dto::MeResponse,
        dto::DeviceKindDto,
        dto::DeviceSummaryDto,
        dto::DeviceDto,
        dto::PairingCodeRequest,
        dto::PairingCodeDto,
        dto::PairRequest,
        dto::PairResponse,
        dto::DeviceProofRequest,
        dto::DeviceProofResponse,
        dto::RenameDeviceRequest,
        dto::EventKindDto,
        dto::EventDto,
        dto::WsHelloTypeDto,
        dto::WsHelloDto,
        dto::WsReadyDto,
        dto::WsErrorDto,
        dto::UserDto,
        dto::CreateUserRequest,
        dto::UpdateUserRequest,
        dto::SetPasswordRequest,
        dto::SetPinRequest,
        dto::PermissionGrantDto,
        dto::RoleDto,
        dto::CreateRoleRequest,
        dto::UpdateRoleRequest,
        dto::PermissionInfoDto,
        dto::StoreInfoDto,
        dto::UpdateStoreRequest,
        dto::IndustryDto,
        dto::CreateIndustryRequest,
        dto::UpdateIndustryRequest,
        dto::CategoryDto,
        dto::CreateCategoryRequest,
        dto::UpdateCategoryRequest,
        dto::SupplierDto,
        dto::SupplierPage,
        dto::CreateSupplierRequest,
        dto::UpdateSupplierRequest,
        dto::CustomerDto,
        dto::CustomerPage,
        dto::CreateCustomerRequest,
        dto::UpdateCustomerRequest,
        dto::CustomerPaymentRequest,
        dto::ProductUnitDto,
        dto::ProductImageDto,
        dto::ProductDto,
        dto::ProductListItemDto,
        dto::ProductPage,
        dto::BarcodeHitDto,
        dto::InternalBarcodeDto,
        dto::UnitIdsRequest,
        dto::AssignedBarcodeDto,
        dto::SkippedUnitDto,
        dto::AssignInternalDto,
        dto::LabelItemDto,
        dto::ProductUnitRequest,
        dto::ProductRequest,
        dto::UploadImageRequest,
        dto::ImageBytes,
        routes::images::SizeParam,
        dto::ReorderImagesRequest,
        dto::UnitFactorDto,
        dto::StockRowDto,
        dto::StockPage,
        dto::LotStatusDto,
        dto::LotStockDto,
        dto::LedgerEntryDto,
        dto::LedgerPage,
        dto::ExpiringLotDto,
        dto::BalanceMismatchDto,
        dto::InventorySettingsDto,
        dto::ScaleValueKindDto,
        dto::ScaleSettingsDto,
        dto::VietQrSettingsDto,
        dto::ReceiptSettingsDto,
        dto::SalesSettingsDto,
        dto::PrinterKindDto,
        dto::PaperDto,
        dto::PrinterConfigDto,
        dto::SaleUnitDto,
        dto::ScaleLineDto,
        dto::SaleLookupDto,
        dto::VietQrRequest,
        dto::VietQrDto,
        dto::DiscountKindDto,
        dto::DiscountInputDto,
        dto::CheckoutLineRequest,
        dto::CheckoutRequest,
        dto::InvoiceStatusDto,
        dto::InvoiceLineLotDto,
        dto::InvoiceLineDto,
        dto::InvoiceDto,
        dto::InvoiceSummaryDto,
        dto::InvoicePage,
        dto::ReceiptLineDto,
        dto::ReceiptDto,
        dto::CancelInvoiceRequest,
        dto::SaleRefundMethodDto,
        dto::SaleReturnLineRequest,
        dto::CreateSaleReturnRequest,
        dto::SaleReturnLineDto,
        dto::SaleReturnDto,
        dto::SaleReturnSummaryDto,
        dto::SaleReturnPage,
        dto::PayMethodDto,
        dto::PurchaseStatusDto,
        dto::PurchaseLineDto,
        dto::PurchaseDto,
        dto::PurchaseSummaryDto,
        dto::PurchasePage,
        dto::CreatePurchaseRequest,
        dto::UpdatePurchaseRequest,
        dto::AddPurchaseLineRequest,
        dto::ScanPurchaseRequest,
        dto::StocktakeStatusDto,
        dto::StocktakeLineDto,
        dto::StocktakeDto,
        dto::StocktakeSummaryDto,
        dto::StocktakePage,
        dto::CreateStocktakeRequest,
        dto::ScanStocktakeRequest,
        dto::SetStocktakeCountRequest,
        dto::UpdatePurchaseLineRequest,
        dto::RefundMethodDto,
        dto::ReturnStatusDto,
        dto::ReturnLineDto,
        dto::PurchaseReturnDto,
        dto::ReturnSummaryDto,
        dto::PurchaseReturnPage,
        dto::ReturnLineRequest,
        dto::CreatePurchaseReturnRequest,
        dto::SupplierPaymentRequest,
        dto::CashEntryDto,
        dto::DebtEntryDto,
        dto::DebtPage,
        dto::ShiftTotalsDto,
        dto::ShiftDto,
        dto::ShiftPage,
        dto::OpenShiftRequest,
        dto::CloseShiftRequest,
        dto::CashSourceDto,
        dto::ManualCashEntryRequest,
        dto::CashBookEntryDto,
        dto::CashTotalsDto,
        dto::CashBookDto,
        dto::ImportFileRequest,
        dto::XlsxBytes,
        dto::ImportIssueDto,
        dto::ImportCountsDto,
        dto::ImportReportDto,
        dto::ReportGroupDto,
        dto::PeriodDto,
        dto::SalesTotalsDto,
        dto::PeriodRowDto,
        dto::PaymentBreakdownDto,
        dto::PartyRowDto,
        dto::SalesReportDto,
        dto::ProductRowDto,
        dto::ProductsReportDto,
        dto::QvDto,
        dto::MovementRowDto,
        dto::MovementTotalsDto,
        dto::MovementReportDto,
        dto::DebtPartyDto,
        dto::DebtRowDto,
        dto::DebtTotalsDto,
        dto::DebtReportDto,
        dto::ShiftReportRowDto,
        dto::ShiftReportDto,
        dto::LowStockDto,
        dto::ExpiringSummaryDto,
        dto::OverviewDayDto,
        dto::OverviewDto,
        dto::CashLineDto,
        dto::ShiftSummaryDto,
        dto::BackupKindDto,
        dto::BackupSettingsDto,
        dto::DirWarningDto,
        dto::BackupRunDto,
        dto::BackupErrorDto,
        dto::BackupStatusDto,
        dto::BackupDto,
        dto::BackupOverviewDto,
        dto::CreateBackupRequest,
        dto::FkIssueDto,
        dto::FkSummaryDto,
        dto::StockIssueDto,
        dto::DebtIssueDto,
        dto::SearchIssueDto,
        dto::SeqIssueDto,
        dto::IntegrityReportDto,
        dto::SeqRaiseDto,
        dto::RepairReportDto,
        dto::RestoreRequest,
        dto::RestoreReportDto,
        dto::SetupRestoreRequest,
        dto::SetupRestoreResponse,
        dto::DesignateStandbyRequest,
        dto::StandbyStateDto,
        dto::StandbyStatusDto,
        dto::ReplicaStatusDto,
        dto::ConflictKindDto,
        dto::ConflictDto,
    )),
    modifiers(&SecuritySchemes, &CommonResponses)
)]
struct ApiDoc;

/// Hợp đồng OpenAPI của API (được ghi ra `contract/openapi.json`).
pub fn openapi() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

/// Origin luôn được phép: webview của Tauri (Windows, Android) và Vite dev.
const CORS_ORIGINS: [&str; 5] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
    "http://localhost:1420",
    "http://127.0.0.1:1420",
];

/// `http(s)://host[:port]` (không đường dẫn, không `/` cuối): dạng origin hợp lệ cho
/// `pos-server --dev-cors-origin`.
pub fn validate_cors_origin(raw: &str) -> Result<String, String> {
    let bad = || format!("origin không hợp lệ: {raw} (cần dạng http://host[:cổng])");
    let rest = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
        .ok_or_else(bad)?;
    let (host_ok, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (host, after) = v6.split_once(']').ok_or_else(bad)?;
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':').ok_or_else(bad)?),
        };
        let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_hexdigit() || c == ':');
        (ok, port)
    } else {
        let (host, port) = match rest.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (rest, None),
        };
        let ok = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
        (ok, port)
    };
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    if host_ok && port_ok && HeaderValue::from_str(raw).is_ok() {
        Ok(raw.to_string())
    } else {
        Err(bad())
    }
}

/// CORS cố định cộng thêm `extra` (đã kiểm bằng [`validate_cors_origin`]; origin hỏng bị bỏ).
fn cors(extra: &[String]) -> CorsLayer {
    let origins: Vec<HeaderValue> = CORS_ORIGINS
        .iter()
        .map(|o| HeaderValue::from_static(o))
        .chain(extra.iter().filter_map(|o| HeaderValue::from_str(o).ok()))
        .collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
        ])
        .allow_headers([
            HeaderName::from_static(extract::VERSION_HEADER),
            HeaderName::from_static(extract::DEVICE_HEADER),
            HeaderName::from_static(extract::APP_VERSION_HEADER),
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
        ])
        // `Content-Disposition`: giao diện lấy tên file Excel báo cáo do máy chính đặt.
        .expose_headers([header::RETRY_AFTER, header::CONTENT_DISPOSITION])
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

pub fn build_router(state: AppState) -> Router {
    use routes::{
        auth, backups, cash_entries, categories, customers, devices, events, health, images,
        imports, industries, integrity, invoices, labels, products, purchase_returns, purchases,
        replica, reports, roles, sale_returns, sales, setup, shifts, stock, stocktakes, store,
        supplier_debt, suppliers, users,
    };
    Router::new()
        .route("/api/v1/health", get(health::health))
        .route("/api/v1/setup", post(setup::setup))
        .route("/api/v1/setup/restore", post(setup::restore))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/devices", get(devices::list))
        .route(
            "/api/v1/devices/pairing-codes",
            post(devices::create_pairing_code),
        )
        .route(
            "/api/v1/devices/pairing-codes/current",
            axum::routing::delete(devices::cancel_pairing),
        )
        .route("/api/v1/devices/pair", post(devices::pair))
        .route("/api/v1/devices/prove", post(devices::prove))
        .route("/api/v1/devices/{id}", patch(devices::rename))
        .route("/api/v1/devices/{id}/revoke", post(devices::revoke))
        .route("/api/v1/events", get(events::events))
        .route("/api/v1/users", get(users::list).post(users::create))
        .route("/api/v1/users/{id}", patch(users::update))
        .route("/api/v1/users/{id}/password", put(users::set_password))
        .route("/api/v1/users/{id}/pin", put(users::set_pin))
        .route("/api/v1/roles", get(roles::list).post(roles::create))
        .route(
            "/api/v1/roles/{id}",
            patch(roles::update).delete(roles::delete),
        )
        .route("/api/v1/permissions", get(roles::permissions))
        .route(
            "/api/v1/settings/store",
            get(store::get).patch(store::update),
        )
        .route(
            "/api/v1/store/logo",
            put(store::upload_logo)
                .delete(store::delete_logo)
                .layer(DefaultBodyLimit::max(images::UPLOAD_BODY_LIMIT)),
        )
        .route(
            "/api/v1/industries",
            get(industries::list).post(industries::create),
        )
        .route(
            "/api/v1/industries/{id}",
            patch(industries::update).delete(industries::delete),
        )
        .route(
            "/api/v1/categories",
            get(categories::list).post(categories::create),
        )
        .route(
            "/api/v1/categories/{id}",
            patch(categories::update).delete(categories::delete),
        )
        .route(
            "/api/v1/suppliers",
            get(suppliers::list).post(suppliers::create),
        )
        .route(
            "/api/v1/suppliers/{id}",
            get(suppliers::get)
                .patch(suppliers::update)
                .delete(suppliers::delete),
        )
        .route(
            "/api/v1/customers",
            get(customers::list).post(customers::create),
        )
        .route(
            "/api/v1/customers/{id}",
            get(customers::get)
                .patch(customers::update)
                .delete(customers::delete),
        )
        .route("/api/v1/customers/{id}/payments", post(customers::collect))
        .route("/api/v1/customers/{id}/debt", get(customers::history))
        .route(
            "/api/v1/products",
            get(products::list).post(products::create),
        )
        .route(
            "/api/v1/products/{id}",
            get(products::get)
                .put(products::update)
                .delete(products::delete),
        )
        .route(
            "/api/v1/products/{id}/images",
            post(images::upload).layer(DefaultBodyLimit::max(images::UPLOAD_BODY_LIMIT)),
        )
        .route("/api/v1/products/{id}/images/order", put(images::reorder))
        .route(
            "/api/v1/products/{id}/images/{image_id}",
            axum::routing::delete(images::delete),
        )
        .route("/api/v1/images/{image_id}", get(images::get))
        .route("/api/v1/barcodes/{code}", get(products::barcode))
        .route(
            "/api/v1/barcodes/internal",
            post(products::assign_internal_barcodes),
        )
        .route(
            "/api/v1/barcodes/internal/next",
            post(products::next_internal_barcode),
        )
        .route("/api/v1/labels/items", post(labels::items))
        .route("/api/v1/stock", get(stock::list))
        .route("/api/v1/stock/expiring", get(stock::expiring))
        .route("/api/v1/stock/verify", get(stock::verify))
        .route("/api/v1/stock/{product_id}/lots", get(stock::lots))
        .route("/api/v1/stock/{product_id}/ledger", get(stock::ledger_page))
        .route(
            "/api/v1/settings/inventory",
            get(stock::get_settings).put(stock::put_settings),
        )
        .route(
            "/api/v1/settings/sales",
            get(sales::get_settings).put(sales::put_settings),
        )
        .route(
            "/api/v1/settings/printer",
            get(sales::get_printer).put(sales::put_printer),
        )
        .route("/api/v1/sales/lookup", get(sales::lookup))
        .route("/api/v1/sales/vietqr", post(sales::vietqr))
        .route(
            "/api/v1/invoices",
            get(invoices::list).post(invoices::create),
        )
        .route("/api/v1/invoices/{id}", get(invoices::get))
        .route("/api/v1/invoices/{id}/receipt", get(invoices::receipt))
        .route("/api/v1/invoices/{id}/cancel", post(invoices::cancel))
        .route(
            "/api/v1/sale-returns",
            get(sale_returns::list).post(sale_returns::create),
        )
        .route("/api/v1/sale-returns/{id}", get(sale_returns::get))
        .route(
            "/api/v1/sale-returns/{id}/cancel",
            post(sale_returns::cancel),
        )
        .route(
            "/api/v1/purchases",
            get(purchases::list).post(purchases::create),
        )
        .route(
            "/api/v1/purchases/{id}",
            get(purchases::get).patch(purchases::update),
        )
        .route("/api/v1/purchases/{id}/lines", post(purchases::add_line))
        .route("/api/v1/purchases/{id}/scans", post(purchases::scan))
        .route(
            "/api/v1/purchases/{id}/lines/{line_id}",
            patch(purchases::update_line).delete(purchases::remove_line),
        )
        .route("/api/v1/purchases/{id}/complete", post(purchases::complete))
        .route("/api/v1/purchases/{id}/cancel", post(purchases::cancel))
        .route(
            "/api/v1/purchase-returns",
            get(purchase_returns::list).post(purchase_returns::create),
        )
        .route(
            "/api/v1/stocktakes",
            get(stocktakes::list).post(stocktakes::create),
        )
        .route("/api/v1/stocktakes/{id}", get(stocktakes::get))
        .route("/api/v1/stocktakes/{id}/scans", post(stocktakes::scan))
        .route(
            "/api/v1/stocktakes/{id}/lines/{line_id}",
            patch(stocktakes::set_count).delete(stocktakes::remove_line),
        )
        .route("/api/v1/stocktakes/{id}/balance", post(stocktakes::balance))
        .route("/api/v1/stocktakes/{id}/cancel", post(stocktakes::cancel))
        .route("/api/v1/purchase-returns/{id}", get(purchase_returns::get))
        .route(
            "/api/v1/purchase-returns/{id}/cancel",
            post(purchase_returns::cancel),
        )
        .route("/api/v1/suppliers/{id}/payments", post(supplier_debt::pay))
        .route("/api/v1/suppliers/{id}/debt", get(supplier_debt::history))
        .route(
            "/api/v1/backups",
            get(backups::overview).post(backups::create),
        )
        .route("/api/v1/backups/settings", put(backups::update_settings))
        .route("/api/v1/backups/restore", post(backups::restore))
        .route("/api/v1/integrity", get(integrity::check))
        .route("/api/v1/integrity/repair", post(integrity::repair))
        .route("/api/v1/replica/status", get(replica::status))
        .route(
            "/api/v1/replica/standby",
            put(replica::designate).delete(replica::undesignate),
        )
        .route("/api/v1/replica/stream", get(replica::stream))
        .route("/api/v1/shifts", get(shifts::list).post(shifts::open))
        .route("/api/v1/shifts/current", get(shifts::current))
        .route("/api/v1/shifts/{id}", get(shifts::get))
        .route("/api/v1/shifts/{id}/close", post(shifts::close))
        .route("/api/v1/shifts/{id}/summary", get(shifts::summary))
        .route("/api/v1/reports/overview", get(reports::overview_route))
        .route("/api/v1/reports/sales", get(reports::sales))
        .route("/api/v1/reports/products", get(reports::products))
        .route(
            "/api/v1/reports/stock-movement",
            get(reports::stock_movement),
        )
        .route("/api/v1/reports/debts", get(reports::debts))
        .route("/api/v1/reports/shifts", get(reports::shifts))
        .route("/api/v1/reports/sales.xlsx", get(reports::sales_xlsx_route))
        .route(
            "/api/v1/reports/products.xlsx",
            get(reports::products_xlsx_route),
        )
        .route(
            "/api/v1/reports/stock-movement.xlsx",
            get(reports::stock_movement_xlsx),
        )
        .route("/api/v1/reports/debts.xlsx", get(reports::debts_xlsx_route))
        .route(
            "/api/v1/reports/shifts.xlsx",
            get(reports::shifts_xlsx_route),
        )
        .route(
            "/api/v1/cash-entries",
            get(cash_entries::list).post(cash_entries::create),
        )
        .route("/api/v1/imports/template.xlsx", get(imports::template))
        .route(
            "/api/v1/imports/preview",
            post(imports::preview).layer(DefaultBodyLimit::max(imports::IMPORT_BODY_LIMIT)),
        )
        .route(
            "/api/v1/imports/commit",
            post(imports::commit).layer(DefaultBodyLimit::max(imports::IMPORT_BODY_LIMIT)),
        )
        .route("/api/v1/imports/sample.xlsx", get(imports::sample_file))
        .route("/api/v1/imports/sample", post(imports::load_sample))
        .route(
            "/api/v1/exports/products.xlsx",
            get(imports::export_products),
        )
        .fallback(not_found)
        .layer(cors(&state.dev_cors_origins))
        .with_state(state)
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    /// Quảng bá mDNS `_posstudio._tcp` sau khi lắng nghe (cần feature `discovery`; không có
    /// feature thì bỏ qua). Lỗi mDNS chỉ ghi log, server vẫn chạy.
    pub advertise: bool,
    /// Origin CORS thêm cho trình duyệt của điện thoại thật khi dev (`pos-server
    /// --dev-cors-origin`, A21). Vỏ Tauri luôn truyền rỗng.
    pub dev_cors_origins: Vec<String>,
    /// Sao lưu tự động / an toàn dữ liệu (M7). Vỏ dùng `SafetyConfig::default()`.
    pub safety: SafetyConfig,
}

pub struct ServerHandle {
    pub local_addr: SocketAddr,
    /// Gửi tín hiệu (hoặc drop) để dừng server êm.
    pub shutdown: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
    state: AppState,
    /// Tác vụ giữ quảng bá mDNS (gỡ quảng bá khi hub tắt).
    advert: Option<tokio::task::JoinHandle<()>>,
    /// Tác vụ dọn `applied_requests` định kỳ (dừng khi hub tắt).
    pruner: tokio::task::JoinHandle<()>,
    /// Lịch sao lưu hằng ngày (dừng khi hub tắt); `None` khi tắt lịch.
    scheduler: Option<tokio::task::JoinHandle<()>>,
    /// Dò máy chính khác định kỳ (V12); `None` khi `GuardMode::Off`.
    guard: Option<tokio::task::JoinHandle<()>>,
}

impl ServerHandle {
    /// Dừng server và **luôn** đóng file DB trước khi trả về:
    /// 1. bật `closing` (request mới nhận 503 `SERVER_SHUTTING_DOWN`);
    /// 2. gửi `server.shutdown` cho mọi WebSocket và đóng chúng (1001), chờ tối đa `timeout`;
    /// 3. dừng êm, chờ tối đa `timeout`, quá thì huỷ cứng tác vụ serve;
    /// 4. lấy khoá DB (closure đang chạy dở phải xong trước) rồi `Db::close()`. Quá thêm
    ///    `timeout` mà chưa lấy được khoá thì ghi `SERVER_STOP_TIMEOUT` và vẫn chờ tiếp, để
    ///    lần mở lại cùng thư mục / đổi tên `pos.db` không gặp file còn bị giữ.
    pub async fn shutdown_and_wait(self, timeout: std::time::Duration) {
        let Self {
            shutdown,
            mut task,
            state,
            advert,
            mut pruner,
            scheduler,
            guard,
            ..
        } = self;
        state.closing.store(true, Ordering::SeqCst);
        // WebSocket sống mãi: đóng trước, để dừng êm không phải chờ chúng. Hub tắt cũng làm
        // tác vụ mDNS gỡ quảng bá.
        state.hub.shutdown();
        state.hub.wait_idle(timeout).await;
        if let Some(mut advert) = advert
            && tokio::time::timeout(timeout, &mut advert).await.is_err()
        {
            advert.abort();
        }
        if tokio::time::timeout(timeout, &mut pruner).await.is_err() {
            pruner.abort();
        }
        if let Some(mut scheduler) = scheduler
            && tokio::time::timeout(timeout, &mut scheduler).await.is_err()
        {
            scheduler.abort();
        }
        if let Some(mut guard) = guard
            && tokio::time::timeout(timeout, &mut guard).await.is_err()
        {
            guard.abort();
        }
        // Bản sao lưu đang chạy giữ một kết nối đọc tới `pos.db`: chờ xong trước khi đóng DB.
        state.backups.close(timeout).await;
        // Luồng bản sao đọc `pos.db` trên kết nối riêng: chờ lần đọc đang dở xong, giữ khoá tới
        // hết hàm để không lần đọc nào mở file sau khi DB đóng.
        let _replica_files = state.replica.hold_files().await;
        let _ = shutdown.send(());
        if tokio::time::timeout(timeout, &mut task).await.is_err() {
            task.abort();
            let _ = task.await;
        }
        let db = Arc::clone(&state.db);
        let mut closer = tokio::task::spawn_blocking(move || {
            let mut guard = db.lock().unwrap_or_else(|e| e.into_inner());
            guard.close()
        });
        let closed = match tokio::time::timeout(timeout, &mut closer).await {
            Ok(joined) => joined,
            Err(_) => {
                eprintln!(
                    "[pos-api] SERVER_STOP_TIMEOUT: một request còn giữ DB sau {} ms, chờ nó xong để đóng DB",
                    timeout.as_millis()
                );
                closer.await
            }
        };
        match closed {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("[pos-api] không đóng được DB khi tắt: {e}"),
            Err(e) => eprintln!("[pos-api] không đóng được DB khi tắt: {e}"),
        }
        // Kết nối đọc: báo cáo đang chạy dở phải xong trước (giữ khoá); không có hạn chờ riêng vì
        // file DB chỉ thật sự nhả khi cả hai kết nối đã đóng.
        if let Some(reader) = state.reader.as_ref().map(Arc::clone) {
            let closed = tokio::task::spawn_blocking(move || {
                let mut guard = reader.lock().unwrap_or_else(|e| e.into_inner());
                guard.close()
            })
            .await;
            match closed {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("[pos-api] không đóng được kết nối đọc khi tắt: {e}"),
                Err(e) => eprintln!("[pos-api] không đóng được kết nối đọc khi tắt: {e}"),
            }
        }
    }

    /// Token thiết bị máy chính cho vỏ ứng dụng (N3), chạy **trong tiến trình** (không có route
    /// HTTP tương ứng): chưa setup → `None`; `saved` là token máy chính còn hiệu lực → trả
    /// nguyên; không có hoặc sai → cấp lại token cho đúng thiết bị máy chính cũ (cùng
    /// `device_id`, nên cấu hình máy in `printer.<device_id>` và ca đang mở vẫn còn).
    /// Trả `(device_id, device_token, store_id)`.
    pub async fn ensure_main_token(
        &self,
        saved: Option<&str>,
    ) -> Result<Option<(String, String, String)>, BoxError> {
        let saved = saved.map(str::to_owned);
        let found = self
            .state
            .db(move |db| {
                let Some(store_id) = db.store_id() else {
                    return Ok(None);
                };
                if let Some(token) = saved
                    && let Some(device_id) = devices::main_device_for_token(db, &token)
                {
                    return Ok(Some((device_id, token, store_id)));
                }
                let (device_id, token) = devices::reissue_main_token(db, now_ms())?;
                Ok(Some((device_id, token, store_id)))
            })
            .await?;
        Ok(found)
    }

    /// Tay cầm DB của server đang chạy (chỉ để test).
    #[doc(hidden)]
    pub fn db_for_test(&self) -> Arc<Mutex<Db>> {
        Arc::clone(&self.state.db)
    }

    /// Router dùng chung `AppState` (DB, hub) với server đang chạy (chỉ để test gọi HTTP bằng
    /// `oneshot` trong lúc WebSocket nối vào server thật).
    #[doc(hidden)]
    pub fn router_for_test(&self) -> Router {
        build_router(self.state.clone())
    }

    /// Hub sự kiện của server đang chạy (chỉ để test).
    #[doc(hidden)]
    pub fn hub_for_test(&self) -> Arc<EventHub> {
        Arc::clone(&self.state.hub)
    }

    /// Kết nối đọc của server đang chạy (chỉ để test giữ khoá của nó).
    #[doc(hidden)]
    pub fn reader_for_test(&self) -> Option<Arc<Mutex<ReadDb>>> {
        self.state.reader.as_ref().map(Arc::clone)
    }

    /// Dịch vụ sao lưu của server đang chạy (chỉ để test).
    #[doc(hidden)]
    pub fn backups_for_test(&self) -> Arc<BackupService> {
        Arc::clone(&self.state.backups)
    }

    /// Các luồng bản sao của server đang chạy (chỉ để test).
    #[doc(hidden)]
    pub fn replica_for_test(&self) -> Arc<replica::ReplicaHub> {
        Arc::clone(&self.state.replica)
    }

    /// Sao lưu ngay (vỏ: `pre_update` trước khi cài bản cập nhật) và chờ xong; đang có bản khác
    /// chạy thì xếp hàng sau. Future không mượn `self`: người gọi không phải giữ khoá server trong
    /// lúc chụp.
    pub fn backup_now(
        &self,
        kind: backup_worker::BackupKind,
    ) -> impl std::future::Future<Output = Result<backup_worker::BackupInfo, ApiError>> + Send + 'static
    {
        let backups = Arc::clone(&self.state.backups);
        async move { backups.run_now(kind, false).await }
    }

    /// Trạng thái cổng hiện tại (mở / bảo trì / bị thay).
    pub fn gate_state(&self) -> GateState {
        self.state.gate.state()
    }
}

/// Mở `<data_dir>/pos.db`, tạo `<data_dir>/images/`, lắng nghe và phục vụ trong nền.
///
/// Trước khi lắng nghe, máy đã thiết lập kiểm "không có hai máy chính" (V12, [`guard`]): lỗi là
/// [`ServeError`] (bọc trong [`BoxError`], đọc bằng `downcast_ref`).
pub async fn serve(config: ServerConfig) -> Result<ServerHandle, BoxError> {
    serve_with_hub(config, HubConfig::default()).await
}

/// Như [`serve`] với thông số hub cho trước (test rút ngắn heartbeat, kênh nhỏ, ...).
#[doc(hidden)]
pub async fn serve_with_hub(
    config: ServerConfig,
    hub: HubConfig,
) -> Result<ServerHandle, BoxError> {
    std::fs::create_dir_all(config.data_dir.join("images"))?;
    let db_path = config.data_dir.join("pos.db");
    // Spec 6.1: CSDL cũ hơn bản ứng dụng → sao lưu **trước** khi `Db::open` chạy migration.
    let pre_migrate = backup_worker::backup_before_migrate(&config.data_dir, &db_path)?;
    let mut db = Db::open(&db_path)?;
    // V12: không chạy khi đã bị máy chính mới thay (file đánh dấu / dò thấy kỷ nguyên cao hơn)
    // hoặc khi một máy chính khác cùng kỷ nguyên đang chạy. Chưa lắng nghe nên không máy nào trả
    // lời là chính mình (cổng 0).
    let stale = match guard::identity_of(&db, 0) {
        Some(own) => {
            let keys = guard::proof_keys(&db);
            let checked = guard::check_at_start(
                &config.data_dir,
                &own,
                &keys,
                &config.safety.guard,
                config.safety.guard_timeout,
            )
            .await;
            match checked {
                Ok(stale) => stale,
                Err(e) => {
                    if let Err(close) = db.close() {
                        eprintln!("[pos-api] không đóng được DB: {close}");
                    }
                    return Err(Box::new(e));
                }
            }
        }
        None => None,
    };
    // `request_id` cũ hơn 7 ngày (A10); lỗi chỉ ghi log, bảng chỉ dài thêm.
    if let Err(e) = pos_core::requests::prune_applied_requests(&mut db, now_ms()) {
        eprintln!("[pos-api] không dọn được applied_requests: {e}");
    }
    let prune_every = hub.prune_every;
    // Kết nối đọc riêng cho báo cáo (T10), mở sau khi `Db::open` đã migrate. Không mở được thì
    // báo cáo chạy trên kết nối chính (chậm quầy hơn nhưng vẫn đúng).
    let reader = match ReadDb::open(&db_path) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("[pos-api] không mở được kết nối đọc cho báo cáo, dùng kết nối chính: {e}");
            None
        }
    };
    let mut state = AppState::with_hub(db, config.data_dir, hub);
    if let Some(reader) = reader {
        state = state.with_reader(reader);
    }
    state.dev_cors_origins = config.dev_cors_origins;
    state.db_path = Some(db_path.clone());
    state.restore_faults = config.safety.restore_faults.clone();
    state.guard_mode = config.safety.guard.clone();
    state.guard_timeout = config.safety.guard_timeout;
    state.replica = Arc::new(replica::ReplicaHub::new(config.safety.replica.clone()));
    if let Some(outcome) = &stale {
        state.replica.set_conflict(guard::conflict_of(outcome));
    }
    state.backups = Arc::new(BackupService::new(
        Arc::clone(&state.db),
        state.data_dir.clone(),
        Some(db_path),
        &config.safety,
    ));
    state.backups.load_status();
    if let Some(info) = &pre_migrate {
        state
            .backups
            .record_external(pos_core::backup::BackupKind::PreMigrate, info);
    }
    let pruner = start_pruning(&state, prune_every);
    let scheduler = config.safety.backup_scheduler.then(|| {
        backup_worker::start_scheduler(
            Arc::clone(&state.backups),
            Arc::clone(&state.hub),
            config.safety.scheduler_tick,
        )
    });
    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    let local_addr = listener.local_addr()?;
    state.port = Some(local_addr.port());
    let advert = if config.advertise {
        start_advertising(&state, local_addr.port())
    } else {
        None
    };
    let guard = (config.safety.guard != GuardMode::Off).then(|| {
        guard::start_periodic(
            &state,
            config.safety.guard.clone(),
            config.safety.guard_every,
            config.safety.guard_timeout,
        )
    });
    let (shutdown, rx) = oneshot::channel::<()>();
    let app = build_router(state.clone());
    let task = tokio::spawn(async move {
        let served = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = rx.await;
        })
        .await;
        if let Err(e) = served {
            eprintln!("[pos-api] server dừng do lỗi: {e}");
        }
    });
    Ok(ServerHandle {
        local_addr,
        shutdown,
        task,
        state,
        advert,
        pruner,
        scheduler,
        guard,
    })
}

/// Dọn `applied_requests` cũ mỗi `every` cho tới khi hub tắt (A10). Tác vụ chỉ giữ `Weak` tới
/// DB; DB đã đóng thì bỏ qua. Lỗi chỉ ghi log (bảng chỉ dài thêm).
fn start_pruning(state: &AppState, every: std::time::Duration) -> tokio::task::JoinHandle<()> {
    let hub = Arc::clone(&state.hub);
    let db = Arc::downgrade(&state.db);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = hub.closed() => break,
                _ = tokio::time::sleep(every) => {}
            }
            let Some(db) = db.upgrade() else { break };
            let _ = tokio::task::spawn_blocking(move || {
                let mut guard = db.lock().unwrap_or_else(|e| e.into_inner());
                if guard.is_closed() {
                    return;
                }
                if let Err(e) = pos_core::requests::prune_applied_requests(&mut guard, now_ms()) {
                    eprintln!("[pos-api] không dọn được applied_requests: {e}");
                }
            })
            .await;
        }
    })
}

/// Nội dung quảng bá mDNS lấy từ DB hiện tại.
#[cfg_attr(not(feature = "discovery"), allow(dead_code))]
fn current_advert(db: &Db, port: u16) -> discovery::Advert {
    let store_id = db.store_id();
    let store_name = store_id
        .as_ref()
        .map(|_| pos_core::store::get_store_info(db).name);
    let epoch = store_id
        .as_ref()
        .map(|_| pos_core::store::main_epoch(db.conn()).epoch);
    discovery::Advert {
        store_id,
        store_name,
        epoch,
        api_version: API_VERSION.to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        port,
    }
}

/// Dựng tác vụ quảng bá mDNS: quảng bá ngay, quảng bá lại khi thông tin cửa hàng đổi (vừa
/// thiết lập, đổi tên), gỡ quảng bá khi hub tắt. Tác vụ chỉ giữ `Weak` tới DB. Lỗi mDNS chỉ
/// ghi log (vẫn nhập IP tay được).
#[cfg(feature = "discovery")]
fn start_advertising(state: &AppState, port: u16) -> Option<tokio::task::JoinHandle<()>> {
    let advert = {
        let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
        current_advert(&db, port)
    };
    let advertiser = match discovery::Advertiser::start(&advert) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("[pos-api] không quảng bá được mDNS (vẫn nhập IP tay được): {e}");
            return None;
        }
    };
    let hub = Arc::clone(&state.hub);
    let db = Arc::downgrade(&state.db);
    Some(tokio::spawn(async move {
        let mut advertiser = advertiser;
        loop {
            hub.store_changed().await;
            if hub.is_closed() {
                break;
            }
            let Some(db) = db.upgrade() else { break };
            let updated = tokio::task::spawn_blocking(move || {
                let guard = db.lock().unwrap_or_else(|e| e.into_inner());
                (!guard.is_closed()).then(|| current_advert(&guard, port))
            })
            .await;
            if let Ok(Some(a)) = updated {
                match tokio::task::spawn_blocking(move || {
                    advertiser.update(&a);
                    advertiser
                })
                .await
                {
                    Ok(a) => advertiser = a,
                    Err(_) => return,
                }
            }
        }
        let _ = tokio::task::spawn_blocking(move || advertiser.stop()).await;
    }))
}

#[cfg(not(feature = "discovery"))]
fn start_advertising(_state: &AppState, _port: u16) -> Option<tokio::task::JoinHandle<()>> {
    eprintln!("[pos-api] bản dựng không có feature `discovery`: bỏ qua quảng bá mDNS");
    None
}
