//! Gói sao lưu `.posbak`: tạo, liệt kê, đọc / kiểm, lấy ảnh, giữ N bản.
//!
//! Gói là zip gồm `manifest.json`, `pos.db` (nén deflate, chụp bằng [`snapshot_to`]) và — khi
//! chọn "kèm ảnh" — `images/<file>`. Bản không kèm ảnh chép ảnh còn dùng vào **kho ảnh chung**
//! `<thư mục sao lưu>/images/` (chỉ thêm; [`prune`] dọn ảnh không gói nào còn nhắc tới), V1.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, SecondsFormat, Utc};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{BackupKind, MANIFEST_FORMAT};
use crate::catalog::images::{ImageSize, image_path};
use crate::db::{snapshot_to, supported_schema_version};
use crate::error::CoreError;
use crate::ids::new_id;

const DB_ENTRY: &str = "pos.db";
const MANIFEST_ENTRY: &str = "manifest.json";
const IMAGES_PREFIX: &str = "images/";
/// Thư mục kho ảnh chung, nằm trong thư mục sao lưu.
pub const POOL_DIR: &str = "images";
/// Đuôi file gói sao lưu.
pub const EXTENSION: &str = "posbak";
/// `manifest.json` lớn hơn thế này là gói lạ (danh sách ảnh 20.000 hàng × 2 file ≈ 2 MB).
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

/// Mô tả một gói, lưu ở `manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub app_version: String,
    pub schema_version: i64,
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    /// Thế hệ CSDL lúc chụp (`db_identity`); rỗng với CSDL trước migration 8.
    pub generation: String,
    pub main_epoch: i64,
    pub kind: BackupKind,
    /// UTC, ISO 8601 mili-giây (`…Z`).
    pub created_at: String,
    pub db_size: u64,
    pub db_sha256: String,
    /// Tên file ảnh (`<id>.jpg`, `<id>_thumb.jpg`) của các ảnh còn dùng lúc chụp, có trong gói
    /// (`images_included`) hoặc trong kho ảnh chung.
    pub images: Vec<String>,
    pub images_included: bool,
}

/// Một gói trong thư mục sao lưu; `manifest` lỗi khi không đọc được gói (vẫn được liệt kê).
#[derive(Debug, Clone)]
pub struct BackupInfo {
    pub file_name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub manifest: Result<Manifest, String>,
}

/// Nguồn để chụp: file CSDL (mở một kết nối **chỉ đọc mới**, không dùng khoá của `Db`) hoặc một
/// kết nối có sẵn (CSDL bộ nhớ của test).
pub enum BackupSource<'a> {
    File(&'a Path),
    Conn(&'a Connection),
}

/// Kết quả lấy ảnh của một gói về thư mục ảnh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImagesReport {
    pub copied: usize,
    pub missing: Vec<String>,
}

/// Kết quả dọn bản cũ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// Tên file gói đã xoá.
    pub removed: Vec<String>,
    /// Số file ảnh đã xoá khỏi kho ảnh chung.
    pub images_removed: usize,
}

fn io_err(what: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::Database(format!("{what}: {e}"))
}

fn corrupted() -> CoreError {
    CoreError::validation("file", "bản sao lưu bị hỏng")
}

fn unreadable(e: impl std::fmt::Display) -> CoreError {
    CoreError::validation(
        "file",
        &format!("không đọc được bản sao lưu (không phải file .posbak hợp lệ): {e}"),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Mở file CSDL chỉ để đọc, không giữ khoá của `Db`. CSDL WAL đã đóng sạch (không còn `-shm`)
/// mà SQLite không mở chỉ đọc được thì mở thường với `query_only`.
pub(crate) fn open_read(path: &Path) -> Result<Connection, CoreError> {
    let ro = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .and_then(|c| {
        c.pragma_update(None, "busy_timeout", 5000)?;
        // Mở được chưa đủ: lỗi `-shm` chỉ lộ ra ở lần đọc đầu tiên.
        c.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })?;
        Ok(c)
    });
    match ro {
        Ok(c) => Ok(c),
        Err(_) => {
            let c = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            c.pragma_update(None, "busy_timeout", 5000)?;
            c.pragma_update(None, "query_only", "ON")?;
            Ok(c)
        }
    }
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// `PRAGMA quick_check` trả đúng một dòng `ok`.
pub(crate) fn quick_check_ok(conn: &Connection) -> Result<bool, CoreError> {
    let mut stmt = conn.prepare("PRAGMA quick_check")?;
    let rows: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows == ["ok"])
}

/// Thông tin đọc từ bản chụp (không từ CSDL đang chạy) để ghi vào manifest.
struct SnapshotFacts {
    schema_version: i64,
    store_id: Option<String>,
    store_name: Option<String>,
    generation: String,
    main_epoch: i64,
    image_ids: Vec<String>,
}

fn snapshot_facts(path: &Path) -> Result<SnapshotFacts, CoreError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if !quick_check_ok(&conn)? {
        return Err(CoreError::Database(
            "bản chụp CSDL không qua quick_check".into(),
        ));
    }
    let schema_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let has_settings = table_exists(&conn, "settings")?;
    let setting = |key: &str| -> Option<serde_json::Value> {
        if has_settings {
            crate::store::read_setting_conn(&conn, key)
        } else {
            None
        }
    };
    let store_id = setting("store_id").and_then(|v| v.as_str().map(str::to_string));
    let store_name =
        setting("store").and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string));
    let generation = if table_exists(&conn, "db_identity")? {
        crate::db::generation(&conn)?
    } else {
        String::new()
    };
    let main_epoch = if has_settings && table_exists(&conn, "devices")? {
        crate::store::main_epoch(&conn).epoch
    } else {
        1
    };
    let image_ids = if table_exists(&conn, "product_images")? {
        let mut stmt =
            conn.prepare("SELECT id FROM product_images WHERE deleted_at IS NULL ORDER BY id")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };
    Ok(SnapshotFacts {
        schema_version,
        store_id,
        store_name,
        generation,
        main_epoch,
        image_ids,
    })
}

/// SHA-256 (hex) và kích thước của dữ liệu đọc từ `r`; ghi kèm vào `sink` nếu có.
fn hash_copy(mut r: impl Read, mut sink: Option<&mut dyn Write>) -> io::Result<(String, u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if let Some(w) = sink.as_deref_mut() {
            w.write_all(&buf[..n])?;
        }
        total += n as u64;
    }
    Ok((hex(&h.finalize()), total))
}

/// Tên file an toàn (không có thư mục, không `..`) lấy từ manifest / gói.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
        && name.chars().all(|c| !c.is_control())
}

/// Chép `src` vào `dest` qua `dest.tmp` (fsync rồi đổi tên).
fn copy_atomic(src: &Path, dest: &Path) -> Result<(), CoreError> {
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let res = (|| -> io::Result<()> {
        let mut r = File::open(src)?;
        let mut w = File::create(&tmp)?;
        io::copy(&mut r, &mut w)?;
        w.sync_all()?;
        drop(w);
        fs::rename(&tmp, dest)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res.map_err(|e| io_err("lỗi chép ảnh", e))
}

/// Ghi `r` vào `dest` qua `dest.tmp` (fsync rồi đổi tên).
fn write_atomic_from(mut r: impl Read, dest: &Path) -> Result<(), CoreError> {
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let res = (|| -> io::Result<()> {
        let mut w = File::create(&tmp)?;
        io::copy(&mut r, &mut w)?;
        w.sync_all()?;
        drop(w);
        fs::rename(&tmp, dest)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res.map_err(|e| io_err("lỗi ghi ảnh", e))
}

/// Tên gói: `posbak-<8 ký tự cuối store_id>-<YYYYMMDD-HHMMSS giờ máy>-<kind>.posbak` (ASCII).
fn archive_name(store_id: Option<&str>, at: DateTime<Local>, kind: BackupKind) -> String {
    let id: String = store_id
        .map(|s| s.chars().filter(char::is_ascii_alphanumeric).collect())
        .unwrap_or_default();
    let tail = if id.len() >= 8 {
        id[id.len() - 8..].to_ascii_lowercase()
    } else {
        "00000000".to_string()
    };
    format!(
        "posbak-{tail}-{}-{}.{EXTENSION}",
        at.format("%Y%m%d-%H%M%S"),
        kind.as_str()
    )
}

/// Chụp CSDL thành một gói `.posbak` trong `dest_dir` (tạo nếu chưa có): [`snapshot_to`] vào
/// file tạm → `quick_check` → SHA-256 → ảnh còn dùng vào kho ảnh chung (hoặc vào gói nếu
/// `include_images`) → zip → đọc lại `pos.db` trong gói so SHA-256 → `sync_all` → đổi tên thành
/// tên cuối. Lỗi giữa chừng xoá file tạm; không có gói dở dang mang tên `.posbak`.
pub fn create_backup(
    src: BackupSource,
    images_dir: &Path,
    dest_dir: &Path,
    kind: BackupKind,
    include_images: bool,
    app_version: &str,
) -> Result<BackupInfo, CoreError> {
    fs::create_dir_all(dest_dir).map_err(|e| io_err("không tạo được thư mục sao lưu", e))?;
    let id = new_id();
    let tmp_db = dest_dir.join(format!(".tmp-{id}.db"));
    let tmp_zip = dest_dir.join(format!(".tmp-{id}.{EXTENSION}"));
    let result = build_archive(
        src,
        images_dir,
        dest_dir,
        kind,
        include_images,
        app_version,
        &tmp_db,
        &tmp_zip,
    );
    let _ = fs::remove_file(&tmp_db);
    let mut journal = tmp_db.as_os_str().to_owned();
    journal.push("-journal");
    let _ = fs::remove_file(PathBuf::from(journal));
    if result.is_err() {
        let _ = fs::remove_file(&tmp_zip);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn build_archive(
    src: BackupSource,
    images_dir: &Path,
    dest_dir: &Path,
    kind: BackupKind,
    include_images: bool,
    app_version: &str,
    tmp_db: &Path,
    tmp_zip: &Path,
) -> Result<BackupInfo, CoreError> {
    match src {
        BackupSource::File(path) => {
            let conn = open_read(path)?;
            snapshot_to(&conn, tmp_db)?;
        }
        BackupSource::Conn(conn) => snapshot_to(conn, tmp_db)?,
    }
    let facts = snapshot_facts(tmp_db)?;
    let (db_sha256, db_size) = hash_copy(
        File::open(tmp_db).map_err(|e| io_err("không đọc được bản chụp", e))?,
        None,
    )
    .map_err(|e| io_err("không đọc được bản chụp", e))?;

    // Ảnh còn dùng: vào kho ảnh chung (chỉ thêm) hoặc chờ đưa vào gói.
    let pool = dest_dir.join(POOL_DIR);
    let mut images = Vec::new();
    let mut to_pack = Vec::new();
    for image_id in &facts.image_ids {
        for size in [ImageSize::Full, ImageSize::Thumb] {
            let path = image_path(images_dir, image_id, size);
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            if !path.is_file() {
                continue;
            }
            if include_images {
                to_pack.push((name.clone(), path));
            } else {
                let target = pool.join(&name);
                if !target.is_file() {
                    fs::create_dir_all(&pool)
                        .map_err(|e| io_err("không tạo được kho ảnh sao lưu", e))?;
                    copy_atomic(&path, &target)?;
                }
            }
            images.push(name);
        }
    }

    let local = Local::now();
    let manifest = Manifest {
        format: MANIFEST_FORMAT,
        app_version: app_version.to_string(),
        schema_version: facts.schema_version,
        store_id: facts.store_id.clone(),
        store_name: facts.store_name,
        generation: facts.generation,
        main_epoch: facts.main_epoch,
        kind,
        created_at: local
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
        db_size,
        db_sha256,
        images,
        images_included: include_images,
    };

    write_zip(tmp_zip, tmp_db, &manifest, &to_pack)?;
    // Đọc lại đúng gói vừa ghi: `pos.db` trong gói phải khớp SHA-256 của bản chụp.
    verify_db_entry(tmp_zip, &manifest)?;

    let mut file_name = archive_name(facts.store_id.as_deref(), local, kind);
    let mut n = 2;
    while dest_dir.join(&file_name).exists() {
        let base = archive_name(facts.store_id.as_deref(), local, kind);
        let stem = base.trim_end_matches(&format!(".{EXTENSION}"));
        file_name = format!("{stem}-{n}.{EXTENSION}");
        n += 1;
    }
    let path = dest_dir.join(&file_name);
    fs::rename(tmp_zip, &path).map_err(|e| io_err("không đổi tên được gói sao lưu", e))?;
    let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(BackupInfo {
        file_name,
        path,
        size_bytes,
        manifest: Ok(manifest),
    })
}

fn write_zip(
    tmp_zip: &Path,
    tmp_db: &Path,
    manifest: &Manifest,
    to_pack: &[(String, PathBuf)],
) -> Result<(), CoreError> {
    let werr = |e: &dyn std::fmt::Display| io_err("không ghi được gói sao lưu", e);
    let file = File::create(tmp_zip).map_err(|e| werr(&e))?;
    let mut zip = ZipWriter::new(BufWriter::with_capacity(1024 * 1024, file));
    let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

    let json = serde_json::to_vec_pretty(manifest).map_err(|e| werr(&e))?;
    zip.start_file(MANIFEST_ENTRY, deflate)
        .map_err(|e| werr(&e))?;
    zip.write_all(&json).map_err(|e| werr(&e))?;

    zip.start_file(
        DB_ENTRY,
        deflate.large_file(manifest.db_size >= u64::from(u32::MAX)),
    )
    .map_err(|e| werr(&e))?;
    let mut db = File::open(tmp_db).map_err(|e| werr(&e))?;
    io::copy(&mut db, &mut zip).map_err(|e| werr(&e))?;

    for (name, path) in to_pack {
        zip.start_file(format!("{IMAGES_PREFIX}{name}"), stored)
            .map_err(|e| werr(&e))?;
        let mut f = File::open(path).map_err(|e| werr(&e))?;
        io::copy(&mut f, &mut zip).map_err(|e| werr(&e))?;
    }

    let out = zip.finish().map_err(|e| werr(&e))?;
    let file = out.into_inner().map_err(|e| werr(&e.into_error()))?;
    file.sync_all().map_err(|e| werr(&e))?;
    Ok(())
}

fn open_zip(path: &Path) -> Result<ZipArchive<BufReader<File>>, CoreError> {
    let file = File::open(path).map_err(|e| io_err("không mở được bản sao lưu", e))?;
    ZipArchive::new(BufReader::new(file)).map_err(unreadable)
}

fn manifest_from<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Manifest, CoreError> {
    let entry = zip.by_name(MANIFEST_ENTRY).map_err(unreadable)?;
    let mut json = Vec::new();
    entry
        .take(MAX_MANIFEST_BYTES)
        .read_to_end(&mut json)
        .map_err(unreadable)?;
    let manifest: Manifest = serde_json::from_slice(&json).map_err(unreadable)?;
    if manifest.format > MANIFEST_FORMAT {
        return Err(CoreError::validation(
            "file",
            "bản sao lưu được tạo bởi phiên bản mới hơn, hãy cập nhật ứng dụng",
        ));
    }
    Ok(manifest)
}

fn verify_db_entry(path: &Path, manifest: &Manifest) -> Result<(), CoreError> {
    let mut zip = open_zip(path)?;
    let entry = zip.by_name(DB_ENTRY).map_err(|_| corrupted())?;
    let (sha, size) = hash_copy(entry, None).map_err(|_| corrupted())?;
    if sha != manifest.db_sha256 || size != manifest.db_size {
        return Err(corrupted());
    }
    Ok(())
}

/// Đọc `manifest.json` của gói. Không phải zip / thiếu / hỏng → lỗi field `file`.
pub fn read_manifest(path: &Path) -> Result<Manifest, CoreError> {
    manifest_from(&mut open_zip(path)?)
}

fn mtime_utc(meta: &fs::Metadata) -> String {
    meta.modified()
        .ok()
        .map(|t| DateTime::<Utc>::from(t).to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}

/// Các gói `*.posbak` trong `dir` (bỏ file tạm), mới nhất trước (theo `created_at` của
/// manifest; gói đọc không được theo giờ sửa file). Thư mục chưa có → danh sách rỗng.
pub fn list_backups(dir: &Path) -> Result<Vec<BackupInfo>, CoreError> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out: Vec<(String, BackupInfo)> = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| io_err("không đọc được thư mục sao lưu", e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("không đọc được thư mục sao lưu", e))?;
        let Some(file_name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if file_name.starts_with('.') || !file_name.ends_with(&format!(".{EXTENSION}")) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let manifest = read_manifest(&path).map_err(|e| e.message());
        let key = match &manifest {
            Ok(m) => m.created_at.clone(),
            Err(_) => mtime_utc(&meta),
        };
        out.push((
            key,
            BackupInfo {
                file_name,
                path,
                size_bytes: meta.len(),
                manifest,
            },
        ));
    }
    out.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.file_name.cmp(&a.1.file_name))
    });
    Ok(out.into_iter().map(|(_, i)| i).collect())
}

/// Giải nén `pos.db` của gói ra `dest` (ghi đè) và kiểm: kích thước + SHA-256 khớp manifest,
/// `quick_check` = ok, `user_version` khớp. Sai → xoá `dest`, lỗi field `file` "bản sao lưu bị
/// hỏng".
pub fn extract_db(archive: &Path, dest: &Path) -> Result<Manifest, CoreError> {
    let mut zip = open_zip(archive)?;
    let manifest = manifest_from(&mut zip)?;
    let res = (|| -> Result<(), CoreError> {
        let entry = zip.by_name(DB_ENTRY).map_err(|_| corrupted())?;
        let mut out = File::create(dest).map_err(|e| io_err("không ghi được CSDL tạm", e))?;
        let (sha, size) = hash_copy(entry, Some(&mut out)).map_err(|_| corrupted())?;
        out.sync_all()
            .map_err(|e| io_err("không ghi được CSDL tạm", e))?;
        drop(out);
        if sha != manifest.db_sha256 || size != manifest.db_size {
            return Err(corrupted());
        }
        let conn = Connection::open_with_flags(
            dest,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| corrupted())?;
        if !quick_check_ok(&conn).unwrap_or(false) {
            return Err(corrupted());
        }
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|_| corrupted())?;
        if version != manifest.schema_version {
            return Err(corrupted());
        }
        Ok(())
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(dest);
        return Err(e);
    }
    Ok(manifest)
}

/// Lấy ảnh của gói về `images_dir`: từ chính gói (`images/`), thiếu thì từ kho ảnh chung
/// `<thư mục của gói>/images/`. Ảnh đã có ở `images_dir` thì bỏ qua (id ảnh không đổi nội dung).
pub fn restore_images(archive: &Path, images_dir: &Path) -> Result<ImagesReport, CoreError> {
    let mut zip = open_zip(archive)?;
    let manifest = manifest_from(&mut zip)?;
    fs::create_dir_all(images_dir).map_err(|e| io_err("không tạo được thư mục ảnh", e))?;
    let pool = archive
        .parent()
        .map(|p| p.join(POOL_DIR))
        .unwrap_or_else(|| PathBuf::from(POOL_DIR));
    let mut report = ImagesReport::default();
    for name in &manifest.images {
        if !safe_name(name) {
            report.missing.push(name.clone());
            continue;
        }
        let target = images_dir.join(name);
        if target.is_file() {
            continue;
        }
        let from_zip = match zip.by_name(&format!("{IMAGES_PREFIX}{name}")) {
            Ok(entry) => {
                write_atomic_from(entry, &target)?;
                true
            }
            Err(_) => false,
        };
        if from_zip {
            report.copied += 1;
            continue;
        }
        let pooled = pool.join(name);
        if pooled.is_file() {
            copy_atomic(&pooled, &target)?;
            report.copied += 1;
        } else {
            report.missing.push(name.clone());
        }
    }
    Ok(report)
}

/// Giữ `keep_auto` bản tự động (hằng ngày, chốt ca) và `keep_special` bản đặc biệt mới nhất
/// (theo `created_at` của manifest); xoá các bản cũ hơn. Gói đọc không được thì giữ nguyên. Sau
/// đó dọn kho ảnh chung: xoá ảnh không gói nào còn nhắc tới (bỏ qua bước này nếu còn gói đọc
/// không được, vì không biết gói đó cần ảnh nào). Người gọi bảo đảm không có bản nào đang ghi
/// vào `dir` cùng lúc.
pub fn prune(dir: &Path, keep_auto: usize, keep_special: usize) -> Result<PruneReport, CoreError> {
    prune_except(dir, keep_auto, keep_special, &[])
}

/// Như [`prune`], nhưng **không bao giờ** xoá các gói tên `protect` (và ảnh chúng nhắc tới):
/// gói vừa tạo (giờ máy lùi thì `created_at` của nó cũ nhất và sẽ bị xếp xoá trước) và gói đang
/// được khôi phục. Gói được bảo vệ vẫn chiếm chỗ của nó trong `keep_auto` / `keep_special`
/// (thường là bản mới nhất); chỉ khi nó rơi ra ngoài thì số bản giữ tạm nhiều hơn một.
pub fn prune_except(
    dir: &Path,
    keep_auto: usize,
    keep_special: usize,
    protect: &[&str],
) -> Result<PruneReport, CoreError> {
    let all = list_backups(dir)?;
    let mut report = PruneReport::default();
    let (mut auto_seen, mut special_seen) = (0usize, 0usize);
    let mut kept = Vec::new();
    let mut unreadable = false;
    // `list_backups` đã sắp mới nhất trước.
    for info in all {
        let Ok(m) = &info.manifest else {
            unreadable = true;
            continue;
        };
        let within = if m.kind.is_auto() {
            auto_seen += 1;
            auto_seen <= keep_auto
        } else {
            special_seen += 1;
            special_seen <= keep_special
        };
        let keep = within || protect.contains(&info.file_name.as_str());
        if keep {
            kept.push(info);
        } else {
            fs::remove_file(&info.path).map_err(|e| io_err("không xoá được bản cũ", e))?;
            report.removed.push(info.file_name);
        }
    }

    let pool = dir.join(POOL_DIR);
    if unreadable || !pool.is_dir() {
        return Ok(report);
    }
    let referenced: std::collections::HashSet<&str> = kept
        .iter()
        .filter_map(|i| i.manifest.as_ref().ok())
        .flat_map(|m| m.images.iter().map(String::as_str))
        .collect();
    let entries = fs::read_dir(&pool).map_err(|e| io_err("không đọc được kho ảnh", e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err("không đọc được kho ảnh", e))?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if referenced.contains(name.as_str()) {
            continue;
        }
        if entry.metadata().map(|m| m.is_file()).unwrap_or(false)
            && fs::remove_file(entry.path()).is_ok()
        {
            report.images_removed += 1;
        }
    }
    Ok(report)
}

/// Sao lưu trước khi chạy migration (spec 6.1): file `db_path` có và `user_version` nhỏ hơn
/// phiên bản ứng dụng → gói kind `pre_migrate` vào `dest_dir`. Không có file, CSDL trống
/// (`user_version` 0) hoặc đã mới → `None`. Gọi **trước** `Db::open`.
pub fn backup_before_migrate(
    db_path: &Path,
    images_dir: &Path,
    dest_dir: &Path,
    app_version: &str,
) -> Result<Option<BackupInfo>, CoreError> {
    if !db_path.is_file() {
        return Ok(None);
    }
    let version: i64 = {
        let conn = open_read(db_path)?;
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))?
    };
    if version == 0 || version >= supported_schema_version() {
        return Ok(None);
    }
    create_backup(
        BackupSource::File(db_path),
        images_dir,
        dest_dir,
        BackupKind::PreMigrate,
        false,
        app_version,
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_names() {
        assert!(safe_name("0190a-b_thumb.jpg"));
        for bad in ["", ".", "..", "../x.jpg", "a/b.jpg", "a\\b.jpg", "C:x.jpg"] {
            assert!(!safe_name(bad), "{bad}");
        }
    }

    #[test]
    fn name_uses_store_tail_or_zeros() {
        let at = Local::now();
        let n = archive_name(
            Some("0190abcd-1234-7000-8000-00aabbccddee"),
            at,
            BackupKind::Daily,
        );
        assert!(n.starts_with("posbak-bbccddee-"), "{n}");
        assert!(n.ends_with("-daily.posbak"), "{n}");
        let n = archive_name(None, at, BackupKind::PreMigrate);
        assert!(n.starts_with("posbak-00000000-"), "{n}");
        assert!(n.ends_with("-pre_migrate.posbak"), "{n}");
    }
}
