//! Vỏ Tauri của POS Studio: chọn chế độ thiết bị, chạy server nhúng ở máy chính, giữ token thiết
//! bị (`device.json`), tìm máy chính qua mDNS và in hoá đơn.

mod credentials;
mod device_config;
mod printing;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use pos_api::discovery::DiscoveredServer;
use pos_api::{BoxError, ServerConfig, ServerHandle};
use serde::Serialize;
use tauri::{Manager, RunEvent};

use crate::credentials::Credentials;
use crate::device_config::{DeviceConfig, DeviceMode, validate_server_url};

/// Thông tin kết nối giao diện cần để biết gọi API ở đâu và bằng token thiết bị nào.
#[derive(Debug, Clone, Serialize)]
pub struct ConnectionInfo {
    pub mode: Option<DeviceMode>,
    pub base_url: Option<String>,
    pub app_version: String,
    /// `PORT_IN_USE` khi cổng của máy chính đang bận; `SERVER_START_FAILED` với lỗi khởi động khác.
    pub error: Option<String>,
    /// Token thiết bị do vỏ giữ (`device.json`); `None` khi chưa ghép nối / chưa thiết lập.
    pub device_token: Option<String>,
    pub device_id: Option<String>,
    /// Cửa hàng mà token thuộc về (quầy phụ kiểm "đúng máy chính" theo `/health`).
    pub store_id: Option<String>,
}

struct Shell {
    config_dir: PathBuf,
    data_dir: PathBuf,
    config: Mutex<DeviceConfig>,
    /// Bản trong bộ nhớ của `device.json`.
    credentials: Mutex<Option<Credentials>>,
    /// Khoá async: `get_connection` giữ nó trong lúc hỏi server nhúng về token máy chính.
    server: tauri::async_runtime::Mutex<Option<ServerHandle>>,
    error: Mutex<Option<String>>,
    /// Giữ suốt một lần đổi chế độ / ghi token để hai lần gọi không đan xen.
    op: tauri::async_runtime::Mutex<()>,
}

/// Chờ server cũ dừng êm trước khi mở lại hoặc tắt.
const RESTART_TIMEOUT: Duration = Duration::from_secs(5);
/// Chờ khi thoát ứng dụng.
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
/// Thời gian tìm lại máy chính khi quầy phụ mất kết nối nhiều lần (N12).
const REDISCOVER_TIMEOUT: Duration = Duration::from_secs(3);
/// Thời gian chờ một địa chỉ tìm lại được chứng minh biết token thiết bị.
const PROVE_TIMEOUT: Duration = Duration::from_secs(3);
/// Giới hạn thời gian tìm máy chính mà giao diện được xin.
const DISCOVER_MIN_MS: u64 = 500;
const DISCOVER_MAX_MS: u64 = 10_000;
/// Tên thiết bị mặc định khi hệ điều hành không cho tên máy.
const DEFAULT_DEVICE_NAME: &str = "Quầy";

const NOT_COUNTER: &str = "NOT_COUNTER";
const DISCOVERY_FAILED: &str = "DISCOVERY_FAILED";
const INVALID_CREDENTIALS: &str = "INVALID_CREDENTIALS";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn error_code(e: &BoxError) -> &'static str {
    match e.downcast_ref::<std::io::Error>() {
        Some(io) if io.kind() == std::io::ErrorKind::AddrInUse => "PORT_IN_USE",
        _ => "SERVER_START_FAILED",
    }
}

impl Shell {
    fn info(&self) -> ConnectionInfo {
        let cfg = lock(&self.config);
        let creds = lock(&self.credentials);
        ConnectionInfo {
            mode: cfg.mode,
            base_url: cfg.base_url(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            error: lock(&self.error).clone(),
            device_token: creds.as_ref().map(|c| c.device_token.clone()),
            device_id: creds.as_ref().map(|c| c.device_id.clone()),
            store_id: creds.as_ref().map(|c| c.store_id.clone()),
        }
    }

    /// Ghi `device.json` rồi mới đổi bản trong bộ nhớ.
    fn store_credentials(&self, creds: Credentials) -> std::io::Result<()> {
        credentials::save(&self.data_dir, &creds)?;
        *lock(&self.credentials) = Some(creds);
        Ok(())
    }

    fn drop_credentials(&self) -> std::io::Result<()> {
        credentials::clear(&self.data_dir)?;
        *lock(&self.credentials) = None;
        Ok(())
    }

    /// Máy chính: bảo đảm token đã lưu là token máy chính còn hiệu lực, mất / sai thì cấp lại
    /// cho đúng thiết bị cũ (N3). Lỗi chỉ ghi log và giữ token đang có.
    async fn refresh_main_credentials(&self) {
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
    async fn reconcile_server(&self) {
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
        };
        match pos_api::serve(config).await {
            Ok(handle) => {
                *self.server.lock().await = Some(handle);
                *lock(&self.error) = None;
            }
            Err(e) => {
                eprintln!("[pos-studio] không khởi động được server nhúng: {e}");
                *lock(&self.error) = Some(error_code(&e).to_string());
            }
        }
    }

    async fn stop_server(&self, timeout: Duration) {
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

/// Tên máy của hệ điều hành làm tên thiết bị mặc định khi ghép nối.
fn hostname_or_default(computer_name: Option<String>, host_name: Option<String>) -> String {
    [computer_name, host_name]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_DEVICE_NAME.to_string())
}

/// Máy chính: kiểm (và cấp lại nếu mất) token máy chính trước khi trả; quầy phụ: token đã lưu.
#[tauri::command]
async fn get_connection(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    shell.refresh_main_credentials().await;
    Ok(shell.info())
}

/// Đổi chế độ: kiểm tra, lưu, rồi mới cập nhật state và đồng bộ server. Lỗi thì không đổi gì.
/// Đổi sang quầy phụ không xoá `device.json` (chỉ [`forget_server`] xoá).
#[tauri::command]
async fn set_mode(
    mode: DeviceMode,
    server_url: Option<String>,
    shell: tauri::State<'_, Shell>,
) -> Result<ConnectionInfo, String> {
    // Tuần tự hoá các lần đổi chế độ (mỗi lần có thể dừng/mở server).
    let _guard = shell.op.lock().await;
    let mut candidate = lock(&shell.config).clone();
    candidate.mode = Some(mode);
    if mode != DeviceMode::Main {
        candidate.server_url =
            Some(validate_server_url(server_url.as_deref()).map_err(str::to_string)?);
    }
    candidate
        .save(&shell.config_dir)
        .map_err(|e| e.to_string())?;
    *lock(&shell.config) = candidate;
    shell.reconcile_server().await;
    shell.refresh_main_credentials().await;
    Ok(shell.info())
}

/// Lưu token thiết bị: sau khi thiết lập (máy chính) và sau khi ghép nối (quầy phụ).
#[tauri::command]
async fn save_device_credentials(
    device_token: String,
    device_id: String,
    store_id: String,
    shell: tauri::State<'_, Shell>,
) -> Result<(), String> {
    if device_token.trim().is_empty() || device_id.trim().is_empty() {
        return Err(INVALID_CREDENTIALS.to_string());
    }
    let _guard = shell.op.lock().await;
    shell
        .store_credentials(Credentials {
            device_token,
            device_id,
            store_id,
        })
        .map_err(|e| e.to_string())
}

/// Xoá token khi thiết bị bị thu hồi; giữ chế độ và địa chỉ máy chính (để ghép lại).
#[tauri::command]
async fn clear_device_credentials(shell: tauri::State<'_, Shell>) -> Result<(), String> {
    let _guard = shell.op.lock().await;
    shell.drop_credentials().map_err(|e| e.to_string())
}

/// Chỉ ở quầy phụ: xoá token, địa chỉ máy chính và chế độ (về màn chọn chế độ).
#[tauri::command]
async fn forget_server(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    let mut candidate = lock(&shell.config).clone();
    if candidate.mode != Some(DeviceMode::Counter) {
        return Err(NOT_COUNTER.to_string());
    }
    // Xoá token trước: lỗi sau đó chỉ đưa quầy về màn ghép nối, không giữ token cũ.
    shell.drop_credentials().map_err(|e| e.to_string())?;
    candidate.mode = None;
    candidate.server_url = None;
    candidate
        .save(&shell.config_dir)
        .map_err(|e| e.to_string())?;
    *lock(&shell.config) = candidate;
    shell.reconcile_server().await;
    Ok(shell.info())
}

/// Tìm máy chính trong LAN qua mDNS trong `timeout_ms` (kẹp vào 500..=10 000).
#[tauri::command]
async fn discover_servers(timeout_ms: u64) -> Result<Vec<DiscoveredServer>, String> {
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
async fn rediscover_server(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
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
    Ok(shell.info())
}

/// Tên máy (`COMPUTERNAME` / `HOSTNAME`) làm tên mặc định khi ghép nối; rỗng thì "Quầy".
#[tauri::command]
fn device_hostname() -> String {
    hostname_or_default(
        std::env::var("COMPUTERNAME").ok(),
        std::env::var("HOSTNAME").ok(),
    )
}

/// Đưa cửa sổ đang chạy ra trước khi lần mở thứ hai thoát.
#[cfg(desktop)]
fn focus_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Hai máy chính cùng mở một thư mục dữ liệu sẽ tranh cổng và DB, kể cả khi chạy dev.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        focus_main(app)
    }));
    builder
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let config = DeviceConfig::load(&config_dir);
            let saved = credentials::load(&data_dir);
            let shell = Shell {
                config_dir,
                data_dir,
                config: Mutex::new(config),
                credentials: Mutex::new(saved),
                server: tauri::async_runtime::Mutex::new(None),
                error: Mutex::new(None),
                op: tauri::async_runtime::Mutex::new(()),
            };
            tauri::async_runtime::block_on(async {
                shell.reconcile_server().await;
                shell.refresh_main_credentials().await;
            });
            app.manage(shell);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_connection,
            set_mode,
            save_device_credentials,
            clear_device_credentials,
            forget_server,
            discover_servers,
            rediscover_server,
            device_hostname,
            printing::print_receipt,
            printing::print_test,
            printing::open_cash_drawer,
            printing::list_printers,
            printing::receipt_preview,
        ])
        .build(tauri::generate_context!())
        .expect("error while building POS Studio")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<Shell>().stop_server(EXIT_TIMEOUT));
            }
        });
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

    fn found(store_id: &str, urls: &[&str]) -> DiscoveredServer {
        DiscoveredServer {
            instance: format!("POS Studio {store_id}"),
            store_id: Some(store_id.to_string()),
            store_name: Some("Tạp hoá".into()),
            api_version: "1".into(),
            app_version: "0.1.0".into(),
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

    #[test]
    fn hostname_falls_back_to_default() {
        assert_eq!(hostname_or_default(Some("QUAY-01".into()), None), "QUAY-01");
        assert_eq!(
            hostname_or_default(Some("  ".into()), Some("may-2".into())),
            "may-2"
        );
        assert_eq!(hostname_or_default(None, None), "Quầy");
    }
}
