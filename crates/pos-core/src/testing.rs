//! Dữ liệu mẫu cho test (bật bằng feature `testing`).

use std::collections::HashSet;

use rusqlite::params;

use crate::auth::password;
use crate::auth::setup::{SetupInput, setup_store};
use crate::auth::{Actor, Permission};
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
    let mut db = Db::open_in_memory().expect("mở DB trong bộ nhớ");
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
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT permission, value FROM role_permissions \
             WHERE role_id = ?1 AND deleted_at IS NULL",
        )
        .expect("prepare");
    let rows: Vec<(String, Option<i64>)> = stmt
        .query_map([&role_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect();
    let mut permissions = HashSet::new();
    let mut discount_max_pct = None;
    for (key, value) in rows {
        let p: Permission = key.parse().expect("quyền hợp lệ");
        if p == Permission::SaleDiscount {
            discount_max_pct = value.map(|v| v as u8);
        }
        permissions.insert(p);
    }
    Actor {
        user_id: Some(user_id.to_string()),
        device_id,
        permissions,
        discount_max_pct,
    }
}
