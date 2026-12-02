//! DTO của API (JSON) và chuyển đổi từ kiểu của `pos-core`.

use chrono::{Datelike, NaiveDate};
use pos_core::auth::devices::{DeviceInfo, DeviceKind, Paired, PairingCode};
use pos_core::auth::roles::{PermissionGrant, RoleInfo};
use pos_core::auth::session::LoginOutput;
use pos_core::auth::setup::SetupOutput;
use pos_core::auth::users::UserInfo;
use pos_core::auth::{Actor, Permission};
use pos_core::cash::book::{CashBook, CashBookEntry};
use pos_core::cash::shifts::{Shift, ShiftSummary};
use pos_core::cash::{CashEntry, CashSource, PayMethod};
use pos_core::catalog::Page;
use pos_core::catalog::barcodes::{Assigned, LabelItem, Skipped};
use pos_core::catalog::categories::Category;
use pos_core::catalog::customers::Customer;
use pos_core::catalog::industries::Industry;
use pos_core::catalog::products::{Product, ProductInput, ProductUnitInput};
use pos_core::catalog::search::{BarcodeHit, ProductListItem};
use pos_core::catalog::suppliers::Supplier;
use pos_core::error::CoreError;
use pos_core::events::EventKind;
use pos_core::import::ImportReport;
use pos_core::inventory::ledger::BalanceMismatch;
use pos_core::inventory::settings::InventorySettings;
use pos_core::inventory::stock::{
    ExpiringLot, LedgerEntry, LotStatus, LotStock, StockRow, UnitFactor,
};
use pos_core::purchasing::orders::{PurchaseLine, PurchaseOrder, PurchaseStatus, PurchaseSummary};
use pos_core::purchasing::returns::{
    PurchaseReturn, RefundMethod, ReturnLine, ReturnStatus, ReturnSummary,
};
use pos_core::purchasing::supplier_debt::DebtEntry;
use pos_core::reports::debts::{DebtReport, DebtRow, Party};
use pos_core::reports::movement::{MovementReport, MovementRow, MovementTotals, Qv};
use pos_core::reports::overview::Overview;
use pos_core::reports::products::{ProductRow, ProductsReport};
use pos_core::reports::sales::{PartyRow, PaymentBreakdown, PeriodRow, SalesReport};
use pos_core::reports::shifts::ShiftReportRow;
use pos_core::reports::{DateRange, Group, Period, SalesTotals};
use pos_core::sales::invoices::{
    Checkout, CheckoutLine, CheckoutResult, DiscountInput, Invoice, InvoiceLine, InvoiceLineLot,
    InvoiceStatus, InvoiceSummary, Receipt, ReceiptLine,
};
use pos_core::sales::lookup::{SaleLookup, SaleUnit, ScaleLine};
use pos_core::sales::printer::{Paper, PrinterConfig, PrinterKind};
use pos_core::sales::returns::{
    NewSaleReturn, NewSaleReturnLine, SaleRefundMethod, SaleReturn, SaleReturnLine,
    SaleReturnSummary,
};
use pos_core::sales::settings::{
    ReceiptSettings, SalesSettings, ScaleSettings, ScaleValueKind, VietQrSettings,
};
use pos_core::sales::vietqr::InvoiceQr;
use pos_core::stocktake::{Stocktake, StocktakeLine, StocktakeStatus, StocktakeSummary};
use pos_core::store::StoreInfo;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub api_version: String,
    pub app_version: String,
    /// `true` khi cửa hàng chưa được thiết lập.
    pub setup_required: bool,
    /// Tên cửa hàng; chỉ có khi đã thiết lập.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_name: Option<String>,
    /// Mã cửa hàng (không bí mật); chỉ có khi đã thiết lập. Quầy phụ dùng để kiểm "đúng cửa
    /// hàng" trước khi ghép nối và sau khi máy chính đổi IP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_id: Option<String>,
    /// Kỷ nguyên máy chính (V12); chỉ có khi đã thiết lập. Tăng mỗi lần nâng máy dự phòng: máy
    /// trả lời kỷ nguyên thấp hơn kỷ nguyên client đã thấy là máy chính cũ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_epoch: Option<i64>,
    /// Thiết bị máy chính của kỷ nguyên hiện tại; chỉ có khi đã thiết lập.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_device_id: Option<String>,
    /// `superseded` khi máy này đã bị máy chính mới thay (mọi route khác trả 503
    /// `MAIN_SUPERSEDED`).
    pub status: HealthStatusDto,
}

/// Trạng thái của máy trả lời `/health`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatusDto {
    Ok,
    Superseded,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetupRequest {
    pub store_name: String,
    pub owner_username: String,
    pub owner_display_name: String,
    pub owner_password: String,
    pub device_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SetupResponse {
    pub store_id: String,
    pub owner_user_id: String,
    pub device_id: String,
    /// Token thiết bị, chỉ trả về một lần.
    pub device_token: String,
}

impl From<SetupOutput> for SetupResponse {
    fn from(o: SetupOutput) -> Self {
        SetupResponse {
            store_id: o.store_id,
            owner_user_id: o.owner_user_id,
            device_id: o.device_id,
            device_token: o.device_token,
        }
    }
}

/// Đăng nhập bằng đúng một trong `password` hoặc `pin`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    pub username: String,
    pub password: Option<String>,
    pub pin: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role_id: String,
    pub role_name: String,
    pub active: bool,
    pub has_pin: bool,
}

impl From<UserInfo> for UserDto {
    fn from(u: UserInfo) -> Self {
        UserDto {
            id: u.id,
            username: u.username,
            display_name: u.display_name,
            role_id: u.role_id,
            role_name: u.role_name,
            active: u.active,
            has_pin: u.has_pin,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LoginResponse {
    /// Token phiên, chỉ trả về một lần.
    pub session_token: String,
    pub user: UserDto,
    /// Khoá các quyền đang có (ví dụ `product.view`).
    pub permissions: Vec<String>,
}

pub fn permission_keys(perms: impl IntoIterator<Item = Permission>) -> Vec<String> {
    perms.into_iter().map(|p| p.as_str().to_string()).collect()
}

impl From<LoginOutput> for LoginResponse {
    fn from(o: LoginOutput) -> Self {
        LoginResponse {
            session_token: o.session_token,
            user: o.user.into(),
            permissions: permission_keys(o.permissions),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeResponse {
    pub user: UserDto,
    pub permissions: Vec<String>,
    /// Mức giảm giá tối đa (%): 0 khi vai trò không có quyền `sale.discount`, 100 với chủ cửa hàng.
    pub discount_max_pct: Option<u8>,
    /// Thiết bị của phiên hiện tại.
    pub device: DeviceSummaryDto,
}

/// Loại thiết bị: `main` (máy chính), `counter` (quầy phụ), `mobile` (điện thoại).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKindDto {
    Main,
    Counter,
    Mobile,
}

impl From<DeviceKind> for DeviceKindDto {
    fn from(k: DeviceKind) -> Self {
        match k {
            DeviceKind::Main => DeviceKindDto::Main,
            DeviceKind::Counter => DeviceKindDto::Counter,
            DeviceKind::Mobile => DeviceKindDto::Mobile,
        }
    }
}

impl From<DeviceKindDto> for DeviceKind {
    fn from(k: DeviceKindDto) -> Self {
        match k {
            DeviceKindDto::Main => DeviceKind::Main,
            DeviceKindDto::Counter => DeviceKind::Counter,
            DeviceKindDto::Mobile => DeviceKind::Mobile,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceSummaryDto {
    pub id: String,
    pub name: String,
    pub kind: DeviceKindDto,
}

impl From<DeviceInfo> for DeviceSummaryDto {
    fn from(d: DeviceInfo) -> Self {
        DeviceSummaryDto {
            id: d.id,
            name: d.name,
            kind: d.kind.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceDto {
    pub id: String,
    pub name: String,
    pub kind: DeviceKindDto,
    pub created_at: String,
    /// Lúc ghép nối (máy chính: lúc thiết lập / cấp lại token).
    pub paired_at: String,
    /// Có giá trị khi thiết bị đã bị thu hồi.
    pub revoked_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_ip: Option<String>,
    /// Bản ứng dụng thiết bị báo lần cuối.
    pub app_version: Option<String>,
    /// Đang có kết nối sự kiện (WebSocket) mở tới máy chính.
    pub online: bool,
    /// Là thiết bị đang gửi request.
    pub is_current: bool,
    /// Là máy dự phòng được chỉ định (`settings.standby`, chưa thu hồi).
    pub is_standby: bool,
}

impl DeviceDto {
    /// `standby_id`: máy dự phòng đang được chỉ định (`settings.standby.device_id`).
    pub fn new(
        d: DeviceInfo,
        current_device_id: &str,
        online: bool,
        standby_id: Option<&str>,
    ) -> DeviceDto {
        DeviceDto {
            is_current: d.id == current_device_id,
            is_standby: standby_id == Some(d.id.as_str()) && d.revoked_at.is_none(),
            online,
            id: d.id,
            name: d.name,
            kind: d.kind.into(),
            created_at: d.created_at,
            paired_at: d.paired_at,
            revoked_at: d.revoked_at,
            last_seen_at: d.last_seen_at,
            last_ip: d.last_ip,
            app_version: d.app_version,
        }
    }
}

/// Tạo mã ghép nối; có `replace_device_id` thì là mã ghép lại vào thiết bị đó (giữ `device_id`).
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PairingCodeRequest {
    #[serde(default)]
    pub replace_device_id: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PairingCodeDto {
    /// 6 chữ số; hết hạn sau 5 phút, sai 5 lần thì bị huỷ.
    pub code: String,
    pub expires_at: String,
    pub replace_device_id: Option<String>,
    /// Các địa chỉ `ip:cổng` trong LAN của máy chính để nhập trên quầy phụ.
    pub addresses: Vec<String>,
    /// Nội dung QR cho điện thoại quét:
    /// `posstudio://pair?v=1&s=<store_id>&c=<mã>&u=http://<ip:cổng>…` (tối đa 4 địa chỉ, theo
    /// thứ tự `addresses`). Chỉ hiện trên màn hình; không đặt vào URL hay log.
    pub qr_payload: String,
    /// Ảnh SVG của `qr_payload`, bắt đầu bằng `<svg`.
    pub qr_svg: String,
}

impl PairingCodeDto {
    pub fn new(c: PairingCode, store_id: &str, addresses: Vec<String>) -> PairingCodeDto {
        let qr_payload = crate::pairing_qr::payload(store_id, &c.code, &addresses);
        let qr_svg = crate::pairing_qr::svg(&qr_payload);
        PairingCodeDto {
            code: c.code,
            expires_at: c.expires_at,
            replace_device_id: c.replace_device_id,
            addresses,
            qr_payload,
            qr_svg,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PairRequest {
    /// Mã 6 chữ số hiện trên máy chính.
    pub code: String,
    /// Tên thiết bị, 1–50 ký tự.
    pub name: String,
    /// `counter` hoặc `mobile` (không ghép được `main`).
    pub kind: DeviceKindDto,
}

/// Hỏi máy chính chứng minh nó biết token của thiết bị (quầy phụ hỏi trước khi chuyển sang địa
/// chỉ mới tìm được qua mDNS, N12); thiết bị không gửi token.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DeviceProofRequest {
    pub device_id: String,
    /// Chuỗi ngẫu nhiên do thiết bị chọn, 16–128 ký tự `[A-Za-z0-9_-]`.
    pub nonce: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DeviceProofResponse {
    /// HMAC-SHA256 hex, khoá = SHA-256 hex của token thiết bị, trên
    /// `"pos-studio/device-proof/v1\n{device_id}\n{nonce}\n{host}"` với `host` là header
    /// `Host` của request. Thiết bị không có / đã thu hồi, hoặc `Host` không phải địa chỉ của máy
    /// chính, thì là một giá trị không khớp (không báo lỗi riêng).
    pub proof: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PairResponse {
    pub device_id: String,
    /// Token thiết bị, chỉ trả về một lần.
    pub device_token: String,
    pub store_id: String,
    pub store_name: String,
    pub name: String,
    pub kind: DeviceKindDto,
    /// `true` khi ghép lại vào thiết bị cũ (giữ `device_id`).
    pub replaced: bool,
}

impl From<Paired> for PairResponse {
    fn from(p: Paired) -> Self {
        PairResponse {
            device_id: p.device_id,
            device_token: p.device_token,
            store_id: p.store_id,
            store_name: p.store_name,
            name: p.name,
            kind: p.kind.into(),
            replaced: p.replaced,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameDeviceRequest {
    pub name: String,
}

/// Chỉ định máy dự phòng: một quầy phụ desktop đã ghép nối, chưa thu hồi.
#[derive(Debug, Deserialize, ToSchema)]
pub struct DesignateStandbyRequest {
    pub device_id: String,
}

/// Trạng thái máy dự phòng nhìn từ máy chính: `streaming` (đang theo kịp), `snapshotting`
/// (đang nhận ảnh chụp toàn bộ), `lagging` (dòng chưa xác nhận đầu tiên cũ hơn 60 giây),
/// `disconnected` (mất kết nối quá 10 phút), `never` (chưa từng nối).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StandbyStateDto {
    Streaming,
    Snapshotting,
    Lagging,
    Disconnected,
    Never,
}

impl From<crate::replica::StandbyState> for StandbyStateDto {
    fn from(s: crate::replica::StandbyState) -> Self {
        use crate::replica::StandbyState as S;
        match s {
            S::Streaming => StandbyStateDto::Streaming,
            S::Snapshotting => StandbyStateDto::Snapshotting,
            S::Lagging => StandbyStateDto::Lagging,
            S::Disconnected => StandbyStateDto::Disconnected,
            S::Never => StandbyStateDto::Never,
        }
    }
}

/// Máy dự phòng được chỉ định và vị trí bản sao của nó.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct StandbyStatusDto {
    pub device_id: String,
    pub name: String,
    /// Lúc chỉ định.
    pub since: String,
    /// Đang có luồng bản sao mở.
    pub connected: bool,
    pub state: StandbyStateDto,
    /// `seq` `change_log` bản sao đã xác nhận.
    pub acked_seq: i64,
    /// `seq` `change_log` mới nhất của máy chính.
    pub head_seq: i64,
    /// Số dòng `change_log` bản sao chưa có.
    pub lag_rows: i64,
    /// Tuổi (giây) của dòng chưa xác nhận đầu tiên; `null` khi đã kịp.
    pub lag_seconds: Option<i64>,
    pub last_ack_at: Option<String>,
    pub connected_at: Option<String>,
    pub disconnected_at: Option<String>,
    /// Lần gửi ảnh chụp toàn bộ gần nhất.
    pub snapshot_at: Option<String>,
}

/// Trạng thái máy dự phòng (`standby` = `null` khi chưa chỉ định).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ReplicaStatusDto {
    pub standby: Option<StandbyStatusDto>,
    /// Máy chính khác của cùng cửa hàng mà lần dò gần nhất thấy (V12); `null` khi không có.
    pub conflict: Option<ConflictDto>,
}

/// Loại xung đột máy chính: `another_main` (máy khác cùng kỷ nguyên đang chạy — chỉ một máy được
/// làm máy chính), `other_is_stale` (máy chính cũ, kỷ nguyên thấp hơn, còn chạy — nó tự chuyển
/// "bị thay" khi dò thấy máy này).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKindDto {
    AnotherMain,
    OtherIsStale,
}

/// Máy chính khác của cùng cửa hàng mà lần dò gần nhất thấy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ConflictDto {
    pub kind: ConflictKindDto,
    /// Địa chỉ của máy kia (`http://ip:port`).
    pub url: String,
    /// Kỷ nguyên của máy kia.
    pub epoch: i64,
    /// Lúc phát hiện (UTC ISO 8601).
    pub detected_at: String,
}

/// Loại tin trên WebSocket `/api/v1/events`: sự kiện miền (sinh từ `change_log`) và các tin
/// điều khiển chỉ có ở WS (`heartbeat`, `resync`, `server.shutdown`, `session.revoked`,
/// `ready`, `error`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum EventKindDto {
    #[serde(rename = "product.changed")]
    ProductChanged,
    #[serde(rename = "price.changed")]
    PriceChanged,
    #[serde(rename = "stock.changed")]
    StockChanged,
    #[serde(rename = "catalog.changed")]
    CatalogChanged,
    #[serde(rename = "supplier.changed")]
    SupplierChanged,
    #[serde(rename = "purchase.changed")]
    PurchaseChanged,
    #[serde(rename = "stocktake.changed")]
    StocktakeChanged,
    #[serde(rename = "invoice.changed")]
    InvoiceChanged,
    #[serde(rename = "sale_return.changed")]
    SaleReturnChanged,
    #[serde(rename = "customer.changed")]
    CustomerChanged,
    #[serde(rename = "shift.changed")]
    ShiftChanged,
    #[serde(rename = "cash.changed")]
    CashChanged,
    #[serde(rename = "settings.changed")]
    SettingsChanged,
    #[serde(rename = "user.changed")]
    UserChanged,
    #[serde(rename = "device.changed")]
    DeviceChanged,
    #[serde(rename = "device.revoked")]
    DeviceRevoked,
    #[serde(rename = "heartbeat")]
    Heartbeat,
    #[serde(rename = "resync")]
    Resync,
    #[serde(rename = "server.shutdown")]
    ServerShutdown,
    /// Máy chính đang khôi phục / dữ liệu vừa được thay; kết nối đóng 1012, nối lại sau.
    #[serde(rename = "server.restarted")]
    ServerRestarted,
    #[serde(rename = "session.revoked")]
    SessionRevoked,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "error")]
    Error,
}

impl From<EventKind> for EventKindDto {
    fn from(k: EventKind) -> Self {
        match k {
            EventKind::ProductChanged => EventKindDto::ProductChanged,
            EventKind::PriceChanged => EventKindDto::PriceChanged,
            EventKind::StockChanged => EventKindDto::StockChanged,
            EventKind::CatalogChanged => EventKindDto::CatalogChanged,
            EventKind::SupplierChanged => EventKindDto::SupplierChanged,
            EventKind::PurchaseChanged => EventKindDto::PurchaseChanged,
            EventKind::StocktakeChanged => EventKindDto::StocktakeChanged,
            EventKind::InvoiceChanged => EventKindDto::InvoiceChanged,
            EventKind::SaleReturnChanged => EventKindDto::SaleReturnChanged,
            EventKind::CustomerChanged => EventKindDto::CustomerChanged,
            EventKind::ShiftChanged => EventKindDto::ShiftChanged,
            EventKind::CashChanged => EventKindDto::CashChanged,
            EventKind::SettingsChanged => EventKindDto::SettingsChanged,
            EventKind::UserChanged => EventKindDto::UserChanged,
            EventKind::DeviceChanged => EventKindDto::DeviceChanged,
            EventKind::DeviceRevoked => EventKindDto::DeviceRevoked,
        }
    }
}

/// Một tin sự kiện trên WebSocket. Không mang dữ liệu: client tự gọi lại API theo quyền của
/// mình. Tin điều khiển (`heartbeat`, `resync`, ...) có `ids` rỗng và `origin_device_id` null.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventDto {
    pub kind: EventKindDto,
    /// Id thực thể bị đổi (tối đa 200; `settings.changed` mang **khoá** cài đặt).
    pub ids: Vec<String>,
    /// `true` khi quá nhiều id: làm mới cả loại.
    pub truncated: bool,
    /// `seq` `change_log` lớn nhất của sự kiện (tin điều khiển: `seq` mới nhất máy chính biết).
    pub seq: i64,
    /// Thiết bị gây ra thay đổi.
    pub origin_device_id: Option<String>,
    /// Lúc máy chính phát tin (ISO-8601 UTC).
    pub at: String,
}

/// Tin đầu tiên client gửi (trong 5 giây sau khi nối), mang token thiết bị và token phiên
/// (không bao giờ đặt token trong URL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WsHelloTypeDto {
    Hello,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WsHelloDto {
    #[serde(rename = "type")]
    pub msg_type: WsHelloTypeDto,
    pub device_token: String,
    pub session_token: String,
    /// Bản ứng dụng client (vd. `0.1.0`), ghi vào hiện diện thiết bị.
    #[serde(default)]
    pub app_version: Option<String>,
    /// `seq` cuối client đã thấy (để dành cho M7; hiện server không phát lại).
    #[serde(default)]
    pub last_seq: Option<i64>,
}

/// Trả lời `hello` hợp lệ: kết nối đã được nhận, từ đây server đẩy sự kiện.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WsReadyDto {
    /// Luôn là `ready`.
    pub kind: EventKindDto,
    pub device_id: String,
    pub server_app_version: String,
    /// `seq` `change_log` mới nhất lúc nhận kết nối.
    pub seq: i64,
}

/// Lỗi bắt tay (hiện chỉ có `API_VERSION_MISMATCH`, đi kèm mã đóng 4409).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WsErrorDto {
    /// Luôn là `error`.
    pub kind: EventKindDto,
    pub code: String,
    pub message: String,
    /// Với `API_VERSION_MISMATCH`: `{server, server_app_version}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateUserRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role_id: String,
    pub pin: Option<String>,
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUserRequest {
    pub display_name: Option<String>,
    pub role_id: Option<String>,
    pub active: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPasswordRequest {
    pub password: String,
}

/// `pin: null` xoá PIN.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPinRequest {
    pub pin: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PermissionGrantDto {
    /// Khoá quyền, ví dụ `sale.discount`.
    pub permission: String,
    /// Chỉ dùng cho `sale.discount`: mức giảm tối đa (%).
    #[serde(default)]
    pub value: Option<i64>,
}

impl From<PermissionGrant> for PermissionGrantDto {
    fn from(g: PermissionGrant) -> Self {
        PermissionGrantDto {
            permission: g.permission.as_str().to_string(),
            value: g.value,
        }
    }
}

impl PermissionGrantDto {
    pub fn into_core(self) -> Result<PermissionGrant, CoreError> {
        Ok(PermissionGrant {
            permission: self.permission.parse()?,
            value: self.value,
        })
    }
}

pub fn grants_into_core(dtos: Vec<PermissionGrantDto>) -> Result<Vec<PermissionGrant>, CoreError> {
    dtos.into_iter()
        .map(PermissionGrantDto::into_core)
        .collect()
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleDto {
    pub id: String,
    pub name: String,
    pub is_builtin: bool,
    /// Mã vai trò dựng sẵn (`owner`, `cashier`, `warehouse`); vai trò tự tạo là null.
    pub code: Option<String>,
    pub permissions: Vec<PermissionGrantDto>,
}

impl From<RoleInfo> for RoleDto {
    fn from(r: RoleInfo) -> Self {
        RoleDto {
            id: r.id,
            name: r.name,
            is_builtin: r.is_builtin,
            code: r.code,
            permissions: r.permissions.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRoleRequest {
    pub name: String,
    pub permissions: Vec<PermissionGrantDto>,
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateRoleRequest {
    pub name: Option<String>,
    pub permissions: Option<Vec<PermissionGrantDto>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionInfoDto {
    pub key: String,
    /// Nhãn tiếng Việt.
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StoreInfoDto {
    pub store_id: String,
    pub name: String,
    pub address: String,
    pub phone: String,
    /// Logo in trên hoá đơn (PNG xám ≤ 576 × 200, base64); `null` khi chưa có.
    pub logo_png: Option<String>,
}

impl From<StoreInfo> for StoreInfoDto {
    fn from(s: StoreInfo) -> Self {
        StoreInfoDto {
            store_id: s.store_id,
            name: s.name,
            address: s.address,
            phone: s.phone,
            logo_png: s.logo_png,
        }
    }
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStoreRequest {
    pub name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
}

/// Phân biệt trường vắng mặt (`None`: giữ nguyên) với `null` (`Some(None)`: xoá giá trị).
fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

// ===== Ngành hàng, danh mục, nhà cung cấp =====

#[derive(Debug, Serialize, ToSchema)]
pub struct IndustryDto {
    pub id: String,
    pub name: String,
    pub sort: i64,
}

impl From<Industry> for IndustryDto {
    fn from(i: Industry) -> Self {
        IndustryDto {
            id: i.id,
            name: i.name,
            sort: i.sort,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateIndustryRequest {
    pub name: String,
    pub sort: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateIndustryRequest {
    pub name: Option<String>,
    pub sort: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CategoryDto {
    pub id: String,
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i64,
}

impl From<Category> for CategoryDto {
    fn from(c: Category) -> Self {
        CategoryDto {
            id: c.id,
            industry_id: c.industry_id,
            parent_id: c.parent_id,
            name: c.name,
            sort: c.sort,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCategoryRequest {
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: Option<i64>,
}

/// Vắng `parent_id` thì giữ nguyên; `parent_id: null` đưa danh mục về gốc.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCategoryRequest {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub parent_id: Option<Option<String>>,
    pub sort: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub tax_code: Option<String>,
    pub note: String,
    /// Chỉ đọc; bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debt_balance: Option<i64>,
}

impl From<Supplier> for SupplierDto {
    fn from(s: Supplier) -> Self {
        SupplierDto {
            id: s.id,
            code: s.code,
            name: s.name,
            phone: s.phone,
            address: s.address,
            tax_code: s.tax_code,
            note: s.note,
            debt_balance: s.debt_balance,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierPage {
    pub items: Vec<SupplierDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<Supplier>> for SupplierPage {
    fn from(p: Page<Supplier>) -> Self {
        SupplierPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSupplierRequest {
    /// Để trống thì tự sinh `NCC000001`, ...
    pub code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub tax_code: Option<String>,
    pub note: Option<String>,
}

/// Vắng trường thì giữ nguyên; `tax_code: null` xoá mã số thuế.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateSupplierRequest {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub tax_code: Option<Option<String>>,
    pub note: Option<String>,
}

// ===== Khách hàng =====

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub note: String,
    /// Công nợ hiện tại (VND); `> 0` là khách đang nợ cửa hàng. Chỉ đọc.
    pub debt_balance: i64,
    /// UTC ISO.
    pub updated_at: String,
}

impl From<Customer> for CustomerDto {
    fn from(c: Customer) -> Self {
        CustomerDto {
            id: c.id,
            code: c.code,
            name: c.name,
            phone: c.phone,
            address: c.address,
            note: c.note,
            debt_balance: c.debt_balance,
            updated_at: c.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerPage {
    pub items: Vec<CustomerDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<Customer>> for CustomerPage {
    fn from(p: Page<Customer>) -> Self {
        CustomerPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCustomerRequest {
    /// Để trống thì tự sinh `KH000001`, ...
    pub code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub note: Option<String>,
}

/// Vắng trường thì giữ nguyên.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCustomerRequest {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CustomerPaymentRequest {
    /// UUID v7 (chữ thường) do client sinh, nên gửi: gửi lại cùng `id` thì nhận lại phiếu cũ
    /// (200, `replayed: true`) mà không ghi thêm.
    pub id: Option<String>,
    /// VND, lớn hơn 0; được thu vượt nợ.
    pub amount: i64,
    pub method: PayMethodDto,
    /// Tiền vào ca của két (`shift`) hay quỹ cửa hàng (`store_fund`).
    pub source: CashSourceDto,
    pub note: Option<String>,
}

// ===== Sản phẩm =====

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductUnitDto {
    pub id: String,
    pub name: String,
    /// Số phần nghìn đơn vị cơ bản trong một đơn vị này; đơn vị cơ bản có 1000.
    pub factor_milli: i64,
    pub sale_price: i64,
    /// Giá nhập gần nhất; bị bỏ hẳn khỏi JSON nếu người xem thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_purchase_price: Option<i64>,
    pub for_purchase: bool,
    pub for_sale: bool,
    pub is_default_purchase: bool,
    pub is_default_sale: bool,
    pub sort: i64,
    pub barcodes: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductImageDto {
    pub id: String,
    pub sort: i64,
    pub is_primary: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductDto {
    pub id: String,
    pub sku: String,
    pub name: String,
    pub category_id: Option<String>,
    pub brand: Option<String>,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    pub scale_plu: Option<String>,
    pub min_stock_milli: i64,
    pub description: String,
    pub active: bool,
    pub units: Vec<ProductUnitDto>,
    pub images: Vec<ProductImageDto>,
    pub primary_image_id: Option<String>,
    pub updated_at: String,
}

impl ProductDto {
    /// Lọc trường theo quyền của người xem: thiếu `product.view_cost` thì không có giá nhập.
    pub fn from_product(p: Product, actor: &Actor) -> ProductDto {
        let see_cost = actor.permissions.contains(&Permission::ProductViewCost);
        ProductDto {
            id: p.id,
            sku: p.sku,
            name: p.name,
            category_id: p.category_id,
            brand: p.brand,
            base_unit: p.base_unit,
            track_lot: p.track_lot,
            is_weighed: p.is_weighed,
            scale_plu: p.scale_plu,
            min_stock_milli: p.min_stock_milli,
            description: p.description,
            active: p.active,
            units: p
                .units
                .into_iter()
                .map(|u| ProductUnitDto {
                    id: u.id,
                    name: u.name,
                    factor_milli: u.factor_milli,
                    sale_price: u.sale_price,
                    last_purchase_price: see_cost.then_some(u.last_purchase_price),
                    for_purchase: u.for_purchase,
                    for_sale: u.for_sale,
                    is_default_purchase: u.is_default_purchase,
                    is_default_sale: u.is_default_sale,
                    sort: u.sort,
                    barcodes: u.barcodes,
                })
                .collect(),
            images: p
                .images
                .into_iter()
                .map(|i| ProductImageDto {
                    id: i.id,
                    sort: i.sort,
                    is_primary: i.is_primary,
                })
                .collect(),
            primary_image_id: p.primary_image_id,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductListItemDto {
    pub id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub default_sale_unit_name: String,
    pub default_sale_price: i64,
    pub primary_image_id: Option<String>,
    pub active: bool,
}

impl From<ProductListItem> for ProductListItemDto {
    fn from(i: ProductListItem) -> Self {
        ProductListItemDto {
            id: i.id,
            sku: i.sku,
            name: i.name,
            base_unit: i.base_unit,
            default_sale_unit_name: i.default_sale_unit_name,
            default_sale_price: i.default_sale_price,
            primary_image_id: i.primary_image_id,
            active: i.active,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductPage {
    pub items: Vec<ProductListItemDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<ProductListItem>> for ProductPage {
    fn from(p: Page<ProductListItem>) -> Self {
        ProductPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BarcodeHitDto {
    pub product_id: String,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub product_name: String,
    pub primary_image_id: Option<String>,
}

impl From<BarcodeHit> for BarcodeHitDto {
    fn from(h: BarcodeHit) -> Self {
        BarcodeHitDto {
            product_id: h.product_id,
            unit_id: h.unit_id,
            unit_name: h.unit_name,
            factor_milli: h.factor_milli,
            sale_price: h.sale_price,
            product_name: h.product_name,
            primary_image_id: h.primary_image_id,
        }
    }
}

// ===== Mã vạch nội bộ, dữ liệu tem (M6) =====

/// Một mã vạch nội bộ EAN-13 vừa cấp (chỉ giữ chỗ, chưa gắn vào hàng).
#[derive(Debug, Serialize, ToSchema)]
pub struct InternalBarcodeDto {
    pub barcode: String,
}

/// Danh sách id đơn vị tính, tối đa 500.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UnitIdsRequest {
    pub unit_ids: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AssignedBarcodeDto {
    pub product_id: String,
    pub unit_id: String,
    pub barcode: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SkippedUnitDto {
    pub unit_id: String,
    /// Lý do (hiện nguyên văn): đã có mã vạch, hàng cân, đã xoá, không tìm thấy.
    pub reason: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AssignInternalDto {
    pub assigned: Vec<AssignedBarcodeDto>,
    pub skipped: Vec<SkippedUnitDto>,
}

impl AssignInternalDto {
    pub fn new(assigned: Vec<Assigned>, skipped: Vec<Skipped>) -> AssignInternalDto {
        AssignInternalDto {
            assigned: assigned
                .into_iter()
                .map(|a| AssignedBarcodeDto {
                    product_id: a.product_id,
                    unit_id: a.unit_id,
                    barcode: a.barcode,
                })
                .collect(),
            skipped: skipped
                .into_iter()
                .map(|s| SkippedUnitDto {
                    unit_id: s.unit_id,
                    reason: s.reason,
                })
                .collect(),
        }
    }
}

/// Dữ liệu in tem của một đơn vị tính.
#[derive(Debug, Serialize, ToSchema)]
pub struct LabelItemDto {
    pub product_id: String,
    pub unit_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    /// Mã vạch đầu tiên (theo thứ tự tạo) của đơn vị; `null` khi chưa có.
    pub barcode: Option<String>,
    pub is_weighed: bool,
    /// Hàng đang kinh doanh.
    pub active: bool,
    pub for_sale: bool,
}

impl From<LabelItem> for LabelItemDto {
    fn from(i: LabelItem) -> Self {
        LabelItemDto {
            product_id: i.product_id,
            unit_id: i.unit_id,
            sku: i.sku,
            product_name: i.product_name,
            unit_name: i.unit_name,
            factor_milli: i.factor_milli,
            sale_price: i.sale_price,
            barcode: i.barcode,
            is_weighed: i.is_weighed,
            active: i.active,
            for_sale: i.for_sale,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ProductUnitRequest {
    /// Có `id` = sửa đơn vị có sẵn (khi PUT); vắng = đơn vị mới.
    pub id: Option<String>,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    /// Vắng thì giữ giá trị cũ (đơn vị mới: 0). Bị bỏ qua nếu người gọi thiếu `product.view_cost`.
    pub last_purchase_price: Option<i64>,
    pub for_purchase: bool,
    pub for_sale: bool,
    pub is_default_purchase: bool,
    pub is_default_sale: bool,
    #[serde(default)]
    pub barcodes: Vec<String>,
}

fn default_true() -> bool {
    true
}

/// Thân của `POST /products` và `PUT /products/{id}` (PUT thay toàn bộ).
#[derive(Debug, Deserialize, ToSchema)]
pub struct ProductRequest {
    /// Để trống thì tự sinh (tạo mới) hoặc giữ nguyên (sửa).
    pub sku: Option<String>,
    pub name: String,
    pub category_id: Option<String>,
    pub brand: Option<String>,
    pub base_unit: String,
    #[serde(default)]
    pub track_lot: bool,
    #[serde(default)]
    pub is_weighed: bool,
    /// Bắt buộc (4–6 chữ số) khi `is_weighed`, ngược lại phải vắng.
    pub scale_plu: Option<String>,
    #[serde(default)]
    pub min_stock_milli: i64,
    pub description: Option<String>,
    #[serde(default = "default_true")]
    #[schema(default = true)]
    pub active: bool,
    pub units: Vec<ProductUnitRequest>,
}

impl ProductRequest {
    /// Chuyển sang đầu vào của core. Giá nhập chỉ chuyển tiếp khi người gọi có
    /// `product.view_cost`; ngược lại là `None` (giữ giá trị đang lưu).
    pub fn into_input(self, actor: &Actor) -> ProductInput {
        let see_cost = actor.permissions.contains(&Permission::ProductViewCost);
        ProductInput {
            sku: self.sku,
            name: self.name,
            category_id: self.category_id,
            brand: self.brand,
            base_unit: self.base_unit,
            track_lot: self.track_lot,
            is_weighed: self.is_weighed,
            scale_plu: self.scale_plu,
            min_stock_milli: self.min_stock_milli,
            description: self.description,
            active: self.active,
            units: self
                .units
                .into_iter()
                .map(|u| ProductUnitInput {
                    id: u.id,
                    name: u.name,
                    factor_milli: u.factor_milli,
                    sale_price: u.sale_price,
                    last_purchase_price: if see_cost {
                        u.last_purchase_price
                    } else {
                        None
                    },
                    for_purchase: u.for_purchase,
                    for_sale: u.for_sale,
                    is_default_purchase: u.is_default_purchase,
                    is_default_sale: u.is_default_sale,
                    barcodes: u.barcodes,
                })
                .collect(),
        }
    }
}

impl From<pos_core::catalog::images::ProductImage> for ProductImageDto {
    fn from(i: pos_core::catalog::images::ProductImage) -> ProductImageDto {
        ProductImageDto {
            id: i.id,
            sort: i.sort,
            is_primary: i.is_primary,
        }
    }
}

/// Thân `multipart/form-data` của `POST /products/{id}/images`.
#[derive(Debug, ToSchema)]
pub struct UploadImageRequest {
    /// File ảnh JPEG, PNG hoặc WebP, tối đa 10 MB.
    #[schema(value_type = String, format = Binary)]
    pub file: Vec<u8>,
}

/// Nội dung nhị phân của một ảnh JPEG.
#[derive(Debug, ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct ImageBytes(#[allow(dead_code)] pub Vec<u8>);

/// Thân của `PUT /products/{id}/images/order`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ReorderImagesRequest {
    /// Đủ mọi id ảnh của sản phẩm; ảnh đứng đầu là ảnh đại diện.
    pub ids: Vec<String>,
}

// ===== Kho =====

#[derive(Debug, Serialize, ToSchema)]
pub struct UnitFactorDto {
    pub name: String,
    /// Số phần nghìn đơn vị cơ bản trong một đơn vị này.
    pub factor_milli: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StockRowDto {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    /// Tồn theo phần nghìn đơn vị cơ bản.
    pub qty_milli: i64,
    pub min_stock_milli: i64,
    pub below_min: bool,
    /// Giá trị tồn (VND); bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
    /// Giá vốn trên 1 đơn vị cơ bản; bị bỏ hẳn nếu thiếu `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_cost: Option<i64>,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần.
    pub display_units: Vec<UnitFactorDto>,
}

impl From<StockRow> for StockRowDto {
    fn from(r: StockRow) -> Self {
        StockRowDto {
            product_id: r.product_id,
            sku: r.sku,
            name: r.name,
            base_unit: r.base_unit,
            track_lot: r.track_lot,
            qty_milli: r.qty_milli,
            min_stock_milli: r.min_stock_milli,
            below_min: r.below_min,
            value: r.value,
            unit_cost: r.unit_cost,
            display_units: r
                .display_units
                .into_iter()
                .map(|u| UnitFactorDto {
                    name: u.name,
                    factor_milli: u.factor_milli,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StockPage {
    pub items: Vec<StockRowDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<StockRow>> for StockPage {
    fn from(p: Page<StockRow>) -> Self {
        StockPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LotStatusDto {
    Ok,
    Expiring,
    Expired,
}

impl From<LotStatus> for LotStatusDto {
    fn from(s: LotStatus) -> Self {
        match s {
            LotStatus::Ok => LotStatusDto::Ok,
            LotStatus::Expiring => LotStatusDto::Expiring,
            LotStatus::Expired => LotStatusDto::Expired,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LotStockDto {
    /// `null` cho phần tồn không theo lô.
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_milli: i64,
    pub status: LotStatusDto,
    /// Số ngày đến hạn (âm nếu đã hết hạn); `null` nếu không có hạn dùng.
    pub days_left: Option<i64>,
}

impl From<LotStock> for LotStockDto {
    fn from(l: LotStock) -> Self {
        LotStockDto {
            lot_id: l.lot_id,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
            qty_milli: l.qty_milli,
            status: l.status.into(),
            days_left: l.days_left,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LedgerEntryDto {
    pub id: String,
    pub created_at: String,
    pub kind: String,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    pub ref_code: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_delta_milli: i64,
    /// Tồn luỹ kế của sản phẩm sau phát sinh này.
    pub balance_after_milli: i64,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_delta: Option<i64>,
}

impl From<LedgerEntry> for LedgerEntryDto {
    fn from(e: LedgerEntry) -> Self {
        LedgerEntryDto {
            id: e.id,
            created_at: e.created_at,
            kind: e.kind,
            ref_type: e.ref_type,
            ref_id: e.ref_id,
            ref_code: e.ref_code,
            lot_no: e.lot_no,
            expiry_date: e.expiry_date,
            qty_delta_milli: e.qty_delta_milli,
            balance_after_milli: e.balance_after_milli,
            value_delta: e.value_delta,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LedgerPage {
    pub items: Vec<LedgerEntryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<LedgerEntry>> for LedgerPage {
    fn from(p: Page<LedgerEntry>) -> Self {
        LedgerPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExpiringLotDto {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub lot_id: String,
    pub lot_no: Option<String>,
    pub expiry_date: String,
    pub qty_milli: i64,
    /// Số ngày đến hạn; âm nếu đã hết hạn.
    pub days_left: i64,
    pub base_unit: String,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần.
    pub display_units: Vec<UnitFactorDto>,
}

impl From<ExpiringLot> for ExpiringLotDto {
    fn from(l: ExpiringLot) -> Self {
        ExpiringLotDto {
            product_id: l.product_id,
            sku: l.sku,
            name: l.name,
            lot_id: l.lot_id,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
            qty_milli: l.qty_milli,
            days_left: l.days_left,
            base_unit: l.base_unit,
            display_units: l
                .display_units
                .into_iter()
                .map(|u| UnitFactorDto {
                    name: u.name,
                    factor_milli: u.factor_milli,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BalanceMismatchDto {
    pub product_id: String,
    pub lot_id: Option<String>,
    pub expected_qty_milli: i64,
    pub actual_qty_milli: i64,
    pub expected_value: Option<i64>,
    pub actual_value: Option<i64>,
}

impl From<BalanceMismatch> for BalanceMismatchDto {
    fn from(m: BalanceMismatch) -> Self {
        BalanceMismatchDto {
            product_id: m.product_id,
            lot_id: m.lot_id,
            expected_qty_milli: m.expected_qty_milli,
            actual_qty_milli: m.actual_qty_milli,
            expected_value: m.expected_value,
            actual_value: m.actual_value,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InventorySettingsDto {
    /// Số ngày cảnh báo trước hạn dùng, từ 1 đến 365.
    pub expiry_warning_days: i64,
    pub block_expired_sale: bool,
}

impl From<InventorySettings> for InventorySettingsDto {
    fn from(s: InventorySettings) -> Self {
        InventorySettingsDto {
            expiry_warning_days: s.expiry_warning_days,
            block_expired_sale: s.block_expired_sale,
        }
    }
}

impl From<InventorySettingsDto> for InventorySettings {
    fn from(s: InventorySettingsDto) -> Self {
        InventorySettings {
            expiry_warning_days: s.expiry_warning_days,
            block_expired_sale: s.block_expired_sale,
        }
    }
}

// ===== Phiếu nhập hàng =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PayMethodDto {
    Cash,
    Transfer,
}

impl From<PayMethod> for PayMethodDto {
    fn from(m: PayMethod) -> Self {
        match m {
            PayMethod::Cash => PayMethodDto::Cash,
            PayMethod::Transfer => PayMethodDto::Transfer,
        }
    }
}

impl From<PayMethodDto> for PayMethod {
    fn from(m: PayMethodDto) -> Self {
        match m {
            PayMethodDto::Cash => PayMethod::Cash,
            PayMethodDto::Transfer => PayMethod::Transfer,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PurchaseStatusDto {
    Draft,
    Completed,
    Cancelled,
}

impl From<PurchaseStatus> for PurchaseStatusDto {
    fn from(s: PurchaseStatus) -> Self {
        match s {
            PurchaseStatus::Draft => PurchaseStatusDto::Draft,
            PurchaseStatus::Completed => PurchaseStatusDto::Completed,
            PurchaseStatus::Cancelled => PurchaseStatusDto::Cancelled,
        }
    }
}

impl From<PurchaseStatusDto> for PurchaseStatus {
    fn from(s: PurchaseStatusDto) -> Self {
        match s {
            PurchaseStatusDto::Draft => PurchaseStatus::Draft,
            PurchaseStatusDto::Completed => PurchaseStatus::Completed,
            PurchaseStatusDto::Cancelled => PurchaseStatus::Cancelled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseLineDto {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub track_lot: bool,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub qty_milli: i64,
    /// Giá nhập; bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_price: Option<i64>,
    /// Chiết khấu dòng; bị bỏ hẳn nếu thiếu `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount: Option<i64>,
    /// Thành tiền; bị bỏ hẳn nếu thiếu `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_total: Option<i64>,
    pub lot_no: Option<String>,
    /// `YYYY-MM-DD`.
    pub expiry_date: Option<String>,
}

impl From<PurchaseLine> for PurchaseLineDto {
    fn from(l: PurchaseLine) -> Self {
        PurchaseLineDto {
            id: l.id,
            product_id: l.product_id,
            sku: l.sku,
            product_name: l.product_name,
            track_lot: l.track_lot,
            unit_id: l.unit_id,
            unit_name: l.unit_name,
            factor_milli: l.factor_milli,
            qty_milli: l.qty_milli,
            unit_price: l.unit_price,
            discount: l.discount,
            line_total: l.line_total,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseDto {
    pub id: String,
    pub code: String,
    pub status: PurchaseStatusDto,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    /// Các trường tiền (`subtotal`, `discount`, `total`, `paid`, `debt`) bị bỏ hẳn khỏi JSON
    /// nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtotal: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discount: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paid: Option<i64>,
    pub paid_method: PayMethodDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debt: Option<i64>,
    pub note: String,
    pub lines: Vec<PurchaseLineDto>,
    pub created_by_name: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
}

impl From<PurchaseOrder> for PurchaseDto {
    fn from(o: PurchaseOrder) -> Self {
        PurchaseDto {
            id: o.id,
            code: o.code,
            status: o.status.into(),
            supplier_id: o.supplier_id,
            supplier_name: o.supplier_name,
            subtotal: o.subtotal,
            discount: o.discount,
            total: o.total,
            paid: o.paid,
            paid_method: o.paid_method.into(),
            debt: o.debt,
            note: o.note,
            lines: o.lines.into_iter().map(Into::into).collect(),
            created_by_name: o.created_by_name,
            created_at: o.created_at,
            completed_at: o.completed_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseSummaryDto {
    pub id: String,
    pub code: String,
    pub status: PurchaseStatusDto,
    pub supplier_name: Option<String>,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    pub line_count: i64,
    pub created_at: String,
    pub completed_at: Option<String>,
}

impl From<PurchaseSummary> for PurchaseSummaryDto {
    fn from(s: PurchaseSummary) -> Self {
        PurchaseSummaryDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            supplier_name: s.supplier_name,
            total: s.total,
            line_count: s.line_count,
            created_at: s.created_at,
            completed_at: s.completed_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchasePage {
    pub items: Vec<PurchaseSummaryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<PurchaseSummary>> for PurchasePage {
    fn from(p: Page<PurchaseSummary>) -> Self {
        PurchasePage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreatePurchaseRequest {
    pub supplier_id: Option<String>,
    pub note: Option<String>,
}

/// Vắng trường thì giữ nguyên; `supplier_id: null` bỏ chọn nhà cung cấp.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdatePurchaseRequest {
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub supplier_id: Option<Option<String>>,
    /// Chiết khấu cả phiếu (VND), từ 0 đến tổng tiền hàng.
    pub discount: Option<i64>,
    /// Số đã trả NCC (VND), từ 0 đến tổng thanh toán.
    pub paid: Option<i64>,
    pub paid_method: Option<PayMethodDto>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddPurchaseLineRequest {
    pub product_id: String,
    /// Bỏ trống thì dùng đơn vị nhập mặc định.
    pub unit_id: Option<String>,
    pub qty_milli: i64,
    /// Bỏ trống thì dùng giá nhập gần nhất của đơn vị; khác giá đó cần quyền `purchase.edit_cost`.
    pub unit_price: Option<i64>,
    /// Chiết khấu dòng (VND), mặc định 0.
    pub discount: Option<i64>,
    pub lot_no: Option<String>,
    /// `YYYY-MM-DD`; bắt buộc với hàng theo lô khi hoàn thành.
    pub expiry_date: Option<String>,
    /// UUID do client sinh để gửi lại an toàn khi mất phản hồi. Gửi lại cùng id cho cùng phiếu
    /// thì không ghi gì và trả phiếu hiện tại; id đã dùng cho thao tác / phiếu khác hoặc không
    /// phải UUID trả `VALIDATION_FAILED` (`request_id`). Giữ 7 ngày.
    pub request_id: Option<String>,
    /// `true`: cộng vào dòng cùng (hàng, đơn vị, số lô, hạn dùng, đơn giá) không chiết khấu thay vì
    /// thêm dòng mới (dòng có chiết khấu không gộp). Mặc định `false`.
    #[serde(default)]
    pub merge: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScanPurchaseRequest {
    pub barcode: String,
    pub qty_milli: i64,
    /// UUID do client sinh để gửi lại an toàn khi mất phản hồi. Gửi lại cùng id cho cùng phiếu
    /// thì không cộng thêm và trả phiếu hiện tại; id đã dùng cho thao tác / phiếu khác hoặc không
    /// phải UUID trả `VALIDATION_FAILED` (`request_id`). Giữ 7 ngày.
    pub request_id: Option<String>,
}

/// Vắng trường thì giữ nguyên; `lot_no` / `expiry_date` là `null` thì xoá giá trị.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdatePurchaseLineRequest {
    pub unit_id: Option<String>,
    pub qty_milli: Option<i64>,
    pub unit_price: Option<i64>,
    pub discount: Option<i64>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub lot_no: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub expiry_date: Option<Option<String>>,
}

// ===== Trả hàng NCC và công nợ NCC =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefundMethodDto {
    /// Trừ vào công nợ NCC.
    Debt,
    Cash,
    Transfer,
}

impl From<RefundMethod> for RefundMethodDto {
    fn from(m: RefundMethod) -> Self {
        match m {
            RefundMethod::Debt => RefundMethodDto::Debt,
            RefundMethod::Cash => RefundMethodDto::Cash,
            RefundMethod::Transfer => RefundMethodDto::Transfer,
        }
    }
}

impl From<RefundMethodDto> for RefundMethod {
    fn from(m: RefundMethodDto) -> Self {
        match m {
            RefundMethodDto::Debt => RefundMethod::Debt,
            RefundMethodDto::Cash => RefundMethod::Cash,
            RefundMethodDto::Transfer => RefundMethod::Transfer,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReturnStatusDto {
    Completed,
    Cancelled,
}

impl From<ReturnStatus> for ReturnStatusDto {
    fn from(s: ReturnStatus) -> Self {
        match s {
            ReturnStatus::Completed => ReturnStatusDto::Completed,
            ReturnStatus::Cancelled => ReturnStatusDto::Cancelled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnLineDto {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_id: String,
    pub unit_name: String,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    pub qty_milli: i64,
    /// `unit_price` và `line_total` bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_price: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_total: Option<i64>,
}

impl From<ReturnLine> for ReturnLineDto {
    fn from(l: ReturnLine) -> Self {
        ReturnLineDto {
            id: l.id,
            product_id: l.product_id,
            sku: l.sku,
            product_name: l.product_name,
            unit_id: l.unit_id,
            unit_name: l.unit_name,
            lot_id: l.lot_id,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
            qty_milli: l.qty_milli,
            unit_price: l.unit_price,
            line_total: l.line_total,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseReturnDto {
    pub id: String,
    pub code: String,
    pub status: ReturnStatusDto,
    pub supplier_id: String,
    pub supplier_name: String,
    pub purchase_order_id: Option<String>,
    pub purchase_order_code: Option<String>,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    pub refund_method: RefundMethodDto,
    pub note: String,
    pub lines: Vec<ReturnLineDto>,
    pub created_at: String,
}

impl From<PurchaseReturn> for PurchaseReturnDto {
    fn from(r: PurchaseReturn) -> Self {
        PurchaseReturnDto {
            id: r.id,
            code: r.code,
            status: r.status.into(),
            supplier_id: r.supplier_id,
            supplier_name: r.supplier_name,
            purchase_order_id: r.purchase_order_id,
            purchase_order_code: r.purchase_order_code,
            total: r.total,
            refund_method: r.refund_method.into(),
            note: r.note,
            lines: r.lines.into_iter().map(Into::into).collect(),
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReturnSummaryDto {
    pub id: String,
    pub code: String,
    pub status: ReturnStatusDto,
    pub supplier_id: String,
    pub supplier_name: String,
    pub purchase_order_code: Option<String>,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    pub refund_method: RefundMethodDto,
    pub line_count: i64,
    pub created_at: String,
}

impl From<ReturnSummary> for ReturnSummaryDto {
    fn from(s: ReturnSummary) -> Self {
        ReturnSummaryDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            supplier_id: s.supplier_id,
            supplier_name: s.supplier_name,
            purchase_order_code: s.purchase_order_code,
            total: s.total,
            refund_method: s.refund_method.into(),
            line_count: s.line_count,
            created_at: s.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PurchaseReturnPage {
    pub items: Vec<ReturnSummaryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<ReturnSummary>> for PurchaseReturnPage {
    fn from(p: Page<ReturnSummary>) -> Self {
        PurchaseReturnPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReturnLineRequest {
    pub product_id: String,
    pub unit_id: String,
    /// Bắt buộc với hàng theo lô; không được có với hàng không theo lô.
    pub lot_id: Option<String>,
    pub qty_milli: i64,
    /// Giá trả theo đơn vị `unit_id` (VND). Bỏ trống: giá trên phiếu nhập gốc (cùng hàng, cùng
    /// đơn vị), không có thì giá nhập gần nhất của đơn vị.
    pub unit_price: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreatePurchaseReturnRequest {
    pub supplier_id: String,
    /// Trả theo phiếu nhập đã hoàn thành của cùng NCC; số lượng bị chặn bởi đã nhập trừ đã trả.
    pub purchase_order_id: Option<String>,
    pub refund_method: RefundMethodDto,
    pub note: Option<String>,
    pub lines: Vec<ReturnLineRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SupplierPaymentRequest {
    /// UUID v7 (chữ thường) do client sinh, nên gửi: gửi lại cùng `id` thì nhận lại phiếu cũ
    /// (200, `replayed: true`) mà không ghi thêm.
    pub id: Option<String>,
    /// VND, lớn hơn 0; được phép trả vượt nợ.
    pub amount: i64,
    pub method: PayMethodDto,
    pub note: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashEntryDto {
    pub id: String,
    pub code: String,
    /// `receipt` (phiếu thu) hoặc `payment` (phiếu chi).
    pub kind: String,
    pub method: PayMethodDto,
    pub amount: i64,
    pub category: String,
    /// `YYYY-MM-DD` theo giờ máy.
    pub entry_date: String,
    /// Ca của két; `null` = quỹ cửa hàng.
    pub shift_id: Option<String>,
    pub note: String,
    /// UTC ISO.
    pub created_at: String,
    /// `true` khi gửi lại `id` client đã có: phiếu cũ, không ghi thêm (thu nợ khách, phiếu tay).
    pub replayed: bool,
}

impl From<CashEntry> for CashEntryDto {
    fn from(e: CashEntry) -> Self {
        CashEntryDto {
            id: e.id,
            code: e.code,
            kind: e.kind.as_str().to_string(),
            method: e.method.into(),
            amount: e.amount,
            category: e.category,
            entry_date: e.entry_date,
            shift_id: e.shift_id,
            note: e.note,
            created_at: e.created_at,
            replayed: e.replayed,
        }
    }
}

// ===== Ca và sổ quỹ =====

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftTotalsDto {
    pub cash_receipts: i64,
    pub cash_payments: i64,
    pub transfer_receipts: i64,
    pub transfer_payments: i64,
    /// Số hoá đơn đã hoàn thành của ca.
    pub invoice_count: i64,
    /// Tiền mặt phải có: `opening_cash + cash_receipts − cash_payments`.
    pub expected_cash: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftDto {
    pub id: String,
    pub device_id: String,
    pub device_name: String,
    pub opened_by: Option<String>,
    pub opened_by_name: Option<String>,
    /// UTC ISO.
    pub opened_at: String,
    pub opening_cash: i64,
    pub closed_by: Option<String>,
    pub closed_by_name: Option<String>,
    /// `null` khi ca còn mở.
    pub closed_at: Option<String>,
    /// Tiền phải có lúc chốt ca; `null` khi ca còn mở.
    pub expected_cash: Option<i64>,
    pub counted_cash: Option<i64>,
    /// `counted_cash − expected_cash`, có thể âm.
    pub diff: Option<i64>,
    pub handed_to_store_fund: i64,
    pub note: String,
    pub totals: ShiftTotalsDto,
}

impl From<Shift> for ShiftDto {
    fn from(s: Shift) -> Self {
        let t = s.totals;
        ShiftDto {
            id: s.id,
            device_id: s.device_id,
            device_name: s.device_name,
            opened_by: s.opened_by,
            opened_by_name: s.opened_by_name,
            opened_at: s.opened_at,
            opening_cash: s.opening_cash,
            closed_by: s.closed_by,
            closed_by_name: s.closed_by_name,
            closed_at: s.closed_at,
            expected_cash: s.expected_cash,
            counted_cash: s.counted_cash,
            diff: s.diff,
            handed_to_store_fund: s.handed_to_store_fund,
            note: s.note,
            totals: ShiftTotalsDto {
                cash_receipts: t.cash_receipts,
                cash_payments: t.cash_payments,
                transfer_receipts: t.transfer_receipts,
                transfer_payments: t.transfer_payments,
                invoice_count: t.invoice_count,
                expected_cash: t.expected_cash,
            },
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftPage {
    pub items: Vec<ShiftDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<Shift>> for ShiftPage {
    fn from(p: Page<Shift>) -> Self {
        ShiftPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct OpenShiftRequest {
    /// Tiền đầu ca trong két (VND, >= 0).
    pub opening_cash: i64,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CloseShiftRequest {
    /// Tiền đếm được trong két.
    pub counted_cash: i64,
    /// Số tiền nộp về quỹ cửa hàng, từ 0 đến `counted_cash`; mặc định 0.
    #[serde(default)]
    pub handed_to_store_fund: i64,
    /// Trống thì giữ ghi chú lúc mở ca.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CashSourceDto {
    /// Ca đang mở của két (thiết bị đang gọi).
    Shift,
    /// Quỹ cửa hàng.
    StoreFund,
}

impl From<CashSourceDto> for CashSource {
    fn from(s: CashSourceDto) -> Self {
        match s {
            CashSourceDto::Shift => CashSource::Shift,
            CashSourceDto::StoreFund => CashSource::StoreFund,
        }
    }
}

/// Phiếu thu / chi lập tay. Không huỷ được: ghi sai thì lập phiếu ngược kèm ghi chú.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ManualCashEntryRequest {
    /// UUID v7 (chữ thường) do client sinh, nên gửi: gửi lại cùng `id` thì nhận lại phiếu cũ
    /// (200, `replayed: true`) mà không ghi thêm.
    pub id: Option<String>,
    /// `receipt` (phiếu thu) hoặc `payment` (phiếu chi).
    pub kind: String,
    pub method: PayMethodDto,
    /// VND, lớn hơn 0.
    pub amount: i64,
    pub source: CashSourceDto,
    /// `customer`, `supplier` hoặc `other`.
    pub partner_type: Option<String>,
    /// Bắt buộc khi `partner_type` là `customer` hoặc `supplier`.
    pub partner_id: Option<String>,
    /// Bắt buộc, tối đa 500 ký tự.
    pub note: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashBookEntryDto {
    pub id: String,
    pub code: String,
    /// `receipt` hoặc `payment`.
    pub kind: String,
    pub method: PayMethodDto,
    pub amount: i64,
    pub category: String,
    /// `YYYY-MM-DD` theo giờ máy.
    pub entry_date: String,
    /// UTC ISO.
    pub created_at: String,
    /// `null` = quỹ cửa hàng.
    pub shift_id: Option<String>,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    /// Mã chứng từ gốc; với `ref_type` `shift` là tên két và giờ mở ca.
    pub ref_code: Option<String>,
    pub partner_name: Option<String>,
    pub note: String,
    /// `null` với phiếu lập trước M3.
    pub created_by_name: Option<String>,
}

impl From<CashBookEntry> for CashBookEntryDto {
    fn from(e: CashBookEntry) -> Self {
        CashBookEntryDto {
            id: e.id,
            code: e.code,
            kind: e.kind.as_str().to_string(),
            method: e.method.into(),
            amount: e.amount,
            category: e.category,
            entry_date: e.entry_date,
            created_at: e.created_at,
            shift_id: e.shift_id,
            ref_type: e.ref_type,
            ref_id: e.ref_id,
            ref_code: e.ref_code,
            partner_name: e.partner_name,
            note: e.note,
            created_by_name: e.created_by_name,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashTotalsDto {
    pub receipts_cash: i64,
    pub payments_cash: i64,
    pub receipts_transfer: i64,
    pub payments_transfer: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CashBookDto {
    pub items: Vec<CashBookEntryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
    /// Tổng trên toàn bộ bộ lọc (không theo trang). Với `fund=all` (không lọc `category`) không
    /// tính phiếu `fund_transfer` (nộp quỹ lúc chốt ca, nếu không sẽ đếm trùng hai lần).
    pub totals: CashTotalsDto,
    /// Số dư tiền mặt của quỹ cửa hàng (mọi thời điểm, không theo bộ lọc). Bị bỏ khỏi JSON khi
    /// người xem thiếu `cash.view_all_shifts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_fund_cash_balance: Option<i64>,
}

impl From<CashBook> for CashBookDto {
    fn from(b: CashBook) -> Self {
        let t = b.totals;
        CashBookDto {
            items: b.page.items.into_iter().map(Into::into).collect(),
            next_cursor: b.page.next_cursor,
            totals: CashTotalsDto {
                receipts_cash: t.receipts_cash,
                payments_cash: t.payments_cash,
                receipts_transfer: t.receipts_transfer,
                payments_transfer: t.payments_transfer,
            },
            store_fund_cash_balance: b.store_fund_cash_balance,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DebtEntryDto {
    pub id: String,
    pub created_at: String,
    /// `opening`, `purchase`, `purchase_return`, `payment`, `purchase_cancel`,
    /// `purchase_return_cancel`.
    pub kind: String,
    /// `> 0` là cửa hàng nợ thêm NCC.
    pub delta: i64,
    pub balance_after: i64,
    pub ref_type: Option<String>,
    pub ref_id: Option<String>,
    pub ref_code: Option<String>,
    pub note: String,
}

impl From<DebtEntry> for DebtEntryDto {
    fn from(d: DebtEntry) -> Self {
        DebtEntryDto {
            id: d.id,
            created_at: d.created_at,
            kind: d.kind,
            delta: d.delta,
            balance_after: d.balance_after,
            ref_type: d.ref_type,
            ref_id: d.ref_id,
            ref_code: d.ref_code,
            note: d.note,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DebtPage {
    pub items: Vec<DebtEntryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<DebtEntry>> for DebtPage {
    fn from(p: Page<DebtEntry>) -> Self {
        DebtPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

// ===== Kiểm kho =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StocktakeStatusDto {
    Counting,
    Balanced,
    Cancelled,
}

impl From<StocktakeStatus> for StocktakeStatusDto {
    fn from(s: StocktakeStatus) -> Self {
        match s {
            StocktakeStatus::Counting => StocktakeStatusDto::Counting,
            StocktakeStatus::Balanced => StocktakeStatusDto::Balanced,
            StocktakeStatus::Cancelled => StocktakeStatusDto::Cancelled,
        }
    }
}

impl From<StocktakeStatusDto> for StocktakeStatus {
    fn from(s: StocktakeStatusDto) -> Self {
        match s {
            StocktakeStatusDto::Counting => StocktakeStatus::Counting,
            StocktakeStatusDto::Balanced => StocktakeStatus::Balanced,
            StocktakeStatusDto::Cancelled => StocktakeStatus::Cancelled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StocktakeLineDto {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    /// Theo đơn vị cơ bản; `null` = chưa đếm.
    pub counted_qty_milli: Option<i64>,
    pub counted_at: Option<String>,
    /// Tồn hệ thống lúc đếm; bị bỏ hẳn khỏi JSON nếu thiếu quyền `stocktake.balance` (đếm mù).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_qty_milli: Option<i64>,
    /// `đếm − tồn lúc đếm`; bị bỏ hẳn nếu thiếu `stocktake.balance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_milli: Option<i64>,
}

impl From<StocktakeLine> for StocktakeLineDto {
    fn from(l: StocktakeLine) -> Self {
        StocktakeLineDto {
            id: l.id,
            product_id: l.product_id,
            sku: l.sku,
            name: l.name,
            base_unit: l.base_unit,
            track_lot: l.track_lot,
            lot_id: l.lot_id,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
            counted_qty_milli: l.counted_qty_milli,
            counted_at: l.counted_at,
            system_qty_milli: l.system_qty_milli,
            diff_milli: l.diff_milli,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StocktakeDto {
    pub id: String,
    pub code: String,
    pub status: StocktakeStatusDto,
    pub scope_note: String,
    pub category_id: Option<String>,
    pub lines: Vec<StocktakeLineDto>,
    pub created_by_name: Option<String>,
    pub created_at: String,
    pub balanced_at: Option<String>,
}

impl From<Stocktake> for StocktakeDto {
    fn from(s: Stocktake) -> Self {
        StocktakeDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            scope_note: s.scope_note,
            category_id: s.category_id,
            lines: s.lines.into_iter().map(Into::into).collect(),
            created_by_name: s.created_by_name,
            created_at: s.created_at,
            balanced_at: s.balanced_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StocktakeSummaryDto {
    pub id: String,
    pub code: String,
    pub status: StocktakeStatusDto,
    pub scope_note: String,
    pub line_count: i64,
    pub counted_count: i64,
    pub created_at: String,
    pub balanced_at: Option<String>,
}

impl From<StocktakeSummary> for StocktakeSummaryDto {
    fn from(s: StocktakeSummary) -> Self {
        StocktakeSummaryDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            scope_note: s.scope_note,
            line_count: s.line_count,
            counted_count: s.counted_count,
            created_at: s.created_at,
            balanced_at: s.balanced_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StocktakePage {
    pub items: Vec<StocktakeSummaryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<StocktakeSummary>> for StocktakePage {
    fn from(p: Page<StocktakeSummary>) -> Self {
        StocktakePage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateStocktakeRequest {
    pub scope_note: Option<String>,
    /// Có thì tạo sẵn dòng cho mọi (hàng, lô) còn tồn của danh mục này và danh mục con.
    pub category_id: Option<String>,
}

/// Quét một mặt hàng vào phiếu kiểm. Cần `barcode` hoặc `product_id`. Hàng theo lô: truyền
/// `lot_id` (lô đã có) hoặc `expiry_date` (+ `lot_no`); lô chưa tồn tại chỉ được tạo lúc cân bằng.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ScanStocktakeRequest {
    pub barcode: Option<String>,
    pub product_id: Option<String>,
    /// Đơn vị của `qty_milli` khi không có mã vạch; bỏ trống thì đơn vị cơ bản.
    pub unit_id: Option<String>,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    /// `YYYY-MM-DD`.
    pub expiry_date: Option<String>,
    /// Theo đơn vị quét, phải lớn hơn 0; mặc định 1000 (một đơn vị).
    pub qty_milli: Option<i64>,
    /// UUID do client sinh để gửi lại an toàn khi mất phản hồi. Gửi lại cùng id cho cùng phiếu
    /// thì không cộng thêm và trả phiếu hiện tại; id đã dùng cho thao tác / phiếu khác hoặc không
    /// phải UUID trả `VALIDATION_FAILED` (`request_id`). Giữ 7 ngày.
    pub request_id: Option<String>,
}

/// Đặt số đếm tuyệt đối theo đơn vị cơ bản. Trường bắt buộc: số (>= 0) để đặt, `null` để đánh
/// dấu chưa đếm; vắng trường trả `VALIDATION_FAILED` (`counted_qty_milli`).
#[derive(Debug, Deserialize, ToSchema)]
pub struct SetStocktakeCountRequest {
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<i64>, nullable, required = true)]
    pub counted_qty_milli: Option<Option<i64>>,
}

// ===== Nhập / xuất Excel =====

/// Thân `multipart/form-data` của `POST /imports/preview` và `POST /imports/commit`.
#[derive(Debug, ToSchema)]
pub struct ImportFileRequest {
    /// File Excel `.xlsx` theo mẫu, tối đa 10 MB.
    #[schema(value_type = String, format = Binary)]
    pub file: Vec<u8>,
}

/// Nội dung nhị phân của một file Excel `.xlsx`.
#[derive(Debug, ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct XlsxBytes(#[allow(dead_code)] pub Vec<u8>);

/// Một lỗi ở một ô (hoặc cả dòng khi `column` là `null`).
#[derive(Debug, Serialize, ToSchema)]
pub struct ImportIssueDto {
    /// Tên sheet, ví dụ `HangHoa`; rỗng với thông báo chung của báo cáo.
    pub sheet: String,
    /// Số dòng theo Excel (dòng 1 là tiêu đề).
    pub row: u32,
    /// Tiêu đề cột; `null` khi lỗi của cả dòng.
    pub column: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ImportCountsDto {
    pub industries_created: u32,
    pub categories_created: u32,
    pub suppliers_created: u32,
    pub suppliers_updated: u32,
    pub customers_created: u32,
    pub customers_updated: u32,
    pub products_created: u32,
    pub products_updated: u32,
    pub opening_stock_rows: u32,
    /// Dòng nợ đầu kỳ của nhà cung cấp.
    pub opening_debt_rows: u32,
    /// Dòng nợ đầu kỳ của khách hàng.
    pub opening_customer_debt_rows: u32,
}

/// Kết quả kiểm tra (`preview`) hoặc nhập (`commit`).
#[derive(Debug, Serialize, ToSchema)]
pub struct ImportReportDto {
    /// `true` khi không có lỗi; với `commit` nghĩa là đã ghi xong. `false` thì không ghi gì.
    pub ok: bool,
    pub counts: ImportCountsDto,
    pub errors: Vec<ImportIssueDto>,
}

impl From<ImportReport> for ImportReportDto {
    fn from(r: ImportReport) -> Self {
        let c = r.counts;
        ImportReportDto {
            ok: r.ok,
            counts: ImportCountsDto {
                industries_created: c.industries_created,
                categories_created: c.categories_created,
                suppliers_created: c.suppliers_created,
                suppliers_updated: c.suppliers_updated,
                customers_created: c.customers_created,
                customers_updated: c.customers_updated,
                products_created: c.products_created,
                products_updated: c.products_updated,
                opening_stock_rows: c.opening_stock_rows,
                opening_debt_rows: c.opening_debt_rows,
                opening_customer_debt_rows: c.opening_customer_debt_rows,
            },
            errors: r
                .errors
                .into_iter()
                .map(|e| ImportIssueDto {
                    sheet: e.sheet,
                    row: e.row,
                    column: e.column,
                    message: e.message,
                })
                .collect(),
        }
    }
}

// ===== Cài đặt bán hàng =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScaleValueKindDto {
    /// Phần giá trị trên tem là khối lượng (kg).
    Weight,
    /// Phần giá trị trên tem là thành tiền.
    Price,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ScaleSettingsDto {
    pub enabled: bool,
    /// Tiền tố mã cân, mỗi tiền tố đúng 2 chữ số và bắt đầu bằng 2.
    pub prefixes: Vec<String>,
    /// Số chữ số của mã PLU, từ 4 đến 6.
    pub plu_len: u8,
    pub value_kind: ScaleValueKindDto,
    /// Số chữ số thập phân của phần giá trị, từ 0 đến 3.
    pub value_decimals: u8,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct VietQrSettingsDto {
    /// Mã BIN ngân hàng, đúng 6 chữ số.
    pub bank_bin: String,
    /// Số tài khoản, 1–19 ký tự chữ số hoặc chữ in hoa.
    pub account_no: String,
    /// Tên chủ tài khoản, in hoa không dấu, tối đa 50 ký tự.
    pub account_name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ReceiptSettingsDto {
    /// Dòng chữ cuối hoá đơn, tối đa 200 ký tự.
    pub footer: String,
    pub show_barcode: bool,
    pub show_transfer_qr: bool,
    /// In logo cửa hàng (nếu đã tải lên) ở đầu hoá đơn. Không gửi thì là `true`.
    #[serde(default = "default_true")]
    #[schema(required = true)]
    pub show_logo: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SalesSettingsDto {
    /// Cho phép bán vượt tồn (người bán còn cần quyền `sale.sell_out_of_stock`).
    pub allow_sell_beyond_stock: bool,
    pub scale: ScaleSettingsDto,
    /// Tiền tố mã vạch nội bộ (2 chữ số, bắt đầu bằng 2; mặc định `29`), không được trùng tiền
    /// tố mã cân. Không gửi thì là `29`.
    #[serde(default = "default_internal_prefix")]
    #[schema(required = true)]
    pub internal_prefix: String,
    /// Không có = chưa cấu hình VietQR.
    pub vietqr: Option<VietQrSettingsDto>,
    pub receipt: ReceiptSettingsDto,
}

fn default_internal_prefix() -> String {
    pos_core::sales::settings::DEFAULT_INTERNAL_PREFIX.to_string()
}

impl From<SalesSettings> for SalesSettingsDto {
    fn from(s: SalesSettings) -> Self {
        SalesSettingsDto {
            allow_sell_beyond_stock: s.allow_sell_beyond_stock,
            scale: ScaleSettingsDto {
                enabled: s.scale.enabled,
                prefixes: s.scale.prefixes,
                plu_len: s.scale.plu_len,
                value_kind: match s.scale.value_kind {
                    ScaleValueKind::Weight => ScaleValueKindDto::Weight,
                    ScaleValueKind::Price => ScaleValueKindDto::Price,
                },
                value_decimals: s.scale.value_decimals,
            },
            internal_prefix: s.internal_prefix,
            vietqr: s.vietqr.map(|q| VietQrSettingsDto {
                bank_bin: q.bank_bin,
                account_no: q.account_no,
                account_name: q.account_name,
            }),
            receipt: ReceiptSettingsDto {
                footer: s.receipt.footer,
                show_barcode: s.receipt.show_barcode,
                show_transfer_qr: s.receipt.show_transfer_qr,
                show_logo: s.receipt.show_logo,
            },
        }
    }
}

impl From<SalesSettingsDto> for SalesSettings {
    fn from(s: SalesSettingsDto) -> Self {
        SalesSettings {
            allow_sell_beyond_stock: s.allow_sell_beyond_stock,
            scale: ScaleSettings {
                enabled: s.scale.enabled,
                prefixes: s.scale.prefixes,
                plu_len: s.scale.plu_len,
                value_kind: match s.scale.value_kind {
                    ScaleValueKindDto::Weight => ScaleValueKind::Weight,
                    ScaleValueKindDto::Price => ScaleValueKind::Price,
                },
                value_decimals: s.scale.value_decimals,
            },
            internal_prefix: s.internal_prefix,
            vietqr: s.vietqr.map(|q| VietQrSettings {
                bank_bin: q.bank_bin,
                account_no: q.account_no,
                account_name: q.account_name,
            }),
            receipt: ReceiptSettings {
                footer: s.receipt.footer,
                show_barcode: s.receipt.show_barcode,
                show_transfer_qr: s.receipt.show_transfer_qr,
                show_logo: s.receipt.show_logo,
            },
        }
    }
}

// ===== Máy in (theo thiết bị) =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrinterKindDto {
    /// Chưa cấu hình, không in.
    None,
    /// Máy in mạng, gửi qua TCP (mặc định cổng 9100).
    Network,
    /// Máy in của hệ điều hành (USB / chia sẻ), gửi job RAW.
    System,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PaperDto {
    /// 58 mm, 384 chấm.
    Mm58,
    /// 80 mm, 576 chấm.
    Mm80,
}

/// Cấu hình máy in của thiết bị đang gọi API.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PrinterConfigDto {
    pub kind: PrinterKindDto,
    /// `host:port` khi `kind = network` (thiếu cổng thì 9100); lưu dạng đã chuẩn hoá.
    pub address: String,
    /// Tên máy in của hệ điều hành khi `kind = system`.
    pub system_name: String,
    pub paper: PaperDto,
    /// Tự in sau khi thanh toán.
    pub auto_print: bool,
    /// Mở ngăn kéo đựng tiền khi in hoá đơn có tiền mặt.
    pub open_drawer: bool,
    /// Số bản in, 1..=3.
    pub copies: u8,
}

impl From<PrinterConfig> for PrinterConfigDto {
    fn from(c: PrinterConfig) -> Self {
        PrinterConfigDto {
            kind: match c.kind {
                PrinterKind::None => PrinterKindDto::None,
                PrinterKind::Network => PrinterKindDto::Network,
                PrinterKind::System => PrinterKindDto::System,
            },
            address: c.address,
            system_name: c.system_name,
            paper: match c.paper {
                Paper::Mm58 => PaperDto::Mm58,
                Paper::Mm80 => PaperDto::Mm80,
            },
            auto_print: c.auto_print,
            open_drawer: c.open_drawer,
            copies: c.copies,
        }
    }
}

impl From<PrinterConfigDto> for PrinterConfig {
    fn from(c: PrinterConfigDto) -> Self {
        PrinterConfig {
            kind: match c.kind {
                PrinterKindDto::None => PrinterKind::None,
                PrinterKindDto::Network => PrinterKind::Network,
                PrinterKindDto::System => PrinterKind::System,
            },
            address: c.address,
            system_name: c.system_name,
            paper: match c.paper {
                PaperDto::Mm58 => Paper::Mm58,
                PaperDto::Mm80 => Paper::Mm80,
            },
            auto_print: c.auto_print,
            open_drawer: c.open_drawer,
            copies: c.copies,
        }
    }
}

// ===== Tra hàng bán =====

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleUnitDto {
    pub unit_id: String,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub is_default_sale: bool,
}

impl From<SaleUnit> for SaleUnitDto {
    fn from(u: SaleUnit) -> Self {
        SaleUnitDto {
            unit_id: u.unit_id,
            name: u.name,
            factor_milli: u.factor_milli,
            sale_price: u.sale_price,
            is_default_sale: u.is_default_sale,
        }
    }
}

/// Phần đọc từ tem cân.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScaleLineDto {
    /// Mã cân đã chuẩn hoá; gửi lại khi thanh toán.
    pub code: String,
    /// Số lượng theo đơn vị cơ bản × 1000.
    pub qty_milli: i64,
    /// Thành tiền in trên tem (chỉ khi tem ghi giá).
    pub amount: Option<i64>,
}

impl From<ScaleLine> for ScaleLineDto {
    fn from(l: ScaleLine) -> Self {
        ScaleLineDto {
            code: l.code,
            qty_milli: l.qty_milli,
            amount: l.amount,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleLookupDto {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    /// Đơn vị tìm thấy (theo mã vạch, đơn vị cơ bản của hàng cân, hoặc đơn vị mặc định bán).
    pub unit: SaleUnitDto,
    /// Mọi đơn vị dùng để bán.
    pub units: Vec<SaleUnitDto>,
    /// Tổng tồn theo đơn vị cơ bản × 1000 (có thể âm).
    pub stock_qty_milli: i64,
    /// Tồn bán được (trừ lô hết hạn khi cài đặt chặn bán hàng hết hạn).
    pub sellable_qty_milli: i64,
    pub expired_qty_milli: i64,
    pub primary_image_id: Option<String>,
    /// Chỉ có khi tra bằng mã cân.
    pub scale: Option<ScaleLineDto>,
}

impl From<SaleLookup> for SaleLookupDto {
    fn from(l: SaleLookup) -> Self {
        SaleLookupDto {
            product_id: l.product_id,
            sku: l.sku,
            name: l.name,
            base_unit: l.base_unit,
            track_lot: l.track_lot,
            is_weighed: l.is_weighed,
            unit: l.unit.into(),
            units: l.units.into_iter().map(Into::into).collect(),
            stock_qty_milli: l.stock_qty_milli,
            sellable_qty_milli: l.sellable_qty_milli,
            expired_qty_milli: l.expired_qty_milli,
            primary_image_id: l.primary_image_id,
            scale: l.scale.map(Into::into),
        }
    }
}

// ===== VietQR =====

#[derive(Debug, Deserialize, ToSchema)]
pub struct VietQrRequest {
    /// UUID v7 của hoá đơn: hoá đơn đã có, hoặc `id` client sẽ gửi khi thanh toán.
    pub invoice_id: String,
    /// Số tiền chuyển khoản (VND), `1..=1.000.000.000.000`.
    pub amount: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VietQrDto {
    pub invoice_id: String,
    /// Mã hoá đơn (thật hoặc đã giữ trước), cũng là nội dung chuyển khoản.
    pub code: String,
    pub amount: i64,
    /// Chuỗi VietQR (EMVCo) đầy đủ, gồm CRC.
    pub payload: String,
    /// Ảnh SVG của mã QR.
    pub svg: String,
    pub bank_bin: String,
    pub account_no: String,
    pub account_name: String,
}

impl From<InvoiceQr> for VietQrDto {
    fn from(q: InvoiceQr) -> Self {
        VietQrDto {
            invoice_id: q.invoice_id,
            code: q.code,
            amount: q.amount,
            payload: q.payload,
            svg: q.svg,
            bank_bin: q.bank_bin,
            account_no: q.account_no,
            account_name: q.account_name,
        }
    }
}

// ===== Hoá đơn =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiscountKindDto {
    Amount,
    Percent,
}

/// Giảm giá: `amount` là số tiền (VND), `percent` là phần trăm nguyên `0..=100`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
pub struct DiscountInputDto {
    pub kind: DiscountKindDto,
    pub value: i64,
}

impl DiscountInputDto {
    /// Sang kiểu của core; phần trăm ngoài `0..=100` là lỗi ở `field`.
    pub fn into_core(self, field: &str) -> Result<DiscountInput, CoreError> {
        match self.kind {
            DiscountKindDto::Amount => Ok(DiscountInput::Amount(self.value)),
            DiscountKindDto::Percent => u8::try_from(self.value)
                .ok()
                .filter(|p| *p <= 100)
                .map(DiscountInput::Percent)
                .ok_or_else(|| CoreError::validation(field, "phần trăm giảm giá từ 0 đến 100")),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckoutLineRequest {
    pub product_id: String,
    pub unit_id: String,
    /// Số lượng theo đơn vị `unit_id` × 1000; dòng mã cân phải khớp tem.
    pub qty_milli: i64,
    /// Bỏ trống: giá bán của đơn vị. Khác giá bán thì cần `product.edit_price`.
    pub unit_price: Option<i64>,
    pub discount: Option<DiscountInputDto>,
    /// Mã cân đã quét (từ tra hàng bán).
    pub scale_code: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckoutRequest {
    /// UUID v7 (chữ thường) do client sinh; gửi lại cùng `id` thì nhận lại hoá đơn cũ.
    pub id: String,
    pub customer_id: Option<String>,
    /// 1..=300 dòng.
    pub lines: Vec<CheckoutLineRequest>,
    /// Giảm giá cả đơn, tính trên tổng sau giảm giá dòng.
    pub discount: Option<DiscountInputDto>,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub note: Option<String>,
    /// Tổng (VND) quầy đã hiện cho khách. Màn bán hàng luôn gửi; khác tổng máy chính tính lại
    /// (giá bán đổi trong lúc hoá đơn chờ) thì 409 `PRICE_CHANGED` (`details`: `expected_total`,
    /// `actual_total`) và không ghi gì. Gửi lại `id` đã có thì không so.
    pub expected_total: Option<i64>,
}

impl CheckoutRequest {
    pub fn into_core(self) -> Result<Checkout, CoreError> {
        let mut lines = Vec::with_capacity(self.lines.len());
        for (i, l) in self.lines.into_iter().enumerate() {
            lines.push(CheckoutLine {
                product_id: l.product_id,
                unit_id: l.unit_id,
                qty_milli: l.qty_milli,
                unit_price: l.unit_price,
                discount: l
                    .discount
                    .map(|d| d.into_core(&format!("lines[{i}].discount")))
                    .transpose()?,
                scale_code: l.scale_code,
            });
        }
        Ok(Checkout {
            id: self.id,
            customer_id: self.customer_id,
            lines,
            discount: self.discount.map(|d| d.into_core("discount")).transpose()?,
            paid_cash: self.paid_cash,
            paid_transfer: self.paid_transfer,
            note: self.note.unwrap_or_default(),
            expected_total: self.expected_total,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InvoiceStatusDto {
    Completed,
    Cancelled,
}

impl From<InvoiceStatus> for InvoiceStatusDto {
    fn from(s: InvoiceStatus) -> Self {
        match s {
            InvoiceStatus::Completed => InvoiceStatusDto::Completed,
            InvoiceStatus::Cancelled => InvoiceStatusDto::Cancelled,
        }
    }
}

impl From<InvoiceStatusDto> for InvoiceStatus {
    fn from(s: InvoiceStatusDto) -> Self {
        match s {
            InvoiceStatusDto::Completed => InvoiceStatus::Completed,
            InvoiceStatusDto::Cancelled => InvoiceStatus::Cancelled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoiceLineLotDto {
    /// `null`: hàng không theo lô, hoặc phần "không rõ lô" (bán vượt tồn).
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    pub expiry_date: Option<String>,
    /// Theo đơn vị cơ bản × 1000.
    pub qty_milli_base: i64,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_value: Option<i64>,
}

impl From<InvoiceLineLot> for InvoiceLineLotDto {
    fn from(l: InvoiceLineLot) -> Self {
        InvoiceLineLotDto {
            lot_id: l.lot_id,
            lot_no: l.lot_no,
            expiry_date: l.expiry_date,
            qty_milli_base: l.qty_milli_base,
            cost_value: l.cost_value,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoiceLineDto {
    pub id: String,
    pub product_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub qty_milli: i64,
    pub base_qty_milli: i64,
    /// Giá bán của đơn vị lúc bán.
    pub list_price: i64,
    pub unit_price: i64,
    pub discount: i64,
    /// Thành tiền sau giảm giá dòng.
    pub line_total: i64,
    /// Phần giảm giá cả đơn phân bổ vào dòng.
    pub alloc_discount: i64,
    pub net_total: i64,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_value: Option<i64>,
    /// Đã trả (phiếu trả chưa huỷ), theo đơn vị của dòng × 1000.
    pub returned_qty_milli: i64,
    pub returned_amount: i64,
    pub scale_code: Option<String>,
    /// Theo thứ tự đã xuất (FEFO).
    pub lots: Vec<InvoiceLineLotDto>,
}

impl From<InvoiceLine> for InvoiceLineDto {
    fn from(l: InvoiceLine) -> Self {
        InvoiceLineDto {
            id: l.id,
            product_id: l.product_id,
            sku: l.sku,
            product_name: l.product_name,
            unit_id: l.unit_id,
            unit_name: l.unit_name,
            factor_milli: l.factor_milli,
            qty_milli: l.qty_milli,
            base_qty_milli: l.base_qty_milli,
            list_price: l.list_price,
            unit_price: l.unit_price,
            discount: l.discount,
            line_total: l.line_total,
            alloc_discount: l.alloc_discount,
            net_total: l.net_total,
            cost_value: l.cost_value,
            returned_qty_milli: l.returned_qty_milli,
            returned_amount: l.returned_amount,
            scale_code: l.scale_code,
            lots: l.lots.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoiceDto {
    pub id: String,
    pub code: String,
    pub status: InvoiceStatusDto,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub shift_id: String,
    pub device_id: String,
    pub cashier_id: Option<String>,
    pub cashier_name: Option<String>,
    /// Tổng thành tiền các dòng (sau giảm giá dòng).
    pub subtotal: i64,
    /// Giảm giá cả đơn (VND).
    pub discount: i64,
    pub discount_pct: Option<u8>,
    pub total: i64,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub change_amount: i64,
    pub debt_amount: i64,
    pub note: String,
    pub lines: Vec<InvoiceLineDto>,
    /// UTC ISO.
    pub created_at: String,
    pub cancelled_at: Option<String>,
    pub cancel_reason: Option<String>,
    /// Số phiếu trả hàng chưa huỷ.
    pub active_return_count: i64,
    /// `true` khi `POST /invoices` gặp lại `id` đã có (trả hoá đơn cũ, không ghi gì).
    pub replayed: bool,
}

impl From<Invoice> for InvoiceDto {
    fn from(i: Invoice) -> Self {
        InvoiceDto {
            id: i.id,
            code: i.code,
            status: i.status.into(),
            customer_id: i.customer_id,
            customer_name: i.customer_name,
            customer_phone: i.customer_phone,
            shift_id: i.shift_id,
            device_id: i.device_id,
            cashier_id: i.cashier_id,
            cashier_name: i.cashier_name,
            subtotal: i.subtotal,
            discount: i.discount,
            discount_pct: i.discount_pct,
            total: i.total,
            paid_cash: i.paid_cash,
            paid_transfer: i.paid_transfer,
            change_amount: i.change_amount,
            debt_amount: i.debt_amount,
            note: i.note,
            lines: i.lines.into_iter().map(Into::into).collect(),
            created_at: i.created_at,
            cancelled_at: i.cancelled_at,
            cancel_reason: i.cancel_reason,
            active_return_count: i.active_return_count,
            replayed: false,
        }
    }
}

impl From<CheckoutResult> for InvoiceDto {
    fn from(r: CheckoutResult) -> Self {
        InvoiceDto {
            replayed: r.replayed,
            ..r.invoice.into()
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoiceSummaryDto {
    pub id: String,
    pub code: String,
    pub status: InvoiceStatusDto,
    pub customer_name: Option<String>,
    pub cashier_name: Option<String>,
    pub total: i64,
    pub debt_amount: i64,
    pub created_at: String,
}

impl From<InvoiceSummary> for InvoiceSummaryDto {
    fn from(s: InvoiceSummary) -> Self {
        InvoiceSummaryDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            customer_name: s.customer_name,
            cashier_name: s.cashier_name,
            total: s.total,
            debt_amount: s.debt_amount,
            created_at: s.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvoicePage {
    pub items: Vec<InvoiceSummaryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<InvoiceSummary>> for InvoicePage {
    fn from(p: Page<InvoiceSummary>) -> Self {
        InvoicePage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceiptLineDto {
    pub name: String,
    pub unit_name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub line_total: i64,
}

impl From<ReceiptLine> for ReceiptLineDto {
    fn from(l: ReceiptLine) -> Self {
        ReceiptLineDto {
            name: l.name,
            unit_name: l.unit_name,
            qty_milli: l.qty_milli,
            unit_price: l.unit_price,
            discount: l.discount,
            line_total: l.line_total,
        }
    }
}

/// Dữ liệu in hoá đơn nhiệt.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReceiptDto {
    pub store_name: String,
    pub store_address: String,
    pub store_phone: String,
    pub code: String,
    /// UTC ISO.
    pub created_at: String,
    pub cashier_name: String,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub lines: Vec<ReceiptLineDto>,
    pub subtotal: i64,
    pub discount: i64,
    pub total: i64,
    pub paid_cash: i64,
    pub paid_transfer: i64,
    pub change_amount: i64,
    pub debt_amount: i64,
    pub footer: String,
    pub show_barcode: bool,
    /// Chuỗi VietQR (số tiền = tổng, nội dung = mã HD) khi bật in QR và đã cài VietQR.
    pub transfer_qr: Option<String>,
    pub cancelled: bool,
    /// Logo cửa hàng (PNG xám, base64) khi đã tải lên và bật in logo; máy in hoà sắc lúc in.
    pub logo: Option<String>,
}

impl From<Receipt> for ReceiptDto {
    fn from(r: Receipt) -> Self {
        ReceiptDto {
            store_name: r.store_name,
            store_address: r.store_address,
            store_phone: r.store_phone,
            code: r.code,
            created_at: r.created_at,
            cashier_name: r.cashier_name,
            customer_name: r.customer_name,
            customer_phone: r.customer_phone,
            lines: r.lines.into_iter().map(Into::into).collect(),
            subtotal: r.subtotal,
            discount: r.discount,
            total: r.total,
            paid_cash: r.paid_cash,
            paid_transfer: r.paid_transfer,
            change_amount: r.change_amount,
            debt_amount: r.debt_amount,
            footer: r.footer,
            show_barcode: r.show_barcode,
            transfer_qr: r.transfer_qr,
            cancelled: r.cancelled,
            logo: r.logo,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CancelInvoiceRequest {
    /// Lý do huỷ, 1..=200 ký tự.
    pub reason: String,
}

// ===== Trả hàng bán =====

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SaleRefundMethodDto {
    Cash,
    Transfer,
    /// Trừ vào công nợ của khách (hoá đơn phải có khách).
    Debt,
}

impl From<SaleRefundMethod> for SaleRefundMethodDto {
    fn from(m: SaleRefundMethod) -> Self {
        match m {
            SaleRefundMethod::Cash => SaleRefundMethodDto::Cash,
            SaleRefundMethod::Transfer => SaleRefundMethodDto::Transfer,
            SaleRefundMethod::Debt => SaleRefundMethodDto::Debt,
        }
    }
}

impl From<SaleRefundMethodDto> for SaleRefundMethod {
    fn from(m: SaleRefundMethodDto) -> Self {
        match m {
            SaleRefundMethodDto::Cash => SaleRefundMethod::Cash,
            SaleRefundMethodDto::Transfer => SaleRefundMethod::Transfer,
            SaleRefundMethodDto::Debt => SaleRefundMethod::Debt,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaleReturnLineRequest {
    pub invoice_line_id: String,
    /// Theo đơn vị của dòng hoá đơn × 1000.
    pub qty_milli: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSaleReturnRequest {
    /// UUID v7 (chữ thường) do client sinh; gửi lại cùng `id` thì nhận lại phiếu cũ.
    pub id: String,
    pub invoice_id: String,
    /// 1..=300 dòng; dòng trùng `invoice_line_id` được gộp.
    pub lines: Vec<SaleReturnLineRequest>,
    pub refund_method: SaleRefundMethodDto,
    pub note: Option<String>,
}

impl From<CreateSaleReturnRequest> for NewSaleReturn {
    fn from(r: CreateSaleReturnRequest) -> Self {
        NewSaleReturn {
            id: r.id,
            invoice_id: r.invoice_id,
            lines: r
                .lines
                .into_iter()
                .map(|l| NewSaleReturnLine {
                    invoice_line_id: l.invoice_line_id,
                    qty_milli: l.qty_milli,
                })
                .collect(),
            refund_method: r.refund_method.into(),
            note: r.note.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleReturnLineDto {
    pub id: String,
    pub invoice_line_id: String,
    pub product_id: String,
    pub product_name: String,
    pub unit_name: String,
    pub qty_milli: i64,
    pub base_qty_milli: i64,
    /// Tiền hoàn của dòng.
    pub amount: i64,
    /// Bị bỏ hẳn khỏi JSON nếu thiếu quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_value: Option<i64>,
}

impl From<SaleReturnLine> for SaleReturnLineDto {
    fn from(l: SaleReturnLine) -> Self {
        SaleReturnLineDto {
            id: l.id,
            invoice_line_id: l.invoice_line_id,
            product_id: l.product_id,
            product_name: l.product_name,
            unit_name: l.unit_name,
            qty_milli: l.qty_milli,
            base_qty_milli: l.base_qty_milli,
            amount: l.amount,
            cost_value: l.cost_value,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleReturnDto {
    pub id: String,
    pub code: String,
    pub status: ReturnStatusDto,
    pub invoice_id: String,
    pub invoice_code: String,
    pub customer_id: Option<String>,
    pub customer_name: Option<String>,
    pub total: i64,
    pub refund_method: SaleRefundMethodDto,
    pub refund_cash: i64,
    pub refund_transfer: i64,
    pub refund_debt: i64,
    /// Ca của két chi tiền hoàn; `null` = quỹ cửa hàng (hoặc hoàn vào nợ).
    pub shift_id: Option<String>,
    pub note: String,
    pub lines: Vec<SaleReturnLineDto>,
    pub created_by_name: Option<String>,
    /// UTC ISO.
    pub created_at: String,
    pub cancelled_at: Option<String>,
    /// `true` khi `POST /sale-returns` gặp lại `id` đã có (trả phiếu cũ, không ghi gì).
    pub replayed: bool,
}

impl From<SaleReturn> for SaleReturnDto {
    fn from(r: SaleReturn) -> Self {
        SaleReturnDto {
            id: r.id,
            code: r.code,
            status: r.status.into(),
            invoice_id: r.invoice_id,
            invoice_code: r.invoice_code,
            customer_id: r.customer_id,
            customer_name: r.customer_name,
            total: r.total,
            refund_method: r.refund_method.into(),
            refund_cash: r.refund_cash,
            refund_transfer: r.refund_transfer,
            refund_debt: r.refund_debt,
            shift_id: r.shift_id,
            note: r.note,
            lines: r.lines.into_iter().map(Into::into).collect(),
            created_by_name: r.created_by_name,
            created_at: r.created_at,
            cancelled_at: r.cancelled_at,
            replayed: false,
        }
    }
}

impl From<(SaleReturn, bool)> for SaleReturnDto {
    fn from((r, replayed): (SaleReturn, bool)) -> Self {
        SaleReturnDto {
            replayed,
            ..r.into()
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleReturnSummaryDto {
    pub id: String,
    pub code: String,
    pub status: ReturnStatusDto,
    pub invoice_id: String,
    pub invoice_code: String,
    pub customer_name: Option<String>,
    pub total: i64,
    pub refund_method: SaleRefundMethodDto,
    pub line_count: i64,
    /// UTC ISO.
    pub created_at: String,
}

impl From<SaleReturnSummary> for SaleReturnSummaryDto {
    fn from(s: SaleReturnSummary) -> Self {
        SaleReturnSummaryDto {
            id: s.id,
            code: s.code,
            status: s.status.into(),
            invoice_id: s.invoice_id,
            invoice_code: s.invoice_code,
            customer_name: s.customer_name,
            total: s.total,
            refund_method: s.refund_method.into(),
            line_count: s.line_count,
            created_at: s.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SaleReturnPage {
    pub items: Vec<SaleReturnSummaryDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<SaleReturnSummary>> for SaleReturnPage {
    fn from(p: Page<SaleReturnSummary>) -> Self {
        SaleReturnPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

// ===== Báo cáo (M6) =====

fn unit_factors(units: Vec<UnitFactor>) -> Vec<UnitFactorDto> {
    units
        .into_iter()
        .map(|u| UnitFactorDto {
            name: u.name,
            factor_milli: u.factor_milli,
        })
        .collect()
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportGroupDto {
    Day,
    /// Tuần bắt đầu thứ Hai.
    Week,
    Month,
}

impl From<Group> for ReportGroupDto {
    fn from(g: Group) -> Self {
        match g {
            Group::Day => ReportGroupDto::Day,
            Group::Week => ReportGroupDto::Week,
            Group::Month => ReportGroupDto::Month,
        }
    }
}

/// Một kỳ của báo cáo (ngày giờ máy chính); kỳ tuần / tháng bị cắt theo `from` / `to`.
#[derive(Debug, Serialize, ToSchema)]
pub struct PeriodDto {
    /// Ngày `2026-11-03`; tuần là thứ Hai đầu tuần `2026-11-02`; tháng `2026-11`.
    pub key: String,
    /// `YYYY-MM-DD`.
    pub start: String,
    /// `YYYY-MM-DD`, gồm cả ngày này.
    pub end: String,
    /// Nhãn ngắn để hiện: `03/11`, `02/11–08/11`, `11/2026`; khi các kỳ trải qua hơn một năm
    /// thì nhãn ngày / tuần có năm: `31/12/2026`, `28/12/2026–03/01/2027`.
    pub label: String,
}

/// Các kỳ trải qua hơn một năm dương lịch (nhãn ngày / tuần khi đó phải có năm).
fn spans_years<'a>(mut periods: impl Iterator<Item = &'a Period>) -> bool {
    let Some(first) = periods.next() else {
        return false;
    };
    let year = first.start.year();
    first.end.year() != year || periods.any(|p| p.start.year() != year || p.end.year() != year)
}

fn period_dto(p: Period, group: Group, with_year: bool) -> PeriodDto {
    let dm = if with_year { "%d/%m/%Y" } else { "%d/%m" };
    let label = match group {
        Group::Day => p.start.format(dm).to_string(),
        Group::Week => format!("{}–{}", p.start.format(dm), p.end.format(dm)),
        Group::Month => p.start.format("%m/%Y").to_string(),
    };
    PeriodDto {
        key: p.key,
        start: ymd(p.start),
        end: ymd(p.end),
        label,
    }
}

/// Tổng doanh thu (VND). Doanh thu thuần = doanh thu − trả hàng (theo ngày trả).
#[derive(Debug, Serialize, ToSchema)]
pub struct SalesTotalsDto {
    /// Số hoá đơn đã hoàn thành (lọc danh mục: hoá đơn có dòng thuộc danh mục).
    pub invoice_count: i64,
    /// Tiền hàng = Σ (thành tiền dòng + giảm giá dòng).
    pub gross: i64,
    /// Giảm giá = giảm giá dòng + giảm cả đơn.
    pub discount: i64,
    /// Doanh thu (sau mọi giảm giá).
    pub sales: i64,
    pub return_count: i64,
    /// Trả hàng (theo ngày trả).
    pub returns: i64,
    /// Doanh thu thuần.
    pub net: i64,
    /// Giá vốn hàng bán (trừ phần trả lại); chỉ có khi có quyền `report.profit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cogs: Option<i64>,
    /// Lợi nhuận gộp = thuần − giá vốn; chỉ có khi có quyền `report.profit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profit: Option<i64>,
}

impl From<SalesTotals> for SalesTotalsDto {
    fn from(t: SalesTotals) -> Self {
        SalesTotalsDto {
            invoice_count: t.invoice_count,
            gross: t.gross,
            discount: t.discount,
            sales: t.sales,
            return_count: t.return_count,
            returns: t.returns,
            net: t.net,
            cogs: t.cogs,
            profit: t.profit,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PeriodRowDto {
    pub period: PeriodDto,
    pub totals: SalesTotalsDto,
}

fn period_rows(rows: Vec<PeriodRow>, group: Group) -> Vec<PeriodRowDto> {
    let with_year = spans_years(rows.iter().map(|r| &r.period));
    rows.into_iter()
        .map(|r| PeriodRowDto {
            period: period_dto(r.period, group, with_year),
            totals: r.totals.into(),
        })
        .collect()
}

/// Tiền theo phương thức thanh toán (VND).
#[derive(Debug, Serialize, ToSchema)]
pub struct PaymentBreakdownDto {
    /// Tiền mặt thực nhận (khách đưa − tiền thối).
    pub cash: i64,
    pub transfer: i64,
    /// Ghi nợ khách.
    pub debt: i64,
    pub refund_cash: i64,
    pub refund_transfer: i64,
    /// Trả hàng trừ vào nợ khách.
    pub refund_debt: i64,
}

impl From<PaymentBreakdown> for PaymentBreakdownDto {
    fn from(p: PaymentBreakdown) -> Self {
        PaymentBreakdownDto {
            cash: p.cash,
            transfer: p.transfer,
            debt: p.debt,
            refund_cash: p.refund_cash,
            refund_transfer: p.refund_transfer,
            refund_debt: p.refund_debt,
        }
    }
}

/// Doanh thu của một thu ngân hoặc một quầy.
#[derive(Debug, Serialize, ToSchema)]
pub struct PartyRowDto {
    /// `null` khi chứng từ không ghi người / quầy (tên "Không rõ").
    pub id: Option<String>,
    pub name: String,
    pub totals: SalesTotalsDto,
}

impl From<PartyRow> for PartyRowDto {
    fn from(p: PartyRow) -> Self {
        PartyRowDto {
            id: p.id,
            name: p.name,
            totals: p.totals.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SalesReportDto {
    /// `YYYY-MM-DD` (giờ máy chính).
    pub from: String,
    pub to: String,
    pub group: ReportGroupDto,
    pub totals: SalesTotalsDto,
    /// Đủ mọi kỳ trong khoảng (kỳ trống có số 0).
    pub series: Vec<PeriodRowDto>,
    /// `null` khi lọc theo danh mục (tiền thanh toán gắn với cả hoá đơn).
    pub payments: Option<PaymentBreakdownDto>,
    /// Doanh thu thuần giảm dần.
    pub by_cashier: Vec<PartyRowDto>,
    pub by_device: Vec<PartyRowDto>,
}

impl From<SalesReport> for SalesReportDto {
    fn from(r: SalesReport) -> Self {
        SalesReportDto {
            from: ymd(r.range.from),
            to: ymd(r.range.to),
            group: r.group.into(),
            totals: r.totals.into(),
            series: period_rows(r.series, r.group),
            payments: r.payments.map(Into::into),
            by_cashier: r.by_cashier.into_iter().map(Into::into).collect(),
            by_device: r.by_device.into_iter().map(Into::into).collect(),
        }
    }
}

/// Một hàng (hoặc một danh mục) của báo cáo hàng bán chạy. Số lượng theo phần nghìn **đơn vị
/// cơ bản**.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductRowDto {
    /// Id hàng hoặc id danh mục; `null` = "Chưa phân loại".
    pub id: Option<String>,
    /// Chỉ có khi nhóm theo hàng.
    pub sku: Option<String>,
    pub name: String,
    pub base_unit: Option<String>,
    /// Đơn vị bán hoặc nhập được, hệ số giảm dần (nhóm theo hàng).
    pub display_units: Vec<UnitFactorDto>,
    pub sold_milli: i64,
    pub returned_milli: i64,
    pub net_milli: i64,
    pub sales: i64,
    pub returns: i64,
    pub net: i64,
    /// Giá vốn; chỉ có khi có quyền `report.profit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cogs: Option<i64>,
    /// Lợi nhuận gộp; chỉ có khi có quyền `report.profit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profit: Option<i64>,
    /// Tỉ suất lợi nhuận (phần vạn của doanh thu thuần); chỉ có khi có quyền `report.profit`
    /// và doanh thu thuần khác 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin_bp: Option<i64>,
}

impl From<ProductRow> for ProductRowDto {
    fn from(r: ProductRow) -> Self {
        ProductRowDto {
            id: r.id,
            sku: r.sku,
            name: r.name,
            base_unit: r.base_unit,
            display_units: unit_factors(r.display_units),
            sold_milli: r.sold_milli,
            returned_milli: r.returned_milli,
            net_milli: r.net_milli,
            sales: r.sales,
            returns: r.returns,
            net: r.net,
            cogs: r.cogs,
            profit: r.profit,
            margin_bp: r.margin_bp,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProductsReportDto {
    pub from: String,
    pub to: String,
    pub rows: Vec<ProductRowDto>,
    /// Số dòng trước khi cắt theo `limit`.
    pub total_rows: i64,
    /// Tổng theo bộ lọc (như báo cáo doanh thu), không phụ thuộc `q` và `limit`.
    pub totals: SalesTotalsDto,
}

impl ProductsReportDto {
    pub fn new(range: DateRange, r: ProductsReport) -> Self {
        ProductsReportDto {
            from: ymd(range.from),
            to: ymd(range.to),
            rows: r.rows.into_iter().map(Into::into).collect(),
            total_rows: r.total_rows,
            totals: r.totals.into(),
        }
    }
}

/// Số lượng (phần nghìn đơn vị cơ bản) và giá trị (VND).
#[derive(Debug, Serialize, ToSchema)]
pub struct QvDto {
    pub qty_milli: i64,
    /// Giá trị theo giá vốn; chỉ có khi có quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

impl From<Qv> for QvDto {
    fn from(q: Qv) -> Self {
        QvDto {
            qty_milli: q.qty_milli,
            value: q.value,
        }
    }
}

/// Xuất – nhập – tồn của một hàng. Cột xuất (`purchase_return`, `sale`) là số dương;
/// `opening + purchase − purchase_return − sale + sale_return + adjust = closing`.
#[derive(Debug, Serialize, ToSchema)]
pub struct MovementRowDto {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub display_units: Vec<UnitFactorDto>,
    pub opening: QvDto,
    /// Nhập (gồm tồn đầu kỳ nhập Excel, trừ phiếu nhập huỷ).
    pub purchase: QvDto,
    /// Trả nhà cung cấp.
    pub purchase_return: QvDto,
    /// Bán (trừ hoá đơn huỷ, ghi vào ngày huỷ).
    pub sale: QvDto,
    /// Khách trả.
    pub sale_return: QvDto,
    /// Kiểm kho (có dấu).
    pub adjust: QvDto,
    /// Điều chỉnh giá vốn (chỉ giá trị); chỉ có khi có quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_adjust: Option<i64>,
    pub closing: QvDto,
}

impl From<MovementRow> for MovementRowDto {
    fn from(r: MovementRow) -> Self {
        MovementRowDto {
            product_id: r.product_id,
            sku: r.sku,
            name: r.name,
            base_unit: r.base_unit,
            display_units: unit_factors(r.display_units),
            opening: r.opening.into(),
            purchase: r.purchase.into(),
            purchase_return: r.purchase_return.into(),
            sale: r.sale.into(),
            sale_return: r.sale_return.into(),
            adjust: r.adjust.into(),
            cost_adjust: r.cost_adjust,
            closing: r.closing.into(),
        }
    }
}

/// Tổng của mọi hàng khớp bộ lọc (không chỉ trang hiện tại).
#[derive(Debug, Serialize, ToSchema)]
pub struct MovementTotalsDto {
    pub opening: QvDto,
    pub purchase: QvDto,
    pub purchase_return: QvDto,
    pub sale: QvDto,
    pub sale_return: QvDto,
    pub adjust: QvDto,
    /// Chỉ có khi có quyền `product.view_cost`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_adjust: Option<i64>,
    pub closing: QvDto,
}

impl From<MovementTotals> for MovementTotalsDto {
    fn from(t: MovementTotals) -> Self {
        MovementTotalsDto {
            opening: t.opening.into(),
            purchase: t.purchase.into(),
            purchase_return: t.purchase_return.into(),
            sale: t.sale.into(),
            sale_return: t.sale_return.into(),
            adjust: t.adjust.into(),
            cost_adjust: t.cost_adjust,
            closing: t.closing.into(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MovementReportDto {
    pub from: String,
    pub to: String,
    /// Theo mã hàng.
    pub items: Vec<MovementRowDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
    pub totals: MovementTotalsDto,
}

impl MovementReportDto {
    pub fn new(range: DateRange, r: MovementReport) -> Self {
        MovementReportDto {
            from: ymd(range.from),
            to: ymd(range.to),
            items: r.page.items.into_iter().map(Into::into).collect(),
            next_cursor: r.page.next_cursor,
            totals: r.totals.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DebtPartyDto {
    Customer,
    Supplier,
}

impl From<Party> for DebtPartyDto {
    fn from(p: Party) -> Self {
        match p {
            Party::Customer => DebtPartyDto::Customer,
            Party::Supplier => DebtPartyDto::Supplier,
        }
    }
}

/// Công nợ của một khách hàng / NCC trong kỳ. Số dương: khách nợ cửa hàng / cửa hàng nợ NCC.
/// `opening + increase − decrease = closing`.
#[derive(Debug, Serialize, ToSchema)]
pub struct DebtRowDto {
    pub id: String,
    pub code: String,
    /// Đối tác đã xoá có hậu tố "(đã xoá)".
    pub name: String,
    pub phone: String,
    pub opening: i64,
    pub increase: i64,
    pub decrease: i64,
    pub closing: i64,
    /// Bút toán công nợ gần nhất trước cuối kỳ (UTC ISO).
    pub last_activity_at: Option<String>,
}

impl From<DebtRow> for DebtRowDto {
    fn from(r: DebtRow) -> Self {
        DebtRowDto {
            id: r.id,
            code: r.code,
            name: r.name,
            phone: r.phone,
            opening: r.opening,
            increase: r.increase,
            decrease: r.decrease,
            closing: r.closing,
            last_activity_at: r.last_activity_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DebtTotalsDto {
    pub opening: i64,
    pub increase: i64,
    pub decrease: i64,
    pub closing: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DebtReportDto {
    pub party: DebtPartyDto,
    pub from: String,
    pub to: String,
    /// Nợ cuối kỳ giảm dần.
    pub rows: Vec<DebtRowDto>,
    pub totals: DebtTotalsDto,
}

impl From<DebtReport> for DebtReportDto {
    fn from(r: DebtReport) -> Self {
        DebtReportDto {
            party: r.party.into(),
            from: ymd(r.range.from),
            to: ymd(r.range.to),
            rows: r.rows.into_iter().map(Into::into).collect(),
            totals: DebtTotalsDto {
                opening: r.totals.opening,
                increase: r.totals.increase,
                decrease: r.totals.decrease,
                closing: r.totals.closing,
            },
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftReportRowDto {
    /// Ca kèm tiền đầu ca, tiền phải có / đếm được / chênh lệch.
    pub shift: ShiftDto,
    /// Σ tổng hoá đơn đã hoàn thành của ca.
    pub sales: i64,
    /// Σ phiếu trả của ca.
    pub returns: i64,
    pub net: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftReportDto {
    pub from: String,
    pub to: String,
    /// Mới mở trước.
    pub rows: Vec<ShiftReportRowDto>,
}

impl ShiftReportDto {
    pub fn new(range: DateRange, rows: Vec<ShiftReportRow>) -> Self {
        ShiftReportDto {
            from: ymd(range.from),
            to: ymd(range.to),
            rows: rows
                .into_iter()
                .map(|r| ShiftReportRowDto {
                    shift: r.shift.into(),
                    sales: r.sales,
                    returns: r.returns,
                    net: r.net,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LowStockDto {
    /// Số hàng dưới mức tồn tối thiểu.
    pub count: i64,
    /// Tối đa 10 hàng, thiếu nhiều nhất trước.
    pub top: Vec<StockRowDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ExpiringSummaryDto {
    /// Lô còn tồn đã hết hạn.
    pub expired_count: i64,
    /// Lô còn tồn hết hạn trong `threshold_days` ngày tới.
    pub expiring_count: i64,
    pub threshold_days: i64,
    /// Tối đa 10 lô, hạn gần nhất trước.
    pub top: Vec<ExpiringLotDto>,
}

/// Một ngày của biểu đồ 30 ngày (từ tổng chứng từ; không có tiền hàng / giảm giá / giá vốn).
#[derive(Debug, Serialize, ToSchema)]
pub struct OverviewDayDto {
    pub period: PeriodDto,
    pub invoice_count: i64,
    /// Doanh thu (sau mọi giảm giá).
    pub sales: i64,
    pub return_count: i64,
    pub returns: i64,
    /// `sales − returns`.
    pub net: i64,
}

/// Tổng quan; mỗi phần chỉ có khi có quyền (thiếu quyền thì vắng hẳn khỏi JSON).
#[derive(Debug, Serialize, ToSchema)]
pub struct OverviewDto {
    /// Doanh thu hôm nay (giờ máy chính); cần `report.sales` (giá vốn / lợi nhuận theo
    /// `report.profit`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<SalesTotalsDto>,
    /// Cần `report.sales`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yesterday: Option<SalesTotalsDto>,
    /// 30 ngày tới hôm nay, kỳ cuối là hôm nay; cần `report.sales`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_30_days: Option<Vec<OverviewDayDto>>,
    /// Cần `product.view`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low_stock: Option<LowStockDto>,
    /// Cần `product.view`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiring: Option<ExpiringSummaryDto>,
    /// `cash.view_all_shifts`: mọi quầy; chỉ `cash.shift`: ca của quầy này và ca chính người
    /// dùng mở ở quầy khác.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_shifts: Option<Vec<ShiftDto>>,
}

impl From<Overview> for OverviewDto {
    fn from(o: Overview) -> Self {
        OverviewDto {
            today: o.today.map(Into::into),
            yesterday: o.yesterday.map(Into::into),
            last_30_days: o.last_30_days.map(|s| {
                let with_year = spans_years(s.iter().map(|d| &d.period));
                s.into_iter()
                    .map(|d| OverviewDayDto {
                        period: period_dto(d.period, Group::Day, with_year),
                        invoice_count: d.invoice_count,
                        sales: d.sales,
                        return_count: d.return_count,
                        returns: d.returns,
                        net: d.net,
                    })
                    .collect()
            }),
            low_stock: o.low_stock.map(|l| LowStockDto {
                count: l.count,
                top: l.top.into_iter().map(Into::into).collect(),
            }),
            expiring: o.expiring.map(|e| ExpiringSummaryDto {
                expired_count: e.expired_count,
                expiring_count: e.expiring_count,
                threshold_days: e.threshold_days,
                top: e.top.into_iter().map(Into::into).collect(),
            }),
            open_shifts: o
                .open_shifts
                .map(|s| s.into_iter().map(Into::into).collect()),
        }
    }
}

/// Phiếu quỹ của ca gộp theo loại / phương thức / nhóm.
#[derive(Debug, Serialize, ToSchema)]
pub struct CashLineDto {
    /// `receipt` (thu) hoặc `payment` (chi).
    pub kind: String,
    pub method: PayMethodDto,
    /// `sale`, `sale_return`, `customer_payment`, `other_receipt`, `other_payment`, ...
    pub category: String,
    pub count: i64,
    pub amount: i64,
}

/// Tóm tắt chốt ca để in phiếu chốt ca; không có giá vốn.
#[derive(Debug, Serialize, ToSchema)]
pub struct ShiftSummaryDto {
    pub shift: ShiftDto,
    /// Doanh thu của ca (hoá đơn và phiếu trả của chính ca); không có `cogs` / `profit`.
    pub sales: SalesTotalsDto,
    pub payments: PaymentBreakdownDto,
    /// Không gồm phiếu nộp tiền về quỹ lúc chốt ca.
    pub cash_lines: Vec<CashLineDto>,
    pub store_name: String,
    pub store_address: String,
    pub store_phone: String,
}

impl ShiftSummaryDto {
    pub fn new(s: ShiftSummary, store: StoreInfo) -> Self {
        ShiftSummaryDto {
            shift: s.shift.into(),
            sales: s.sales.into(),
            payments: s.payments.into(),
            cash_lines: s
                .cash_lines
                .into_iter()
                .map(|l| CashLineDto {
                    kind: l.kind.as_str().to_string(),
                    method: l.method.into(),
                    category: l.category,
                    count: l.count,
                    amount: l.amount,
                })
                .collect(),
            store_name: store.name,
            store_address: store.address,
            store_phone: store.phone,
        }
    }
}

// ===== Sao lưu & toàn vẹn (M7) =====

/// Lý do tạo bản sao lưu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BackupKindDto {
    Daily,
    ShiftClose,
    Manual,
    PreRestore,
    PreMigrate,
    PreUpdate,
    PrePromote,
}

impl From<pos_core::backup::BackupKind> for BackupKindDto {
    fn from(k: pos_core::backup::BackupKind) -> Self {
        use pos_core::backup::BackupKind as K;
        match k {
            K::Daily => BackupKindDto::Daily,
            K::ShiftClose => BackupKindDto::ShiftClose,
            K::Manual => BackupKindDto::Manual,
            K::PreRestore => BackupKindDto::PreRestore,
            K::PreMigrate => BackupKindDto::PreMigrate,
            K::PreUpdate => BackupKindDto::PreUpdate,
            K::PrePromote => BackupKindDto::PrePromote,
        }
    }
}

/// Cài đặt sao lưu (đồng bộ, lưu ở `settings` khoá `backup`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BackupSettingsDto {
    /// Tự sao lưu (hằng ngày, khi chốt ca).
    pub enabled: bool,
    /// Thư mục sao lưu, đường dẫn đầy đủ **trên máy chính**; `null` / rỗng = `<thư mục dữ
    /// liệu>/backups`. Đổi thư mục chỉ làm được từ chính máy chính (`MAIN_DEVICE_REQUIRED`).
    pub dir: Option<String>,
    /// Số bản tự động giữ lại, 1–365.
    pub keep: u32,
    /// Giờ sao lưu hằng ngày (giờ máy chính), `HH:MM`.
    pub daily_at: String,
    /// Sao lưu khi chốt ca.
    pub on_shift_close: bool,
}

impl From<pos_core::backup::BackupSettings> for BackupSettingsDto {
    fn from(s: pos_core::backup::BackupSettings) -> Self {
        BackupSettingsDto {
            enabled: s.enabled,
            dir: s.dir,
            keep: s.keep,
            daily_at: s.daily_at,
            on_shift_close: s.on_shift_close,
        }
    }
}

impl From<BackupSettingsDto> for pos_core::backup::BackupSettings {
    fn from(s: BackupSettingsDto) -> Self {
        pos_core::backup::BackupSettings {
            enabled: s.enabled,
            dir: s.dir,
            keep: s.keep,
            daily_at: s.daily_at,
            on_shift_close: s.on_shift_close,
        }
    }
}

/// Cảnh báo về thư mục sao lưu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirWarningDto {
    /// Cùng ổ đĩa với dữ liệu: ổ hỏng thì mất cả hai — nên chọn ổ khác / USB.
    SameDiskAsData,
    /// Thư mục trong cài đặt không dùng được trên máy này: bản sao lưu vào thư mục mặc định.
    Unavailable,
}

impl From<crate::backup_worker::DirWarning> for DirWarningDto {
    fn from(w: crate::backup_worker::DirWarning) -> Self {
        match w {
            crate::backup_worker::DirWarning::SameDiskAsData => DirWarningDto::SameDiskAsData,
            crate::backup_worker::DirWarning::Unavailable => DirWarningDto::Unavailable,
        }
    }
}

/// Lần sao lưu thành công gần nhất.
#[derive(Debug, Serialize, ToSchema)]
pub struct BackupRunDto {
    pub kind: BackupKindDto,
    pub file_name: String,
    pub size_bytes: u64,
    /// UTC ISO 8601.
    pub finished_at: String,
}

/// Lần sao lưu lỗi gần nhất (mới hơn lần thành công gần nhất).
#[derive(Debug, Serialize, ToSchema)]
pub struct BackupErrorDto {
    /// UTC ISO 8601.
    pub at: String,
    pub message: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BackupStatusDto {
    /// Đang có bản sao lưu chạy.
    pub running: bool,
    pub last_ok: Option<BackupRunDto>,
    pub last_error: Option<BackupErrorDto>,
    /// Ngày (giờ máy chính, `YYYY-MM-DD`) của bản hằng ngày gần nhất.
    pub last_daily_date: Option<String>,
    /// Thư mục sao lưu đang dùng thật trên máy chính.
    pub dir_effective: String,
    pub dir_warning: Option<DirWarningDto>,
    /// Giờ máy chính đang lùi so với bản sao lưu mới nhất (`created_at` muộn hơn bây giờ quá
    /// 5 phút): bản mới bị xếp sau bản cũ khi giữ N bản — nên chỉnh lại giờ máy.
    pub clock_behind: bool,
}

impl From<crate::backup_worker::BackupStatus> for BackupStatusDto {
    fn from(s: crate::backup_worker::BackupStatus) -> Self {
        BackupStatusDto {
            running: s.running,
            last_ok: s.last_ok.map(|b| BackupRunDto {
                kind: b.kind.into(),
                file_name: b.file_name,
                size_bytes: b.size_bytes,
                finished_at: b.finished_at,
            }),
            last_error: s
                .last_error
                .map(|(at, message)| BackupErrorDto { at, message }),
            last_daily_date: s.last_daily_date.map(|d| d.format("%Y-%m-%d").to_string()),
            dir_effective: s.dir_effective.display().to_string(),
            dir_warning: s.dir_warning.map(Into::into),
            clock_behind: s.clock_behind,
        }
    }
}

/// Một gói `.posbak` trong thư mục sao lưu. Gói đọc không được vẫn được liệt kê, với `error`.
#[derive(Debug, Serialize, ToSchema)]
pub struct BackupDto {
    pub file_name: String,
    pub size_bytes: u64,
    /// UTC ISO 8601; `null` khi gói hỏng.
    pub created_at: Option<String>,
    pub kind: Option<BackupKindDto>,
    pub schema_version: Option<i64>,
    pub store_name: Option<String>,
    /// Gói tự chứa ảnh ("kèm ảnh"); không thì ảnh nằm ở kho ảnh chung của thư mục sao lưu.
    pub images_included: bool,
    /// Lý do không đọc được gói.
    pub error: Option<String>,
}

impl From<pos_core::backup::BackupInfo> for BackupDto {
    fn from(b: pos_core::backup::BackupInfo) -> Self {
        match b.manifest {
            Ok(m) => BackupDto {
                file_name: b.file_name,
                size_bytes: b.size_bytes,
                created_at: Some(m.created_at),
                kind: Some(m.kind.into()),
                schema_version: Some(m.schema_version),
                store_name: m.store_name,
                images_included: m.images_included,
                error: None,
            },
            Err(e) => BackupDto {
                file_name: b.file_name,
                size_bytes: b.size_bytes,
                created_at: None,
                kind: None,
                schema_version: None,
                store_name: None,
                images_included: false,
                error: Some(e),
            },
        }
    }
}

/// Khôi phục một bản sao lưu: **đúng một** trong `file_name` (gói trong thư mục sao lưu đang
/// dùng) hoặc `path` (đường dẫn đầy đủ tới file `.posbak` **trên máy chính**).
#[derive(Debug, Deserialize, ToSchema)]
pub struct RestoreRequest {
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

/// Kết quả khôi phục.
#[derive(Debug, Serialize, ToSchema)]
pub struct RestoreReportDto {
    /// Bản đã khôi phục.
    pub restored: BackupDto,
    /// Bản sao lưu dữ liệu ngay trước khi khôi phục; `null` khi máy chưa thiết lập.
    pub pre_restore: Option<BackupDto>,
    /// Số ảnh hàng đã lấy về từ gói / kho ảnh chung.
    pub images_copied: u64,
    /// Số ảnh hàng không tìm thấy (gói không kèm ảnh và kho ảnh chung không còn).
    pub images_missing: u64,
    /// Kỷ nguyên máy chính sau khi khôi phục.
    pub main_epoch: i64,
}

impl From<crate::restore::RestoreReport> for RestoreReportDto {
    fn from(r: crate::restore::RestoreReport) -> Self {
        let restored = pos_core::backup::BackupInfo {
            file_name: r.file_name,
            path: std::path::PathBuf::new(),
            size_bytes: r.size_bytes,
            manifest: Ok(r.manifest),
        };
        RestoreReportDto {
            restored: restored.into(),
            pre_restore: r.pre_restore.map(Into::into),
            images_copied: r.images.copied as u64,
            images_missing: r.images.missing.len() as u64,
            main_epoch: r.main_epoch,
        }
    }
}

/// Khôi phục lên máy chưa thiết lập.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SetupRestoreRequest {
    /// Đường dẫn đầy đủ tới file `.posbak` trên máy này.
    pub path: String,
}

/// Kết quả khôi phục lúc thiết lập: token thiết bị máy chính mới (như `SetupResponse`).
#[derive(Debug, Serialize, ToSchema)]
pub struct SetupRestoreResponse {
    pub store_id: String,
    pub device_id: String,
    /// Token thiết bị máy chính, chỉ trả về một lần.
    pub device_token: String,
    pub restore: RestoreReportDto,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BackupOverviewDto {
    pub settings: BackupSettingsDto,
    pub status: BackupStatusDto,
    /// Mới nhất trước.
    pub items: Vec<BackupDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateBackupRequest {
    /// Gói tự chứa ảnh (nên chọn khi mang bản sao lưu đi nơi khác); mặc định `false`.
    #[serde(default)]
    pub include_images: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FkIssueDto {
    pub table: String,
    pub rowid: Option<i64>,
    pub parent: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FkSummaryDto {
    pub total: i64,
    /// Tối đa 100 mẫu.
    pub samples: Vec<FkIssueDto>,
}

/// Số dư kho lệch sổ kho. Giá trị (`*_value`) vắng khi thiếu `product.view_cost`.
#[derive(Debug, Serialize, ToSchema)]
pub struct StockIssueDto {
    pub product_id: String,
    pub sku: String,
    pub name: String,
    pub lot_id: Option<String>,
    pub lot_no: Option<String>,
    /// Theo sổ kho.
    pub expected_qty_milli: i64,
    /// Số dư đang lưu.
    pub actual_qty_milli: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_value: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_value: Option<i64>,
}

/// Công nợ lệch sổ: `expected` = Σ sổ công nợ, `actual` = số dư đang lưu.
#[derive(Debug, Serialize, ToSchema)]
pub struct DebtIssueDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub expected: i64,
    pub actual: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SearchIssueDto {
    /// Số hàng chưa xoá.
    pub products: i64,
    /// Số dòng trong chỉ mục tìm.
    pub indexed: i64,
}

/// Dãy số chứng từ tụt lại: số kế tiếp sẽ cấp không lớn hơn mã lớn nhất đã dùng.
#[derive(Debug, Serialize, ToSchema)]
pub struct SeqIssueDto {
    pub prefix: String,
    pub next_value: i64,
    pub max_used: i64,
}

/// Báo cáo kiểm tra toàn vẹn.
#[derive(Debug, Serialize, ToSchema)]
pub struct IntegrityReportDto {
    /// UTC ISO 8601.
    pub checked_at: String,
    pub duration_ms: i64,
    /// `true` = `PRAGMA quick_check`, `false` = `PRAGMA integrity_check`.
    pub quick: bool,
    /// Kết quả kiểm tra của SQLite; `["ok"]` khi tốt.
    pub sqlite: Vec<String>,
    pub foreign_keys: FkSummaryDto,
    pub stock: Vec<StockIssueDto>,
    pub customer_debt: Vec<DebtIssueDto>,
    pub supplier_debt: Vec<DebtIssueDto>,
    pub search_index: Option<SearchIssueDto>,
    pub sequences: Vec<SeqIssueDto>,
    /// Mọi mục đều tốt.
    pub ok: bool,
}

fn debt_issue(d: pos_core::integrity::DebtIssue) -> DebtIssueDto {
    DebtIssueDto {
        id: d.id,
        code: d.code,
        name: d.name,
        expected: d.expected,
        actual: d.actual,
    }
}

impl From<pos_core::integrity::IntegrityReport> for IntegrityReportDto {
    fn from(r: pos_core::integrity::IntegrityReport) -> Self {
        IntegrityReportDto {
            checked_at: r.checked_at,
            duration_ms: r.duration_ms,
            quick: r.quick,
            sqlite: r.sqlite,
            foreign_keys: FkSummaryDto {
                total: r.foreign_keys.total,
                samples: r
                    .foreign_keys
                    .samples
                    .into_iter()
                    .map(|f| FkIssueDto {
                        table: f.table,
                        rowid: f.rowid,
                        parent: f.parent,
                    })
                    .collect(),
            },
            stock: r
                .stock
                .into_iter()
                .map(|s| StockIssueDto {
                    product_id: s.product_id,
                    sku: s.sku,
                    name: s.name,
                    lot_id: s.lot_id,
                    lot_no: s.lot_no,
                    expected_qty_milli: s.expected_qty_milli,
                    actual_qty_milli: s.actual_qty_milli,
                    expected_value: s.expected_value,
                    actual_value: s.actual_value,
                })
                .collect(),
            customer_debt: r.customer_debt.into_iter().map(debt_issue).collect(),
            supplier_debt: r.supplier_debt.into_iter().map(debt_issue).collect(),
            search_index: r.search_index.map(|s| SearchIssueDto {
                products: s.products,
                indexed: s.indexed,
            }),
            sequences: r
                .sequences
                .into_iter()
                .map(|s| SeqIssueDto {
                    prefix: s.prefix,
                    next_value: s.next_value,
                    max_used: s.max_used,
                })
                .collect(),
            ok: r.ok,
        }
    }
}

/// Dãy số chứng từ đã nâng.
#[derive(Debug, Serialize, ToSchema)]
pub struct SeqRaiseDto {
    pub prefix: String,
    pub from: i64,
    pub to: i64,
}

/// Kết quả "Dựng lại số dư từ sổ".
#[derive(Debug, Serialize, ToSchema)]
pub struct RepairReportDto {
    /// Số dòng tồn theo lô đã sửa / thêm.
    pub stock_rows: usize,
    /// Số dòng tồn / giá trị theo hàng đã sửa / thêm.
    pub cost_rows: usize,
    pub customers: usize,
    pub suppliers: usize,
    pub search_rebuilt: bool,
    pub sequences: Vec<SeqRaiseDto>,
}

impl From<pos_core::integrity::RepairReport> for RepairReportDto {
    fn from(r: pos_core::integrity::RepairReport) -> Self {
        RepairReportDto {
            stock_rows: r.stock_rows,
            cost_rows: r.cost_rows,
            customers: r.customers,
            suppliers: r.suppliers,
            search_rebuilt: r.search_rebuilt,
            sequences: r
                .sequences
                .into_iter()
                .map(|(prefix, from, to)| SeqRaiseDto { prefix, from, to })
                .collect(),
        }
    }
}
