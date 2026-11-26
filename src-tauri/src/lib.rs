//! Vỏ Tauri của POS Studio: chọn chế độ thiết bị và chạy server nhúng ở máy chính.

mod device_config;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Mutex;

use pos_api::{BoxError, ServerConfig, ServerHandle};
use serde::Serialize;
use tauri::{Manager, RunEvent};

use crate::device_config::{DeviceConfig, DeviceMode};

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
}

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

    /// Khởi động server nhúng nếu đang ở chế độ máy chính và server chưa chạy.
    fn start_server_if_main(&self) {
        let port = {
            let cfg = lock(&self.config);
            if cfg.mode != Some(DeviceMode::Main) {
                return;
            }
            cfg.port
        };
        if lock(&self.server).is_some() {
            return;
        }
        let config = ServerConfig {
            data_dir: self.data_dir.clone(),
            bind: SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
        };
        match tauri::async_runtime::block_on(pos_api::serve(config)) {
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

    fn stop_server(&self) {
        if let Some(handle) = lock(&self.server).take() {
            let _ = handle.shutdown.send(());
        }
    }
}

#[tauri::command]
fn get_connection(shell: tauri::State<'_, Shell>) -> ConnectionInfo {
    shell.info()
}

#[tauri::command]
fn set_mode(
    mode: DeviceMode,
    server_url: Option<String>,
    shell: tauri::State<'_, Shell>,
) -> Result<ConnectionInfo, String> {
    {
        let mut cfg = lock(&shell.config);
        cfg.mode = Some(mode);
        cfg.server_url = server_url
            .map(|u| u.trim().trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty());
        cfg.save(&shell.config_dir).map_err(|e| e.to_string())?;
    }
    if mode == DeviceMode::Main {
        shell.start_server_if_main();
    } else {
        *lock(&shell.error) = None;
    }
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
    // Hai máy chính cùng mở một thư mục dữ liệu sẽ tranh DB. Chỉ bản release: bản dev trùng
    // identifier sẽ chuyển giao cho bản đã cài đang chạy rồi thoát.
    #[cfg(desktop)]
    let builder = if cfg!(debug_assertions) {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main(app)
        }))
    };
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
            };
            shell.start_server_if_main();
            app.manage(shell);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_connection, set_mode])
        .build(tauri::generate_context!())
        .expect("error while building POS Studio")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Shell>().stop_server();
            }
        });
}
