//! Khôi phục bản sao lưu **tại chỗ** (spec 11.1, V5): không khởi động lại tiến trình.
//!
//! 1. giải nén + kiểm gói vào `<data_dir>/restore-tmp/<id>/` (lỗi → 400, chưa đụng gì);
//! 2. cổng `Maintenance` (request mới nhận 503 `SERVER_MAINTENANCE`), sao lưu `pre_restore`;
//! 3. chỉnh bản sao tạm cho máy này (`finalize_restored`: xoá phiên, thế hệ mới, kỷ nguyên,
//!    máy chính);
//! 4. đóng mọi WebSocket (`server.restarted`, 1012);
//! 5. dừng dịch vụ sao lưu, khoá `db` rồi `reader`, đóng cả hai (`reader` trước), đổi tên `pos.db` (+`-wal`,
//!    `-shm`) thành `pos.db.before-restore-<lúc>`, chuyển bản tạm vào;
//! 6. mở lại `Db` và `ReadDb`, thay vào trong `Mutex` (mọi bản sao của `AppState` thấy ngay);
//! 7. lấy ảnh của gói, cổng `Open`, quảng bá mDNS lại.
//!
//! Lỗi ở bước 5–6 → xoá file mới, trả file cũ về chỗ, mở lại, 500 `RESTORE_FAILED`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use chrono::Utc;
use pos_core::auth::Actor;
use pos_core::backup::restore::{
    CurrentIdentity, MainDevice, current_identity, current_identity_from_file, finalize_restored,
    prepare_restore,
};
use pos_core::backup::settings as backup_settings;
use pos_core::backup::{
    self, BackupInfo, BackupKind, BackupSource, ImagesReport, KEEP_SPECIAL, Manifest,
};
use pos_core::db::{Db, ReadDb};
use pos_core::error::CoreError;
use tokio::sync::Notify;

use crate::backup_worker::{APP_VERSION, resolve_dir};
use crate::error::ApiError;
use crate::{AppState, BoxError, blocking};

/// Thư mục tạm (trong thư mục dữ liệu, cùng ổ để đổi tên được) chứa CSDL đang chuẩn bị.
pub const RESTORE_TMP: &str = "restore-tmp";

/// Kết quả một lần khôi phục.
#[derive(Debug, Clone)]
pub struct RestoreReport {
    /// Gói đã khôi phục.
    pub file_name: String,
    pub size_bytes: u64,
    pub manifest: Manifest,
    /// Bản sao lưu dữ liệu ngay trước khi khôi phục; `None` khi máy chưa thiết lập.
    pub pre_restore: Option<BackupInfo>,
    pub images: ImagesReport,
    /// Kỷ nguyên máy chính sau khi khôi phục.
    pub main_epoch: i64,
}

/// Điểm dừng cho test: khôi phục dừng ở bước 5 (đã khoá `db` / `reader`, cổng `Maintenance`)
/// tới khi [`RestorePause::release`].
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct RestorePause {
    reached: Notify,
    released: Mutex<bool>,
    cv: Condvar,
}

impl RestorePause {
    pub fn new() -> Arc<RestorePause> {
        Arc::new(RestorePause::default())
    }

    /// Chờ tới khi khôi phục tới điểm dừng.
    pub async fn reached(&self) {
        self.reached.notified().await;
    }

    pub fn release(&self) {
        *self.released.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }

    fn wait_here(&self) {
        self.reached.notify_one();
        let mut released = self.released.lock().unwrap_or_else(|e| e.into_inner());
        while !*released {
            released = self.cv.wait(released).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Lỗi / điểm dừng giả cho test khôi phục (chỉ đặt được từ code, không có cờ dòng lệnh).
#[doc(hidden)]
#[derive(Debug, Clone, Default)]
pub struct RestoreFaults {
    /// Lỗi giả ở bước 6 (sau khi đã chuyển file mới vào chỗ `pos.db`).
    pub fail_reopen: bool,
    pub pause: Option<Arc<RestorePause>>,
}

/// Khôi phục cho máy chính đang chạy: `by` là chủ đăng nhập **trên thiết bị máy chính** (route đã
/// kiểm quyền và loại thiết bị).
pub async fn restore_in_place(
    state: &AppState,
    archive: PathBuf,
    by: &Actor,
) -> Result<RestoreReport, ApiError> {
    restore(state, archive, Some(by)).await
}

/// Khôi phục lên máy **chưa thiết lập** (`POST /setup/restore`): kỷ nguyên của bản + 1 (máy
/// mới thay máy cũ, V5), giữ máy chính của bản (vỏ cấp lại token, N3). Đã thiết lập → 409
/// `SETUP_ALREADY_DONE`.
pub async fn restore_at_setup(
    state: &AppState,
    archive: PathBuf,
) -> Result<RestoreReport, ApiError> {
    restore(state, archive, None).await
}

/// Dò máy chính khác (theo `SafetyConfig::guard`): còn máy chính cùng cửa hàng chưa "bị thay"
/// trả lời → 409 `MAIN_STILL_RUNNING`.
async fn ensure_no_live_main(state: &AppState, store_id: &str) -> Result<(), ApiError> {
    let peers = crate::guard::probe(&state.guard_mode, state.guard_timeout).await;
    match peers
        .iter()
        .find(|p| p.store_id.as_deref() == Some(store_id) && !p.superseded)
    {
        Some(p) => Err(ApiError::main_still_running(&p.url)),
        None => Ok(()),
    }
}

fn file_name_of(archive: &Path) -> String {
    archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Kỷ nguyên tối thiểu và có tăng kỷ nguyên không, theo CSDL hiện tại.
fn epoch_rule(current: &CurrentIdentity) -> (i64, bool) {
    if current.store_id.is_some() {
        (current.main_epoch, false)
    } else {
        (0, true)
    }
}

/// Bước 3: chỉnh bản tạm (mở bằng `Db::open`: migrate nếu bản cũ hơn), rồi đóng.
fn finalize_copy(
    prepared: &Path,
    current: &CurrentIdentity,
    by_user: Option<&str>,
    source: &str,
    manifest: &Manifest,
) -> Result<i64, CoreError> {
    let (floor, bump) = epoch_rule(current);
    let mut db = Db::open(prepared)?;
    let main: Option<&MainDevice> = current.main_device.as_ref();
    let epoch = finalize_restored(
        &mut db,
        main,
        floor,
        bump,
        &current.carry,
        by_user,
        source,
        manifest,
    )?;
    db.close()?;
    Ok(epoch.epoch)
}

async fn restore(
    state: &AppState,
    archive: PathBuf,
    by: Option<&Actor>,
) -> Result<RestoreReport, ApiError> {
    let Some(db_path) = state.db_path.clone() else {
        return Err(ApiError::restore_failed(
            "server không chạy trên file CSDL, không khôi phục được",
        ));
    };
    let at_setup = by.is_none();
    let this_device = by.map(|a| a.device_id.clone());
    let current = state
        .db(move |db| {
            let current = current_identity(db.conn(), this_device.as_deref())?;
            if at_setup && current.store_id.is_some() {
                return Err(CoreError::SetupAlreadyDone);
            }
            Ok(current)
        })
        .await?;
    if !at_setup && current.main_device.is_none() {
        return Err(ApiError::main_device_required());
    }

    // 1. Chuẩn bị (chưa đụng gì).
    let work = state
        .data_dir
        .join(RESTORE_TMP)
        .join(pos_core::ids::new_id());
    let prepared = {
        let (archive, work, current) = (archive.clone(), work.clone(), current.clone());
        blocking(move || prepare_restore(&archive, &work, &current)).await?
    };
    let prepared = match prepared {
        Ok(p) => p,
        Err(e) => {
            let _ = fs::remove_dir_all(&work);
            return Err(e.into());
        }
    };
    // Máy mới thay máy chính hỏng: kỷ nguyên sẽ cao hơn máy chính cũ, máy cũ còn chạy sẽ tự tắt
    // (dữ liệu bán sau lúc sao lưu nằm lại ở đó) → từ chối khi còn thấy máy chính cùng cửa hàng.
    if at_setup && let Err(e) = ensure_no_live_main(state, &prepared.store_id).await {
        let _ = fs::remove_dir_all(&work);
        return Err(e);
    }

    // 2. Bảo trì.
    if !state.gate.begin_maintenance() {
        let _ = fs::remove_dir_all(&work);
        return Err(state.gate.error().unwrap_or_else(ApiError::maintenance));
    }
    let by_user = by.and_then(|a| a.user_id.clone());
    let result = restore_under_maintenance(
        state,
        &archive,
        &db_path,
        &prepared.db_path,
        prepared.manifest,
        &current,
        by_user,
    )
    .await;
    state.gate.end_maintenance();
    let _ = fs::remove_dir_all(&work);
    result
}

async fn restore_under_maintenance(
    state: &AppState,
    archive: &Path,
    db_path: &Path,
    prepared: &Path,
    manifest: Manifest,
    current: &CurrentIdentity,
    by_user: Option<String>,
) -> Result<RestoreReport, ApiError> {
    // 2. Luôn có bản của dữ liệu hiện tại (trừ máy chưa thiết lập: không có gì để giữ).
    let pre_restore = if current.store_id.is_some() {
        // Gói đang khôi phục không bị dọn (nó có thể là bản đặc biệt cũ nhất): ảnh của nó trong
        // kho ảnh chung còn cần cho bước 7.
        let protect = Some(file_name_of(archive));
        Some(
            state
                .backups
                .run_now_protecting(BackupKind::PreRestore, false, protect)
                .await?,
        )
    } else {
        None
    };

    // 3. Chỉnh bản tạm.
    let file_name = file_name_of(archive);
    let main_epoch = {
        let (prepared, current, source, manifest) = (
            prepared.to_path_buf(),
            current.clone(),
            file_name.clone(),
            manifest.clone(),
        );
        blocking(move || finalize_copy(&prepared, &current, by_user.as_deref(), &source, &manifest))
            .await??
    };

    // 4. Đóng mọi WebSocket (client tự nối lại khi hết bảo trì).
    // Luồng bản sao cũng đóng (1012): máy dự phòng nối lại, thấy thế hệ mới và chụp lại.
    state.hub.restart_all();
    state.replica.restart_all();

    // 5–6. Thay file dưới khoá; bản sao lưu tự động và luồng bản sao không được đọc cùng lúc
    // (chúng giữ kết nối đọc riêng tới `pos.db`).
    let swapped = {
        let _turn = state.backups.hold().await;
        let _replica_files = state.replica.hold_files().await;
        let (st, db_path, prepared) =
            (state.clone(), db_path.to_path_buf(), prepared.to_path_buf());
        blocking(move || swap_under_locks(&st, &db_path, &prepared)).await?
    };
    let seq = swapped.map_err(|e| ApiError::restore_failed(&e))?;

    // 7. Ảnh, nhật ký sao lưu, quảng bá lại.
    let images = {
        let (archive, images_dir) = (archive.to_path_buf(), state.data_dir.join("images"));
        blocking(move || backup::restore_images(&archive, &images_dir)).await?
    };
    let images = images.unwrap_or_else(|e| {
        eprintln!("[pos-api] không lấy được ảnh của bản sao lưu: {e}");
        ImagesReport::default()
    });
    if let Some(info) = &pre_restore {
        let (service, info) = (Arc::clone(&state.backups), info.clone());
        let _ = blocking(move || service.record_external(BackupKind::PreRestore, &info)).await;
    }
    state.hub.reset_seq(seq);
    state.hub.notify_store_changed();
    let size_bytes = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
    Ok(RestoreReport {
        file_name,
        size_bytes,
        manifest,
        pre_restore,
        images,
        main_epoch,
    })
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

const SIDECARS: [&str; 2] = ["-wal", "-shm"];

/// Đổi tên `db_path` (+ `-wal`, `-shm`) thành `<db_path>.before-restore-<stamp>` rồi chuyển
/// `prepared` vào chỗ `db_path`. Lỗi giữa chừng → trả các file đã đổi tên về chỗ cũ.
fn swap_files(db_path: &Path, prepared: &Path, stamp: &str) -> io::Result<PathBuf> {
    let before = with_suffix(db_path, &format!(".before-restore-{stamp}"));
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |moved: &[(PathBuf, PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            let _ = fs::rename(to, from);
        }
    };
    for suffix in std::iter::once("").chain(SIDECARS) {
        let from = with_suffix(db_path, suffix);
        if from.exists() {
            let to = with_suffix(&before, suffix);
            if let Err(e) = fs::rename(&from, &to) {
                undo(&moved);
                return Err(e);
            }
            moved.push((from, to));
        }
    }
    if let Err(e) = fs::rename(prepared, db_path) {
        undo(&moved);
        return Err(e);
    }
    Ok(before)
}

/// Bỏ file mới, trả file cũ (`before`) về chỗ `db_path`.
fn rollback_files(db_path: &Path, before: &Path) {
    for suffix in std::iter::once("").chain(SIDECARS) {
        let p = with_suffix(db_path, suffix);
        if p.exists()
            && let Err(e) = fs::remove_file(&p)
        {
            eprintln!("[pos-api] không xoá được {}: {e}", p.display());
        }
    }
    for suffix in std::iter::once("").chain(SIDECARS) {
        let from = with_suffix(before, suffix);
        if from.exists()
            && let Err(e) = fs::rename(&from, with_suffix(db_path, suffix))
        {
            eprintln!("[pos-api] không trả lại được {}: {e}", from.display());
        }
    }
}

fn stamp() -> String {
    Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string()
}

/// Bước 5–6 (luồng chặn): khoá `db` rồi `reader`, đóng, đổi file, mở lại. Trả `seq` mới nhất của
/// CSDL mới. Lỗi → CSDL cũ được mở lại, chuỗi lý do cho `RESTORE_FAILED`.
fn swap_under_locks(state: &AppState, db_path: &Path, prepared: &Path) -> Result<i64, String> {
    let mut db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let mut reader = state
        .reader
        .as_ref()
        .map(|r| r.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(pause) = &state.restore_faults.pause {
        pause.wait_here();
    }
    if db.is_closed() {
        return Err("server đang tắt".into());
    }
    // Kết nối đọc đóng trước: kết nối chính đóng cuối cùng thì SQLite checkpoint và xoá `-wal`.
    if let Some(r) = reader.as_mut() {
        r.close()
            .map_err(|e| format!("không đóng được kết nối đọc: {e}"))?;
    }
    if let Err(e) = db.close() {
        reopen_old(&mut db, reader.as_deref_mut(), db_path);
        return Err(format!("không đóng được CSDL: {e}"));
    }
    let before = match swap_files(db_path, prepared, &stamp()) {
        Ok(b) => b,
        Err(e) => {
            reopen_old(&mut db, reader.as_deref_mut(), db_path);
            return Err(format!("không thay được file CSDL: {e}"));
        }
    };
    let had_reader = reader.is_some();
    let opened = (|| -> Result<(Db, Option<ReadDb>), CoreError> {
        let new_db = Db::open(db_path)?;
        if state.restore_faults.fail_reopen {
            return Err(CoreError::Database("lỗi giả khi mở lại (test)".into()));
        }
        let new_reader = if had_reader {
            Some(ReadDb::open(db_path)?)
        } else {
            None
        };
        Ok((new_db, new_reader))
    })();
    match opened {
        Ok((new_db, new_reader)) => {
            let seq = new_db.last_event_seq();
            *db = new_db;
            if let (Some(r), Some(nr)) = (reader.as_deref_mut(), new_reader) {
                *r = nr;
            }
            Ok(seq)
        }
        Err(e) => {
            // Kết nối mới (nếu đã mở) đã bị drop trong closure: file đã nhả trước khi xoá.
            rollback_files(db_path, &before);
            reopen_old(&mut db, reader.as_deref_mut(), db_path);
            Err(format!("không mở được CSDL đã khôi phục: {e}"))
        }
    }
}

/// Mở lại CSDL cũ (đã đóng) sau khi khôi phục lỗi giữa chừng.
fn reopen_old(db: &mut Db, reader: Option<&mut ReadDb>, db_path: &Path) {
    if db.is_closed() {
        match Db::open(db_path) {
            Ok(old) => *db = old,
            Err(e) => eprintln!("[pos-api] KHÔNG MỞ LẠI ĐƯỢC CSDL sau khi khôi phục lỗi: {e}"),
        }
    }
    if let Some(r) = reader
        && r.is_closed()
    {
        match ReadDb::open(db_path) {
            Ok(old) => *r = old,
            Err(e) => eprintln!("[pos-api] không mở lại được kết nối đọc: {e}"),
        }
    }
}

/// Khôi phục khi server **chưa chạy** (`pos-server --restore <file>`): cùng các bước, không có
/// cổng / hub. Máy chưa thiết lập (hoặc chưa có `pos.db`) → như khôi phục lúc thiết lập.
pub fn restore_offline(data_dir: &Path, archive: &Path) -> Result<RestoreReport, BoxError> {
    let db_path = data_dir.join("pos.db");
    fs::create_dir_all(data_dir.join("images"))?;
    let current = current_identity_from_file(&db_path)?;
    let work = data_dir.join(RESTORE_TMP).join(pos_core::ids::new_id());
    let result = restore_offline_in(data_dir, archive, &db_path, &work, &current);
    let _ = fs::remove_dir_all(&work);
    result
}

fn restore_offline_in(
    data_dir: &Path,
    archive: &Path,
    db_path: &Path,
    work: &Path,
    current: &CurrentIdentity,
) -> Result<RestoreReport, BoxError> {
    let prepared = prepare_restore(archive, work, current)?;
    let images_dir = data_dir.join("images");
    let file_name = file_name_of(archive);
    let pre_restore = if current.store_id.is_some() {
        let settings = backup_settings::get_from_file(db_path).unwrap_or_default();
        let (dir, _) = resolve_dir(&settings, data_dir, true);
        let info = backup::create_backup(
            BackupSource::File(db_path),
            &images_dir,
            &dir,
            BackupKind::PreRestore,
            false,
            APP_VERSION,
        )?;
        let keep = [info.file_name.as_str(), file_name.as_str()];
        if let Err(e) = backup::prune_except(&dir, settings.keep as usize, KEEP_SPECIAL, &keep) {
            eprintln!("[pos-api] không dọn được bản sao lưu cũ: {e}");
        }
        Some(info)
    } else {
        None
    };
    let main_epoch = finalize_copy(
        &prepared.db_path,
        current,
        None,
        &file_name,
        &prepared.manifest,
    )?;
    let before = swap_files(db_path, &prepared.db_path, &stamp())?;
    match Db::open(db_path) {
        Ok(mut db) => db.close()?,
        Err(e) => {
            rollback_files(db_path, &before);
            return Err(e.into());
        }
    }
    let images = backup::restore_images(archive, &images_dir).unwrap_or_else(|e| {
        eprintln!("[pos-api] không lấy được ảnh của bản sao lưu: {e}");
        ImagesReport::default()
    });
    Ok(RestoreReport {
        file_name,
        size_bytes: fs::metadata(archive).map(|m| m.len()).unwrap_or(0),
        manifest: prepared.manifest,
        pre_restore,
        images,
        main_epoch,
    })
}
