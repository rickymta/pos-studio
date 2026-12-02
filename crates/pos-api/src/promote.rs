//! Nâng máy dự phòng thành máy chính (spec 11.2, V11), chạy trên máy dự phòng (vỏ ứng dụng hoặc
//! `pos-server --promote-standby`), khi **không** có server nào đang phục vụ thư mục dữ liệu:
//!
//! 1. mở bản sao `<standby_dir>/pos.db` (không có → `NO_REPLICA`), đúng cửa hàng;
//! 2. xác thực chủ trên **chính bản sao** (máy chính đã chết nên không hỏi được), argon2 trên
//!    luồng chặn (`INVALID_CREDENTIALS` / `PERMISSION_DENIED`);
//! 3. dừng `Replicator` (nhả file bản sao);
//! 4. máy chính cũ còn trả lời `/health` (`main_url`) hoặc dò thấy máy chính cùng cửa hàng →
//!    `MAIN_STILL_RUNNING` (bản sao chưa bị đụng; người gọi chạy lại `Replicator`);
//! 5. sao lưu bản sao (`pre_promote`) vào `<data_dir>/backups`;
//! 6. [`pos_core::replica::promote`] (kỷ nguyên +1, thế hệ mới, số chứng từ +100, FTS, toàn vẹn);
//! 7. dời `standby/pos.db` → `<data_dir>/pos.db` (file cũ nếu có → `pos.db.before-promote-<ts>`),
//!    ảnh `standby/images/*` → `<data_dir>/images/` (không ghi đè); xoá file đánh dấu "bị thay"
//!    cũ.
//!
//! Bước 6 đã ghi (kỷ nguyên mới, `replica_state` đã xoá) mà bước sau lỗi → gọi lại
//! [`promote_standby`] sẽ **làm tiếp** (xác thực chủ trên CSDL đã nâng, kiểm máy chính cũ, bước
//! cuối của nâng, dời file) thay vì `NO_REPLICA`; [`replica_summary`] báo `promoted`. Lỗi dời ảnh
//! không làm hỏng việc nâng (ghi log, báo trong [`Promoted::images_error`]).
//!
//! Sau đó người gọi chạy `serve` như máy chính (guard vẫn chạy).

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pos_core::backup::{self, BackupInfo, BackupKind, BackupSource};
use pos_core::error::CoreError;
use pos_core::replica::{
    PromoteInput, PromoteReport, REPLICA_DB_FILE, ReplicaDb, head_seq, is_promoted_by, open_source,
    promote, resume_promote, verify_owner,
};
use serde::Serialize;

use crate::backup_worker::{APP_VERSION, DEFAULT_DIR};
use crate::guard::{self, GuardMode};

/// Mã lỗi: thư mục máy dự phòng không có bản sao.
pub const NO_REPLICA: &str = "NO_REPLICA";
/// Mã lỗi: máy chính cũ (hoặc một máy chính khác của cửa hàng) còn trả lời.
pub const MAIN_STILL_RUNNING: &str = "MAIN_STILL_RUNNING";
/// Mã lỗi: lỗi file / CSDL khi nâng.
pub const PROMOTE_FAILED: &str = "PROMOTE_FAILED";

/// Khoảng nhảy số chứng từ khi nâng (V11).
pub const SEQ_GAP: i64 = 100;
/// Chờ máy chính cũ trả lời `/health`.
pub const ALIVE_TIMEOUT: Duration = Duration::from_secs(3);
/// Thời gian dò máy chính khác (mDNS).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Yêu cầu nâng.
#[derive(Clone)]
pub struct PromoteRequest {
    /// Thư mục dữ liệu của máy chính mới (`<data_dir>/pos.db` sau khi nâng).
    pub data_dir: PathBuf,
    /// Thư mục bản sao (`pos.db`, `images/`).
    pub standby_dir: PathBuf,
    /// Máy chính đang theo (để kiểm còn sống).
    pub main_url: Option<String>,
    /// Cửa hàng của token thiết bị (bản sao phải cùng cửa hàng).
    pub store_id: String,
    /// Thiết bị này (quầy dự phòng đã ghép nối).
    pub device_id: String,
    pub username: String,
    pub password: String,
    /// Nguồn dò máy chính khác còn chạy.
    pub guard: GuardMode,
}

impl std::fmt::Debug for PromoteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromoteRequest")
            .field("data_dir", &self.data_dir)
            .field("standby_dir", &self.standby_dir)
            .field("main_url", &self.main_url)
            .field("store_id", &self.store_id)
            .field("device_id", &self.device_id)
            .field("username", &self.username)
            .field("password", &"***")
            .field("guard", &self.guard)
            .finish()
    }
}

/// Lỗi nâng: mã ổn định (`NO_REPLICA`, `INVALID_CREDENTIALS`, `PERMISSION_DENIED`,
/// `MAIN_STILL_RUNNING`, `VALIDATION_FAILED`, `PROMOTE_FAILED`) + lời giải thích.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PromoteError {
    pub code: String,
    pub message: String,
}

impl PromoteError {
    fn new(code: &str, message: impl Into<String>) -> PromoteError {
        PromoteError {
            code: code.to_string(),
            message: message.into(),
        }
    }

    fn failed(what: &str, e: impl std::fmt::Display) -> PromoteError {
        PromoteError::new(PROMOTE_FAILED, format!("{what}: {e}"))
    }
}

impl From<CoreError> for PromoteError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Database(m) => PromoteError::new(PROMOTE_FAILED, m),
            other => PromoteError::new(other.code(), other.message()),
        }
    }
}

impl std::fmt::Display for PromoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PromoteError {}

/// Kết quả nâng.
#[derive(Debug, Clone)]
pub struct Promoted {
    pub report: PromoteReport,
    /// Bản sao lưu của bản sao trước khi nâng.
    pub pre_promote: BackupInfo,
    /// CSDL máy chính mới (`<data_dir>/pos.db`).
    pub db_path: PathBuf,
    /// CSDL cũ ở thư mục dữ liệu đã đổi tên (nếu có).
    pub previous_db: Option<PathBuf>,
    /// Số file ảnh đã dời sang `<data_dir>/images`.
    pub images_moved: usize,
    /// Lỗi khi dời ảnh (CSDL đã nâng và dời xong; ảnh còn lại ở `standby/images`).
    pub images_error: Option<String>,
    /// Lần này làm tiếp một lần nâng trước bị lỗi giữa chừng.
    pub resumed: bool,
}

/// Tóm tắt bản sao cho giao diện nâng (tên cửa hàng để xác nhận, dữ liệu tới lúc nào).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplicaSummary {
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    pub last_seq: i64,
    /// Lần áp lô / cài ảnh chụp gần nhất (UTC ISO 8601).
    pub applied_at: String,
    pub source_url: Option<String>,
    /// Bản sao đã nâng (kỷ nguyên mới) nhưng chưa dời xong vào thư mục dữ liệu: lần nâng trước
    /// lỗi giữa chừng, nâng lại sẽ làm tiếp. Không được chạy `Replicator` trên nó.
    pub promoted: bool,
}

/// Giá trị JSON của khoá `settings` (chưa xoá); `None` khi thiếu / hỏng.
fn setting_of(conn: &pos_core::db::Connection, key: &str) -> Option<serde_json::Value> {
    let json: String = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [key],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&json).ok()
}

/// Tóm tắt bản sao ở `standby_dir` (`None` khi chưa có bản sao). Chỉ đọc, trên kết nối riêng
/// (đọc được trong lúc `Replicator` đang áp lô, WAL).
pub fn replica_summary(standby_dir: &Path) -> Result<Option<ReplicaSummary>, CoreError> {
    let path = standby_dir.join(REPLICA_DB_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let conn = open_source(&path)?;
    let state: Option<(i64, String, Option<String>)> = conn
        .query_row(
            "SELECT last_seq, applied_at, source_url FROM replica_state WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    let Some((last_seq, applied_at, source_url)) = state else {
        // Không còn `replica_state`: bản sao đã nâng dở (kỷ nguyên mới thuộc một thiết bị).
        let epoch = pos_core::store::main_epoch(&conn);
        if epoch.device_id.is_none() || setting_of(&conn, "store_id").is_none() {
            return Ok(None);
        }
        return Ok(Some(ReplicaSummary {
            store_id: setting_of(&conn, "store_id").and_then(|v| v.as_str().map(str::to_string)),
            store_name: setting_of(&conn, "store")
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string)),
            last_seq: head_seq(&conn)?,
            applied_at: epoch.since.unwrap_or_default(),
            source_url: None,
            promoted: true,
        }));
    };
    Ok(Some(ReplicaSummary {
        store_id: setting_of(&conn, "store_id").and_then(|v| v.as_str().map(str::to_string)),
        store_name: setting_of(&conn, "store")
            .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string)),
        last_seq,
        applied_at,
        source_url,
        promoted: false,
    }))
}

/// Thư mục máy dự phòng chứa bản sao đã nâng dở ([`ReplicaSummary::promoted`]): vỏ không chạy
/// `Replicator` lên nó.
pub fn standby_promoted(standby_dir: &Path) -> bool {
    replica_summary(standby_dir).is_ok_and(|s| s.is_some_and(|s| s.promoted))
}

/// Bước 1–2: bản sao đúng cửa hàng, chủ đúng mật khẩu. Trả `user_id`.
fn check_replica_and_owner(req: &PromoteRequest) -> Result<String, PromoteError> {
    let replica = match ReplicaDb::open(&req.standby_dir) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Err(PromoteError::new(
                NO_REPLICA,
                "Máy này chưa có bản sao dữ liệu của máy chính.",
            ));
        }
        Err(e) => return Err(e.into()),
    };
    let checked = (|| {
        let st = replica.state()?;
        if st.store_id.as_deref() != Some(req.store_id.as_str()) {
            return Err(CoreError::validation(
                "store_id",
                "bản sao không thuộc cửa hàng của thiết bị này",
            ));
        }
        verify_owner(replica.conn(), &req.username, &req.password)
    })();
    replica.close()?;
    Ok(checked?)
}

/// Máy chính cũ / máy chính khác cùng cửa hàng còn trả lời → `MAIN_STILL_RUNNING`.
async fn ensure_main_gone(req: &PromoteRequest) -> Result<(), PromoteError> {
    let alive = |url: &str| {
        PromoteError::new(
            MAIN_STILL_RUNNING,
            format!(
                "Máy chính ở {url} vẫn đang chạy. Chỉ nâng máy dự phòng khi máy chính đã hỏng \
                 hoặc đã tắt."
            ),
        )
    };
    let same_store = |p: &guard::PeerHealth| {
        p.store_id.as_deref() == Some(req.store_id.as_str()) && !p.superseded
    };
    if let Some(url) = req.main_url.as_deref()
        && let Some(h) = guard::health_of(url, ALIVE_TIMEOUT).await
        && same_store(&h)
    {
        return Err(alive(url));
    }
    if let Some(p) = guard::probe(&req.guard, PROBE_TIMEOUT)
        .await
        .into_iter()
        .find(|p| same_store(p))
    {
        return Err(alive(&p.url));
    }
    Ok(())
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

const DB_SUFFIXES: [&str; 3] = ["", "-wal", "-shm"];

/// Dời ảnh (thư mục phẳng) sang `dest` mà không ghi đè; trả số file đã dời.
fn move_images(src: &Path, dest: &Path) -> std::io::Result<usize> {
    fs::create_dir_all(dest)?;
    let Ok(entries) = fs::read_dir(src) else {
        return Ok(0);
    };
    let mut moved = 0;
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().ends_with(".tmp") {
            continue;
        }
        let target = dest.join(&name);
        if target.exists() {
            continue;
        }
        if fs::rename(entry.path(), &target).is_err() {
            fs::copy(entry.path(), &target)?;
            let _ = fs::remove_file(entry.path());
        }
        moved += 1;
    }
    Ok(moved)
}

/// Bước 7: dời CSDL đã nâng vào thư mục dữ liệu (ảnh dời riêng, [`move_images`]).
fn move_db_into_data_dir(
    req: &PromoteRequest,
    stamp: &str,
) -> std::io::Result<(PathBuf, Option<PathBuf>)> {
    fs::create_dir_all(&req.data_dir)?;
    let db_path = req.data_dir.join("pos.db");
    let previous = if db_path.exists() {
        let old = req.data_dir.join(format!("pos.db.before-promote-{stamp}"));
        for suffix in DB_SUFFIXES {
            let from = with_suffix(&db_path, suffix);
            if from.exists() {
                fs::rename(&from, with_suffix(&old, suffix))?;
            }
        }
        Some(old)
    } else {
        for suffix in ["-wal", "-shm"] {
            let _ = fs::remove_file(with_suffix(&db_path, suffix));
        }
        None
    };
    let replica_db = req.standby_dir.join("pos.db");
    for suffix in DB_SUFFIXES {
        let from = with_suffix(&replica_db, suffix);
        if from.exists() {
            fs::rename(&from, with_suffix(&db_path, suffix))?;
        }
    }
    Ok((db_path, previous))
}

/// Nâng bản sao (xem đầu module). `stop_replicator` được chờ **sau** khi xác thực chủ, trước
/// khi đụng tới file bản sao; lỗi sau bước đó thì người gọi chạy lại `Replicator`.
pub async fn promote_standby<F>(
    req: PromoteRequest,
    stop_replicator: F,
) -> Result<Promoted, PromoteError>
where
    F: Future<Output = ()>,
{
    let checking = req.clone();
    let pending = crate::blocking(move || promoted_pending(&checking))
        .await
        .map_err(|e| PromoteError::failed("không đọc được bản sao", e.code()))??;
    if pending {
        return resume_standby(req, stop_replicator).await;
    }
    let checking = req.clone();
    let user_id = crate::blocking(move || check_replica_and_owner(&checking))
        .await
        .map_err(|e| PromoteError::failed("không xác thực được", e.code()))??;
    stop_replicator.await;
    ensure_main_gone(&req).await?;

    let r = req.clone();
    let pre_promote = crate::blocking(move || {
        let src = r.standby_dir.join("pos.db");
        backup::create_backup(
            BackupSource::File(&src),
            &r.standby_dir.join("images"),
            &r.data_dir.join(DEFAULT_DIR),
            BackupKind::PrePromote,
            false,
            APP_VERSION,
        )
    })
    .await
    .map_err(|e| PromoteError::failed("không sao lưu được bản sao", e.code()))??;

    let r = req.clone();
    let report = crate::blocking(move || {
        promote(
            &r.standby_dir.join("pos.db"),
            PromoteInput {
                this_device_id: &r.device_id,
                by_user: &user_id,
                seq_gap: SEQ_GAP,
            },
        )
    })
    .await
    .map_err(|e| PromoteError::failed("không nâng được bản sao", e.code()))??;
    move_and_finish(&req, report, pre_promote, false)
}

/// Bản sao ở `standby_dir` đã nâng dở bởi chính thiết bị này.
fn promoted_pending(req: &PromoteRequest) -> Result<bool, PromoteError> {
    let path = req.standby_dir.join(REPLICA_DB_FILE);
    if !path.is_file() {
        return Ok(false);
    }
    let conn = open_source(&path)?;
    Ok(is_promoted_by(&conn, &req.device_id)?)
}

/// Làm tiếp một lần nâng đã ghi kỷ nguyên mới mà lỗi trước khi dời xong (xem đầu module).
async fn resume_standby<F>(
    req: PromoteRequest,
    stop_replicator: F,
) -> Result<Promoted, PromoteError>
where
    F: Future<Output = ()>,
{
    let checking = req.clone();
    let user_id = crate::blocking(move || -> Result<String, PromoteError> {
        let conn = open_source(&checking.standby_dir.join(REPLICA_DB_FILE))?;
        let store = setting_of(&conn, "store_id").and_then(|v| v.as_str().map(str::to_string));
        if store.as_deref() != Some(checking.store_id.as_str()) {
            return Err(CoreError::validation(
                "store_id",
                "bản sao không thuộc cửa hàng của thiết bị này",
            )
            .into());
        }
        Ok(verify_owner(&conn, &checking.username, &checking.password)?)
    })
    .await
    .map_err(|e| PromoteError::failed("không xác thực được", e.code()))??;
    stop_replicator.await;
    ensure_main_gone(&req).await?;

    let r = req.clone();
    let (report, pre_promote) = crate::blocking(move || -> Result<_, CoreError> {
        let src = r.standby_dir.join(REPLICA_DB_FILE);
        let backups = r.data_dir.join(DEFAULT_DIR);
        // Bản pre_promote của lần nâng trước (cùng cửa hàng); mất thì chụp CSDL đã nâng dở.
        let earlier = backup::list_backups(&backups)?.into_iter().find(|b| {
            b.manifest.as_ref().is_ok_and(|m| {
                m.kind == BackupKind::PrePromote && m.store_id.as_deref() == Some(&r.store_id)
            })
        });
        let pre_promote = match earlier {
            Some(b) => b,
            None => backup::create_backup(
                BackupSource::File(&src),
                &r.standby_dir.join("images"),
                &backups,
                BackupKind::PrePromote,
                false,
                APP_VERSION,
            )?,
        };
        let report = resume_promote(
            &src,
            PromoteInput {
                this_device_id: &r.device_id,
                by_user: &user_id,
                seq_gap: SEQ_GAP,
            },
        )?;
        Ok((report, pre_promote))
    })
    .await
    .map_err(|e| PromoteError::failed("không nâng tiếp được bản sao", e.code()))??;
    move_and_finish(&req, report, pre_promote, true)
}

/// Bước 7 (dời CSDL — lỗi thì nâng lại sẽ làm tiếp; ảnh — lỗi không làm hỏng việc nâng) và xoá
/// file đánh dấu "bị thay" cũ.
fn move_and_finish(
    req: &PromoteRequest,
    report: PromoteReport,
    pre_promote: BackupInfo,
    resumed: bool,
) -> Result<Promoted, PromoteError> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let (db_path, previous_db) = move_db_into_data_dir(req, &stamp)
        .map_err(|e| PromoteError::failed("không dời được dữ liệu vào thư mục máy chính", e))?;
    let (images_moved, images_error) = match move_images(
        &req.standby_dir.join("images"),
        &req.data_dir.join("images"),
    ) {
        Ok(n) => (n, None),
        Err(e) => {
            eprintln!("[pos-api] không dời hết ảnh của bản sao (còn ở standby/images): {e}");
            (0, Some(e.to_string()))
        }
    };
    if let Err(e) = guard::clear_marker(&req.data_dir) {
        eprintln!("[pos-api] không xoá được file đánh dấu máy chính bị thay: {e}");
    }
    Ok(Promoted {
        report,
        pre_promote,
        db_path,
        previous_db,
        images_moved,
        images_error,
        resumed,
    })
}
