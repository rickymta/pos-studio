//! Máy dự phòng trong ứng dụng (spec 11.2, V9, V11; chỉ desktop): quầy phụ desktop đã ghép nối
//! chạy `Replicator` kéo bản sao của máy chính vào `<app_data_dir>/standby/` (máy chính chưa chỉ
//! định máy này thì `Replicator` nằm chờ `NOT_STANDBY` tới khi giao diện gọi `standby_refresh`);
//! lệnh nâng bản sao thành máy chính; lệnh chuyển máy chính đã bị thay thành quầy phụ.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pos_api::promote::{PromoteRequest, ReplicaSummary, replica_summary, standby_promoted};
use pos_api::replica::client::{ReplicaStatus, ReplicatorConfig, ReplicatorHandle, spawn};
use serde::Serialize;

use crate::credentials::Credentials;
use crate::device_config::DeviceMode;
use crate::{ConnectionInfo, NOT_COUNTER, Shell, lock};

/// Thư mục bản sao trong thư mục dữ liệu của ứng dụng.
pub const STANDBY_DIR: &str = "standby";
/// Chờ tối đa giữa hai lần nối lại máy chính.
const BACKOFF_MAX: Duration = Duration::from_secs(30);

const NO_REPLICA: &str = pos_api::promote::NO_REPLICA;
const CONFIRM_MISMATCH: &str = "CONFIRM_MISMATCH";
const NOT_SUPERSEDED: &str = "NOT_SUPERSEDED";
const DEMOTE_FAILED: &str = "DEMOTE_FAILED";

/// `<data>/standby`.
pub fn standby_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(STANDBY_DIR)
}

/// Việc cần làm với `Replicator` để khớp cấu hình.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandbyAction {
    Start,
    Stop,
    Keep,
}

/// Chạy `Replicator` khi máy là quầy phụ (`Counter`) đã ghép nối (có token): mọi quầy desktop
/// thử nối một lần lúc mở (V9). Máy chính, điện thoại, chưa ghép nối thì không chạy.
pub fn standby_action(
    mode: Option<DeviceMode>,
    creds: Option<&Credentials>,
    running: bool,
) -> StandbyAction {
    let wanted =
        mode == Some(DeviceMode::Counter) && creds.is_some_and(|c| !c.device_token.is_empty());
    match (running, wanted) {
        (false, true) => StandbyAction::Start,
        (true, false) => StandbyAction::Stop,
        _ => StandbyAction::Keep,
    }
}

/// `Replicator` đang chạy và cấu hình nó được dựng từ.
pub struct Running {
    handle: ReplicatorHandle,
    server_url: String,
    device_id: String,
    device_token: String,
}

/// `Replicator` của vỏ (khoá async: dừng phải chờ tác vụ xong).
pub type StandbyState = tauri::async_runtime::Mutex<Option<Running>>;

/// Trạng thái máy dự phòng cho giao diện: trạng thái `Replicator` (các trường của
/// `ReplicaStatus` ở mức trên cùng) cộng tóm tắt bản sao trên đĩa (`replica`: có bản sao chưa,
/// tên cửa hàng, dữ liệu tới lúc nào) — có cả khi `Replicator` không chạy (máy chính đã chết).
#[derive(Debug, Clone, Serialize)]
pub struct StandbyInfo {
    #[serde(flatten)]
    pub status: ReplicaStatus,
    pub replica: Option<ReplicaSummary>,
}

impl Shell {
    /// Đưa `Replicator` về đúng trạng thái mà chế độ / token / địa chỉ hiện tại yêu cầu (đổi địa
    /// chỉ máy chính hoặc token thì chạy lại).
    pub(crate) async fn reconcile_standby(&self) {
        let (mode, creds, url) = {
            let cfg = lock(&self.config);
            (
                cfg.mode,
                lock(&self.credentials).clone(),
                cfg.server_url.clone(),
            )
        };
        let mut slot = self.standby.lock().await;
        let changed = match (slot.as_ref(), creds.as_ref(), url.as_deref()) {
            (Some(r), Some(c), Some(u)) => {
                r.server_url != u || r.device_id != c.device_id || r.device_token != c.device_token
            }
            _ => false,
        };
        if changed && let Some(r) = slot.take() {
            r.handle.stop().await;
        }
        match standby_action(mode, creds.as_ref(), slot.is_some()) {
            StandbyAction::Keep => {}
            StandbyAction::Stop => {
                if let Some(r) = slot.take() {
                    r.handle.stop().await;
                }
            }
            StandbyAction::Start => {
                let (Some(c), Some(u)) = (creds, url) else {
                    return;
                };
                // Lần nâng trước dừng giữa chừng: bản sao đã là CSDL máy chính (kỷ nguyên mới).
                // `Replicator` không được đụng vào; nâng lại sẽ làm tiếp.
                if standby_promoted(&standby_dir(&self.data_dir)) {
                    eprintln!(
                        "[pos-studio] bản sao đã nâng dở: không chạy Replicator, hãy nâng lại để \
                         hoàn tất"
                    );
                    return;
                }
                let handle = spawn(ReplicatorConfig {
                    server_url: u.clone(),
                    device_id: c.device_id.clone(),
                    device_token: c.device_token.clone(),
                    dir: standby_dir(&self.data_dir),
                    app_version: env!("CARGO_PKG_VERSION").to_string(),
                    backoff_max: BACKOFF_MAX,
                });
                *slot = Some(Running {
                    handle,
                    server_url: u,
                    device_id: c.device_id,
                    device_token: c.device_token,
                });
            }
        }
    }

    /// Dừng `Replicator` (nhả file bản sao).
    pub(crate) async fn stop_standby(&self) {
        let running = self.standby.lock().await.take();
        if let Some(r) = running {
            r.handle.stop().await;
        }
    }

    fn replica_summary(&self) -> Option<ReplicaSummary> {
        match replica_summary(&standby_dir(&self.data_dir)) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[pos-studio] không đọc được bản sao: {e}");
                None
            }
        }
    }
}

/// Trạng thái máy dự phòng (`Idle` khi không phải quầy phụ / chưa ghép nối).
#[tauri::command]
pub async fn standby_status(shell: tauri::State<'_, Shell>) -> Result<StandbyInfo, String> {
    let status = shell
        .standby
        .lock()
        .await
        .as_ref()
        .map(|r| r.handle.status.borrow().clone())
        .unwrap_or_default();
    let dir = standby_dir(&shell.data_dir);
    let replica = tauri::async_runtime::spawn_blocking(move || replica_summary(&dir))
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|e| {
            eprintln!("[pos-studio] không đọc được bản sao: {e}");
            None
        });
    Ok(StandbyInfo { status, replica })
}

/// Giao diện thấy `settings.changed` id `standby` (vừa được chỉ định / bỏ chỉ định): nối lại
/// ngay thay vì chờ.
#[tauri::command]
pub async fn standby_refresh(shell: tauri::State<'_, Shell>) -> Result<(), String> {
    let _guard = shell.op.lock().await;
    shell.reconcile_standby().await;
    if let Some(r) = shell.standby.lock().await.as_ref() {
        r.handle.refresh();
    }
    Ok(())
}

/// So tên cửa hàng gõ vào (bước 2 của xác nhận hai bước) với tên trong bản sao: bỏ khoảng trắng
/// thừa, không phân biệt hoa thường.
pub fn store_name_matches(typed: &str, replica: Option<&str>) -> bool {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    match replica {
        Some(name) => !name.trim().is_empty() && norm(typed) == norm(name),
        None => false,
    }
}

/// Nâng máy dự phòng này làm máy chính (V11). Chỉ ở quầy phụ đã ghép nối, có bản sao; tên cửa
/// hàng phải khớp (`CONFIRM_MISMATCH`). Dừng `Replicator`, từ chối khi máy chính cũ còn trả lời
/// (`MAIN_STILL_RUNNING`), sao lưu bản sao, nâng, dời vào thư mục dữ liệu, rồi chạy server nhúng
/// như máy chính (token của quầy này nay là token máy chính, N3). Lỗi trả mã (`NO_REPLICA`,
/// `INVALID_CREDENTIALS`, `PERMISSION_DENIED`, `MAIN_STILL_RUNNING`, ...); lỗi sau khi đã dừng
/// `Replicator` thì chạy lại nó.
#[tauri::command]
pub async fn promote_standby(
    username: String,
    password: String,
    confirm_store_name: String,
    shell: tauri::State<'_, Shell>,
) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    let (mode, creds, url) = {
        let cfg = lock(&shell.config);
        (
            cfg.mode,
            lock(&shell.credentials).clone(),
            cfg.server_url.clone(),
        )
    };
    let Some(creds) = creds.filter(|_| mode == Some(DeviceMode::Counter)) else {
        return Err(NOT_COUNTER.to_string());
    };
    let Some(summary) = shell.replica_summary() else {
        return Err(NO_REPLICA.to_string());
    };
    if !store_name_matches(&confirm_store_name, summary.store_name.as_deref()) {
        return Err(CONFIRM_MISMATCH.to_string());
    }
    let req = PromoteRequest {
        data_dir: shell.data_dir.clone(),
        standby_dir: standby_dir(&shell.data_dir),
        main_url: url,
        store_id: creds.store_id.clone(),
        device_id: creds.device_id.clone(),
        username,
        password,
        guard: pos_api::GuardMode::Mdns,
    };
    match pos_api::promote::promote_standby(req, shell.stop_standby()).await {
        Ok(p) => {
            eprintln!(
                "[pos-studio] đã nâng máy dự phòng thành máy chính (kỷ nguyên {}), bản sao lưu \
                 trước khi nâng: {}",
                p.report.epoch,
                p.pre_promote.path.display()
            );
            if let Some(e) = &p.images_error {
                eprintln!("[pos-studio] một số ảnh chưa dời được (còn ở standby/images): {e}");
            }
        }
        Err(e) => {
            eprintln!("[pos-studio] không nâng được máy dự phòng: {e}");
            shell.reconcile_standby().await;
            return Err(e.code);
        }
    }
    let mut candidate = lock(&shell.config).clone();
    candidate.mode = Some(DeviceMode::Main);
    if let Err(e) = candidate.save(&shell.config_dir) {
        // Dữ liệu đã nâng; lần mở sau vẫn là quầy phụ nếu không lưu được → báo lỗi rõ.
        eprintln!("[pos-studio] không lưu được chế độ máy chính: {e}");
    }
    *lock(&shell.config) = candidate;
    shell.reconcile_standby().await;
    shell.reconcile_server().await;
    shell.refresh_main_credentials().await;
    Ok(shell.info())
}

/// Đổi tên `pos.db` (+`-wal`, `-shm`) thành `pos.db.superseded-<stamp>`; không có thì thôi.
pub fn set_aside_superseded_db(data_dir: &Path, stamp: &str) -> std::io::Result<Option<PathBuf>> {
    let db = data_dir.join("pos.db");
    if !db.exists() {
        return Ok(None);
    }
    let aside = data_dir.join(format!("pos.db.superseded-{stamp}"));
    for suffix in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{suffix}", db.display()));
        if from.exists() {
            std::fs::rename(&from, PathBuf::from(format!("{}{suffix}", aside.display())))?;
        }
    }
    Ok(Some(aside))
}

/// Máy chính đã bị máy chính mới thay (`MAIN_SUPERSEDED`, lúc khởi động hoặc khi đang chạy):
/// dừng server, cất `pos.db` sang `pos.db.superseded-<ts>`, xoá token và file đánh dấu, về chế
/// độ chưa chọn (màn chọn chế độ / ghép nối với máy chính mới). Khác → `NOT_SUPERSEDED`.
#[tauri::command]
pub async fn demote_to_counter(shell: tauri::State<'_, Shell>) -> Result<ConnectionInfo, String> {
    let _guard = shell.op.lock().await;
    let superseded_at_start = lock(&shell.error)
        .as_ref()
        .is_some_and(|e| e.code == pos_api::error::MAIN_SUPERSEDED);
    let superseded_running = shell
        .server
        .lock()
        .await
        .as_ref()
        .is_some_and(|h| h.gate_state() == pos_api::GateState::Superseded);
    if lock(&shell.config).mode != Some(DeviceMode::Main)
        || !(superseded_at_start || superseded_running)
    {
        return Err(NOT_SUPERSEDED.to_string());
    }
    shell.stop_server(crate::desktop::RESTART_TIMEOUT).await;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let aside = set_aside_superseded_db(&shell.data_dir, &stamp).map_err(|e| {
        eprintln!("[pos-studio] không cất được pos.db của máy chính cũ: {e}");
        DEMOTE_FAILED.to_string()
    })?;
    if let Some(p) = aside {
        eprintln!("[pos-studio] dữ liệu máy chính cũ cất ở {}", p.display());
    }
    if let Err(e) = pos_api::guard::clear_marker(&shell.data_dir) {
        eprintln!("[pos-studio] không xoá được file đánh dấu: {e}");
    }
    shell.drop_credentials().map_err(|e| e.to_string())?;
    let mut candidate = lock(&shell.config).clone();
    candidate.mode = None;
    candidate.server_url = None;
    candidate
        .save(&shell.config_dir)
        .map_err(|e| e.to_string())?;
    *lock(&shell.config) = candidate;
    *lock(&shell.error) = None;
    shell.reconcile_server().await;
    shell.reconcile_standby().await;
    Ok(shell.info())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creds() -> Credentials {
        Credentials {
            device_token: "tok".into(),
            device_id: "dev".into(),
            store_id: "s".into(),
        }
    }

    #[test]
    fn standby_action_follows_mode() {
        let c = creds();
        assert_eq!(
            standby_action(Some(DeviceMode::Counter), Some(&c), false),
            StandbyAction::Start
        );
        assert_eq!(
            standby_action(Some(DeviceMode::Counter), Some(&c), true),
            StandbyAction::Keep
        );
        // Đang chạy rồi đổi sang máy chính / mất token / về chưa chọn chế độ → dừng.
        assert_eq!(
            standby_action(Some(DeviceMode::Main), Some(&c), true),
            StandbyAction::Stop
        );
        assert_eq!(
            standby_action(Some(DeviceMode::Counter), None, true),
            StandbyAction::Stop
        );
        assert_eq!(standby_action(None, Some(&c), true), StandbyAction::Stop);
        // Điện thoại / máy chính / quầy chưa ghép nối: không chạy.
        for (mode, cr) in [
            (Some(DeviceMode::Mobile), Some(&c)),
            (Some(DeviceMode::Main), Some(&c)),
            (Some(DeviceMode::Counter), None),
            (None, None),
        ] {
            assert_eq!(standby_action(mode, cr, false), StandbyAction::Keep);
        }
        let empty = Credentials {
            device_token: String::new(),
            ..creds()
        };
        assert_eq!(
            standby_action(Some(DeviceMode::Counter), Some(&empty), false),
            StandbyAction::Keep
        );
    }

    #[test]
    fn standby_dir_layout() {
        // `Replicator` và `pos_api::promote` dùng `<dir>/pos.db` và `<dir>/images`.
        let data = Path::new("data");
        let dir = standby_dir(data);
        assert_eq!(dir, data.join("standby"));
        assert_eq!(dir.join("pos.db"), Path::new("data/standby/pos.db"));
        assert_eq!(dir.join("images"), Path::new("data/standby/images"));
        // Chưa có bản sao → không có tóm tắt (nút nâng ẩn, lệnh nâng trả NO_REPLICA).
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(replica_summary(&standby_dir(tmp.path())).unwrap(), None);
    }

    #[test]
    fn store_name_confirmation() {
        assert!(store_name_matches("Tạp hoá Mẫu", Some("Tạp hoá Mẫu")));
        assert!(store_name_matches("  tạp hoá   mẫu ", Some("Tạp hoá Mẫu")));
        assert!(!store_name_matches("Tạp hoá", Some("Tạp hoá Mẫu")));
        assert!(!store_name_matches("", Some("")));
        assert!(!store_name_matches("x", None));
    }

    #[test]
    fn superseded_db_set_aside_with_wal() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(set_aside_superseded_db(dir.path(), "1").unwrap(), None);
        for s in ["", "-wal", "-shm"] {
            std::fs::write(dir.path().join(format!("pos.db{s}")), s).unwrap();
        }
        let aside = set_aside_superseded_db(dir.path(), "20261202-101010")
            .unwrap()
            .unwrap();
        assert_eq!(aside, dir.path().join("pos.db.superseded-20261202-101010"));
        assert!(!dir.path().join("pos.db").exists());
        assert!(!dir.path().join("pos.db-wal").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("pos.db.superseded-20261202-101010-wal"))
                .unwrap(),
            "-wal"
        );
    }
}
