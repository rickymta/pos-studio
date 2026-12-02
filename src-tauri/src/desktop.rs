//! Phần chỉ có trên desktop: server nhúng của máy chính (kèm token máy chính, N3), tìm máy chính
//! qua mDNS và tự tìm lại máy chính khi đổi IP (N11, N12). Bản Android không biên dịch module này
//! (A1, A8).

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use pos_api::discovery::DiscoveredServer;
use pos_api::{BoxError, GateState, GuardMode, ServeError, ServerConfig, ServerHandle};
use tauri::Manager;

use crate::credentials::{self, Credentials};
use crate::device_config::{DeviceConfig, DeviceMode, validate_server_url};
use crate::{ServerError, Shell, lock};

/// Server nhúng đang chạy. Khoá async: `get_connection` giữ nó trong lúc hỏi server nhúng về
/// token máy chính.
pub type ServerState = tauri::async_runtime::Mutex<Option<ServerHandle>>;

/// Chờ server cũ dừng êm trước khi mở lại hoặc tắt.
pub const RESTART_TIMEOUT: Duration = Duration::from_secs(5);
/// Chờ khi thoát ứng dụng.
pub const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
/// Thời gian tìm lại máy chính khi quầy phụ mất kết nối nhiều lần (N12).
const REDISCOVER_TIMEOUT: Duration = Duration::from_secs(3);
/// Thời gian chờ một địa chỉ tìm lại được chứng minh biết token thiết bị.
const PROVE_TIMEOUT: Duration = Duration::from_secs(3);
/// Giới hạn thời gian tìm máy chính mà giao diện được xin.
const DISCOVER_MIN_MS: u64 = 500;
const DISCOVER_MAX_MS: u64 = 10_000;

const DISCOVERY_FAILED: &str = "DISCOVERY_FAILED";

/// Mã lỗi khởi động server nhúng cho giao diện: chặn hai máy chính (`ANOTHER_MAIN_RUNNING`,
/// `MAIN_SUPERSEDED`), cổng bận (`PORT_IN_USE`), còn lại `SERVER_START_FAILED`.
fn error_code(e: &BoxError) -> &'static str {
    if let Some(guard) = e.downcast_ref::<ServeError>() {
        return guard.code();
    }
    match e.downcast_ref::<std::io::Error>() {
        Some(io) if io.kind() == std::io::ErrorKind::AddrInUse => "PORT_IN_USE",
        _ => "SERVER_START_FAILED",
    }
}

/// Mã lỗi kèm địa chỉ máy chính kia (nếu có).
fn server_error(e: &BoxError) -> ServerError {
    let url = match e.downcast_ref::<ServeError>() {
        Some(ServeError::AnotherMainRunning { url }) => Some(url.clone()),
        Some(ServeError::MainSuperseded { url, .. }) => url.clone(),
        None => None,
    };
    ServerError::new(error_code(e), url)
}

impl Shell {
    /// Máy chính đang chạy mà bị máy chính mới thay (kiểm định kỳ, V12): ghi `MAIN_SUPERSEDED`
    /// (kèm địa chỉ máy mới từ file đánh dấu) để giao diện hiện màn bị thay.
    pub(crate) async fn note_superseded(&self) {
        let superseded = self
            .server
            .lock()
            .await
            .as_ref()
            .is_some_and(|h| h.gate_state() == GateState::Superseded);
        if superseded {
            let url = pos_api::guard::read_marker(&self.data_dir).map(|m| m.url);
            *lock(&self.error) = Some(ServerError::new(pos_api::error::MAIN_SUPERSEDED, url));
        }
    }

    /// Máy chính: bảo đảm token đã lưu là token máy chính còn hiệu lực, mất / sai thì cấp lại
    /// cho đúng thiết bị cũ (N3). Lỗi chỉ ghi log và giữ token đang có.
    pub(crate) async fn refresh_main_credentials(&self) {
        if lock(&self.config).mode != Some(DeviceMode::Main) {
            return;
        }
        let server = self.server.lock().await;
        let Some(handle) = server.as_ref() else {
            return;
        };
        let saved = lock(&self.credentials)
            .as_ref()
            .map(|c| c.device_token.clone());
        match handle.ensure_main_token(saved.as_deref()).await {
            Ok(Some((device_id, device_token, store_id))) => {
                let fresh = Credentials {
                    device_token,
                    device_id,
                    store_id,
                };
                if lock(&self.credentials).as_ref() != Some(&fresh) {
                    let saved = credentials::save(&self.data_dir, &fresh);
                    if let Err(e) = saved {
                        // Vẫn dùng token mới trong lần chạy này; lần sau cấp lại tiếp.
                        eprintln!("[pos-studio] không lưu được device.json: {e}");
                    }
                    *lock(&self.credentials) = Some(fresh);
                }
            }
            // Chưa thiết lập cửa hàng: token cũ (nếu có) không thuộc DB này.
            Ok(None) => *lock(&self.credentials) = None,
            Err(e) => eprintln!("[pos-studio] không kiểm được token máy chính: {e}"),
        }
    }

    /// Đưa server nhúng về đúng trạng thái mà cấu hình hiện tại yêu cầu.
    pub(crate) async fn reconcile_server(&self) {
        let cfg = lock(&self.config).clone();
        let current = self
            .server
            .lock()
            .await
            .as_ref()
            .map(|h| h.local_addr.port());
        match server_action(current, &cfg) {
            ServerAction::Keep => {}
            ServerAction::Stop => {
                self.stop_server(RESTART_TIMEOUT).await;
                *lock(&self.error) = None;
            }
            ServerAction::Start(port) => self.start_server(port).await,
            ServerAction::Restart(port) => {
                // Đợi server cũ nhả DB và cổng trước khi mở server mới.
                self.stop_server(RESTART_TIMEOUT).await;
                self.start_server(port).await;
            }
        }
    }

    async fn start_server(&self, port: u16) {
        let config = ServerConfig {
            data_dir: self.data_dir.clone(),
            bind: SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
            // Máy chính quảng bá mDNS để quầy phụ tìm thấy (N11).
            advertise: true,
            // Vỏ ứng dụng chỉ dùng danh sách CORS cố định (A21).
            dev_cors_origins: Vec::new(),
            // Sao lưu hằng ngày / khi chốt ca theo cài đặt; chặn hai máy chính của cùng cửa hàng
            // qua mDNS lúc khởi động và định kỳ (M7, V12).
            safety: pos_api::SafetyConfig {
                guard: GuardMode::Mdns,
                backup_scheduler: true,
                ..pos_api::SafetyConfig::default()
            },
        };
        match pos_api::serve(config).await {
            Ok(handle) => {
                *self.server.lock().await = Some(handle);
                *lock(&self.error) = None;
            }
            Err(e) => {
                eprintln!("[pos-studio] không khởi động được server nhúng: {e}");
                *lock(&self.error) = Some(server_error(&e));
            }
        }
    }

    pub(crate) async fn stop_server(&self, timeout: Duration) {
        let handle = self.server.lock().await.take();
        if let Some(handle) = handle {
            handle.shutdown_and_wait(timeout).await;
        }
    }
}

/// Việc cần làm với server nhúng để khớp cấu hình.
#[derive(Debug, PartialEq, Eq)]
enum ServerAction {
    Keep,
    Start(u16),
    Stop,
    Restart(u16),
}

/// `current` là cổng server đang chạy (nếu có).
fn server_action(current: Option<u16>, cfg: &DeviceConfig) -> ServerAction {
    let wanted = (cfg.mode == Some(DeviceMode::Main)).then_some(cfg.port);
    match (current, wanted) {
        (None, None) => ServerAction::Keep,
        (None, Some(p)) => ServerAction::Start(p),
        (Some(_), None) => ServerAction::Stop,
        (Some(c), Some(p)) if c == p => ServerAction::Keep,
        (Some(_), Some(p)) => ServerAction::Restart(p),
    }
}

/// Các địa chỉ mới (theo thứ tự ưu tiên) của máy quảng bá cùng cửa hàng `store_id` qua mDNS
/// (N12): rỗng khi không thấy, hoặc địa chỉ đang lưu vẫn nằm trong các địa chỉ được quảng bá.
/// `store_id` là công khai nên đây chỉ là ứng viên: phải qua `verify_server` mới được lưu.
fn rediscover_candidates(
    current: Option<&str>,
    store_id: &str,
    found: &[DiscoveredServer],
) -> Vec<String> {
    let same_store: Vec<&DiscoveredServer> = found
        .iter()
        .filter(|s| s.store_id.as_deref() == Some(store_id))
        .collect();
    let urls = || {
        same_store
            .iter()
            .flat_map(|s| s.urls.iter())
            .filter_map(|u| validate_server_url(Some(u)).ok())
    };
    if let Some(current) = current
        && urls().any(|u| u == current)
    {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for u in urls() {
        if !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

/// Tìm máy chính trong LAN qua mDNS trong `timeout_ms` (kẹp vào 500..=10 000).
#[tauri::command]
pub async fn discover_servers(timeout_ms: u64) -> Result<Vec<DiscoveredServer>, String> {
    let timeout = Duration::from_millis(timeout_ms.clamp(DISCOVER_MIN_MS, DISCOVER_MAX_MS));
    pos_api::discovery::browse(timeout).await.map_err(|e| {
        eprintln!("[pos-studio] không tìm được máy chính qua mDNS: {e}");
        DISCOVERY_FAILED.to_string()
    })
}

/// Quầy phụ mất kết nối nhiều lần: tìm máy chính cùng `store_id` ở địa chỉ khác (DHCP đổi IP)
/// rồi lưu địa chỉ mới, không phải ghép lại (N12). `store_id` là công khai (TXT mDNS, `/health`)
/// nên chỉ lưu địa chỉ khi máy ở đó chứng minh biết token của thiết bị này mà quầy không phải
/// gửi token (`POST /devices/prove`); máy giả mạo cùng `store_id` không nhận được token, phiên
/// hay mật khẩu thu ngân. Không phải quầy phụ / chưa ghép nối / không thấy / không chứng minh
/// được thì trả nguyên thông tin hiện tại.
#[tauri::command]
pub async fn rediscover_server(
    shell: tauri::State<'_, Shell>,
) -> Result<crate::ConnectionInfo, String> {
    let target = || {
        let cfg = lock(&shell.config);
        let creds = lock(&shell.credentials).clone();
        match (cfg.mode, creds) {
            (Some(DeviceMode::Counter), Some(c)) if !c.store_id.is_empty() => {
                Some((c, cfg.server_url.clone()))
            }
            _ => None,
        }
    };
    let Some((creds, current)) = target() else {
        return Ok(shell.info());
    };
    let store_id = creds.store_id.clone();
    // Tìm không giữ khoá: vài giây tìm không chặn get_connection.
    let found = pos_api::discovery::browse(REDISCOVER_TIMEOUT)
        .await
        .map_err(|e| {
            eprintln!("[pos-studio] không tìm lại được máy chính qua mDNS: {e}");
            DISCOVERY_FAILED.to_string()
        })?;
    // Hỏi từng ứng viên (không giữ khoá); địa chỉ đầu tiên chứng minh được thì dùng.
    let mut verified = None;
    for url in rediscover_candidates(current.as_deref(), &store_id, &found) {
        match pos_api::proof::verify_server(
            &url,
            &creds.device_id,
            &creds.device_token,
            PROVE_TIMEOUT,
        )
        .await
        {
            Ok(true) => {
                verified = Some(url);
                break;
            }
            Ok(false) => {
                eprintln!("[pos-studio] {url} cùng cửa hàng nhưng không chứng minh được token");
            }
            Err(e) => eprintln!("[pos-studio] không hỏi được {url}: {e}"),
        }
    }
    let Some(url) = verified else {
        return Ok(shell.info());
    };
    let _guard = shell.op.lock().await;
    // Cấu hình / token có thể đã đổi trong lúc tìm.
    match target() {
        Some((now, _)) if now == creds => {}
        _ => return Ok(shell.info()),
    }
    let mut candidate = lock(&shell.config).clone();
    candidate.server_url = Some(url);
    candidate
        .save(&shell.config_dir)
        .map_err(|e| e.to_string())?;
    *lock(&shell.config) = candidate;
    // `Replicator` nối tới địa chỉ mới.
    shell.reconcile_standby().await;
    Ok(shell.info())
}

/// Đưa cửa sổ đang chạy ra trước khi lần mở thứ hai thoát.
pub fn focus_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(mode: Option<DeviceMode>, port: u16) -> DeviceConfig {
        DeviceConfig {
            mode,
            port,
            server_url: None,
        }
    }

    #[test]
    fn server_action_matches_config() {
        let main = cfg(Some(DeviceMode::Main), 47615);
        assert_eq!(server_action(None, &main), ServerAction::Start(47615));
        assert_eq!(server_action(Some(47615), &main), ServerAction::Keep);
        assert_eq!(
            server_action(Some(40000), &main),
            ServerAction::Restart(47615)
        );
        let counter = cfg(Some(DeviceMode::Counter), 47615);
        assert_eq!(server_action(Some(47615), &counter), ServerAction::Stop);
        assert_eq!(server_action(None, &counter), ServerAction::Keep);
        assert_eq!(server_action(None, &cfg(None, 47615)), ServerAction::Keep);
    }

    #[test]
    fn server_action_unchanged_for_counter_with_credentials() {
        // Token đã lưu nằm ở device.json, không ảnh hưởng tới việc chạy server nhúng.
        let counter = DeviceConfig {
            mode: Some(DeviceMode::Counter),
            port: 47615,
            server_url: Some("http://192.168.1.10:47615".into()),
        };
        assert_eq!(server_action(None, &counter), ServerAction::Keep);
        assert_eq!(server_action(Some(47615), &counter), ServerAction::Stop);
        let main = DeviceConfig {
            mode: Some(DeviceMode::Main),
            ..counter
        };
        assert_eq!(server_action(None, &main), ServerAction::Start(47615));
    }

    #[test]
    fn error_code_maps_guard_errors() {
        let superseded: BoxError = Box::new(ServeError::MainSuperseded {
            url: Some("http://192.168.1.20:47615".into()),
            epoch: 2,
        });
        assert_eq!(error_code(&superseded), "MAIN_SUPERSEDED");
        assert_eq!(
            server_error(&superseded),
            ServerError::new("MAIN_SUPERSEDED", Some("http://192.168.1.20:47615".into()))
        );
        let other: BoxError = Box::new(ServeError::AnotherMainRunning {
            url: "http://192.168.1.21:47615".into(),
        });
        assert_eq!(error_code(&other), "ANOTHER_MAIN_RUNNING");
        assert_eq!(
            server_error(&other).url.as_deref(),
            Some("http://192.168.1.21:47615")
        );
        let busy: BoxError = Box::new(std::io::Error::from(std::io::ErrorKind::AddrInUse));
        assert_eq!(error_code(&busy), "PORT_IN_USE");
        assert_eq!(server_error(&busy), ServerError::new("PORT_IN_USE", None));
        let other_io: BoxError = Box::new(std::io::Error::other("x"));
        assert_eq!(error_code(&other_io), "SERVER_START_FAILED");
    }

    fn found(store_id: &str, urls: &[&str]) -> DiscoveredServer {
        DiscoveredServer {
            instance: format!("POS Studio {store_id}"),
            store_id: Some(store_id.to_string()),
            store_name: Some("Tạp hoá".into()),
            api_version: "1".into(),
            app_version: "0.1.0".into(),
            epoch: Some(1),
            urls: urls.iter().map(|u| u.to_string()).collect(),
        }
    }

    #[test]
    fn rediscover_candidates_only_same_store_and_new_urls() {
        let list = [
            found("other", &["http://192.168.1.50:47615"]),
            found(
                "s1",
                &["http://192.168.1.77:47615", "http://10.0.0.2:47615"],
            ),
            // Máy thứ hai quảng bá cùng store_id (giả mạo, hoặc trùng địa chỉ): vẫn chỉ là ứng
            // viên, phải chứng minh biết token mới được lưu.
            found(
                "s1",
                &["http://192.168.1.66:47615", "http://192.168.1.77:47615"],
            ),
        ];
        let cur = Some("http://192.168.1.10:47615");
        assert_eq!(
            rediscover_candidates(cur, "s1", &list),
            vec![
                "http://192.168.1.77:47615",
                "http://10.0.0.2:47615",
                "http://192.168.1.66:47615"
            ]
        );
        // Địa chỉ đang lưu vẫn còn quảng bá → không đổi.
        assert!(rediscover_candidates(Some("http://10.0.0.2:47615"), "s1", &list).is_empty());
        // Không thấy cửa hàng của mình → không nhảy sang cửa hàng khác.
        assert!(rediscover_candidates(cur, "s2", &list).is_empty());
        // URL hỏng bị bỏ qua.
        let bad = [found(
            "s1",
            &["http://[::1]junk", "http://192.168.1.9:47615"],
        )];
        assert_eq!(
            rediscover_candidates(cur, "s1", &bad),
            vec!["http://192.168.1.9:47615"]
        );
        assert_eq!(
            rediscover_candidates(None, "s1", &list)
                .first()
                .map(String::as_str),
            Some("http://192.168.1.77:47615")
        );
    }
}
