//! Dữ liệu mẫu cho test (bật bằng feature `testing`).

use std::path::Path;

use rusqlite::params;

use crate::auth::Actor;
use crate::auth::password;
use crate::auth::roles::build_actor;
use crate::auth::setup::{SetupInput, setup_store};
use crate::db::Db;
use crate::ids::new_id;

pub const SEED_PASSWORD: &str = "matkhau123";

#[derive(Debug, Clone)]
pub struct SeedIds {
    pub store_id: String,
    pub owner_user_id: String,
    pub cashier_user_id: String,
    pub warehouse_user_id: String,
    pub owner_role_id: String,
    pub cashier_role_id: String,
    pub warehouse_role_id: String,
    pub device_id: String,
    pub device_token: String,
}

/// DB trong bộ nhớ đã setup: chủ `chu`, `thu_ngan` (Thu ngân), `thu_kho` (Thủ kho);
/// mật khẩu đều là `matkhau123`.
pub fn seeded_db() -> (Db, SeedIds) {
    seed(Db::open_in_memory().expect("mở DB trong bộ nhớ"))
}

/// Như [`seeded_db`] nhưng trên file `path` (để test dựng server thật trên thư mục dữ liệu).
pub fn seeded_db_at(path: &Path) -> (Db, SeedIds) {
    seed(Db::open(path).expect("mở DB trên file"))
}

fn seed(mut db: Db) -> (Db, SeedIds) {
    let out = setup_store(
        &mut db,
        SetupInput {
            store_name: "Tạp hoá Test".into(),
            owner_username: "chu".into(),
            owner_display_name: "Chủ cửa hàng".into(),
            owner_password: SEED_PASSWORD.into(),
            device_name: "Máy chính".into(),
        },
    )
    .expect("setup");

    let role_id = |db: &Db, name: &str| -> String {
        db.conn()
            .query_row("SELECT id FROM roles WHERE name = ?1", [name], |r| r.get(0))
            .expect("vai trò dựng sẵn")
    };
    let owner_role_id = role_id(&db, "Chủ cửa hàng");
    let cashier_role_id = role_id(&db, "Thu ngân");
    let warehouse_role_id = role_id(&db, "Thủ kho");

    let cashier_user_id = new_id();
    let warehouse_user_id = new_id();
    let hash = password::hash(SEED_PASSWORD);
    let actor = Actor::system(out.device_id.clone());
    db.write(&actor, |ctx| {
        for (id, username, display, role) in [
            (&cashier_user_id, "thu_ngan", "Thu ngân", &cashier_role_id),
            (&warehouse_user_id, "thu_kho", "Thủ kho", &warehouse_role_id),
        ] {
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO users(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, username, display_name, password_hash, role_id, active) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1)",
                params![
                    id,
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    username,
                    display,
                    hash,
                    role
                ],
            )?;
        }
        Ok(())
    })
    .expect("tạo user mẫu");

    let ids = SeedIds {
        store_id: out.store_id,
        owner_user_id: out.owner_user_id,
        cashier_user_id,
        warehouse_user_id,
        owner_role_id,
        cashier_role_id,
        warehouse_role_id,
        device_id: out.device_id,
        device_token: out.device_token,
    };
    (db, ids)
}

/// Dựng `Actor` của một user từ vai trò của họ (quyền + mức giảm giá tối đa), trên thiết bị chính.
pub fn actor_for(db: &Db, user_id: &str) -> Actor {
    let device_id: String = db
        .conn()
        .query_row("SELECT id FROM devices WHERE kind = 'main'", [], |r| {
            r.get(0)
        })
        .expect("thiết bị chính");
    let role_id: String = db
        .conn()
        .query_row("SELECT role_id FROM users WHERE id = ?1", [user_id], |r| {
            r.get(0)
        })
        .expect("user");
    build_actor(
        db.conn(),
        user_id,
        &role_id,
        &device_id,
        Some(crate::auth::DeviceKind::Main),
    )
    .expect("dựng actor")
}

/// Ghi một phát sinh kho qua `inventory::ledger::post` (cho test kho trước khi có chứng từ).
/// Panic nếu `post` trả lỗi; test cần kiểm tra lỗi thì gọi `db.write` với `ledger::post`.
pub fn post_for_test(
    db: &mut Db,
    actor: &Actor,
    m: crate::inventory::ledger::Movement,
) -> crate::inventory::ledger::Posted {
    db.write(actor, |ctx| crate::inventory::ledger::post(ctx, &m))
        .expect("post kho")
}

/// Thêm một thiết bị quầy (`counter`) và trả `id`. Token không dùng được để đăng nhập.
pub fn add_device(db: &mut Db, name: &str) -> String {
    let main: String = db
        .conn()
        .query_row("SELECT id FROM devices WHERE kind = 'main'", [], |r| {
            r.get(0)
        })
        .expect("thiết bị chính");
    let id = new_id();
    db.write(&Actor::system(main), |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO devices(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, name, kind, token_hash) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 'counter', ?7)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                name,
                format!("test-{id}")
            ],
        )?;
        Ok(())
    })
    .expect("thêm thiết bị");
    id
}

/// Ghép nối một quầy (`counter`) qua đúng luồng thật (chủ tạo mã → `pair`) và trả
/// `(id, token)`; token dùng được để đăng nhập.
pub fn add_paired_device(db: &mut Db, name: &str) -> (String, String) {
    add_paired_device_kind(db, name, crate::auth::DeviceKind::Counter)
}

/// Như [`add_paired_device`] với loại thiết bị cho trước (`counter` hoặc `mobile`).
pub fn add_paired_device_kind(
    db: &mut Db,
    name: &str,
    kind: crate::auth::DeviceKind,
) -> (String, String) {
    use crate::auth::devices::{PairInput, issue_pairing_code, pair};
    let owner: String = db
        .conn()
        .query_row(
            "SELECT u.id FROM users u JOIN roles r ON r.id = u.role_id \
             WHERE r.code = 'owner' AND u.deleted_at IS NULL ORDER BY u.created_at LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("chủ cửa hàng");
    let actor = actor_for(db, &owner);
    let now = chrono::Utc::now().timestamp_millis();
    let code = issue_pairing_code(db, &actor, None, now).expect("tạo mã ghép nối");
    let paired = pair(
        db,
        PairInput {
            code: code.code,
            name: name.into(),
            kind,
        },
        now,
    )
    .expect("ghép nối");
    (paired.device_id, paired.device_token)
}

/// Như [`actor_for`] nhưng trên thiết bị `device_id`.
pub fn actor_on(db: &Db, user_id: &str, device_id: &str) -> Actor {
    let role_id: String = db
        .conn()
        .query_row("SELECT role_id FROM users WHERE id = ?1", [user_id], |r| {
            r.get(0)
        })
        .expect("user");
    let kind: Option<String> = db
        .conn()
        .query_row("SELECT kind FROM devices WHERE id = ?1", [device_id], |r| {
            r.get(0)
        })
        .ok();
    let kind = kind.as_deref().and_then(crate::auth::DeviceKind::parse);
    build_actor(db.conn(), user_id, &role_id, device_id, kind).expect("dựng actor")
}

/// Mở ca trên thiết bị của `actor` với tiền đầu ca `opening` và trả `id` ca. Panic nếu lỗi.
pub fn open_shift_for_test(db: &mut Db, actor: &Actor, opening: i64) -> String {
    crate::cash::shifts::open(
        db,
        actor,
        crate::cash::shifts::OpenShift {
            opening_cash: opening,
            note: String::new(),
        },
    )
    .expect("mở ca")
    .id
}

pub use crate::import::Doc;

/// Lùi thời điểm của chứng từ `id` về `at_utc` (UTC ISO, vd. từ [`vn`]): mọi mốc thời gian
/// muộn hơn `at_utc` của chứng từ và các dòng liên quan (dòng, lô, `stock_ledger` theo
/// `ref_id`, `cash_entries`, `*_debt_ledger`) thành `at_utc`. Gọi theo thứ tự thời gian, sau
/// mỗi thao tác (vd. bán → lùi về giờ bán; huỷ → lùi về giờ huỷ). Panic nếu lỗi.
pub fn backdate_doc(db: &Db, doc: Doc, id: &str, at_utc: &str) {
    crate::import::backdate::backdate(db.conn(), doc, id, at_utc).expect("lùi giờ chứng từ");
}

/// Tên các bảng đồng bộ (có `id` + `row_version` + `updated_by_device`), sắp theo tên.
pub fn synced_tables(conn: &rusqlite::Connection) -> Vec<String> {
    crate::db::synced_tables_with_columns(conn)
        .expect("liệt kê bảng đồng bộ")
        .into_iter()
        .map(|(t, _)| t)
        .collect()
}

/// SHA-256 (hex) của mọi dòng trong `table`, cột theo `PRAGMA table_info`, dòng sắp theo các cột
/// từ trái sang (cột đầu là `id` / `seq`), để so hai CSDL từng dòng (bản sao lưu, bản sao).
pub fn table_digest(conn: &rusqlite::Connection, table: &str) -> String {
    use rusqlite::types::ValueRef;
    use sha2::{Digest, Sha256};
    let cols = crate::db::table_columns(conn, table).expect("cột của bảng");
    assert!(!cols.is_empty(), "không có bảng {table}");
    let order = (1..=cols.len())
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let list = cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut stmt = conn
        .prepare(&format!("SELECT {list} FROM \"{table}\" ORDER BY {order}"))
        .expect("đọc bảng");
    let mut rows = stmt.query([]).expect("đọc bảng");
    let mut h = Sha256::new();
    h.update(cols.join(",").as_bytes());
    while let Some(row) = rows.next().expect("đọc dòng") {
        h.update(b"\x1erow");
        for i in 0..cols.len() {
            match row.get_ref(i).expect("giá trị") {
                ValueRef::Null => h.update(b"\x1fN"),
                ValueRef::Integer(v) => {
                    h.update(b"\x1fI");
                    h.update(v.to_le_bytes());
                }
                ValueRef::Real(v) => {
                    h.update(b"\x1fR");
                    h.update(v.to_le_bytes());
                }
                ValueRef::Text(t) => {
                    h.update(b"\x1fT");
                    h.update((t.len() as u64).to_le_bytes());
                    h.update(t);
                }
                ValueRef::Blob(b) => {
                    h.update(b"\x1fB");
                    h.update((b.len() as u64).to_le_bytes());
                    h.update(b);
                }
            }
        }
    }
    h.finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

/// Giờ máy +07:00 `YYYY-MM-DD HH:MM[:SS[.mmm]]` → UTC ISO mili-giây `…Z` (cùng định dạng
/// `created_at`). Panic nếu sai định dạng.
pub fn vn(local: &str) -> String {
    let t = [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|f| chrono::NaiveDateTime::parse_from_str(local, f).ok())
    .unwrap_or_else(|| panic!("giờ sai định dạng: {local}"));
    (t - chrono::Duration::hours(7))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}
