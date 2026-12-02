//! Sao lưu (spec 11.1, M7): danh sách + trạng thái, cài đặt, sao lưu tay, khôi phục. Cần
//! `system.backup`. Đổi thư mục sao lưu và khôi phục chỉ làm được từ thiết bị máy chính (đường
//! dẫn là của máy chính, V4).

use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use pos_core::auth::{DeviceKind, Permission};
use pos_core::backup::archive::EXTENSION;
use pos_core::backup::settings as backup_settings;
use pos_core::backup::{self, BackupKind, BackupSettings};
use pos_core::error::CoreError;

use crate::dto::{
    BackupDto, BackupOverviewDto, BackupSettingsDto, CreateBackupRequest, RestoreReportDto,
    RestoreRequest,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};
use crate::{AppState, blocking};

/// Cài đặt, trạng thái và danh sách bản sao lưu (mới nhất trước) trong thư mục đang dùng.
#[utoipa::path(
    get,
    path = "/api/v1/backups",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = BackupOverviewDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn overview(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<BackupOverviewDto>, ApiError> {
    actor.require(Permission::SystemBackup)?;
    let settings = state.read(|conn| Ok(backup_settings::get(conn))).await?;
    let mut status = state.backups.status(&settings);
    let dir = status.dir_effective.clone();
    let items = blocking(move || backup::list_backups(&dir)).await??;
    status.clock_behind = crate::backup_worker::clock_behind(&items, chrono::Utc::now());
    Ok(Json(BackupOverviewDto {
        settings: settings.into(),
        status: status.into(),
        items: items.into_iter().map(Into::into).collect(),
    }))
}

fn normalized_dir(dir: &Option<String>) -> Option<String> {
    dir.as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

/// Lưu cài đặt sao lưu. `keep` ngoài 1–365 → field `keep`; `daily_at` không phải `HH:MM` → field
/// `daily_at`; thư mục không tuyệt đối / không tồn tại / không ghi được → field `dir`. Đổi
/// thư mục từ thiết bị khác máy chính → 403 `MAIN_DEVICE_REQUIRED`.
#[utoipa::path(
    put,
    path = "/api/v1/backups/settings",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = BackupSettingsDto,
    responses(
        (status = 200, body = BackupSettingsDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, description = "PERMISSION_DENIED; MAIN_DEVICE_REQUIRED khi đổi thư mục từ thiết bị khác máy chính", body = ErrorBody),
    )
)]
pub async fn update_settings(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<BackupSettingsDto>,
) -> Result<Json<BackupSettingsDto>, ApiError> {
    actor.require(Permission::SystemBackup)?;
    let is_main = actor.device_kind == Some(DeviceKind::Main);
    let mut wanted: BackupSettings = req.into();
    wanted.dir = normalized_dir(&wanted.dir);
    // Thử ghi vào thư mục **ngoài** khoá DB (USB chậm không giữ quầy).
    let probe = match wanted.dir.clone() {
        Some(dir) => Some(
            blocking(move || {
                let path = Path::new(&dir);
                if path.is_absolute() && path.is_dir() {
                    backup_settings::check_dir_writable(path)
                } else {
                    Ok(())
                }
            })
            .await?,
        ),
        None => None,
    };
    let saved = state
        .db(move |db| {
            let current = backup_settings::get(db.conn());
            if !is_main && wanted.dir != current.dir {
                return Ok(None);
            }
            let check = move |_: &Path| probe.clone().unwrap_or(Ok(()));
            backup_settings::update(db, &actor, wanted, check).map(Some)
        })
        .await?;
    saved
        .map(|s| Json(s.into()))
        .ok_or_else(ApiError::main_device_required)
}

/// Sao lưu tay ngay (chờ xong; đang có bản khác chạy thì xếp hàng sau). Bản tay được giữ cùng
/// các bản đặc biệt (10 bản mới nhất).
#[utoipa::path(
    post,
    path = "/api/v1/backups",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateBackupRequest,
    responses(
        (status = 201, body = BackupDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 500, description = "Không tạo được bản sao lưu (thư mục, đĩa đầy...)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateBackupRequest>,
) -> Result<(StatusCode, Json<BackupDto>), ApiError> {
    actor.require(Permission::SystemBackup)?;
    let info = state
        .backups
        .run_now(BackupKind::Manual, req.include_images)
        .await?;
    Ok((StatusCode::CREATED, Json(info.into())))
}

/// Đường dẫn tuyệt đối tới một file `.posbak` có thật; sai → lỗi field `field`.
pub(crate) fn posbak_path(raw: &str, field: &str) -> Result<PathBuf, ApiError> {
    let path = PathBuf::from(raw.trim());
    let is_posbak = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
    if !path.is_absolute() || !is_posbak {
        return Err(CoreError::validation(field, "cần đường dẫn đầy đủ tới file .posbak").into());
    }
    if !path.is_file() {
        return Err(CoreError::validation(field, "không tìm thấy file").into());
    }
    Ok(path)
}

/// Tên một gói trong thư mục sao lưu (không có thư mục con / `..`).
fn backup_file_name(name: &str) -> Result<&str, ApiError> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && name.ends_with(&format!(".{EXTENSION}"));
    if ok {
        Ok(name)
    } else {
        Err(CoreError::validation("file_name", "tên bản sao lưu không hợp lệ").into())
    }
}

/// Khôi phục một bản sao lưu **tại chỗ**: máy chính vào bảo trì (request khác nhận 503
/// `SERVER_MAINTENANCE`), sao lưu dữ liệu hiện tại (`pre_restore`), đóng mọi WebSocket (1012,
/// `server.restarted`), thay dữ liệu, xoá mọi phiên (mọi người đăng nhập lại, kể cả người gọi),
/// mở lại. Chỉ từ thiết bị máy chính. Bản của cửa hàng khác / hỏng → 400 field `file`; CSDL
/// mới hơn ứng dụng → 409 `SCHEMA_TOO_NEW`; lỗi giữa chừng → 500 `RESTORE_FAILED` (dữ liệu cũ
/// được giữ).
#[utoipa::path(
    post,
    path = "/api/v1/backups/restore",
    tag = "backup",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = RestoreRequest,
    responses(
        (status = 200, body = RestoreReportDto),
        (status = 400, description = "VALIDATION_FAILED: field file_name / path / file", body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, description = "PERMISSION_DENIED; MAIN_DEVICE_REQUIRED khi gọi từ thiết bị khác máy chính", body = ErrorBody),
        (status = 409, description = "SCHEMA_TOO_NEW: bản sao lưu của phiên bản ứng dụng mới hơn", body = ErrorBody),
        (status = 500, description = "RESTORE_FAILED: lỗi giữa chừng, dữ liệu hiện tại được giữ", body = ErrorBody),
    )
)]
pub async fn restore(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<RestoreRequest>,
) -> Result<Json<RestoreReportDto>, ApiError> {
    actor.require(Permission::SystemBackup)?;
    if actor.device_kind != Some(DeviceKind::Main) {
        return Err(ApiError::main_device_required());
    }
    let archive = match (req.file_name.as_deref(), req.path.as_deref()) {
        (Some(name), None) => {
            let name = backup_file_name(name.trim())?.to_string();
            let settings = state.read(|conn| Ok(backup_settings::get(conn))).await?;
            let path = state.backups.dir_for(&settings).join(name);
            if !path.is_file() {
                return Err(CoreError::validation("file_name", "không có bản sao lưu này").into());
            }
            path
        }
        (None, Some(path)) => posbak_path(path, "path")?,
        _ => {
            return Err(CoreError::validation(
                "file_name",
                "chọn đúng một trong file_name hoặc path",
            )
            .into());
        }
    };
    let report = crate::restore::restore_in_place(&state, archive, &actor).await?;
    Ok(Json(report.into()))
}
