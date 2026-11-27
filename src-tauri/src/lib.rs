//! Vỏ Tauri của POS Studio: chọn chế độ thiết bị, chạy server nhúng ở máy chính và in hoá đơn.

mod device_config;
mod printing;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use pos_api::{BoxError, ServerConfig, ServerHandle};
use serde::Serialize;
use tauri::{Manager, RunEvent};

use crate::device_config::{DeviceConfig, DeviceMode, validate_server_url};

/// Thông tin kết nối giao diện cần để biết gọi API ở đâu.
#[derive(Debug, Clone, Serialize)]
pub struct ConnectionInfo {
    pub mode: Option<DeviceMode>,
    pub base_url: Option<String>,
    pub app_version: String,
    /// `PORT_IN_USE` khi cổng của máy chính đang bận; `SERVER_START_FAILED` với lỗi khởi động khác.
    pub error: Option<String>,
}

struct Shell {
    config_dir: PathBuf,
    data_dir: PathBuf,
    config: Mutex<DeviceConfig>,
    server: Mutex<Option<ServerHandle>>,
    error: Mutex<Option<String>>,
    /// Giữ suốt một lần đổi chế độ để hai lần gọi không đan xen.
    op: tauri::async_runtime::Mutex<()>,
}

/// Chờ server cũ dừng êm trước khi mở lại hoặc tắt.
const RESTART_TIMEOUT: Duration = Duration::from_secs(5);
/// Chờ khi thoát ứng dụng.
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);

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
        ConnectionInfo {
            mode: cfg.mode,
            base_url: cfg.base_url(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            error: lock(&self.error).clone(),
        }
    }

    /// Đưa server nhúng về đúng trạng thái mà cấu hình hiện tại yêu cầu.
    async fn reconcile_server(&self) {
        let cfg = lock(&self.config).clone();
        let current = lock(&self.server).as_ref().map(|h| h.local_addr.port());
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
                *lock(&self.server) = Some(handle);
                *lock(&self.error) = None;
            }
            Err(e) => {
                eprintln!("[pos-studio] không khởi động được server nhúng: {e}");
                *lock(&self.error) = Some(error_code(&e).to_string());
            }
        }
    }

    async fn stop_server(&self, timeout: Duration) {
        let handle = lock(&self.server).take();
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

#[tauri::command]
fn get_connection(shell: tauri::State<'_, Shell>) -> ConnectionInfo {
    shell.info()
}

/// Đổi chế độ: kiểm tra, lưu, rồi mới cập nhật state và đồng bộ server. Lỗi thì không đổi gì.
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
    Ok(shell.info())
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
            let shell = Shell {
                config_dir,
                data_dir,
                config: Mutex::new(config),
                server: Mutex::new(None),
                error: Mutex::new(None),
                op: tauri::async_runtime::Mutex::new(()),
            };
            tauri::async_runtime::block_on(shell.reconcile_server());
            app.manage(shell);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_connection,
            set_mode,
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
}
