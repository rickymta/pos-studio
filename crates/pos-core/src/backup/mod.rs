//! Sao lưu (spec 11.1, M7): gói `.posbak` (zip: `pos.db`, `manifest.json`, `images/` tuỳ chọn)
//! chụp bằng online backup API của SQLite, kho ảnh chung `<thư mục sao lưu>/images/`, giữ N bản,
//! sao lưu trước migration; cài đặt sao lưu ở `settings` khoá `backup`.
//!
//! Không biết HTTP / lịch: tầng API (`backup_worker`) gọi các hàm ở đây **một lần một bản**
//! (dọn kho ảnh chung trong [`prune`] giả định không có bản nào đang ghi cùng thư mục).

pub mod archive;
pub mod restore;
pub mod settings;

use serde::{Deserialize, Serialize};

pub use archive::{
    BackupInfo, BackupSource, ImagesReport, Manifest, PruneReport, backup_before_migrate,
    create_backup, extract_db, list_backups, prune, prune_except, read_manifest, restore_images,
};
pub use settings::BackupSettings;

/// Phiên bản định dạng `manifest.json` mà ứng dụng này ghi và đọc được.
pub const MANIFEST_FORMAT: u32 = 1;
/// Số bản đặc biệt (tay, trước khôi phục / migration / cập nhật / nâng) được giữ (V3).
pub const KEEP_SPECIAL: usize = 10;

/// Lý do tạo một bản sao lưu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    Daily,
    ShiftClose,
    Manual,
    PreRestore,
    PreMigrate,
    PreUpdate,
    PrePromote,
}

impl BackupKind {
    pub const ALL: [BackupKind; 7] = [
        BackupKind::Daily,
        BackupKind::ShiftClose,
        BackupKind::Manual,
        BackupKind::PreRestore,
        BackupKind::PreMigrate,
        BackupKind::PreUpdate,
        BackupKind::PrePromote,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            BackupKind::Daily => "daily",
            BackupKind::ShiftClose => "shift_close",
            BackupKind::Manual => "manual",
            BackupKind::PreRestore => "pre_restore",
            BackupKind::PreMigrate => "pre_migrate",
            BackupKind::PreUpdate => "pre_update",
            BackupKind::PrePromote => "pre_promote",
        }
    }

    pub fn parse(s: &str) -> Option<BackupKind> {
        BackupKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Bản tự động (hằng ngày, chốt ca): giữ theo cài đặt `keep`; còn lại là bản đặc biệt.
    pub fn is_auto(&self) -> bool {
        matches!(self, BackupKind::Daily | BackupKind::ShiftClose)
    }
}
