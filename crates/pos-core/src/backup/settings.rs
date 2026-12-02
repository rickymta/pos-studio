//! Cài đặt sao lưu, lưu ở `settings` khoá `backup` (đồng bộ: đi theo bản sao và bản sao lưu).

use std::path::Path;

use chrono::NaiveTime;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::store::{read_setting_conn, write_setting};

const KEY: &str = "backup";
/// Số bản tự động giữ lại mặc định.
pub const DEFAULT_KEEP: u32 = 30;
/// Khoảng hợp lệ của `keep`.
pub const KEEP_RANGE: std::ops::RangeInclusive<u32> = 1..=365;
/// File thử ghi khi kiểm thư mục sao lưu.
const WRITE_TEST_FILE: &str = ".posstudio-write-test";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupSettings {
    /// Tự sao lưu (hằng ngày, khi chốt ca).
    pub enabled: bool,
    /// Thư mục sao lưu (đường dẫn tuyệt đối trên máy chính); `None` = `<data_dir>/backups`.
    pub dir: Option<String>,
    /// Số bản tự động giữ lại, `1..=365`.
    pub keep: u32,
    /// Giờ sao lưu hằng ngày (giờ máy), `HH:MM`.
    pub daily_at: String,
    /// Sao lưu khi chốt ca.
    pub on_shift_close: bool,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings {
            enabled: true,
            dir: None,
            keep: DEFAULT_KEEP,
            daily_at: "22:00".into(),
            on_shift_close: true,
        }
    }
}

/// `HH:MM` đúng hai chữ số mỗi phần, 00:00–23:59.
pub fn parse_daily_at(s: &str) -> Option<NaiveTime> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 2 || c.is_ascii_digit())
    {
        return None;
    }
    let h: u32 = s[..2].parse().ok()?;
    let m: u32 = s[3..].parse().ok()?;
    NaiveTime::from_hms_opt(h, m, 0)
}

/// Cài đặt hiện tại; giá trị thiếu, sai kiểu hoặc ngoài khoảng lấy mặc định.
pub fn get(conn: &Connection) -> BackupSettings {
    let mut s: BackupSettings = read_setting_conn(conn, KEY)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let d = BackupSettings::default();
    if !KEEP_RANGE.contains(&s.keep) {
        s.keep = d.keep;
    }
    if parse_daily_at(&s.daily_at).is_none() {
        s.daily_at = d.daily_at;
    }
    if s.dir.as_deref().is_some_and(|x| x.trim().is_empty()) {
        s.dir = None;
    }
    s
}

/// Cài đặt đọc thẳng từ file CSDL bằng kết nối chỉ đọc riêng (không cần `Db`, không chạy
/// migration): dùng **trước** `Db::open` để biết thư mục cho bản sao lưu trước migration. Không
/// đọc được (file lạ, chưa có bảng `settings`) → `None`.
pub fn get_from_file(db_path: &Path) -> Option<BackupSettings> {
    let conn = super::archive::open_read(db_path).ok()?;
    let has_settings: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'settings'",
            [],
            |r| r.get(0),
        )
        .ok()?;
    (has_settings > 0).then(|| get(&conn))
}

/// Kiểm thư mục ghi được: tạo rồi xoá file `.posstudio-write-test`.
pub fn check_dir_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(WRITE_TEST_FILE);
    std::fs::write(&probe, b"pos-studio")
        .map_err(|e| format!("không ghi được vào thư mục: {e}"))?;
    std::fs::remove_file(&probe).map_err(|e| format!("không xoá được file thử: {e}"))
}

fn to_json(s: &BackupSettings) -> serde_json::Value {
    serde_json::to_value(s).unwrap_or(serde_json::Value::Null)
}

/// Lưu cài đặt sao lưu; cần `system.backup`, ghi audit `settings.backup`. `keep` ngoài `1..=365`
/// → field `keep`; `daily_at` không phải `HH:MM` → field `daily_at`; `dir` không tuyệt đối,
/// không tồn tại hoặc `dir_check` lỗi → field `dir`. `dir` rỗng = mặc định.
pub fn update(
    db: &mut Db,
    actor: &Actor,
    s: BackupSettings,
    dir_check: impl Fn(&Path) -> Result<(), String>,
) -> Result<BackupSettings, CoreError> {
    actor.require(Permission::SystemBackup)?;
    let mut s = s;
    if !KEEP_RANGE.contains(&s.keep) {
        return Err(CoreError::validation("keep", "phải từ 1 đến 365 bản"));
    }
    s.daily_at = s.daily_at.trim().to_string();
    if parse_daily_at(&s.daily_at).is_none() {
        return Err(CoreError::validation(
            "daily_at",
            "giờ sao lưu phải có dạng HH:MM (00:00–23:59)",
        ));
    }
    s.dir = s
        .dir
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty());
    if let Some(dir) = &s.dir {
        let path = Path::new(dir);
        if !path.is_absolute() {
            return Err(CoreError::validation(
                "dir",
                "thư mục sao lưu phải là đường dẫn đầy đủ",
            ));
        }
        if !path.is_dir() {
            return Err(CoreError::validation("dir", "thư mục không tồn tại"));
        }
        dir_check(path).map_err(|reason| CoreError::validation("dir", &reason))?;
    }
    let before = get(db.conn());
    db.write(actor, |ctx| {
        write_setting(ctx, KEY, &to_json(&s))?;
        audit::record(
            ctx,
            "settings.backup",
            "settings",
            KEY,
            Some(to_json(&before)),
            Some(to_json(&s)),
        )
    })?;
    Ok(s)
}
