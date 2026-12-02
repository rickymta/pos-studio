//! Vỏ Tauri của POS Studio: chọn chế độ thiết bị và giữ token thiết bị (`device.json`). Trên
//! desktop còn chạy server nhúng ở máy chính, tìm máy chính qua mDNS và in hoá đơn (`desktop`,
//! `printing`); bản Android chỉ là thiết bị khách, có thêm plugin quét mã (A1).

#[cfg(all(test, desktop))]
mod conf_tests;
mod credentials;
#[cfg(desktop)]
mod desktop;
mod device_config;
#[cfg(desktop)]
mod files;
mod platform;
#[cfg(desktop)]
mod printing;
#[cfg(desktop)]
mod standby;
#[cfg(desktop)]
mod updater;

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::Manager;

use crate::credentials::Credentials;
use crate::device_config::{DeviceConfig, DeviceMode, validate_server_url};
use crate::platform::Platform;

/// Thông tin kết nối giao diện cần để biết gọi API ở đâu và bằng token thiết bị nào.
#[derive(Debug, Clone, Serialize)]
pub struct ConnectionInfo {
    pub mode: Option<DeviceMode>,
    pub base_url: Option<String>,
    pub app_version: String,
    /// `PORT_IN_USE` khi cổng của máy chính đang bận; `ANOTHER_MAIN_RUNNING` khi một máy chính
    /// khác của cửa hàng đang chạy; `MAIN_SUPERSEDED` khi đã có máy chính mới (lúc khởi động hoặc
    /// khi đang chạy); `SERVER_START_FAILED` với lỗi khởi động khác.
    pub error: Option<String>,
    /// Địa chỉ máy chính kia khi `error` là `ANOTHER_MAIN_RUNNING` / `MAIN_SUPERSEDED` (nếu biết).
    pub error_url: Option<String>,
    /// Token thiết bị do vỏ giữ (`device.json`); `None` khi chưa ghép nối / chưa thiết lập.
    pub device_token: Option<String>,
    pub device_id: Option<String>,
    /// Cửa hàng mà token thuộc về (thiết bị khách kiểm "đúng máy chính" theo `/health`).
    pub store_id: Option<String>,
    /// Nền tảng của vỏ (`desktop | android | ios`): giao diện biết có in / mDNS / camera (A2).
    pub platform: Platform,
}

struct Shell {
    config_dir: PathBuf,
    data_dir: PathBuf,
    config: Mutex<DeviceConfig>,
    /// Bản trong bộ nhớ của `device.json`.
    credentials: Mutex<Option<Credentials>>,
    /// Server nhúng của máy chính (chỉ desktop).
    #[cfg(desktop)]
    server: desktop::ServerState,
    /// `Replicator` của quầy phụ desktop (máy dự phòng, chỉ desktop).
    #[cfg(desktop)]
    standby: standby::StandbyState,
    error: Mutex<Option<ServerError>>,
    /// Giữ suốt một lần đổi chế độ / ghi token để hai lần gọi không đan xen.
    op: tauri::async_runtime::Mutex<()>,
}

/// Lỗi của server nhúng mà giao diện cần biết (mã + địa chỉ máy chính kia nếu có).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(mobile, allow(dead_code))]
struct ServerError {
    code: String,
    url: Option<String>,
}

impl ServerError {
    #[cfg(desktop)]
    fn new(code: &str, url: Option<String>) -> Self {
        Self {
            code: code.to_string(),
            url,
        }
    }
}

const NOT_COUNTER: &str = "NOT_COUNTER";
const INVALID_CREDENTIALS: &str = "INVALID_CREDENTIALS";
const MODE_NOT_SUPPORTED: &str = "MODE_NOT_SUPPORTED";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Thông tin kết nối dựng từ cấu hình, token đã lưu và lỗi server (nếu có).
fn connection_info(
    cfg: &DeviceConfig,
    creds: Option<&Credentials>,
    error: Option<ServerError>,
) -> ConnectionInfo {
    let (error, error_url) = match error {
        Some(e) => (Some(e.code), e.url),
        None => (None, None),
    };
    ConnectionInfo {
        mode: cfg.mode,
        base_url: cfg.base_url(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        error,
        error_url,
        device_token: creds.map(|c| c.device_token.clone()),
        device_id: creds.map(|c| c.device_id.clone()),
        store_id: creds.map(|c| c.store_id.clone()),
        platform: platform::CURRENT,
    }
}

impl Shell {
    fn info(&self) -> ConnectionInfo {
        let cfg = lock(&self.config);
        let creds = lock(&self.credentials);
        connection_info(&cfg, creds.as_ref(), lock(&self.error).clone())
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
}

/// Máy chính: kiểm (và cấp lại nếu mất) token máy chính trước khi trả; thiết bị khách: token
/// đã lưu.
#[tauri::command]
async fn get_connection(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    #[cfg(desktop)]
    {
        shell.note_superseded().await;
        shell.refresh_main_credentials().await;
    }
    Ok(shell.info())
}

/// Đổi chế độ: kiểm tra, lưu, rồi mới cập nhật state và đồng bộ server. Lỗi thì không đổi gì.
/// Chế độ không hợp nền tảng (A3) trả `MODE_NOT_SUPPORTED`. Đổi sang thiết bị khách không xoá
/// `device.json` (chỉ [`forget_server`] xoá).
#[tauri::command]
async fn set_mode(
    mode: DeviceMode,
    server_url: Option<String>,
    shell: tauri::State<'_, Shell>,
) -> Result<ConnectionInfo, String> {
    if !platform::mode_allowed(platform::CURRENT, mode) {
        return Err(MODE_NOT_SUPPORTED.to_string());
    }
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
    #[cfg(desktop)]
    {
        shell.reconcile_server().await;
        shell.refresh_main_credentials().await;
        shell.reconcile_standby().await;
    }
    Ok(shell.info())
}

/// Lưu token thiết bị: sau khi thiết lập (máy chính) và sau khi ghép nối (thiết bị khách).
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
        .map_err(|e| e.to_string())?;
    #[cfg(desktop)]
    shell.reconcile_standby().await;
    Ok(())
}

/// Xoá token khi thiết bị bị thu hồi; giữ chế độ và địa chỉ máy chính (để ghép lại).
#[tauri::command]
async fn clear_device_credentials(shell: tauri::State<'_, Shell>) -> Result<(), String> {
    let _guard = shell.op.lock().await;
    shell.drop_credentials().map_err(|e| e.to_string())?;
    #[cfg(desktop)]
    shell.reconcile_standby().await;
    Ok(())
}

/// Chỉ ở thiết bị khách (quầy phụ, điện thoại): xoá token, địa chỉ máy chính và chế độ (về màn
/// chọn chế độ / kết nối). Máy chính hoặc chưa chọn chế độ: `NOT_COUNTER` (giữ mã lỗi của M4).
#[tauri::command]
async fn forget_server(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    let mut candidate = lock(&shell.config).clone();
    if !candidate.mode.is_some_and(DeviceMode::is_client) {
        return Err(NOT_COUNTER.to_string());
    }
    // Xoá token trước: lỗi sau đó chỉ đưa thiết bị về màn ghép nối, không giữ token cũ.
    shell.drop_credentials().map_err(|e| e.to_string())?;
    candidate.mode = None;
    candidate.server_url = None;
    candidate
        .save(&shell.config_dir)
        .map_err(|e| e.to_string())?;
    *lock(&shell.config) = candidate;
    #[cfg(desktop)]
    {
        shell.reconcile_server().await;
        shell.reconcile_standby().await;
    }
    Ok(shell.info())
}

/// Tên thiết bị mặc định khi ghép nối: desktop là tên máy (`COMPUTERNAME` / `HOSTNAME`, rỗng
/// thì "Quầy"), điện thoại là "Điện thoại" (A18).
#[tauri::command]
fn device_hostname() -> String {
    platform::default_device_name(
        platform::CURRENT,
        std::env::var("COMPUTERNAME").ok(),
        std::env::var("HOSTNAME").ok(),
    )
}

/// Desktop: 13 lệnh của M4 (server nhúng, mDNS, in hoá đơn), `print_page` (hộp thoại in, M6),
/// `print_shift_close` / `shift_close_preview` (phiếu chốt ca, M6), máy dự phòng / nâng / lùi khi
/// bị thay, hộp thoại file và cập nhật (M7).
#[cfg(desktop)]
fn handlers() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        get_connection,
        set_mode,
        save_device_credentials,
        clear_device_credentials,
        forget_server,
        desktop::discover_servers,
        desktop::rediscover_server,
        device_hostname,
        printing::print_receipt,
        printing::print_test,
        printing::open_cash_drawer,
        printing::list_printers,
        printing::receipt_preview,
        printing::print_shift_close,
        printing::shift_close_preview,
        printing::print_page,
        standby::standby_status,
        standby::standby_refresh,
        standby::promote_standby,
        standby::demote_to_counter,
        files::pick_folder,
        files::pick_backup_file,
        files::save_file,
        updater::check_update,
        updater::install_update,
    ]
}

/// Điện thoại: chỉ các lệnh chung (không server, không mDNS, không in).
#[cfg(mobile)]
fn handlers() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        get_connection,
        set_mode,
        save_device_credentials,
        clear_device_credentials,
        forget_server,
        device_hostname,
    ]
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Hai máy chính cùng mở một thư mục dữ liệu sẽ tranh cổng và DB, kể cả khi chạy dev.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        desktop::focus_main(app)
    }));
    // Hộp thoại chọn thư mục / file và lưu file, chỉ gọi từ lệnh của vỏ (V16).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    // Tự cập nhật (V15): chỉ gọi từ lệnh của vỏ, khoá / địa chỉ truyền lúc gọi (`updater.rs`).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    // Quét mã bằng camera; giao diện gọi thẳng plugin (A5).
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    #[cfg_attr(mobile, allow(unused_mut))]
    let mut context = tauri::generate_context!();
    // Plugin updater lỗi lúc khởi động nếu thiếu khối `plugins.updater`: bù khối khoá rỗng.
    #[cfg(desktop)]
    updater::ensure_plugin_config(&mut context.config_mut().plugins);
    let app = builder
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
                #[cfg(desktop)]
                server: desktop::ServerState::new(None),
                #[cfg(desktop)]
                standby: standby::StandbyState::new(None),
                error: Mutex::new(None),
                op: tauri::async_runtime::Mutex::new(()),
            };
            #[cfg(desktop)]
            tauri::async_runtime::block_on(async {
                shell.reconcile_server().await;
                shell.refresh_main_credentials().await;
                shell.reconcile_standby().await;
            });
            app.manage(shell);
            Ok(())
        })
        .invoke_handler(handlers())
        .build(context)
        .expect("error while building POS Studio");
    #[cfg(desktop)]
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            let shell = app.state::<Shell>();
            tauri::async_runtime::block_on(async {
                shell.stop_standby().await;
                shell.stop_server(desktop::EXIT_TIMEOUT).await;
            });
        }
    });
    #[cfg(mobile)]
    app.run(|_, _| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_info_serializes_platform() {
        let cfg = DeviceConfig {
            mode: Some(DeviceMode::Counter),
            server_url: Some("http://192.168.1.10:47615".into()),
            ..DeviceConfig::default()
        };
        let json = serde_json::to_value(connection_info(&cfg, None, None)).unwrap();
        #[cfg(desktop)]
        assert_eq!(json["platform"], "desktop");
        assert_eq!(json["mode"], "counter");
        assert_eq!(json["base_url"], "http://192.168.1.10:47615");
        assert_eq!(json["device_token"], serde_json::Value::Null);
    }
}
