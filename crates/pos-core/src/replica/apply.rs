//! Phía máy dự phòng: [`ReplicaDb`] — bản sao **không ghi trực tiếp** (V8).
//!
//! Lúc cài ảnh chụp: bỏ trigger `change_log` (`*_cl_ins` / `*_cl_upd`) và chỉ mục UNIQUE phụ
//! (lưu định nghĩa vào `replica_state.unique_indexes_json`, tạo lại khi nâng), vì áp "trạng thái
//! hiện tại theo từng dòng" có thể tạm trùng (đổi chéo mã vạch); `foreign_keys = OFF`. Áp lô:
//! upsert từng dòng theo cột giao giữa lô và `PRAGMA table_info` của **chính** bản sao, chép
//! nguyên `change_log` (cùng `seq`), một giao dịch.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::REPLICA_DB_FILE;
use super::batch::{Batch, ClientPos, head_seq, sha256_file, user_version};
use crate::backup::archive::quick_check_ok;
use crate::catalog::images::{ImageSize, image_path};
use crate::db::{self, supported_schema_version, synced_tables_with_columns};
use crate::error::CoreError;

/// Vị trí và nguồn của bản sao.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaState {
    /// Thế hệ CSDL của máy chính mà bản sao theo.
    pub generation: String,
    pub schema_version: i64,
    pub store_id: Option<String>,
    /// `seq` `change_log` đã áp.
    pub last_seq: i64,
    /// UTC, ISO 8601 mili-giây.
    pub applied_at: String,
    pub source_url: Option<String>,
}

/// Bản sao của CSDL máy chính trong thư mục máy dự phòng (`<dir>/pos.db`).
pub struct ReplicaDb {
    conn: Connection,
    path: PathBuf,
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn need_resnapshot() -> CoreError {
    CoreError::validation("seq", "cần chụp lại: lô không nối tiếp bản sao")
}

fn io_err(what: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError::Database(format!("{what}: {e}"))
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

const DB_SUFFIXES: [&str; 3] = ["", "-wal", "-shm"];

/// Id ảnh dùng được làm tên file (UUID: chữ, số, `-`; 1–64 ký tự).
pub fn is_safe_image_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn remove_db_files(p: &Path) {
    for s in DB_SUFFIXES {
        let f = with_suffix(p, s);
        if f.exists() {
            let _ = fs::remove_file(f);
        }
    }
}

/// Bỏ mọi trigger `change_log` (`*_cl_ins` / `*_cl_upd`): bản sao không tự ghi `change_log`.
fn drop_change_log_triggers(conn: &Connection) -> Result<(), CoreError> {
    let triggers: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'trigger' \
             AND (name LIKE '%\\_cl\\_ins' ESCAPE '\\' OR name LIKE '%\\_cl\\_upd' ESCAPE '\\') \
             ORDER BY name",
        )?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    for t in &triggers {
        conn.execute_batch(&format!("DROP TRIGGER \"{}\"", t.replace('"', "\"\"")))?;
    }
    Ok(())
}

/// Chuẩn bị file ảnh chụp thành bản sao (V8), trên chính file `incoming`.
fn prepare_incoming(incoming: &Path, source_url: &str) -> Result<(), CoreError> {
    let mut conn = Connection::open(incoming)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    if !quick_check_ok(&conn)? {
        return Err(CoreError::validation(
            "snapshot",
            "ảnh chụp không qua quick_check",
        ));
    }
    let found = user_version(&conn)?;
    let supported = supported_schema_version();
    if found != supported {
        return Err(CoreError::validation(
            "schema_version",
            &format!("ảnh chụp ở phiên bản CSDL {found}, ứng dụng dùng {supported}"),
        ));
    }
    let generation = db::generation(&conn)?;
    let last_seq = head_seq(&conn)?;
    let tx = conn.transaction()?;
    drop_change_log_triggers(&tx)?;
    let uniques: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT name, sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL \
             AND upper(substr(ltrim(sql), 1, 19)) = 'CREATE UNIQUE INDEX' ORDER BY name",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    for (name, _) in &uniques {
        tx.execute_batch(&format!("DROP INDEX \"{}\"", name.replace('"', "\"\"")))?;
    }
    let saved = json!(
        uniques
            .iter()
            .map(|(name, sql)| json!({ "name": name, "sql": sql }))
            .collect::<Vec<_>>()
    )
    .to_string();
    tx.execute("DELETE FROM replica_state", [])?;
    tx.execute(
        "INSERT INTO replica_state(id, source_generation, last_seq, consistent, applied_at, \
         source_url, unique_indexes_json) VALUES (1, ?1, ?2, 1, ?3, ?4, ?5)",
        params![generation, last_seq, now(), source_url, saved],
    )?;
    tx.commit()?;
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
    conn.close().map_err(|(_, e)| CoreError::from(e))?;
    Ok(())
}

/// Thay `<dir>/pos.db` bằng `incoming`: bản cũ (kèm `-wal` / `-shm`) dời sang `pos.db.old`,
/// đổi tên lỗi thì đưa bản cũ về.
fn swap_in(dir: &Path, incoming: &Path) -> Result<(), CoreError> {
    let target = dir.join(REPLICA_DB_FILE);
    let old = dir.join(format!("{REPLICA_DB_FILE}.old"));
    remove_db_files(&old);
    let mut moved = Vec::new();
    for s in DB_SUFFIXES {
        let from = with_suffix(&target, s);
        if from.exists() {
            let to = with_suffix(&old, s);
            if let Err(e) = fs::rename(&from, &to) {
                for (from, to) in moved.into_iter().rev() {
                    let _ = fs::rename(to, from);
                }
                return Err(io_err("không dời được bản sao cũ", e));
            }
            moved.push((from, to));
        }
    }
    if let Err(e) = fs::rename(incoming, &target) {
        for (from, to) in moved.into_iter().rev() {
            let _ = fs::rename(to, from);
        }
        return Err(io_err("không đặt được bản sao mới", e));
    }
    remove_db_files(&old);
    Ok(())
}

impl ReplicaDb {
    /// Cài ảnh chụp `incoming` thành bản sao ở `<dir>/pos.db`: SHA-256 khớp `expect_sha256`
    /// (không → field `snapshot`), `quick_check`, `user_version` bằng của ứng dụng (không →
    /// field `schema_version`), chuẩn bị bản sao (V8), WAL; bản cũ chỉ bị thay khi mọi bước đạt.
    /// Lỗi thì xoá `incoming`. Không được có [`ReplicaDb`] nào đang mở trên `dir`.
    pub fn install_snapshot(
        dir: &Path,
        incoming: &Path,
        expect_sha256: &str,
        source_url: &str,
    ) -> Result<ReplicaDb, CoreError> {
        let res = (|| {
            fs::create_dir_all(dir).map_err(|e| io_err("không tạo được thư mục bản sao", e))?;
            let (sha, _) = sha256_file(incoming)?;
            if !sha.eq_ignore_ascii_case(expect_sha256.trim()) {
                return Err(CoreError::validation(
                    "snapshot",
                    "ảnh chụp bị hỏng (SHA-256 không khớp)",
                ));
            }
            prepare_incoming(incoming, source_url)?;
            swap_in(dir, incoming)
        })();
        if let Err(e) = res {
            remove_db_files(incoming);
            return Err(e);
        }
        ReplicaDb::open(dir)?
            .ok_or_else(|| CoreError::Database("bản sao vừa cài không mở được".into()))
    }

    /// Mở bản sao ở `<dir>/pos.db` (`foreign_keys = OFF`, WAL, `synchronous = FULL`); chưa có
    /// file → `None`; file không phải bản sao (thiếu `replica_state`) → field `replica`.
    pub fn open(dir: &Path) -> Result<Option<ReplicaDb>, CoreError> {
        let path = dir.join(REPLICA_DB_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let conn = Connection::open(&path)?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
        let has_state: Option<i64> = conn
            .query_row("SELECT id FROM replica_state WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()
            .unwrap_or(None);
        if has_state.is_none() {
            return Err(CoreError::validation(
                "replica",
                "CSDL trong thư mục máy dự phòng không phải bản sao",
            ));
        }
        // Nâng dở dang (trigger đã sinh lại mà giao dịch nâng chưa xong): bỏ lại trigger để áp
        // lô không tự ghi `change_log`.
        drop_change_log_triggers(&conn)?;
        Ok(Some(ReplicaDb { conn, path }))
    }

    /// Kết nối của bản sao (đọc: xác thực chủ khi nâng, so digest trong test). Không ghi qua đây.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Đường dẫn file bản sao.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Đóng kết nối (nhả file để cài ảnh chụp mới / nâng).
    pub fn close(self) -> Result<(), CoreError> {
        self.conn.close().map_err(|(_, e)| CoreError::from(e))
    }

    pub fn state(&self) -> Result<ReplicaState, CoreError> {
        let (generation, last_seq, applied_at, source_url): (String, i64, String, Option<String>) =
            self.conn.query_row(
                "SELECT source_generation, last_seq, applied_at, source_url FROM replica_state \
                 WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let store_id = crate::store::read_setting_conn(&self.conn, "store_id")
            .and_then(|v| v.as_str().map(str::to_string));
        Ok(ReplicaState {
            generation,
            schema_version: user_version(&self.conn)?,
            store_id,
            last_seq,
            applied_at,
            source_url,
        })
    }

    /// Vị trí gửi máy chính (`hello`).
    pub fn position(&self) -> Result<ClientPos, CoreError> {
        let s = self.state()?;
        Ok(ClientPos {
            generation: s.generation,
            schema_version: s.schema_version,
            last_seq: s.last_seq,
        })
    }

    /// Áp một lô trong **một** giao dịch. Khác thế hệ / `schema_version`, hoặc lô không phủ vị
    /// trí hiện tại (`from_seq > last_seq` — hở; `b.last_seq < last_seq` — lùi) → field `seq`
    /// "cần chụp lại". Áp lại lô đã áp (hoặc lô bắt đầu sớm hơn vị trí) không đổi gì: mỗi dòng là
    /// trạng thái hiện tại lúc `b.last_seq`, `change_log` chép bằng `INSERT OR IGNORE`.
    /// Bảng lạ (không phải bảng đồng bộ của chính bản sao) → field `table`.
    pub fn apply(&mut self, b: &Batch) -> Result<(), CoreError> {
        let st = self.state()?;
        if b.generation != st.generation
            || b.schema_version != st.schema_version
            || b.from_seq > st.last_seq
            || b.last_seq < st.last_seq
        {
            return Err(need_resnapshot());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let synced: BTreeMap<String, Vec<String>> =
            synced_tables_with_columns(&tx)?.into_iter().collect();
        for t in &b.tables {
            let Some(cols) = synced.get(&t.table) else {
                return Err(CoreError::validation(
                    "table",
                    &format!("bảng lạ trong lô: {}", t.table),
                ));
            };
            // Cột giao: tên lấy từ bản sao, vị trí lấy từ lô.
            let picked: Vec<(usize, &String)> = t
                .cols
                .iter()
                .enumerate()
                .filter_map(|(i, c)| cols.iter().find(|own| *own == c).map(|own| (i, own)))
                .collect();
            let Some(id_pos) = picked
                .iter()
                .find(|(_, c)| c.as_str() == "id")
                .map(|(i, _)| *i)
            else {
                return Err(CoreError::validation(
                    "table",
                    &format!("lô thiếu cột id của bảng {}", t.table),
                ));
            };
            let names = picked
                .iter()
                .map(|(_, c)| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let marks = (1..=picked.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let sets = picked
                .iter()
                .filter(|(_, c)| c.as_str() != "id")
                .map(|(_, c)| format!("\"{c}\" = excluded.\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let on_conflict = if sets.is_empty() {
                "DO NOTHING".to_string()
            } else {
                format!("DO UPDATE SET {sets}")
            };
            let mut upsert = tx.prepare(&format!(
                "INSERT INTO \"{}\" ({names}) VALUES ({marks}) ON CONFLICT(id) {on_conflict}",
                t.table
            ))?;
            let mut present = HashSet::new();
            for row in &t.rows {
                if row.len() != t.cols.len() {
                    return Err(CoreError::validation(
                        "rows",
                        &format!("dòng của bảng {} sai số cột", t.table),
                    ));
                }
                if let Some(id) = row[id_pos].as_text() {
                    present.insert(id.to_string());
                }
                upsert.execute(rusqlite::params_from_iter(
                    picked.iter().map(|(i, _)| &row[*i]),
                ))?;
            }
            // Có thay đổi mà không còn dòng ở máy chính: dòng đã bị xoá hẳn.
            let mut delete = tx.prepare(&format!("DELETE FROM \"{}\" WHERE id = ?1", t.table))?;
            for cl in b.change_log.iter().filter(|c| c.table_name == t.table) {
                if !present.contains(&cl.row_id) {
                    delete.execute([&cl.row_id])?;
                }
            }
        }
        {
            let mut ins = tx.prepare(
                "INSERT OR IGNORE INTO change_log(seq, table_name, row_id, op, \
                 changed_fields_json, row_version, changed_at, device_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for c in &b.change_log {
                ins.execute(params![
                    c.seq,
                    c.table_name,
                    c.row_id,
                    c.op,
                    c.changed_fields_json,
                    c.row_version,
                    c.changed_at,
                    c.device_id
                ])?;
            }
        }
        tx.execute(
            "UPDATE replica_state SET last_seq = ?1, applied_at = ?2 WHERE id = 1",
            params![b.last_seq, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Id mọi ảnh hàng chưa xoá của bản sao (sau khi cài ảnh chụp: xin file còn thiếu).
    pub fn live_image_ids(&self) -> Result<Vec<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM product_images WHERE deleted_at IS NULL ORDER BY id")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Id ảnh (trong `ids`) còn thiếu file `<id>.jpg` hoặc `<id>_thumb.jpg` trong `images_dir`.
    /// Id không phải tên file an toàn (chữ, số, `-`) bị bỏ qua.
    pub fn missing_images(&self, images_dir: &Path, ids: &[String]) -> Vec<String> {
        ids.iter()
            .filter(|id| is_safe_image_id(id))
            .filter(|id| {
                !image_path(images_dir, id, ImageSize::Full).is_file()
                    || !image_path(images_dir, id, ImageSize::Thumb).is_file()
            })
            .cloned()
            .collect()
    }
}
