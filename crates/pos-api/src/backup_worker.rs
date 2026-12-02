//! Dịch vụ sao lưu của máy chính (spec 11.1, V3): sao lưu tay, hằng ngày (giờ cấu hình, chạy bù
//! khi máy bật lại) và khi chốt ca; **một lần một bản** (dọn kho ảnh chung của `prune` giả định
//! không có bản nào đang ghi cùng thư mục).
//!
//! Chụp CSDL bằng kết nối đọc **riêng** tới `pos.db` (`BackupSource::File`), không giữ khoá của
//! `AppState::db` trong lúc chụp — quầy vẫn bán được (RF6). Khoá `db` chỉ được lấy rất ngắn để
//! đọc cài đặt và ghi nhật ký `backup_runs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, SecondsFormat, Utc};
use pos_core::backup::settings::{self as backup_settings, parse_daily_at};
use pos_core::backup::{self, BackupSettings, BackupSource, KEEP_SPECIAL};
pub use pos_core::backup::{BackupInfo, BackupKind};
use pos_core::db::{Connection, Db};
use pos_core::error::CoreError;

use crate::error::ApiError;
use crate::hub::EventHub;

/// Thư mục sao lưu mặc định, trong thư mục dữ liệu.
pub const DEFAULT_DIR: &str = "backups";
/// Số dòng `backup_runs` giữ lại.
const KEEP_RUNS: i64 = 500;
/// Bản hằng ngày lỗi thì thử lại sau chừng này (không thử mỗi phút khi ổ đầy / USB rút).
const DAILY_RETRY_AFTER: Duration = Duration::from_secs(30 * 60);

/// Bản ứng dụng ghi vào manifest.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Thông số an toàn dữ liệu của server (M7). Vỏ dùng mặc định; test tắt / rút ngắn.
#[derive(Debug, Clone)]
pub struct SafetyConfig {
    /// Bật lịch sao lưu hằng ngày.
    pub backup_scheduler: bool,
    /// Chốt ca không tạo bản mới nếu bản tự động gần nhất bắt đầu chưa quá chừng này (15 phút):
    /// nhiều quầy chốt cùng lúc chỉ ra một bản.
    pub shift_backup_debounce: Duration,
    /// Chu kỳ lịch kiểm "đến giờ sao lưu hằng ngày chưa" (60 s).
    pub scheduler_tick: Duration,
    /// Lỗi giả / điểm dừng của khôi phục (chỉ test; vỏ và `pos-server` để mặc định).
    #[doc(hidden)]
    pub restore_faults: crate::restore::RestoreFaults,
    /// Luồng bản sao tới máy dự phòng (nhịp idle / poll, ngưỡng chậm / mất kết nối).
    pub replica: crate::replica::ReplicaConfig,
    /// Chặn hai máy chính (V12): nguồn dò máy chính khác lúc khởi động và định kỳ. Mặc định
    /// `Off` (test, `pos-server` không có `--mdns` / `--guard-peer`); vỏ dùng `Mdns`.
    pub guard: crate::guard::GuardMode,
    /// Chu kỳ dò khi đang chạy (60 s).
    pub guard_every: Duration,
    /// Thời gian chờ của một lần dò (mDNS 2 s; mỗi `GET /health`).
    pub guard_timeout: Duration,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        SafetyConfig {
            backup_scheduler: true,
            shift_backup_debounce: Duration::from_secs(15 * 60),
            scheduler_tick: Duration::from_secs(60),
            restore_faults: crate::restore::RestoreFaults::default(),
            replica: crate::replica::ReplicaConfig::default(),
            guard: crate::guard::GuardMode::Off,
            guard_every: Duration::from_secs(60),
            guard_timeout: Duration::from_secs(2),
        }
    }
}

impl SafetyConfig {
    /// Cho test: tắt lịch hằng ngày (bản khi chốt ca và bản tay vẫn chạy).
    pub fn for_test() -> Self {
        SafetyConfig {
            backup_scheduler: false,
            ..SafetyConfig::default()
        }
    }
}

/// Cảnh báo về thư mục sao lưu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirWarning {
    /// Cùng ổ đĩa với dữ liệu: ổ hỏng thì mất cả hai.
    SameDiskAsData,
    /// Thư mục trong cài đặt không dùng được trên máy này: bản vào `<data_dir>/backups`.
    Unavailable,
}

/// Một lần sao lưu thành công gần nhất.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastBackup {
    pub kind: BackupKind,
    pub file_name: String,
    pub size_bytes: u64,
    /// UTC ISO 8601 mili-giây.
    pub finished_at: String,
}

/// Trạng thái dịch vụ sao lưu (lưu ở `backup_runs`, đọc lại khi khởi động).
#[derive(Debug, Clone)]
pub struct BackupStatus {
    pub running: bool,
    pub last_ok: Option<LastBackup>,
    /// `(lúc, lý do)` của lần lỗi gần nhất, chỉ khi mới hơn lần thành công gần nhất.
    pub last_error: Option<(String, String)>,
    /// Ngày (giờ máy) của bản hằng ngày gần nhất.
    pub last_daily_date: Option<NaiveDate>,
    pub dir_effective: PathBuf,
    pub dir_warning: Option<DirWarning>,
    /// Giờ máy lùi so với bản sao lưu mới nhất ([`clock_behind`]; route danh sách tính).
    pub clock_behind: bool,
}

/// Hôm nay chưa có bản hằng ngày và đã qua giờ `daily_at` → đến giờ. Chưa tới giờ hôm nay mà bản
/// của **hôm qua** cũng chưa có (máy tắt lúc tới giờ) → chạy bù ngay; bản chạy bù tính là của
/// hôm qua ([`daily_covers`]), nên tới giờ hôm nay vẫn có bản của hôm nay (cửa hàng đóng cửa
/// trước `daily_at` vẫn có bản mỗi ngày). `last_daily` ở **tương lai** (giờ máy từng chạy nhanh
/// rồi được chỉnh lại) bị bỏ qua, không chặn bản hằng ngày mãi.
pub fn daily_due(
    now_local: NaiveDateTime,
    daily_at: NaiveTime,
    last_daily: Option<NaiveDate>,
) -> bool {
    let today = now_local.date();
    let last = last_daily.filter(|d| *d <= today);
    if last == Some(today) {
        return false;
    }
    if now_local.time() >= daily_at {
        return true;
    }
    let yesterday = today.pred_opt().unwrap_or(today);
    last.is_none_or(|d| d < yesterday)
}

/// Ngày mà một bản hằng ngày bắt đầu lúc `started_local` (giờ máy) thay cho: chạy trước giờ
/// `daily_at` là bản chạy bù của hôm qua, còn lại là của hôm đó.
pub fn daily_covers(started_local: NaiveDateTime, daily_at: Option<NaiveTime>) -> NaiveDate {
    let day = started_local.date();
    match daily_at {
        Some(at) if started_local.time() < at => day.pred_opt().unwrap_or(day),
        _ => day,
    }
}

/// Giờ máy lùi so với bản sao lưu mới nhất (`created_at` muộn hơn `now` quá 5 phút): bản mới sẽ
/// bị xếp sau bản cũ, giao diện nhắc chỉnh giờ máy.
pub fn clock_behind(items: &[BackupInfo], now: DateTime<Utc>) -> bool {
    let tolerance = chrono::Duration::minutes(5);
    items.iter().any(|i| {
        i.manifest.as_ref().is_ok_and(|m| {
            DateTime::parse_from_rfc3339(&m.created_at)
                .is_ok_and(|at| at.with_timezone(&Utc) > now + tolerance)
        })
    })
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn local_time_of(iso: &str) -> Option<NaiveDateTime> {
    DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|d| d.with_timezone(&Local).naive_local())
}

/// Lý do lỗi cho chủ cửa hàng (không ẩn chi tiết I/O như phản hồi HTTP).
fn reason_of(e: &CoreError) -> String {
    match e {
        CoreError::Database(s) if !s.is_empty() => s.clone(),
        other => other.message(),
    }
}

/// Cùng ổ đĩa: Windows so gốc ổ (`C:`), Unix so `st_dev`.
fn same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => x.dev() == y.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let root = |p: &Path| {
            p.canonicalize().ok().and_then(|c| {
                c.components()
                    .next()
                    .map(|c| c.as_os_str().to_ascii_lowercase())
            })
        };
        match (root(a), root(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        }
    }
}

/// Thư mục sao lưu dùng thật: thư mục trong cài đặt nếu là thư mục (và ghi được khi `probe`),
/// không thì `<data_dir>/backups` + `Unavailable`; cùng ổ với dữ liệu → `SameDiskAsData`.
pub fn resolve_dir(
    settings: &BackupSettings,
    data_dir: &Path,
    probe: bool,
) -> (PathBuf, Option<DirWarning>) {
    let default = data_dir.join(DEFAULT_DIR);
    if let Some(dir) = settings.dir.as_deref() {
        let path = PathBuf::from(dir);
        let usable = path.is_absolute()
            && path.is_dir()
            && (!probe || backup_settings::check_dir_writable(&path).is_ok());
        if !usable {
            return (default, Some(DirWarning::Unavailable));
        }
        let warning = same_disk(&path, data_dir).then_some(DirWarning::SameDiskAsData);
        return (path, warning);
    }
    (default, Some(DirWarning::SameDiskAsData))
}

struct Inner {
    running: bool,
    last_ok: Option<LastBackup>,
    last_error: Option<(String, String)>,
    last_daily_date: Option<NaiveDate>,
    /// Lúc nhận yêu cầu bản tự động gần nhất (gộp bản chốt ca).
    last_auto_request: Option<Instant>,
    /// Đã có bản hằng ngày đang chờ / đang chạy.
    daily_pending: bool,
    /// Bản hằng ngày vừa lỗi: chưa thử lại trước lúc này.
    daily_retry_at: Option<Instant>,
}

/// Dịch vụ sao lưu một luồng (xem đầu module).
pub struct BackupService {
    db: Arc<Mutex<Db>>,
    data_dir: PathBuf,
    /// `None` = CSDL trong bộ nhớ (test): chụp qua kết nối chính, không có bản tự động.
    db_path: Option<PathBuf>,
    debounce: Duration,
    /// Một lần một bản: yêu cầu sau xếp hàng (tokio `Mutex` công bằng theo thứ tự).
    turn: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
    closed: AtomicBool,
}

enum Outcome {
    Done(Box<BackupInfo>),
    Skipped,
}

impl BackupService {
    pub fn new(
        db: Arc<Mutex<Db>>,
        data_dir: PathBuf,
        db_path: Option<PathBuf>,
        config: &SafetyConfig,
    ) -> BackupService {
        BackupService {
            db,
            data_dir,
            db_path,
            debounce: config.shift_backup_debounce,
            turn: tokio::sync::Mutex::new(()),
            inner: Mutex::new(Inner {
                running: false,
                last_ok: None,
                last_error: None,
                last_daily_date: None,
                last_auto_request: None,
                daily_pending: false,
                daily_retry_at: None,
            }),
            closed: AtomicBool::new(false),
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Đọc lại trạng thái từ `backup_runs` (gọi lúc khởi động, sau `Db::open`).
    pub fn load_status(&self) {
        let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_closed() {
            return;
        }
        let conn = guard.conn();
        let last_ok: Option<(String, String, Option<i64>, String)> = conn
            .query_row(
                "SELECT kind, file_name, size_bytes, finished_at FROM backup_runs \
                 WHERE ok = 1 AND file_name IS NOT NULL AND finished_at IS NOT NULL \
                 ORDER BY finished_at DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok();
        let last_err: Option<(String, String)> = conn
            .query_row(
                "SELECT COALESCE(finished_at, started_at), COALESCE(error, '') FROM backup_runs \
                 WHERE ok = 0 ORDER BY started_at DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        // Dòng "ở tương lai" (giờ máy từng chạy nhanh) không được che bản hằng ngày thật.
        let last_daily: Option<String> = conn
            .query_row(
                "SELECT started_at FROM backup_runs WHERE kind = 'daily' AND ok = 1 \
                 AND started_at <= ?1 ORDER BY started_at DESC LIMIT 1",
                [now_iso()],
                |r| r.get(0),
            )
            .ok();
        let daily_at = parse_daily_at(&backup_settings::get(conn).daily_at);
        drop(guard);
        let mut inner = self.inner();
        inner.last_ok = last_ok.and_then(|(kind, file_name, size, finished_at)| {
            Some(LastBackup {
                kind: BackupKind::parse(&kind)?,
                file_name,
                size_bytes: size.unwrap_or(0).max(0) as u64,
                finished_at,
            })
        });
        inner.last_error = last_err.filter(|(at, _)| {
            inner
                .last_ok
                .as_ref()
                .is_none_or(|ok| at.as_str() > ok.finished_at.as_str())
        });
        inner.last_daily_date = last_daily
            .as_deref()
            .and_then(local_time_of)
            .map(|t| daily_covers(t, daily_at));
    }

    /// Trạng thái hiện tại; thư mục tính lại theo `settings` (không thử ghi).
    pub fn status(&self, settings: &BackupSettings) -> BackupStatus {
        let (dir_effective, dir_warning) = resolve_dir(settings, &self.data_dir, false);
        let inner = self.inner();
        BackupStatus {
            running: inner.running,
            last_ok: inner.last_ok.clone(),
            last_error: inner.last_error.clone(),
            last_daily_date: inner.last_daily_date,
            dir_effective,
            dir_warning,
            clock_behind: false,
        }
    }

    /// Đang có bản sao lưu chạy.
    pub fn is_running(&self) -> bool {
        self.inner().running
    }

    /// Giữ lượt sao lưu (không bản nào chạy cho tới khi nhả): khôi phục giữ trong lúc thay file
    /// `pos.db`, vì bản sao lưu mở một kết nối đọc riêng tới file đó.
    pub async fn hold(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.turn.lock().await
    }

    /// Thư mục sao lưu đang dùng theo `settings` (không thử ghi).
    pub fn dir_for(&self, settings: &BackupSettings) -> PathBuf {
        resolve_dir(settings, &self.data_dir, false).0
    }

    /// Yêu cầu một bản tự động, **không chờ**. Chỉ có khi CSDL là file (server thật). Bản chốt ca
    /// bị bỏ nếu bản tự động gần nhất mới được yêu cầu chưa quá `shift_backup_debounce`; bản
    /// hằng ngày bị bỏ nếu đã có một bản hằng ngày đang chờ. Cài đặt (`enabled`,
    /// `on_shift_close`) được kiểm lúc chạy.
    pub fn request(self: &Arc<Self>, kind: BackupKind) {
        if self.db_path.is_none() || self.closed.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut inner = self.inner();
            match kind {
                BackupKind::ShiftClose => {
                    if inner
                        .last_auto_request
                        .is_some_and(|t| t.elapsed() < self.debounce)
                    {
                        return;
                    }
                }
                BackupKind::Daily => {
                    if inner.daily_pending {
                        return;
                    }
                    inner.daily_pending = true;
                }
                _ => {}
            }
            if kind.is_auto() {
                inner.last_auto_request = Some(Instant::now());
            }
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            if let Err(e) = this.run(kind, false, None).await {
                eprintln!("[pos-api] sao lưu {} lỗi: {e}", kind.as_str());
            }
        });
    }

    /// Sao lưu ngay và chờ xong (đang có bản khác chạy thì xếp hàng sau).
    pub async fn run_now(
        self: &Arc<Self>,
        kind: BackupKind,
        include_images: bool,
    ) -> Result<BackupInfo, ApiError> {
        self.run_now_protecting(kind, include_images, None).await
    }

    /// Như [`run_now`](Self::run_now); bước dọn bản cũ không xoá gói tên `protect` (gói đang
    /// được khôi phục: bản `pre_restore` có thể đẩy nó ra khỏi 10 bản đặc biệt, V3).
    pub async fn run_now_protecting(
        self: &Arc<Self>,
        kind: BackupKind,
        include_images: bool,
        protect: Option<String>,
    ) -> Result<BackupInfo, ApiError> {
        match self.run(kind, include_images, protect).await? {
            Outcome::Done(info) => Ok(*info),
            Outcome::Skipped => Err(ApiError::shutting_down()),
        }
    }

    async fn run(
        self: &Arc<Self>,
        kind: BackupKind,
        include_images: bool,
        protect: Option<String>,
    ) -> Result<Outcome, ApiError> {
        let _turn = self.turn.lock().await;
        let result = if self.closed.load(Ordering::SeqCst) {
            Ok(Outcome::Skipped)
        } else {
            let this = Arc::clone(self);
            tokio::task::spawn_blocking(move || this.run_blocking(kind, include_images, protect))
                .await
                .map_err(|e| ApiError::internal(&e.to_string()))
                .and_then(|r| r.map_err(ApiError::from))
        };
        if kind == BackupKind::Daily {
            let mut inner = self.inner();
            inner.daily_pending = false;
            if !matches!(result, Ok(Outcome::Done(_))) {
                inner.daily_retry_at = Some(Instant::now() + DAILY_RETRY_AFTER);
            }
        }
        result
    }

    fn run_blocking(
        &self,
        kind: BackupKind,
        include_images: bool,
        protect: Option<String>,
    ) -> Result<Outcome, CoreError> {
        let run_id = pos_core::ids::new_id();
        let started_at = now_iso();
        // 1. Cài đặt + nhật ký "bắt đầu" (khoá ngắn).
        let settings = {
            let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_closed() {
                return Ok(Outcome::Skipped);
            }
            let settings = backup_settings::get(guard.conn());
            let set_up = guard.store_id().is_some();
            let wanted = !kind.is_auto()
                || (settings.enabled
                    && set_up
                    && (kind != BackupKind::ShiftClose || settings.on_shift_close));
            if !wanted {
                return Ok(Outcome::Skipped);
            }
            guard.conn().execute(
                "INSERT INTO backup_runs(id, kind, started_at) VALUES (?1, ?2, ?3)",
                (&run_id, kind.as_str(), &started_at),
            )?;
            settings
        };
        self.inner().running = true;

        // 2. Chụp (kết nối đọc riêng) + giữ N bản.
        let (dir, _) = resolve_dir(&settings, &self.data_dir, true);
        let images = self.data_dir.join("images");
        let created = match &self.db_path {
            Some(path) => backup::create_backup(
                BackupSource::File(path),
                &images,
                &dir,
                kind,
                include_images,
                APP_VERSION,
            ),
            None => {
                let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
                backup::create_backup(
                    BackupSource::Conn(guard.conn()),
                    &images,
                    &dir,
                    kind,
                    include_images,
                    APP_VERSION,
                )
            }
        };
        if let Ok(info) = &created {
            prune_after(&dir, settings.keep as usize, info, protect.as_deref());
        }

        // 3. Nhật ký "xong" + trạng thái.
        let finished_at = now_iso();
        {
            let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.is_closed() {
                let (file_name, size, ok, error) = match &created {
                    Ok(info) => (
                        Some(info.file_name.clone()),
                        Some(info.size_bytes as i64),
                        1,
                        None,
                    ),
                    Err(e) => (None, None, 0, Some(reason_of(e))),
                };
                let logged = record_finish(
                    guard.conn(),
                    &run_id,
                    &finished_at,
                    file_name,
                    size,
                    ok,
                    error,
                );
                if let Err(e) = logged {
                    eprintln!("[pos-api] không ghi được nhật ký sao lưu: {e}");
                }
            }
        }
        let mut inner = self.inner();
        inner.running = false;
        match created {
            Ok(info) => {
                inner.last_ok = Some(LastBackup {
                    kind,
                    file_name: info.file_name.clone(),
                    size_bytes: info.size_bytes,
                    finished_at,
                });
                inner.last_error = None;
                if kind == BackupKind::Daily {
                    inner.last_daily_date = local_time_of(&started_at)
                        .map(|t| daily_covers(t, parse_daily_at(&settings.daily_at)));
                }
                Ok(Outcome::Done(Box::new(info)))
            }
            Err(e) => {
                inner.last_error = Some((finished_at, reason_of(&e)));
                Err(e)
            }
        }
    }

    /// Ghi vào nhật ký một bản tạo ngoài dịch vụ (bản trước migration của `serve`).
    pub fn record_external(&self, kind: BackupKind, info: &BackupInfo) {
        let at = now_iso();
        {
            let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_closed() {
                return;
            }
            let id = pos_core::ids::new_id();
            let logged = guard
                .conn()
                .execute(
                    "INSERT INTO backup_runs(id, kind, started_at) VALUES (?1, ?2, ?3)",
                    (&id, kind.as_str(), &at),
                )
                .map_err(CoreError::from)
                .and_then(|_| {
                    record_finish(
                        guard.conn(),
                        &id,
                        &at,
                        Some(info.file_name.clone()),
                        Some(info.size_bytes as i64),
                        1,
                        None,
                    )
                });
            if let Err(e) = logged {
                eprintln!("[pos-api] không ghi được nhật ký sao lưu: {e}");
            }
        }
        let mut inner = self.inner();
        inner.last_ok = Some(LastBackup {
            kind,
            file_name: info.file_name.clone(),
            size_bytes: info.size_bytes,
            finished_at: at,
        });
    }

    /// Đến giờ bản hằng ngày chưa (đọc cài đặt dưới khoá ngắn).
    fn daily_wanted(&self) -> bool {
        {
            let inner = self.inner();
            if inner.daily_pending || inner.daily_retry_at.is_some_and(|t| Instant::now() < t) {
                return false;
            }
        }
        let (settings, set_up) = {
            let guard = self.db.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_closed() {
                return false;
            }
            (
                backup_settings::get(guard.conn()),
                guard.store_id().is_some(),
            )
        };
        let Some(at) = parse_daily_at(&settings.daily_at) else {
            return false;
        };
        let last = self.inner().last_daily_date;
        settings.enabled && set_up && daily_due(Local::now().naive_local(), at, last)
    }

    /// Dừng nhận việc mới và chờ bản đang chạy xong (tối đa `timeout`), để `pos.db` không còn
    /// kết nối đọc của bản sao lưu khi server đóng DB.
    pub async fn close(&self, timeout: Duration) {
        self.closed.store(true, Ordering::SeqCst);
        if tokio::time::timeout(timeout, self.turn.lock())
            .await
            .is_err()
        {
            eprintln!(
                "[pos-api] bản sao lưu còn chạy sau {} ms khi tắt server",
                timeout.as_millis()
            );
        }
    }
}

/// Dọn bản cũ sau khi tạo `created`: không bao giờ xoá chính nó (giờ máy lùi thì nó "cũ nhất")
/// hay gói `protect`; giờ máy lùi so với bản mới nhất thì ghi cảnh báo.
fn prune_after(dir: &Path, keep: usize, created: &BackupInfo, protect: Option<&str>) {
    let mut keep_names = vec![created.file_name.as_str()];
    keep_names.extend(protect);
    if let Err(e) = backup::prune_except(dir, keep, KEEP_SPECIAL, &keep_names) {
        eprintln!("[pos-api] không dọn được bản sao lưu cũ: {e}");
    }
    if backup::list_backups(dir).is_ok_and(|items| clock_behind(&items, Utc::now())) {
        eprintln!(
            "[pos-api] giờ máy đang lùi so với bản sao lưu mới nhất trong {}: hãy chỉnh lại giờ máy",
            dir.display()
        );
    }
}

fn record_finish(
    conn: &Connection,
    run_id: &str,
    finished_at: &str,
    file_name: Option<String>,
    size_bytes: Option<i64>,
    ok: i64,
    error: Option<String>,
) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE backup_runs SET finished_at = ?2, file_name = ?3, size_bytes = ?4, ok = ?5, \
         error = ?6 WHERE id = ?1",
        (run_id, finished_at, file_name, size_bytes, ok, error),
    )?;
    conn.execute(
        "DELETE FROM backup_runs WHERE id NOT IN \
         (SELECT id FROM backup_runs ORDER BY started_at DESC LIMIT ?1)",
        [KEEP_RUNS],
    )?;
    Ok(())
}

/// Lịch sao lưu hằng ngày: kiểm ngay lúc khởi động (chạy bù) rồi mỗi `tick`, dừng khi hub tắt.
pub fn start_scheduler(
    service: Arc<BackupService>,
    hub: Arc<EventHub>,
    tick: Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let svc = Arc::clone(&service);
            let due = tokio::task::spawn_blocking(move || svc.daily_wanted())
                .await
                .unwrap_or(false);
            if due && !hub.is_closed() {
                service.request(BackupKind::Daily);
            }
            tokio::select! {
                _ = hub.closed() => break,
                _ = tokio::time::sleep(tick) => {}
            }
        }
    })
}

/// Sao lưu trước khi chạy migration (spec 6.1), gọi **trước** `Db::open`: thư mục theo cài đặt
/// đọc bằng kết nối chỉ đọc (không dùng được thì `<data_dir>/backups`). Lỗi ở thư mục cài đặt
/// thì thử thư mục mặc định; cả hai lỗi → trả lỗi (không migrate khi chưa có bản sao lưu).
pub fn backup_before_migrate(
    data_dir: &Path,
    db_path: &Path,
) -> Result<Option<BackupInfo>, CoreError> {
    if !db_path.is_file() {
        return Ok(None);
    }
    let settings = backup_settings::get_from_file(db_path).unwrap_or_default();
    let (dir, _) = resolve_dir(&settings, data_dir, true);
    let images = data_dir.join("images");
    let made = match backup::backup_before_migrate(db_path, &images, &dir, APP_VERSION) {
        Ok(made) => made.map(|info| (info, dir)),
        Err(e) => {
            let fallback = data_dir.join(DEFAULT_DIR);
            if dir == fallback {
                return Err(e);
            }
            eprintln!(
                "[pos-api] không sao lưu được vào {} trước migration ({e}), dùng {}",
                dir.display(),
                fallback.display()
            );
            backup::backup_before_migrate(db_path, &images, &fallback, APP_VERSION)?
                .map(|info| (info, fallback))
        }
    };
    Ok(made.map(|(info, dir)| {
        prune_after(&dir, settings.keep as usize, &info, None);
        info
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dir_is_same_disk() {
        let s = BackupSettings::default();
        let (dir, w) = resolve_dir(&s, Path::new("/data"), false);
        assert_eq!(dir, Path::new("/data").join(DEFAULT_DIR));
        assert_eq!(w, Some(DirWarning::SameDiskAsData));
    }
}
