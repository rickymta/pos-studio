//! Kết nối SQLite, migration, trigger `change_log` và giao dịch ghi.

use std::cell::RefCell;
use std::path::Path;

use chrono::{SecondsFormat, Utc};
/// Kết nối SQLite mà hàm báo cáo nhận (`ReadDb::conn`, `Db::conn`); xuất lại để crate gọi không cần
/// phụ thuộc `rusqlite`.
pub use rusqlite::Connection;
use rusqlite::{OpenFlags, OptionalExtension, Transaction, TransactionBehavior};

use crate::auth::Actor;
use crate::error::CoreError;
use crate::events::{self, DomainEvent, MAX_EVENT_IDS};
use crate::hlc::Hlc;

/// Danh sách migration, đánh số liên tục từ 1; số hiện tại nằm ở `PRAGMA user_version`.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_product_search.sql")),
    (3, include_str!("../migrations/0003_inventory.sql")),
    (4, include_str!("../migrations/0004_sales.sql")),
    (5, include_str!("../migrations/0005_devices.sql")),
    (6, include_str!("../migrations/0006_applied_requests.sql")),
    (7, include_str!("../migrations/0007_reports.sql")),
    (8, include_str!("../migrations/0008_safety.sql")),
];

/// Khoá `settings` lưu `store_id` (giá trị là chuỗi JSON).
const STORE_ID_KEY: &str = "store_id";

/// Hộp thư sự kiện giữ tối đa từng này phần tử khi không ai lấy (vd. `pos-server --seed-demo`);
/// quá thì xoá và đặt cờ `overflowed` (hub đổi thành `resync`).
const MAX_OUTBOX: usize = 1_000;

pub struct Db {
    conn: Connection,
    hlc: Hlc,
    wall_override: Option<i64>,
    store_id: Option<String>,
    closed: bool,
    /// `seq` `change_log` lớn nhất đã dịch ra sự kiện.
    seen_seq: i64,
    /// Sự kiện của các lần ghi đã commit, chờ tầng API lấy ([`Db::take_events`]).
    outbox: Vec<DomainEvent>,
    /// Đã mất sự kiện (hộp thư tràn hoặc đọc `change_log` lỗi): client phải làm mới toàn bộ.
    overflowed: bool,
    event_id_limit: usize,
}

/// Dấu thời gian cho một dòng ghi: `now` (UTC, mili-giây), `row_version` (HLC), `device_id`.
#[derive(Debug, Clone)]
pub struct Stamp {
    pub now: String,
    pub row_version: String,
    pub device_id: String,
}

/// Ngữ cảnh của một giao dịch ghi.
pub struct WriteCtx<'a> {
    pub tx: &'a Transaction<'a>,
    pub actor: &'a Actor,
    pub store_id: String,
    hlc: RefCell<&'a mut Hlc>,
    wall_override: Option<i64>,
}

impl WriteCtx<'_> {
    /// Mỗi lần gọi, HLC tăng nên `row_version` luôn tăng dần.
    pub fn stamp(&self) -> Stamp {
        let t = Utc::now();
        let row_version = self
            .hlc
            .borrow_mut()
            .tick(self.wall_override.unwrap_or_else(|| t.timestamp_millis()));
        Stamp {
            now: t.to_rfc3339_opts(SecondsFormat::Millis, true),
            row_version,
            device_id: self.actor.device_id.clone(),
        }
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Db, CoreError> {
        let conn = Connection::open(path)?;
        Db::init(conn, true, None)
    }

    pub fn open_in_memory() -> Result<Db, CoreError> {
        Db::init(Connection::open_in_memory()?, false, None)
    }

    /// Mở file CSDL nhưng chỉ chạy migration tới `max_version` (để test migration sau đó).
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn open_at_version_for_test(path: &Path, max_version: i64) -> Result<Db, CoreError> {
        let conn = Connection::open(path)?;
        Db::init(conn, true, Some(max_version))
    }

    fn init(mut conn: Connection, on_disk: bool, upto: Option<i64>) -> Result<Db, CoreError> {
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        if on_disk {
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
        }
        migrate(&mut conn, upto)?;
        regenerate_change_log_triggers(&conn)?;
        let mut hlc = Hlc::new("local");
        let max_version: Option<String> =
            conn.query_row("SELECT MAX(row_version) FROM change_log", [], |r| r.get(0))?;
        if let Some(v) = max_version {
            hlc.observe(&v);
        }
        let store_id = read_store_id(&conn)?;
        let seen_seq = max_change_seq(&conn)?;
        Ok(Db {
            conn,
            hlc,
            wall_override: None,
            store_id,
            closed: false,
            seen_seq,
            outbox: Vec::new(),
            overflowed: false,
            event_id_limit: MAX_EVENT_IDS,
        })
    }

    /// Đóng kết nối file (nhả `pos.db`, `-wal`, `-shm`) để tắt server không giữ file.
    /// Kết nối được thay bằng một CSDL bộ nhớ **trống** (không migration), nên mọi lệnh sau
    /// đó đều lỗi; tầng gọi phải kiểm [`Db::is_closed`] trước. Gọi lần hai không làm gì.
    /// SQLite báo bận khi đóng thì trả lỗi và giữ nguyên kết nối cũ.
    pub fn close(&mut self) -> Result<(), CoreError> {
        if self.closed {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.conn, Connection::open_in_memory()?);
        if let Err((conn, e)) = old.close() {
            self.conn = conn;
            return Err(e.into());
        }
        self.closed = true;
        Ok(())
    }

    /// `true` sau khi [`Db::close`] thành công.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Ép đồng hồ treo tường (mili-giây) dùng cho HLC; `None` = dùng giờ thật. Chỉ để test.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn set_wall_clock_for_test(&mut self, ms: Option<i64>) {
        self.wall_override = ms;
    }

    pub fn schema_version(&self) -> i64 {
        self.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// Lấy (và xoá) các sự kiện miền của những lần ghi đã commit, theo thứ tự ghi.
    pub fn take_events(&mut self) -> Vec<DomainEvent> {
        std::mem::take(&mut self.outbox)
    }

    /// `seq` `change_log` lớn nhất đã dịch ra sự kiện (gửi trong tin `ready` của WebSocket).
    pub fn last_event_seq(&self) -> i64 {
        self.seen_seq
    }

    /// Coi mọi dòng `change_log` hiện có là đã dịch ra sự kiện (bỏ qua, không đưa vào hộp thư).
    /// Dùng sau khi sửa thẳng qua [`Db::conn`] ngoài [`Db::write`] (lùi giờ dữ liệu mẫu), để lần
    /// ghi sau không gán các dòng đó cho actor của nó.
    pub(crate) fn skip_pending_events(&mut self) {
        if let Ok(max) = max_change_seq(&self.conn) {
            self.seen_seq = max;
        }
    }

    /// `true` (rồi xoá cờ) khi đã mất sự kiện kể từ lần gọi trước: hộp thư tràn hoặc đọc
    /// `change_log` lỗi. Tầng API đổi thành sự kiện `resync`.
    pub fn take_overflowed(&mut self) -> bool {
        std::mem::replace(&mut self.overflowed, false)
    }

    /// Đổi số id tối đa mỗi sự kiện (mặc định [`MAX_EVENT_IDS`]). Chỉ để test.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn set_event_id_limit_for_test(&mut self, limit: usize) {
        self.event_id_limit = limit;
    }

    /// Đọc các dòng `change_log` mới sau một lần ghi đã commit và dịch ra sự kiện. Lỗi ở đây
    /// không làm hỏng lần ghi (đã commit): ghi log và đặt cờ `overflowed`.
    fn collect_events(&mut self, origin_device_id: &str) {
        let described = events::read_since(&self.conn, self.seen_seq).and_then(|rows| {
            let max = rows.last().map(|r| r.seq);
            let evs = events::describe(&self.conn, &rows, origin_device_id, self.event_id_limit)?;
            Ok((evs, max))
        });
        match described {
            Ok((evs, max)) => {
                if let Some(max) = max {
                    self.seen_seq = max;
                }
                self.outbox.extend(evs);
                if self.outbox.len() > MAX_OUTBOX {
                    self.outbox.clear();
                    self.overflowed = true;
                }
            }
            Err(e) => {
                eprintln!("[pos-core] không dịch được change_log thành sự kiện: {e}");
                self.overflowed = true;
                // Bỏ qua các dòng không đọc được, để lần ghi sau không gán chúng cho actor khác.
                if let Ok(max) = max_change_seq(&self.conn) {
                    self.seen_seq = max;
                }
            }
        }
    }

    /// `store_id` đã lưu trong `settings` (khoá `store_id`); `None` nếu chưa setup.
    pub fn store_id(&self) -> Option<String> {
        self.store_id.clone()
    }

    /// Chạy `f` trong một transaction `IMMEDIATE`; lỗi thì rollback.
    /// Chưa setup (chưa có `store_id`) thì trả `SETUP_REQUIRED`.
    pub fn write<T>(
        &mut self,
        actor: &Actor,
        f: impl FnOnce(&WriteCtx) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let store_id = self.store_id.clone().ok_or(CoreError::SetupRequired)?;
        self.run(store_id, actor, f)
    }

    /// Như [`Db::write`] nhưng với `store_id` truyền vào, dùng cho setup và test.
    /// Sau khi commit, `store_id` được đọc lại từ `settings` (closure của setup là nơi ghi
    /// dòng `settings` khoá `store_id`).
    #[doc(hidden)]
    pub fn write_setup<T>(
        &mut self,
        store_id: &str,
        actor: &Actor,
        f: impl FnOnce(&WriteCtx) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let out = self.run(store_id.to_string(), actor, f)?;
        self.store_id = read_store_id(&self.conn)?;
        Ok(out)
    }

    fn run<T>(
        &mut self,
        store_id: String,
        actor: &Actor,
        f: impl FnOnce(&WriteCtx) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        self.hlc.set_node(&actor.device_id);
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = {
            let ctx = WriteCtx {
                tx: &tx,
                actor,
                store_id,
                hlc: RefCell::new(&mut self.hlc),
                wall_override: self.wall_override,
            };
            f(&ctx)
        };
        match result {
            Ok(v) => {
                tx.commit()?;
                self.collect_events(&actor.device_id);
                Ok(v)
            }
            Err(e) => {
                // Drop của Transaction tự rollback; lỗi rollback không che lỗi gốc.
                let _ = tx.rollback();
                Err(e)
            }
        }
    }
}

/// Số migration cao nhất ứng dụng hiểu (`PRAGMA user_version` của CSDL đã nâng cấp đủ).
pub fn supported_schema_version() -> i64 {
    MIGRATIONS.iter().map(|(v, _)| *v).max().unwrap_or(0)
}

/// Kết nối SQLite **chỉ đọc** thứ hai tới cùng file CSDL (T10): báo cáo nặng chạy ở đây, không
/// giữ khoá của [`Db`] nên quầy vẫn bán được (WAL cho đọc song song với ghi). Mở **sau** khi
/// [`Db::open`] đã chạy migration; CSDL chưa nâng cấp đủ (hoặc mới hơn ứng dụng) thì lỗi.
pub struct ReadDb {
    conn: Connection,
    closed: bool,
}

impl ReadDb {
    /// Mở `path` với `SQLITE_OPEN_READ_ONLY`, `PRAGMA query_only = ON`, `busy_timeout` 5000;
    /// `schema_version` phải đúng bằng của ứng dụng (lớn hơn → `SCHEMA_TOO_NEW`, nhỏ hơn → lỗi
    /// CSDL).
    pub fn open(path: &Path) -> Result<ReadDb, CoreError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "query_only", "ON")?;
        let found: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let supported = supported_schema_version();
        if found > supported {
            return Err(CoreError::SchemaTooNew { found, supported });
        }
        if found < supported {
            return Err(CoreError::Database(format!(
                "CSDL ở phiên bản {found}, chưa nâng cấp lên {supported}"
            )));
        }
        Ok(ReadDb {
            conn,
            closed: false,
        })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Đóng kết nối file (như [`Db::close`]): kết nối được thay bằng CSDL bộ nhớ trống, nên
    /// tầng gọi phải kiểm [`ReadDb::is_closed`] trước. Gọi lần hai không làm gì.
    pub fn close(&mut self) -> Result<(), CoreError> {
        if self.closed {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.conn, Connection::open_in_memory()?);
        if let Err((conn, e)) = old.close() {
            self.conn = conn;
            return Err(e.into());
        }
        self.closed = true;
        Ok(())
    }

    /// `true` sau khi [`ReadDb::close`] thành công.
    pub fn is_closed(&self) -> bool {
        self.closed
    }
}

/// Tăng số trong `doc_sequences` và trả mã dạng `{prefix}{n:06}` (ví dụ `SP000001`).
pub fn next_code(ctx: &WriteCtx, prefix: &str) -> Result<String, CoreError> {
    let next: i64 = ctx.tx.query_row(
        "INSERT INTO doc_sequences(prefix, next_value) VALUES (?1, 2) \
         ON CONFLICT(prefix) DO UPDATE SET next_value = next_value + 1 \
         RETURNING next_value",
        [prefix],
        |r| r.get(0),
    )?;
    Ok(format!("{prefix}{:06}", next - 1))
}

fn max_change_seq(conn: &Connection) -> Result<i64, CoreError> {
    Ok(
        conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM change_log", [], |r| {
            r.get(0)
        })?,
    )
}

fn read_store_id(conn: &Connection) -> Result<Option<String>, CoreError> {
    let json: Option<String> = match conn.query_row(
        "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
        [STORE_ID_KEY],
        |r| r.get(0),
    ) {
        Ok(v) => Some(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(e) => return Err(e.into()),
    };
    Ok(json.map(|j| j.trim().trim_matches('"').to_string()))
}

/// Chạy các migration chưa áp dụng; `upto` giới hạn số migration cao nhất (chỉ dùng cho test).
fn migrate(conn: &mut Connection, upto: Option<i64>) -> Result<(), CoreError> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let supported = supported_schema_version();
    if current > supported {
        return Err(CoreError::SchemaTooNew {
            found: current,
            supported,
        });
    }
    for (version, sql) in MIGRATIONS
        .iter()
        .filter(|(v, _)| *v > current && upto.is_none_or(|max| *v <= max))
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        if *version == 2 {
            backfill_supplier_search_text(&tx)?;
        }
        if *version == 4 {
            force_discount_levels(&tx)?;
        }
        tx.execute(
            "INSERT INTO schema_migrations(version, applied_at) VALUES (?1, ?2)",
            rusqlite::params![
                version,
                Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
            ],
        )?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

/// Điền `suppliers.search_text` cho các dòng có sẵn khi lên migration 0002.
fn backfill_supplier_search_text(conn: &Connection) -> Result<(), CoreError> {
    let rows: Vec<(String, String)> = {
        let mut stmt =
            conn.prepare("SELECT id, name || ' ' || code || ' ' || phone FROM suppliers")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    for (id, text) in rows {
        conn.execute(
            "UPDATE suppliers SET search_text = ?1 WHERE id = ?2",
            rusqlite::params![crate::text::normalize_search(&text), id],
        )?;
    }
    Ok(())
}

/// Ép quyền `sale.discount` có `value` NULL (chỉ có ở DB cũ, trước F3) về mức 0%: NULL từng
/// bị hiểu là "không giới hạn". Mỗi dòng nhận `row_version` HLC mới, vượt mọi phiên bản trong
/// `change_log`; trigger `role_permissions_cl_upd` (đã có từ lần mở trước) ghi `change_log`.
/// Bỏ qua vai trò chủ cửa hàng dựng sẵn: setup cấp mọi quyền cho vai trò này với value NULL,
/// vai trò bị khoá, và `build_actor` luôn cho chủ 100%.
fn force_discount_levels(conn: &Connection) -> Result<(), CoreError> {
    let ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT id FROM role_permissions WHERE permission = 'sale.discount' \
             AND value IS NULL AND deleted_at IS NULL \
             AND role_id NOT IN (SELECT id FROM roles WHERE code = 'owner') ORDER BY id",
        )?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    if ids.is_empty() {
        return Ok(());
    }
    // Thiết bị ghi là máy chính (migration chỉ chạy trên máy chính).
    let device_id: String = conn
        .query_row(
            "SELECT id FROM devices WHERE kind = 'main' AND deleted_at IS NULL \
             ORDER BY created_at LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "local".to_string());
    let mut hlc = Hlc::new(&device_id);
    let max_version: Option<String> =
        conn.query_row("SELECT MAX(row_version) FROM change_log", [], |r| r.get(0))?;
    if let Some(v) = max_version {
        hlc.observe(&v);
    }
    let t = Utc::now();
    let now = t.to_rfc3339_opts(SecondsFormat::Millis, true);
    for id in ids {
        let row_version = hlc.tick(t.timestamp_millis());
        conn.execute(
            "UPDATE role_permissions SET value = 0, updated_at = ?1, row_version = ?2, \
             updated_by_device = ?3 WHERE id = ?4",
            rusqlite::params![now, row_version, device_id, id],
        )?;
    }
    Ok(())
}

/// Các bảng đồng bộ (có đủ `id` + `row_version` + `updated_by_device`) kèm danh sách cột theo
/// `PRAGMA table_info`, sắp theo tên. `change_log` có `row_version` nhưng không phải bảng nghiệp
/// vụ nên không nằm trong danh sách. Tên lấy từ `sqlite_master` của chính CSDL.
pub(crate) fn synced_tables_with_columns(
    conn: &Connection,
) -> Result<Vec<(String, Vec<String>)>, CoreError> {
    let tables: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             ORDER BY name",
        )?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?
    };
    let mut out = Vec::new();
    for table in tables {
        let cols = table_columns(conn, &table)?;
        let synced = ["id", "row_version", "updated_by_device"]
            .iter()
            .all(|need| cols.iter().any(|c| c == need));
        if synced {
            out.push((table, cols));
        }
    }
    Ok(out)
}

/// Tên cột của `table` theo thứ tự `PRAGMA table_info`.
pub(crate) fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<_, _>>()?;
    Ok(cols)
}

/// Thế hệ CSDL (`db_identity.generation`, migration 8): đổi khi khôi phục / nâng máy dự phòng.
pub fn generation(conn: &Connection) -> Result<String, CoreError> {
    Ok(
        conn.query_row("SELECT generation FROM db_identity WHERE id = 1", [], |r| {
            r.get(0)
        })?,
    )
}

/// Chụp toàn bộ CSDL `src` sang file mới `dest` bằng online backup API của SQLite: một bước
/// `step(-1)` trong **một** giao dịch đọc nên bản chụp là đúng một trạng thái đã commit, và
/// không chặn ghi (WAL). `dest` không được tồn tại trước; bản chụp ở chế độ nhật ký `DELETE`
/// (một file, không `-wal`). Nguồn bận (khoá) thì thử lại trong vài giây.
pub fn snapshot_to(src: &Connection, dest: &Path) -> Result<(), CoreError> {
    use rusqlite::backup::{Backup, StepResult};
    if dest.exists() {
        return Err(CoreError::Database(format!(
            "file đích đã tồn tại: {}",
            dest.display()
        )));
    }
    let mut dst = Connection::open(dest)?;
    {
        let backup = Backup::new(src, &mut dst)?;
        let mut attempts = 0;
        loop {
            match backup.step(-1)? {
                StepResult::Done => break,
                StepResult::More => continue,
                StepResult::Busy | StepResult::Locked => {
                    attempts += 1;
                    if attempts > 200 {
                        return Err(CoreError::Database(
                            "CSDL bận quá lâu, không chụp được bản sao lưu".into(),
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                _ => {
                    return Err(CoreError::Database(
                        "online backup trả trạng thái không rõ".into(),
                    ));
                }
            }
        }
    }
    dst.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get::<_, String>(0))?;
    dst.close().map_err(|(_, e)| CoreError::from(e))?;
    Ok(())
}

/// Sinh lại (DROP + CREATE) trigger `<bảng>_cl_ins` / `<bảng>_cl_upd` cho mọi bảng đồng bộ,
/// để cột thêm ở migration sau được ghi nhận. Chạy mỗi lần mở CSDL, sau migration.
#[doc(hidden)]
pub fn regenerate_change_log_triggers(conn: &Connection) -> Result<(), CoreError> {
    for (table, cols) in synced_tables_with_columns(conn)? {
        let changed = cols
            .iter()
            .map(|c| format!("SELECT '{c}' AS n WHERE OLD.\"{c}\" IS NOT NEW.\"{c}\""))
            .collect::<Vec<_>>()
            .join(" UNION ALL ");
        let now = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS \"{table}_cl_ins\"; DROP TRIGGER IF EXISTS \"{table}_cl_upd\"; \n             CREATE TRIGGER \"{table}_cl_ins\" AFTER INSERT ON \"{table}\" BEGIN \
               INSERT INTO change_log(table_name, row_id, op, changed_fields_json, row_version, \
                                      changed_at, device_id) \
               VALUES ('{table}', NEW.id, 'insert', NULL, NEW.row_version, {now}, \
                       NEW.updated_by_device); \
             END; \
             CREATE TRIGGER \"{table}_cl_upd\" AFTER UPDATE ON \"{table}\" BEGIN \
               INSERT INTO change_log(table_name, row_id, op, changed_fields_json, row_version, \
                                      changed_at, device_id) \
               VALUES ('{table}', NEW.id, 'update', \
                       (SELECT json_group_array(n) FROM ({changed})), \
                       NEW.row_version, {now}, NEW.updated_by_device); \
             END;"
        ))?;
    }
    Ok(())
}
