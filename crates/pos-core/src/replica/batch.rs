//! Phía máy chính (chỉ đọc): kế hoạch đồng bộ cho một vị trí của bản sao, đọc lô tới đầu
//! `change_log`, ghi ảnh chụp.
//!
//! Lô luôn đọc **mọi** dòng `change_log` `(last_seq, head]` và **trạng thái hiện tại** của các
//! dòng đó trong **một** giao dịch đọc (V7), nên áp xong một lô thì bản sao bằng đúng một trạng
//! thái đã commit của máy chính (không có lô "nửa giao dịch").

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rusqlite::types::{ToSqlOutput, Value, ValueRef};
use rusqlite::{Connection, OpenFlags, ToSql};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::{self, snapshot_to, synced_tables_with_columns};
use crate::error::CoreError;

/// Tồn quá số dòng `change_log` này thì chụp lại toàn bộ thay vì gửi lô (V7).
pub const MAX_BATCH_ROWS: i64 = 50_000;

/// Số id mỗi câu `SELECT … WHERE id IN (…)`.
const IDS_PER_QUERY: usize = 500;

/// Một giá trị SQLite trong lô (JSON: `null`, số nguyên, số thực, chuỗi, `{"b64": …}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob { b64: String },
}

impl SqlValue {
    fn from_ref(v: ValueRef<'_>) -> SqlValue {
        match v {
            ValueRef::Null => SqlValue::Null,
            ValueRef::Integer(i) => SqlValue::Int(i),
            ValueRef::Real(f) => SqlValue::Real(f),
            ValueRef::Text(t) => SqlValue::Text(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(b) => SqlValue::Blob {
                b64: STANDARD.encode(b),
            },
        }
    }

    /// `true` khi là `NULL`.
    pub fn is_null(&self) -> bool {
        matches!(self, SqlValue::Null)
    }

    /// Chuỗi khi là `Text`.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            SqlValue::Text(s) => Some(s),
            _ => None,
        }
    }
}

impl ToSql for SqlValue {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            SqlValue::Null => ToSqlOutput::Owned(Value::Null),
            SqlValue::Int(i) => ToSqlOutput::Owned(Value::Integer(*i)),
            SqlValue::Real(f) => ToSqlOutput::Owned(Value::Real(*f)),
            SqlValue::Text(s) => ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes())),
            SqlValue::Blob { b64 } => ToSqlOutput::Owned(Value::Blob(
                STANDARD
                    .decode(b64)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
            )),
        })
    }
}

/// Các dòng (trạng thái hiện tại) của một bảng trong lô; `cols` theo `PRAGMA table_info` của
/// máy chính. Bảng có mặt trong lô mà một `id` của `change_log` không có dòng = dòng đã bị xoá
/// hẳn (bản sao xoá theo).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRows {
    pub table: String,
    pub cols: Vec<String>,
    pub rows: Vec<Vec<SqlValue>>,
}

/// Một dòng `change_log`, chép nguyên văn (giữ `seq`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRow {
    pub seq: i64,
    pub table_name: String,
    pub row_id: String,
    pub op: String,
    pub changed_fields_json: Option<String>,
    pub row_version: String,
    pub changed_at: String,
    pub device_id: String,
}

/// Một lô: mọi thay đổi `(from_seq, last_seq]`, `last_seq` = đầu `change_log` lúc đọc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub generation: String,
    pub schema_version: i64,
    pub from_seq: i64,
    pub last_seq: i64,
    pub tables: Vec<TableRows>,
    pub change_log: Vec<ChangeRow>,
    /// `product_images` chưa xoá có trong lô (bản sao xin file ảnh còn thiếu).
    pub image_ids: Vec<String>,
}

/// Vị trí của bản sao gửi lên máy chính.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientPos {
    pub generation: String,
    pub schema_version: i64,
    pub last_seq: i64,
}

/// Việc máy chính phải làm cho một vị trí.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Chụp lại toàn bộ: `no_position`, `generation`, `schema_version`, `ahead`, `backlog`.
    Snapshot {
        reason: &'static str,
    },
    UpToDate {
        head_seq: i64,
    },
    Batch(Batch),
}

/// Thông tin một ảnh chụp đã ghi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    /// `MAX(seq)` `change_log` **của chính bản chụp**.
    pub seq: i64,
    pub generation: String,
    pub schema_version: i64,
    pub size: u64,
    pub sha256: String,
}

/// Mở kết nối **chỉ đọc** riêng tới CSDL máy chính (mỗi lần đọc lô / ảnh chụp của luồng bản
/// sao), không đụng kết nối ghi hay `reader` của server.
pub fn open_source(path: &std::path::Path) -> Result<Connection, CoreError> {
    crate::backup::archive::open_read(path)
}

/// `MAX(seq)` của `change_log` (0 khi rỗng).
pub fn head_seq(conn: &Connection) -> Result<i64, CoreError> {
    Ok(
        conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM change_log", [], |r| {
            r.get(0)
        })?,
    )
}

pub(crate) fn user_version(conn: &Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Kế hoạch cho vị trí `client` với [`MAX_BATCH_ROWS`]. Xem [`plan_with_limit`].
pub fn plan(conn: &Connection, client: Option<&ClientPos>) -> Result<Plan, CoreError> {
    plan_with_limit(conn, client, MAX_BATCH_ROWS)
}

/// Kế hoạch cho vị trí `client`, trong **một** giao dịch đọc: không có vị trí / khác thế hệ /
/// khác `schema_version` / `last_seq` vượt đầu / tồn quá `max_rows` dòng → [`Plan::Snapshot`];
/// bằng đầu → [`Plan::UpToDate`]; còn lại một lô tới đầu.
pub fn plan_with_limit(
    conn: &Connection,
    client: Option<&ClientPos>,
    max_rows: i64,
) -> Result<Plan, CoreError> {
    // Giao dịch đọc: đầu `change_log` và trạng thái các dòng cùng một thời điểm (WAL).
    let _tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    let generation = db::generation(conn)?;
    let schema_version = user_version(conn)?;
    let head = head_seq(conn)?;
    let Some(c) = client else {
        return Ok(Plan::Snapshot {
            reason: "no_position",
        });
    };
    if c.generation != generation {
        return Ok(Plan::Snapshot {
            reason: "generation",
        });
    }
    if c.schema_version != schema_version {
        return Ok(Plan::Snapshot {
            reason: "schema_version",
        });
    }
    if c.last_seq > head {
        return Ok(Plan::Snapshot { reason: "ahead" });
    }
    if head - c.last_seq > max_rows.max(0) {
        return Ok(Plan::Snapshot { reason: "backlog" });
    }
    if c.last_seq == head {
        return Ok(Plan::UpToDate { head_seq: head });
    }

    let change_log: Vec<ChangeRow> = {
        let mut stmt = conn.prepare(
            "SELECT seq, table_name, row_id, op, changed_fields_json, row_version, changed_at, \
             device_id FROM change_log WHERE seq > ?1 AND seq <= ?2 ORDER BY seq",
        )?;
        stmt.query_map([c.last_seq, head], |r| {
            Ok(ChangeRow {
                seq: r.get(0)?,
                table_name: r.get(1)?,
                row_id: r.get(2)?,
                op: r.get(3)?,
                changed_fields_json: r.get(4)?,
                row_version: r.get(5)?,
                changed_at: r.get(6)?,
                device_id: r.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?
    };
    let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for row in &change_log {
        wanted
            .entry(row.table_name.as_str())
            .or_default()
            .insert(row.row_id.as_str());
    }
    // Tên bảng / cột ghép vào SQL chỉ lấy từ `sqlite_master` / `PRAGMA table_info` của chính
    // CSDL này; bảng lạ trong `change_log` bị bỏ qua (không có trong lô).
    let synced: BTreeMap<String, Vec<String>> =
        synced_tables_with_columns(conn)?.into_iter().collect();
    let mut tables = Vec::new();
    let mut image_ids = Vec::new();
    for (table, ids) in wanted {
        let Some(cols) = synced.get(table) else {
            continue;
        };
        let rows = read_rows(conn, table, cols, ids.into_iter())?;
        if table == "product_images"
            && let (Some(id_col), Some(del_col)) = (
                cols.iter().position(|c| c == "id"),
                cols.iter().position(|c| c == "deleted_at"),
            )
        {
            for r in &rows {
                if r[del_col].is_null()
                    && let Some(id) = r[id_col].as_text()
                {
                    image_ids.push(id.to_string());
                }
            }
        }
        tables.push(TableRows {
            table: table.to_string(),
            cols: cols.clone(),
            rows,
        });
    }
    Ok(Plan::Batch(Batch {
        generation,
        schema_version,
        from_seq: c.last_seq,
        last_seq: head,
        tables,
        change_log,
        image_ids,
    }))
}

fn read_rows<'a>(
    conn: &Connection,
    table: &str,
    cols: &[String],
    ids: impl Iterator<Item = &'a str>,
) -> Result<Vec<Vec<SqlValue>>, CoreError> {
    let ids: Vec<&str> = ids.collect();
    let list = cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(IDS_PER_QUERY) {
        let marks = vec!["?"; chunk.len()].join(", ");
        let mut stmt = conn.prepare(&format!(
            "SELECT {list} FROM \"{table}\" WHERE id IN ({marks}) ORDER BY id"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = rows.next()? {
            let mut values = Vec::with_capacity(cols.len());
            for i in 0..cols.len() {
                values.push(SqlValue::from_ref(row.get_ref(i)?));
            }
            out.push(values);
        }
    }
    Ok(out)
}

/// SHA-256 (hex) và kích thước của file.
pub(crate) fn sha256_file(path: &Path) -> Result<(String, u64), CoreError> {
    let mut f = File::open(path)
        .map_err(|e| CoreError::Database(format!("không mở được {}: {e}", path.display())))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| CoreError::Database(format!("lỗi đọc {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    let hex = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((hex, total))
}

/// Chụp CSDL ở `conn_path` (kết nối **chỉ đọc mới**, không dùng khoá của `Db`) sang file mới
/// `dest` bằng online backup API ([`snapshot_to`]); thông tin đọc từ **chính bản chụp**.
pub fn write_snapshot(conn_path: &Path, dest: &Path) -> Result<SnapshotInfo, CoreError> {
    let src = crate::backup::archive::open_read(conn_path)?;
    snapshot_to(&src, dest)?;
    drop(src);
    let (seq, generation, schema_version) = {
        let d = Connection::open_with_flags(
            dest,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        (head_seq(&d)?, db::generation(&d)?, user_version(&d)?)
    };
    let (sha256, size) = sha256_file(dest)?;
    Ok(SnapshotInfo {
        seq,
        generation,
        schema_version,
        size,
        sha256,
    })
}
