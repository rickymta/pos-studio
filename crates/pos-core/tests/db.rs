use std::collections::BTreeSet;

use pos_core::auth::Actor;
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::{Db, ReadDb, next_code};
use pos_core::error::CoreError;
use pos_core::hlc::Hlc;
use pos_core::ids::new_id;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::testing::{actor_for, post_for_test, seeded_db, seeded_db_at};
use uuid::Uuid;

const COMMON: [&str; 7] = [
    "id",
    "store_id",
    "created_at",
    "updated_at",
    "deleted_at",
    "row_version",
    "updated_by_device",
];

fn tables(db: &Db) -> Vec<String> {
    let mut stmt = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn columns(db: &Db, table: &str) -> BTreeSet<String> {
    let mut stmt = db
        .conn()
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn triggers(db: &Db) -> BTreeSet<String> {
    let mut stmt = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type='trigger'")
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn insert_industry(ctx: &pos_core::db::WriteCtx, id: &str, name: &str) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO industries(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, name, sort) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 0)",
        rusqlite::params![id, ctx.store_id, s.now, s.row_version, s.device_id, name],
    )?;
    Ok(())
}

#[test]
fn open_in_memory_applies_all_migrations() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.schema_version(), 8);
    let versions: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(versions, 8);
    assert_eq!(db.store_id(), None);
}

#[test]
fn file_db_uses_wal_and_foreign_keys() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("pos.db")).unwrap();
    let mode: String = db
        .conn()
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    let fk: i64 = db
        .conn()
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    let sync: i64 = db
        .conn()
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    assert_eq!(fk, 1);
    assert_eq!(sync, 2);
    drop(db);
    // Mở lại file đã migrate: không chạy lại migration, không lỗi.
    let db = Db::open(&dir.path().join("pos.db")).unwrap();
    assert_eq!(db.schema_version(), 8);
}

#[test]
fn new_id_is_v7_and_sortable() {
    let a = new_id();
    let b = new_id();
    assert_eq!(Uuid::parse_str(&a).unwrap().get_version_num(), 7);
    assert!(a < b);
}

#[test]
fn hlc_monotonic_when_wall_clock_goes_back() {
    let mut h = Hlc::new("devA1234xyz");
    let a = h.tick(1000);
    let b = h.tick(900);
    let c = h.tick(900);
    assert!(a < b && b < c);
    assert!(a.ends_with("-A1234xyz"));
    assert_eq!(a, "0000000001000-00000-A1234xyz");
}

#[test]
fn hlc_observe_moves_past_remote() {
    let mut h = Hlc::new("a");
    h.observe("0000000005000-00003-zzzzzzzz");
    assert!(h.tick(1000).as_str() > "0000000005000-00003-zzzzzzzz");
}

#[test]
fn every_business_table_has_sync_columns_and_triggers() {
    let db = Db::open_in_memory().unwrap();
    let trig = triggers(&db);
    let local = [
        "sessions",
        "change_log",
        "schema_migrations",
        "doc_sequences",
        "device_presence",
        "login_attempts",
        "pairing_codes",
        "applied_requests",
        "doc_code_reservations",
        "db_identity",
        "replica_state",
        "replica_peers",
        "backup_runs",
        // FTS5 (virtual table và bảng bóng của nó): cục bộ, không đồng bộ.
        "product_search",
        "product_search_data",
        "product_search_idx",
        "product_search_content",
        "product_search_docsize",
        "product_search_config",
    ];
    let mut synced = 0;
    for t in tables(&db) {
        let cols = columns(&db, &t);
        if local.contains(&t.as_str()) {
            assert!(!cols.contains("store_id"), "{t} là bảng cục bộ");
            assert!(!trig.contains(&format!("{t}_cl_ins")), "{t}");
            assert!(!trig.contains(&format!("{t}_cl_upd")), "{t}");
        } else {
            for c in COMMON {
                assert!(cols.contains(c), "bảng {t} thiếu cột {c}");
            }
            assert!(
                trig.contains(&format!("{t}_cl_ins")),
                "{t} thiếu trigger insert"
            );
            assert!(
                trig.contains(&format!("{t}_cl_upd")),
                "{t} thiếu trigger update"
            );
            synced += 1;
        }
    }
    assert_eq!(synced, 33);
}

#[test]
fn update_records_changed_fields() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("dev-1".into());
    db.write_setup("store-1", &actor, |ctx| {
        insert_industry(ctx, "i1", "Đồ uống")
    })
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5)); // để updated_at khác lần insert
    db.write_setup("store-1", &actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE industries SET name = 'Bia', updated_at = ?1, row_version = ?2 WHERE id = 'i1'",
            rusqlite::params![s.now, s.row_version],
        )?;
        Ok(())
    })
    .unwrap();

    let rows: Vec<(String, Option<String>, String)> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT op, changed_fields_json, device_id FROM change_log ORDER BY seq")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "insert");
    assert_eq!(rows[1].0, "update");
    assert_eq!(rows[1].2, "dev-1");
    let fields: Vec<String> = serde_json::from_str(rows[1].1.as_deref().unwrap()).unwrap();
    for f in ["name", "updated_at", "row_version"] {
        assert!(fields.iter().any(|x| x == f), "thiếu {f}: {fields:?}");
    }
    assert!(!fields.iter().any(|x| x == "created_at"), "{fields:?}");
}

#[test]
fn write_rolls_back_on_error() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("dev-1".into());
    let r: Result<(), CoreError> = db.write_setup("store-1", &actor, |ctx| {
        insert_industry(ctx, "i1", "Đồ uống")?;
        Err(CoreError::NotFound)
    });
    assert_eq!(r.unwrap_err().code(), "NOT_FOUND");
    for t in ["industries", "change_log"] {
        let n: i64 = db
            .conn()
            .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{t}");
    }
}

#[test]
fn write_requires_setup() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("dev-1".into());
    let r = db.write(&actor, |_| Ok(()));
    assert_eq!(r.unwrap_err().code(), "SETUP_REQUIRED");
}

#[test]
fn store_id_is_read_from_settings_and_enables_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let actor = Actor::system("dev-1".into());
    {
        let mut db = Db::open(&path).unwrap();
        db.write_setup("store-9", &actor, |ctx| {
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'store_id', ?6)",
                rusqlite::params![new_id(), ctx.store_id, s.now, s.row_version, s.device_id, "\"store-9\""],
            )?;
            Ok(())
        })
        .unwrap();
        assert_eq!(db.store_id().as_deref(), Some("store-9"));
        let id = db.write(&actor, |ctx| Ok(ctx.store_id.clone())).unwrap();
        assert_eq!(id, "store-9");
    }
    let db = Db::open(&path).unwrap();
    assert_eq!(db.store_id().as_deref(), Some("store-9"));
}

#[test]
fn stamp_row_versions_strictly_increase() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("device-abcdef".into());
    let v = db
        .write_setup("s", &actor, |ctx| {
            Ok((0..50).map(|_| ctx.stamp().row_version).collect::<Vec<_>>())
        })
        .unwrap();
    assert!(v.windows(2).all(|w| w[0] < w[1]));
    assert!(v[0].ends_with("-ceabcdef"));
}

#[test]
fn next_code_increments_per_prefix() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("d".into());
    let codes = db
        .write_setup("s", &actor, |ctx| {
            Ok(vec![
                next_code(ctx, "SP")?,
                next_code(ctx, "SP")?,
                next_code(ctx, "HD")?,
                next_code(ctx, "SP")?,
            ])
        })
        .unwrap();
    assert_eq!(codes, ["SP000001", "SP000002", "HD000001", "SP000003"]);
}

#[test]
fn error_codes_and_messages_are_defined() {
    let e = CoreError::DuplicateBarcode {
        barcode: "893".into(),
        product_id: "p".into(),
        product_name: "Sữa".into(),
    };
    assert_eq!(e.code(), "DUPLICATE_BARCODE");
    assert!(e.message().contains("893") && e.message().contains("Sữa"));
    assert_eq!(CoreError::Database("x".into()).code(), "DATABASE");
}

#[test]
fn hlc_is_seeded_from_change_log_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let actor = Actor::system("dev-1".into());
    {
        let mut db = Db::open(&path).unwrap();
        db.write_setup("s", &actor, |ctx| insert_industry(ctx, "i1", "A"))
            .unwrap();
    }
    let mut db = Db::open(&path).unwrap();
    db.set_wall_clock_for_test(Some(1)); // đồng hồ bị lùi về quá khứ
    db.write_setup("s", &actor, |ctx| insert_industry(ctx, "i2", "B"))
        .unwrap();
    let v: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT row_version FROM change_log ORDER BY seq")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(v.len(), 2);
    assert!(v[0] < v[1], "{v:?}");
}

#[test]
fn regenerating_triggers_picks_up_new_columns() {
    let mut db = Db::open_in_memory().unwrap();
    let actor = Actor::system("dev-1".into());
    db.write_setup("s", &actor, |ctx| insert_industry(ctx, "i1", "A"))
        .unwrap();
    db.conn()
        .execute_batch("ALTER TABLE industries ADD COLUMN extra TEXT")
        .unwrap();
    pos_core::db::regenerate_change_log_triggers(db.conn()).unwrap();
    db.write_setup("s", &actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE industries SET extra = 'x', row_version = ?1 WHERE id = 'i1'",
            [s.row_version],
        )?;
        Ok(())
    })
    .unwrap();
    let json: String = db
        .conn()
        .query_row(
            "SELECT changed_fields_json FROM change_log WHERE op = 'update'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let fields: Vec<String> = serde_json::from_str(&json).unwrap();
    assert!(fields.iter().any(|f| f == "extra"), "{fields:?}");
}

#[test]
fn opening_a_newer_schema_fails_with_schema_too_new() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    drop(Db::open(&path).unwrap());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
    }
    let err = Db::open(&path).err().expect("phải lỗi");
    assert_eq!(err.code(), "SCHEMA_TOO_NEW");
    assert!(matches!(
        err,
        CoreError::SchemaTooNew {
            found: 999,
            supported: 8
        }
    ));
    assert!(err.message().contains("cập nhật ứng dụng"));
}

#[test]
fn hlc_node_differs_for_uuid_v7_devices_created_together() {
    let (a, b) = (new_id(), new_id());
    assert_eq!(a[..8], b[..8], "tiền tố UUID v7 trùng nhau");
    let va = Hlc::new(&a).tick(1000);
    let vb = Hlc::new(&b).tick(1000);
    assert_ne!(va, vb);
    let node = |v: &str| v.rsplit('-').next().unwrap().to_string();
    assert_eq!(node(&va).len(), 8);
    assert!(a.replace('-', "").ends_with(&node(&va)));
}

// ===== Migration 0004 (bán hàng) =====

fn product_input(name: &str) -> ProductInput {
    ProductInput {
        sku: None,
        name: name.into(),
        category_id: None,
        brand: None,
        base_unit: "chai".into(),
        track_lot: false,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![ProductUnitInput {
            id: None,
            name: "chai".into(),
            factor_milli: 1000,
            sale_price: 10_000,
            last_purchase_price: Some(5_000),
            for_purchase: true,
            for_sale: true,
            is_default_purchase: true,
            is_default_sale: true,
            barcodes: vec![],
        }],
    }
}

/// File DB ở bản 3 đã setup (chủ `chu`) kèm một sản phẩm không theo lô; trả `(owner_id, product_id)`.
fn setup_v3(path: &std::path::Path) -> (String, String) {
    let mut db = Db::open_at_version_for_test(path, 3).unwrap();
    assert_eq!(db.schema_version(), 3);
    let out = setup_store(
        &mut db,
        SetupInput {
            store_name: "Tạp hoá".into(),
            owner_username: "chu".into(),
            owner_display_name: "Chủ".into(),
            owner_password: "matkhau123".into(),
            device_name: "Máy chính".into(),
        },
    )
    .unwrap();
    let owner = actor_for(&db, &out.owner_user_id);
    let product_id = products::create(&mut db, &owner, product_input("Nước suối"))
        .unwrap()
        .id;
    (out.owner_user_id, product_id)
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn ledger_rows(db: &Db) -> Vec<(i64, String, String)> {
    let mut stmt = db
        .conn()
        .prepare("SELECT rowid, id, created_at FROM stock_ledger ORDER BY rowid")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn migration_4_rebuilds_stock_ledger_keeping_rows_and_rowid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let (owner_id, product_id) = setup_v3(&path);
    let (before_rows, before_cl) = {
        let mut db = Db::open_at_version_for_test(&path, 3).unwrap();
        let owner = actor_for(&db, &owner_id);
        for (qty, amount) in [(5_000, Some(50_000)), (-2_000, None), (3_000, Some(33_000))] {
            post_for_test(
                &mut db,
                &owner,
                Movement {
                    product_id: &product_id,
                    lot: LotRef::None,
                    qty_delta_milli: qty,
                    kind: if qty > 0 {
                        MovementKind::Purchase
                    } else {
                        MovementKind::PurchaseReturn
                    },
                    ref_type: "test",
                    ref_id: "r1",
                    ref_line_id: None,
                    amount,
                },
            );
        }
        let rows = ledger_rows(&db);
        assert_eq!(rows.len(), 3);
        (rows, count(&db, "SELECT COUNT(*) FROM change_log"))
    };

    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), 8);
    assert_eq!(ledger_rows(&db), before_rows);
    let trig = triggers(&db);
    assert!(trig.contains("stock_ledger_cl_ins"));
    assert!(trig.contains("stock_ledger_cl_upd"));
    // Chép dữ liệu không sinh change_log; vai trò chủ (sale.discount NULL từ setup) không bị ép.
    assert_eq!(count(&db, "SELECT COUNT(*) FROM change_log"), before_cl);
    let owner_discount: Option<i64> = db
        .conn()
        .query_row(
            "SELECT rp.value FROM role_permissions rp JOIN roles r ON r.id = rp.role_id \
             WHERE r.code = 'owner' AND rp.permission = 'sale.discount'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(owner_discount, None);
    let idx: BTreeSet<String> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index' \
                 AND tbl_name = 'stock_ledger'",
            )
            .unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    for name in [
        "stock_ledger_product_idx",
        "stock_ledger_ref_idx",
        "stock_ledger_ref_line_idx",
    ] {
        assert!(idx.contains(name), "thiếu {name}: {idx:?}");
    }
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'stock_ledger_new'"
        ),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM pragma_foreign_key_check"),
        0
    );
    // Trigger mới hoạt động: dòng sổ mới sinh change_log.
    let mut db = db;
    let owner = actor_for(&db, &owner_id);
    post_for_test(
        &mut db,
        &owner,
        Movement {
            product_id: &product_id,
            lot: LotRef::None,
            qty_delta_milli: -1_000,
            kind: MovementKind::Sale,
            ref_type: "test",
            ref_id: "r2",
            ref_line_id: None,
            amount: None,
        },
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM change_log WHERE table_name = 'stock_ledger'"
        ),
        4
    );
}

#[test]
fn stock_ledger_check_accepts_sale_kinds_rejects_unknown() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let product_id = products::create(&mut db, &owner, product_input("Kẹo"))
        .unwrap()
        .id;
    let insert = |kind: &str| {
        db.conn().execute(
            "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_delta_milli, value_delta, kind) \
             VALUES (?1, 's', 't', 't', 'v', 'd', ?2, 0, 0, ?3)",
            rusqlite::params![new_id(), product_id, kind],
        )
    };
    for kind in ["sale", "sale_return", "sale_cancel", "sale_return_cancel"] {
        insert(kind).unwrap_or_else(|e| panic!("{kind}: {e}"));
    }
    let err = insert("foo").unwrap_err().to_string();
    assert!(err.contains("CHECK"), "{err}");
}

#[test]
fn legacy_null_discount_forced_to_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    setup_v3(&path);
    let role_id = new_id();
    let perm_id = new_id();
    let user_id = new_id();
    let old_version: String = {
        let mut db = Db::open_at_version_for_test(&path, 3).unwrap();
        let actor = Actor::system("dev-x".into());
        db.write(&actor, |ctx| {
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO roles(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, name, is_builtin) VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'Cũ', 0)",
                rusqlite::params![role_id, ctx.store_id, s.now, s.row_version, s.device_id],
            )?;
            for (id, perm) in [(perm_id.clone(), "sale.discount"), (new_id(), "sale.sell")] {
                let s = ctx.stamp();
                ctx.tx.execute(
                    "INSERT INTO role_permissions(id, store_id, created_at, updated_at, \
                     row_version, updated_by_device, role_id, permission, value) \
                     VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, NULL)",
                    rusqlite::params![
                        id,
                        ctx.store_id,
                        s.now,
                        s.row_version,
                        s.device_id,
                        role_id,
                        perm
                    ],
                )?;
            }
            let s = ctx.stamp();
            ctx.tx.execute(
                "INSERT INTO users(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, username, display_name, password_hash, role_id, active) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'cu', 'Cũ', 'x', ?6, 1)",
                rusqlite::params![
                    user_id,
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    role_id
                ],
            )?;
            Ok(())
        })
        .unwrap();
        db.conn()
            .query_row("SELECT MAX(row_version) FROM change_log", [], |r| r.get(0))
            .unwrap()
    };

    let db = Db::open(&path).unwrap();
    let (value, row_version): (Option<i64>, String) = db
        .conn()
        .query_row(
            "SELECT value, row_version FROM role_permissions WHERE id = ?1",
            [&perm_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(value, Some(0));
    assert!(row_version > old_version, "{row_version} <= {old_version}");
    let (op, fields, cl_version): (String, String, String) = db
        .conn()
        .query_row(
            "SELECT op, changed_fields_json, row_version FROM change_log \
             WHERE table_name = 'role_permissions' AND row_id = ?1 ORDER BY seq DESC LIMIT 1",
            [&perm_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(op, "update");
    assert_eq!(cl_version, row_version);
    let fields: Vec<String> = serde_json::from_str(&fields).unwrap();
    for f in ["value", "row_version", "updated_at"] {
        assert!(fields.iter().any(|x| x == f), "thiếu {f}: {fields:?}");
    }
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM role_permissions rp JOIN roles r ON r.id = rp.role_id \
             WHERE rp.permission = 'sale.discount' AND rp.value IS NULL \
             AND COALESCE(r.code, '') <> 'owner'"
        ),
        0
    );
    assert_eq!(actor_for(&db, &user_id).discount_max_pct, Some(0));
}

#[test]
fn sales_tables_have_sync_columns_and_triggers() {
    let db = Db::open_in_memory().unwrap();
    let trig = triggers(&db);
    for t in [
        "customers",
        "customer_debt_ledger",
        "shifts",
        "invoices",
        "invoice_lines",
        "invoice_line_lots",
        "sale_returns",
        "sale_return_lines",
        "stock_ledger",
    ] {
        let cols = columns(&db, t);
        for c in COMMON {
            assert!(cols.contains(c), "bảng {t} thiếu cột {c}");
        }
        assert!(trig.contains(&format!("{t}_cl_ins")), "{t}");
        assert!(trig.contains(&format!("{t}_cl_upd")), "{t}");
    }
    let expected: BTreeSet<String> = ["code", "created_at", "ref_id"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(columns(&db, "doc_code_reservations"), expected);
    assert!(!trig.iter().any(|t| t.starts_with("doc_code_reservations")));
}

#[test]
fn shifts_allow_one_open_shift_per_device() {
    let (db, ids) = seeded_db();
    let insert = |id: &str, closed_at: Option<&str>| {
        db.conn().execute(
            "INSERT INTO shifts(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, device_id, opened_at, closed_at) \
             VALUES (?1, 's', 't', 't', ?1, 'd', ?2, 't', ?3)",
            rusqlite::params![id, ids.device_id, closed_at],
        )
    };
    insert("a", None).unwrap();
    insert("b", Some("t2")).unwrap();
    let err = insert("c", None).unwrap_err().to_string();
    assert!(err.contains("UNIQUE"), "{err}");
}

#[test]
fn close_releases_file_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let mut db = Db::open(&path).unwrap();
    let version = db.schema_version();
    assert!(!db.is_closed());
    db.close().unwrap();
    assert!(db.is_closed());
    db.close().expect("đóng lần hai không làm gì");
    assert!(db.is_closed());
    // File không còn bị mở (Windows không cho đổi tên file đang mở).
    let moved = dir.path().join("pos.db.bak");
    std::fs::rename(&path, &moved).expect("đổi tên được sau close");
    std::fs::rename(&moved, &path).unwrap();
    drop(db);
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), version);
}

#[test]
fn read_db_is_read_only_and_sees_commits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let (mut db, ids) = seeded_db_at(&path);
    let reader = ReadDb::open(&path).unwrap();
    let industries = |r: &ReadDb| -> i64 {
        r.conn()
            .query_row("SELECT COUNT(*) FROM industries", [], |r| r.get(0))
            .unwrap()
    };
    let before = industries(&reader);
    let owner = actor_for(&db, &ids.owner_user_id);
    db.write(&owner, |ctx| insert_industry(ctx, &new_id(), "Ngành mới"))
        .unwrap();
    // Lần ghi đã commit thấy ngay ở kết nối đọc.
    assert_eq!(industries(&reader), before + 1);
    let query_only: i64 = reader
        .conn()
        .query_row("PRAGMA query_only", [], |r| r.get(0))
        .unwrap();
    assert_eq!(query_only, 1);
    assert!(reader.conn().execute("DELETE FROM industries", []).is_err());
    assert_eq!(industries(&reader), before + 1);
    // Đang có giao dịch đọc mở trên ReadDb thì Db vẫn ghi được (WAL).
    let tx = reader.conn().unchecked_transaction().unwrap();
    assert_eq!(
        tx.query_row("SELECT COUNT(*) FROM industries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        before + 1
    );
    db.write(&owner, |ctx| insert_industry(ctx, &new_id(), "Ngành nữa"))
        .unwrap();
    // Ảnh chụp của giao dịch đọc không đổi.
    assert_eq!(
        tx.query_row("SELECT COUNT(*) FROM industries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        before + 1
    );
    drop(tx);
    assert_eq!(industries(&reader), before + 2);

    let mut reader = reader;
    reader.close().unwrap();
    assert!(reader.is_closed());
    reader.close().expect("đóng lần hai không làm gì");

    // CSDL mới hơn ứng dụng → SCHEMA_TOO_NEW; chưa nâng cấp đủ → lỗi CSDL.
    db.conn().pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(
        ReadDb::open(&path),
        Err(CoreError::SchemaTooNew { found: 99, .. })
    ));
    let old = dir.path().join("old.db");
    drop(Db::open_at_version_for_test(&old, 6).unwrap());
    assert!(matches!(ReadDb::open(&old), Err(CoreError::Database(_))));
}

// ===== M7 Task 1: migration 0008, kỷ nguyên máy chính =====

#[test]
fn migration_8_adds_local_tables_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let (store_id, users) = {
        let mut db = Db::open_at_version_for_test(&path, 7).unwrap();
        assert_eq!(db.schema_version(), 7);
        let out = setup_store(
            &mut db,
            SetupInput {
                store_name: "Tạp hoá Cũ".into(),
                owner_username: "chu".into(),
                owner_display_name: "Chủ".into(),
                owner_password: "matkhau123".into(),
                device_name: "Máy chính".into(),
            },
        )
        .unwrap();
        let users: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        (out.store_id, users)
    };
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), 8);
    let all = tables(&db);
    for t in [
        "db_identity",
        "replica_state",
        "replica_peers",
        "backup_runs",
    ] {
        assert!(all.iter().any(|x| x == t), "thiếu bảng {t}");
        let cols = columns(&db, t);
        assert!(!cols.contains("row_version"), "{t} là bảng cục bộ");
        assert!(!cols.contains("store_id"), "{t} là bảng cục bộ");
    }
    assert_eq!(pos_core::testing::synced_tables(db.conn()).len(), 33);
    let trig = triggers(&db);
    assert!(!trig.iter().any(|t| t.starts_with("db_identity")
        || t.starts_with("replica_")
        || t.starts_with("backup_runs")));
    let rows: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM db_identity", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1);
    let g = pos_core::db::generation(db.conn()).unwrap();
    assert_eq!(g.len(), 32, "{g}");
    assert!(
        g.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    // Dữ liệu cũ giữ nguyên.
    assert_eq!(db.store_id(), Some(store_id));
    let after: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(after, users);
    // Hai CSDL mới có thế hệ khác nhau.
    let other = Db::open_in_memory().unwrap();
    assert_ne!(pos_core::db::generation(other.conn()).unwrap(), g);
}

#[test]
fn setup_writes_main_epoch_1_and_missing_epoch_defaults() {
    let (db, ids) = seeded_db();
    let e = pos_core::store::main_epoch(db.conn());
    assert_eq!(e.epoch, 1);
    assert_eq!(e.device_id.as_deref(), Some(ids.device_id.as_str()));
    assert!(e.since.is_some());
    // Thiếu khoá (CSDL trước M7) → kỷ nguyên 1, máy chính = thiết bị main cũ nhất.
    db.conn()
        .execute("DELETE FROM settings WHERE key = 'main_epoch'", [])
        .unwrap();
    let e = pos_core::store::main_epoch(db.conn());
    assert_eq!(e.epoch, 1);
    assert_eq!(e.device_id.as_deref(), Some(ids.device_id.as_str()));
    assert_eq!(e.since, None);
}
