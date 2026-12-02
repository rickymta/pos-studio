//! Tự cập nhật (spec 5.4, V15, chỉ desktop): `tauri-plugin-updater` gọi từ lệnh của vỏ.
//!
//! - Khoá công khai **cố định lúc build** (`POS_UPDATER_PUBKEY`); địa chỉ lúc build
//!   (`POS_UPDATER_ENDPOINT`), đổi được lúc chạy bằng `<app_config_dir>/update.json`
//!   `{"endpoint": "https://…"}` (chỉ `https`; file này **không** đổi được khoá).
//! - Thiếu khoá hoặc địa chỉ → tắt: `check_update` trả `enabled: false` mà không gọi mạng, giao diện
//!   báo cài bản mới bằng tay.
//! - Plugin bắt buộc có khối `plugins.updater` (thiếu thì lỗi lúc dựng ứng dụng): `tauri.conf.json`
//!   có khối với khoá rỗng, [`ensure_plugin_config`] bù khi thiếu; mọi lần kiểm đều truyền khoá /
//!   địa chỉ qua `updater_builder()`.
//! - Cài trên máy chính: sao lưu `pre_update` → tải (sự kiện `update-progress`) → dừng máy dự
//!   phòng và server nhúng → cài (Windows: trình cài NSIS chạy chế độ passive, ứng dụng thoát).

use std::path::Path;
use std::time::Duration;

use pos_api::backup_worker::BackupKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{Emitter, Url};
use tauri_plugin_updater::UpdaterExt;

use crate::device_config::DeviceMode;
use crate::{Shell, lock};

/// Khoá công khai minisign của bản dựng (base64 như `pnpm tauri signer generate` in ra).
pub const BUILD_PUBKEY: Option<&str> = option_env!("POS_UPDATER_PUBKEY");
/// Địa chỉ `latest.json` của bản dựng.
pub const BUILD_ENDPOINT: Option<&str> = option_env!("POS_UPDATER_ENDPOINT");
/// File đổi địa chỉ phát hành lúc chạy, trong thư mục cấu hình của ứng dụng.
pub const OVERRIDE_FILE: &str = "update.json";
/// Sự kiện tiến độ tải bản cập nhật.
pub const PROGRESS_EVENT: &str = "update-progress";

const UPDATER_DISABLED: &str = "UPDATER_DISABLED";
const NO_UPDATE: &str = "NO_UPDATE";
const BACKUP_FAILED: &str = "BACKUP_FAILED";
/// Thời gian chờ khi kiểm bản mới (giao diện đang chờ).
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// Phát sự kiện tiến độ mỗi chừng này byte.
const PROGRESS_STEP: u64 = 256 * 1024;

/// Cấu hình updater sau khi gộp giá trị lúc build và file đổi địa chỉ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdaterConfig {
    Disabled,
    Enabled { pubkey: String, endpoint: Url },
}

/// Nội dung `update.json`. Chỉ có địa chỉ: trường khác (kể cả `pubkey`) bị bỏ qua.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateOverride {
    #[serde(default)]
    pub endpoint: Option<String>,
}

fn https_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    (url.scheme() == "https" && url.host_str().is_some()).then_some(url)
}

/// Khoá **chỉ** từ `build_pubkey`; địa chỉ từ file đổi địa chỉ (nếu là `https` hợp lệ), không thì
/// từ `build_endpoint` (cũng phải `https`). Thiếu khoá hoặc địa chỉ → `Disabled`.
pub fn resolve(
    build_pubkey: Option<&str>,
    build_endpoint: Option<&str>,
    override_file: Option<UpdateOverride>,
) -> UpdaterConfig {
    let Some(pubkey) = build_pubkey.map(str::trim).filter(|k| !k.is_empty()) else {
        return UpdaterConfig::Disabled;
    };
    let endpoint = override_file
        .and_then(|o| o.endpoint)
        .and_then(|e| https_url(&e))
        .or_else(|| build_endpoint.and_then(https_url));
    match endpoint {
        Some(endpoint) => UpdaterConfig::Enabled {
            pubkey: pubkey.to_string(),
            endpoint,
        },
        None => UpdaterConfig::Disabled,
    }
}

/// Đọc `<config_dir>/update.json`; không có / hỏng → `None` (hỏng thì ghi log).
pub fn load_override(config_dir: &Path) -> Option<UpdateOverride> {
    let path = config_dir.join(OVERRIDE_FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str(&text) {
        Ok(o) => Some(o),
        Err(e) => {
            eprintln!("[pos-studio] bỏ qua {}: {e}", path.display());
            None
        }
    }
}

/// Bù khối `plugins.updater` tối thiểu (khoá rỗng) khi cấu hình thiếu: plugin đọc khối này lúc
/// khởi động và lỗi nếu không có, làm ứng dụng không mở được.
pub fn ensure_plugin_config(plugins: &mut tauri::utils::config::PluginConfig) {
    let slot = plugins
        .0
        .entry("updater".to_string())
        .or_insert(Value::Null);
    if slot.is_null() {
        *slot = json!({ "pubkey": "", "endpoints": [] });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AvailableUpdate {
    pub version: String,
    /// `pub_date` của `latest.json` (nguyên văn).
    pub date: Option<String>,
    pub notes: Option<String>,
}

/// Kết quả `check_update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    /// `false` khi bản dựng chưa cấu hình tự cập nhật (cài tay).
    pub enabled: bool,
    pub current_version: String,
    pub available: Option<AvailableUpdate>,
    /// Lỗi khi kiểm (mạng, chữ ký, `latest.json` hỏng).
    pub error: Option<String>,
}

impl UpdateInfo {
    fn disabled(current_version: String) -> Self {
        Self {
            enabled: false,
            current_version,
            available: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

fn available(update: &tauri_plugin_updater::Update) -> AvailableUpdate {
    AvailableUpdate {
        version: update.version.clone(),
        date: update
            .raw_json
            .get("pub_date")
            .and_then(Value::as_str)
            .map(str::to_string),
        notes: update.body.clone(),
    }
}

impl Shell {
    fn updater_config(&self) -> UpdaterConfig {
        resolve(
            BUILD_PUBKEY,
            BUILD_ENDPOINT,
            load_override(&self.config_dir),
        )
    }

    /// Máy chính có server nhúng: sao lưu `pre_update` và chờ xong. Không khoá server trong lúc
    /// chụp (CSDL lớn có thể mất vài chục giây).
    async fn backup_before_update(&self) -> Result<(), String> {
        if lock(&self.config).mode != Some(DeviceMode::Main) {
            return Ok(());
        }
        let job = self
            .server
            .lock()
            .await
            .as_ref()
            .map(|h| h.backup_now(BackupKind::PreUpdate));
        match job {
            Some(job) => job
                .await
                .map(|_| ())
                .map_err(|e| format!("{BACKUP_FAILED}: {e}")),
            None => Ok(()),
        }
    }
}

fn updater(
    app: &tauri::AppHandle,
    pubkey: &str,
    endpoint: &Url,
    timeout: Option<Duration>,
) -> Result<tauri_plugin_updater::Updater, tauri_plugin_updater::Error> {
    let mut builder = app
        .updater_builder()
        .pubkey(pubkey)
        .endpoints(vec![endpoint.clone()])?;
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder.build()
}

/// Kiểm bản mới. Tắt → `enabled: false`, không gọi mạng; lỗi khi kiểm nằm trong `error`.
#[tauri::command]
pub async fn check_update(
    app: tauri::AppHandle,
    shell: tauri::State<'_, Shell>,
) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    let UpdaterConfig::Enabled { pubkey, endpoint } = shell.updater_config() else {
        return Ok(UpdateInfo::disabled(current_version));
    };
    let found = match updater(&app, &pubkey, &endpoint, Some(CHECK_TIMEOUT)) {
        Ok(u) => u.check().await,
        Err(e) => Err(e),
    };
    Ok(match found {
        Ok(update) => UpdateInfo {
            enabled: true,
            current_version,
            available: update.as_ref().map(available),
            error: None,
        },
        Err(e) => UpdateInfo {
            enabled: true,
            current_version,
            available: None,
            error: Some(e.to_string()),
        },
    })
}

/// Tải và cài bản mới: máy chính sao lưu `pre_update` trước (lỗi thì dừng), tải (phát
/// `update-progress {downloaded, total}`), dừng máy dự phòng và server nhúng rồi cài. Windows:
/// trình cài chạy và ứng dụng thoát; nền tảng khác khởi động lại. Cài lỗi → mở lại server.
#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle,
    shell: tauri::State<'_, Shell>,
) -> Result<(), String> {
    let UpdaterConfig::Enabled { pubkey, endpoint } = shell.updater_config() else {
        return Err(UPDATER_DISABLED.to_string());
    };
    let update = updater(&app, &pubkey, &endpoint, None)
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| NO_UPDATE.to_string())?;
    shell.backup_before_update().await?;

    let mut downloaded: u64 = 0;
    let mut reported: u64 = 0;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                if downloaded - reported >= PROGRESS_STEP || Some(downloaded) == total {
                    reported = downloaded;
                    let _ = app.emit(PROGRESS_EVENT, Progress { downloaded, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;

    // Không cho đổi chế độ (mở lại server) trong lúc cài.
    let _guard = shell.op.lock().await;
    shell.stop_standby().await;
    shell.stop_server(crate::desktop::EXIT_TIMEOUT).await;
    if let Err(e) = update.install(&bytes) {
        eprintln!("[pos-studio] cài bản cập nhật lỗi: {e}");
        shell.reconcile_server().await;
        shell.refresh_main_credentials().await;
        shell.reconcile_standby().await;
        return Err(e.to_string());
    }
    // Windows thoát ngay trong `install`; nền tảng khác phải tự mở lại bản mới.
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk=";
    const BUILD_URL: &str = "https://updates.example.vn/pos-studio/latest.json";

    fn over(json: &str) -> Option<UpdateOverride> {
        Some(serde_json::from_str(json).unwrap())
    }

    fn enabled(endpoint: &str) -> UpdaterConfig {
        UpdaterConfig::Enabled {
            pubkey: KEY.to_string(),
            endpoint: Url::parse(endpoint).unwrap(),
        }
    }

    #[test]
    fn updater_disabled_without_build_env() {
        assert_eq!(resolve(None, None, None), UpdaterConfig::Disabled);
        // Chỉ có khoá, hoặc chỉ có địa chỉ.
        assert_eq!(resolve(Some(KEY), None, None), UpdaterConfig::Disabled);
        assert_eq!(
            resolve(None, Some(BUILD_URL), None),
            UpdaterConfig::Disabled
        );
        // Khoá rỗng, địa chỉ không phải https.
        assert_eq!(
            resolve(Some("  "), Some(BUILD_URL), None),
            UpdaterConfig::Disabled
        );
        assert_eq!(
            resolve(
                Some(KEY),
                Some("http://updates.example.vn/latest.json"),
                None
            ),
            UpdaterConfig::Disabled
        );
        // File đổi địa chỉ không bật được updater khi bản dựng không có khoá.
        assert_eq!(
            resolve(
                None,
                None,
                over(r#"{"endpoint": "https://x.vn/latest.json"}"#)
            ),
            UpdaterConfig::Disabled
        );
        assert_eq!(
            resolve(Some(KEY), Some(BUILD_URL), None),
            enabled(BUILD_URL)
        );
        assert_eq!(
            UpdateInfo::disabled("0.1.0".into()),
            UpdateInfo {
                enabled: false,
                current_version: "0.1.0".into(),
                available: None,
                error: None,
            }
        );
    }

    #[test]
    fn endpoint_override_cannot_change_key() {
        let other = "https://lan.cuahang.vn/pos/latest.json";
        // Địa chỉ https trong file thay địa chỉ lúc build, khoá vẫn của bản dựng.
        assert_eq!(
            resolve(
                Some(KEY),
                Some(BUILD_URL),
                over(&format!(r#"{{"endpoint": "{other}"}}"#))
            ),
            enabled(other)
        );
        // Bản dựng có khoá nhưng chưa có địa chỉ: file cung cấp địa chỉ.
        assert_eq!(
            resolve(
                Some(KEY),
                None,
                over(&format!(r#"{{"endpoint": "{other}"}}"#))
            ),
            enabled(other)
        );
        // http / hỏng → bỏ qua, giữ địa chỉ lúc build.
        for bad in [
            r#"{"endpoint": "http://lan.cuahang.vn/latest.json"}"#,
            r#"{"endpoint": "file:///C:/latest.json"}"#,
            r#"{"endpoint": "không phải url"}"#,
            r#"{}"#,
        ] {
            assert_eq!(
                resolve(Some(KEY), Some(BUILD_URL), over(bad)),
                enabled(BUILD_URL),
                "{bad}"
            );
        }
        // `pubkey` trong file bị bỏ.
        assert_eq!(
            resolve(
                Some(KEY),
                Some(BUILD_URL),
                over(&format!(
                    r#"{{"endpoint": "{other}", "pubkey": "KHOA-GIA"}}"#
                ))
            ),
            enabled(other)
        );
    }

    #[test]
    fn load_override_reads_file_and_ignores_broken() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_override(dir.path()).is_none());
        std::fs::write(dir.path().join(OVERRIDE_FILE), "{hỏng").unwrap();
        assert!(load_override(dir.path()).is_none());
        std::fs::write(
            dir.path().join(OVERRIDE_FILE),
            r#"{"endpoint": "https://x.vn/latest.json", "pubkey": "KHOA-GIA"}"#,
        )
        .unwrap();
        assert_eq!(
            load_override(dir.path()).unwrap().endpoint.as_deref(),
            Some("https://x.vn/latest.json")
        );
    }

    #[test]
    fn plugin_config_filled_only_when_missing() {
        let mut plugins = tauri::utils::config::PluginConfig::default();
        ensure_plugin_config(&mut plugins);
        assert_eq!(plugins.0["updater"]["pubkey"], "");
        // Plugin đọc được khối bù (không lỗi lúc khởi động).
        let cfg: Result<tauri_plugin_updater::Config, _> =
            serde_json::from_value(plugins.0["updater"].clone());
        assert!(cfg.is_ok(), "{cfg:?}");
        // Thiếu khối → plugin lỗi (lý do phải bù).
        let missing: Result<tauri_plugin_updater::Config, _> = serde_json::from_value(Value::Null);
        assert!(missing.is_err());
        // Có sẵn thì giữ nguyên.
        plugins
            .0
            .insert("updater".into(), json!({ "pubkey": "K", "endpoints": [] }));
        ensure_plugin_config(&mut plugins);
        assert_eq!(plugins.0["updater"]["pubkey"], "K");
    }

    #[test]
    fn shipped_conf_block_is_accepted_by_plugin() {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let block = conf["plugins"]["updater"].clone();
        let cfg: tauri_plugin_updater::Config = serde_json::from_value(block).unwrap();
        assert!(cfg.pubkey.is_empty());
        assert!(cfg.endpoints.is_empty());
    }
}
