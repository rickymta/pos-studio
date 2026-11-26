use pos_core::audit;
use pos_core::auth::password::{hash, verify};
use pos_core::auth::setup::{SetupInput, is_setup_done, setup_store};
use pos_core::auth::{Actor, Permission};
use pos_core::db::Db;
use pos_core::store::{StoreInfoPatch, get_store_info, update_store_info};
use pos_core::testing::{actor_for, seeded_db};

fn input() -> SetupInput {
    SetupInput {
        store_name: "Tạp hoá An".into(),
        owner_username: "chu".into(),
        owner_display_name: "Chủ cửa hàng".into(),
        owner_password: "matkhau123".into(),
        device_name: "Máy chính".into(),
    }
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn setup_creates_store_owner_roles_and_main_device() {
    let mut db = Db::open_in_memory().unwrap();
    assert!(!is_setup_done(&db));
    let out = setup_store(&mut db, input()).unwrap();
    assert!(is_setup_done(&db));
    assert_eq!(db.store_id().as_deref(), Some(out.store_id.as_str()));

    assert_eq!(count(&db, "SELECT COUNT(*) FROM roles"), 3);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM roles WHERE is_builtin = 1"),
        3
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM users"), 1);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM devices WHERE kind = 'main'"),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM role_permissions rp JOIN roles r ON r.id = rp.role_id WHERE r.name = 'Chủ cửa hàng'"
        ),
        30
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM role_permissions rp JOIN roles r ON r.id = rp.role_id WHERE r.name = 'Thu ngân'"
        ),
        7
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM role_permissions rp JOIN roles r ON r.id = rp.role_id WHERE r.name = 'Thủ kho'"
        ),
        8
    );
    let discount: i64 = db
        .conn()
        .query_row(
            "SELECT value FROM role_permissions WHERE permission = 'sale.discount' AND value IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(discount, 10);

    // Token thô không nằm trong DB; DB chỉ giữ SHA-256 (64 ký tự hex).
    let stored: String = db
        .conn()
        .query_row("SELECT token_hash FROM devices", [], |r| r.get(0))
        .unwrap();
    assert_ne!(stored, out.device_token);
    assert_eq!(stored.len(), 64);
    assert!(stored.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(out.device_token.len(), 43); // 32 byte base64url không đệm

    let stored_pw: String = db
        .conn()
        .query_row("SELECT password_hash FROM users", [], |r| r.get(0))
        .unwrap();
    assert!(stored_pw.starts_with("$argon2id$"));
    let role_id: String = db
        .conn()
        .query_row(
            "SELECT role_id FROM users WHERE id = ?1",
            [&out.owner_user_id],
            |r| r.get(0),
        )
        .unwrap();
    let owner_role: String = db
        .conn()
        .query_row(
            "SELECT id FROM roles WHERE name = 'Chủ cửa hàng'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(role_id, owner_role);
}

#[test]
fn setup_twice_fails() {
    let mut db = Db::open_in_memory().unwrap();
    setup_store(&mut db, input()).unwrap();
    let err = setup_store(&mut db, input()).unwrap_err();
    assert_eq!(err.code(), "SETUP_ALREADY_DONE");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM users"), 1);
}

#[test]
fn setup_validates_input() {
    let mut db = Db::open_in_memory().unwrap();
    let mut bad = input();
    bad.store_name = "  ".into();
    let err = setup_store(&mut db, bad).unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
    assert!(err.to_string().contains("store_name"));

    let mut bad = input();
    bad.owner_password = "ngan123".into(); // 7 ký tự
    let err = setup_store(&mut db, bad).unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
    assert!(err.to_string().contains("owner_password"));
    assert!(!is_setup_done(&db));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM roles"), 0);
}

#[test]
fn permission_keys_roundtrip() {
    for p in Permission::ALL {
        assert_eq!(p.as_str().parse::<Permission>().unwrap(), *p);
    }
    assert_eq!(Permission::ALL.len(), 30);
    assert!("khong.ton_tai".parse::<Permission>().is_err());
}

#[test]
fn actor_require_checks_permission() {
    let actor = Actor::system("d".into());
    assert!(actor.require(Permission::SystemBackup).is_ok());
    let mut limited = actor.clone();
    limited.permissions.remove(&Permission::SystemBackup);
    let err = limited.require(Permission::SystemBackup).unwrap_err();
    assert_eq!(err.code(), "PERMISSION_DENIED");
    assert!(err.to_string().contains("system.backup"));
}

#[test]
fn password_hash_verifies_and_differs_each_time() {
    let a = hash("matkhau123");
    assert!(verify("matkhau123", &a));
    assert!(!verify("sai", &a));
    assert_ne!(a, hash("matkhau123"));
    assert!(!verify("matkhau123", "không phải hash"));
}

#[test]
fn store_info_update_requires_permission_and_audits() {
    let (mut db, ids) = seeded_db();
    let info = get_store_info(&db);
    assert_eq!(info.store_id, ids.store_id);
    assert_eq!(info.name, "Tạp hoá Test");

    let cashier = actor_for(&db, &ids.cashier_user_id);
    let err = update_store_info(
        &mut db,
        &cashier,
        StoreInfoPatch {
            name: Some("Hack".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "PERMISSION_DENIED");
    assert_eq!(get_store_info(&db).name, "Tạp hoá Test");

    let owner = actor_for(&db, &ids.owner_user_id);
    let updated = update_store_info(
        &mut db,
        &owner,
        StoreInfoPatch {
            name: Some("Tạp hoá Mới".into()),
            phone: Some("0901234567".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(updated.name, "Tạp hoá Mới");
    assert_eq!(updated.phone, "0901234567");
    assert_eq!(get_store_info(&db), updated);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'store.update'"
        ),
        1
    );

    let err = update_store_info(
        &mut db,
        &owner,
        StoreInfoPatch {
            name: Some(" ".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
}

#[test]
fn audit_record_stores_actor_and_json() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    db.write(&owner, |ctx| {
        audit::record(
            ctx,
            "x.test",
            "thing",
            "t1",
            None,
            Some(serde_json::json!({"a": 1})),
        )
    })
    .unwrap();
    let (user, before, after): (String, Option<String>, String) = db
        .conn()
        .query_row(
            "SELECT user_id, before_json, after_json FROM audit_log WHERE action = 'x.test'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(user, ids.owner_user_id);
    assert_eq!(before, None);
    assert_eq!(after, r#"{"a":1}"#);
}

#[test]
fn seeded_db_has_cashier_and_warehouse() {
    let (db, ids) = seeded_db();
    let cashier = actor_for(&db, &ids.cashier_user_id);
    assert!(cashier.require(Permission::SaleSell).is_ok());
    assert!(cashier.require(Permission::ProductEdit).is_err());
    assert_eq!(cashier.discount_max_pct, Some(10));
    let wh = actor_for(&db, &ids.warehouse_user_id);
    assert!(wh.require(Permission::PurchaseCreate).is_ok());
    let owner = actor_for(&db, &ids.owner_user_id);
    assert_eq!(owner.discount_max_pct, None);
    assert_eq!(owner.permissions.len(), 30);
    let hash: String = db
        .conn()
        .query_row(
            "SELECT password_hash FROM users WHERE username = 'thu_ngan'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(verify("matkhau123", &hash));
}
