use pos_core::audit;
use pos_core::auth::devices::revoke_device;
use pos_core::auth::password::{hash, verify};
use pos_core::auth::roles::{self, PermissionGrant};
use pos_core::auth::session::{self, Credential};
use pos_core::auth::setup::{SetupInput, is_setup_done, setup_store};
use pos_core::auth::token::sha256_hex;
use pos_core::auth::users::{self, NewUser, UserPatch};
use pos_core::auth::{Actor, Permission};
use pos_core::db::Db;
use pos_core::store::{StoreInfoPatch, get_store_info, update_store_info};
use pos_core::testing::{SeedIds, actor_for, add_paired_device, seeded_db};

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
    assert_eq!(owner.discount_max_pct, Some(100));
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

// ===== Task 3: phiên, người dùng, vai trò =====

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const PW: &str = "matkhau123";

fn pw() -> Credential {
    Credential::Password(PW.into())
}

fn login(db: &mut Db, ids: &SeedIds, user: &str, now: i64) -> session::LoginOutput {
    session::login(db, &ids.device_token, user, pw(), now).unwrap()
}

fn auth_code(db: &mut Db, ids: &SeedIds, token: &str, now: i64) -> Result<Actor, String> {
    session::authenticate(db, &ids.device_token, token, now).map_err(|e| e.code().to_string())
}

#[test]
fn login_with_password_and_pin() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    assert_eq!(out.user.username, "chu");
    assert_eq!(out.user.role_name, "Chủ cửa hàng");
    assert!(!out.user.has_pin);
    assert_eq!(out.permissions.len(), 30);
    assert_eq!(out.session_token.len(), 43);
    // DB chỉ lưu SHA-256 của token phiên.
    let stored: String = db
        .conn()
        .query_row("SELECT token_hash FROM sessions", [], |r| r.get(0))
        .unwrap();
    assert_ne!(stored, out.session_token);
    assert_eq!(stored.len(), 64);

    let owner = actor_for(&db, &ids.owner_user_id);
    let info = users::set_pin(&mut db, &owner, &ids.owner_user_id, Some("1234".into())).unwrap();
    assert!(info.has_pin);
    let out = session::login(
        &mut db,
        &ids.device_token,
        "chu",
        Credential::Pin("1234".into()),
        T0,
    )
    .unwrap();
    assert!(out.user.has_pin);
    assert_eq!(out.permissions.len(), 30);
    let err = session::login(
        &mut db,
        &ids.device_token,
        "chu",
        Credential::Pin("9999".into()),
        T0,
    )
    .unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
    // User chưa đặt PIN không đăng nhập bằng PIN được.
    let err = session::login(
        &mut db,
        &ids.device_token,
        "thu_ngan",
        Credential::Pin("1234".into()),
        T0,
    )
    .unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
}

#[test]
fn login_wrong_credentials_same_error() {
    let (mut db, ids) = seeded_db();
    let bad_user = session::login(&mut db, &ids.device_token, "khong_co", pw(), T0).unwrap_err();
    let bad_pass = session::login(
        &mut db,
        &ids.device_token,
        "chu",
        Credential::Password("sai".into()),
        T0,
    )
    .unwrap_err();
    assert_eq!(bad_user.code(), "INVALID_CREDENTIALS");
    assert_eq!(bad_pass.code(), "INVALID_CREDENTIALS");
    assert_eq!(bad_user, bad_pass);
    // Thiết bị sai hoặc đã thu hồi.
    let err = session::login(&mut db, "token-la", "chu", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    db.conn()
        .execute(
            "UPDATE devices SET revoked_at = '2026-01-01T00:00:00.000Z'",
            [],
        )
        .unwrap();
    let err = session::login(&mut db, &ids.device_token, "chu", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "DEVICE_REVOKED");
}

#[test]
fn session_expires_after_12h_idle() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    let t1 = T0 + 11 * HOUR + 59 * MIN;
    let actor = auth_code(&mut db, &ids, &out.session_token, t1).unwrap();
    assert_eq!(actor.user_id.as_deref(), Some(ids.owner_user_id.as_str()));
    assert_eq!(actor.device_id, ids.device_id);
    let t2 = t1 + 12 * HOUR + MIN;
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, t2).unwrap_err(),
        "UNAUTHENTICATED"
    );
    // Phiên đã hết hạn không sống lại.
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, t1).unwrap_err(),
        "UNAUTHENTICATED"
    );
}

#[test]
fn authenticate_rejects_bad_tokens_and_updates_last_seen() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    assert_eq!(
        auth_code(&mut db, &ids, "khong-phai-token", T0).unwrap_err(),
        "UNAUTHENTICATED"
    );
    let err = session::authenticate(&mut db, "token-la", &out.session_token, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    db.conn()
        .execute("DELETE FROM device_presence", [])
        .unwrap();
    auth_code(&mut db, &ids, &out.session_token, T0 + MIN).unwrap();
    let seen: String = db
        .conn()
        .query_row(
            "SELECT last_seen_at FROM device_presence WHERE device_id = ?1",
            [&ids.device_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(seen.starts_with("2027-"));
    session::logout(&mut db, &out.session_token).unwrap();
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, T0 + 2 * MIN).unwrap_err(),
        "UNAUTHENTICATED"
    );
}

#[test]
fn deactivated_user_session_rejected_immediately() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "thu_ngan", T0);
    auth_code(&mut db, &ids, &out.session_token, T0).unwrap();
    let owner = actor_for(&db, &ids.owner_user_id);
    users::update_user(
        &mut db,
        &owner,
        &ids.cashier_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, T0 + 1).unwrap_err(),
        "UNAUTHENTICATED"
    );
    let err = session::login(&mut db, &ids.device_token, "thu_ngan", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
}

#[test]
fn password_change_kills_existing_sessions() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "thu_ngan", T0);
    let owner = actor_for(&db, &ids.owner_user_id);
    users::set_password(&mut db, &owner, &ids.cashier_user_id, "matkhaumoi1").unwrap();
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, T0 + 1).unwrap_err(),
        "UNAUTHENTICATED"
    );
    assert!(session::login(&mut db, &ids.device_token, "thu_ngan", pw(), T0).is_err());
    session::login(
        &mut db,
        &ids.device_token,
        "thu_ngan",
        Credential::Password("matkhaumoi1".into()),
        T0,
    )
    .unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'user.password'"
        ),
        1
    );
}

#[test]
fn cashier_actor_has_role_permissions_and_discount_cap() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "thu_ngan", T0);
    let actor = auth_code(&mut db, &ids, &out.session_token, T0).unwrap();
    assert!(actor.permissions.contains(&Permission::SaleSell));
    assert!(!actor.permissions.contains(&Permission::ProductViewCost));
    assert_eq!(actor.discount_max_pct, Some(10));
    assert_eq!(out.permissions.len(), 7);

    let out = login(&mut db, &ids, "thu_kho", T0);
    let actor = auth_code(&mut db, &ids, &out.session_token, T0).unwrap();
    assert_eq!(actor.discount_max_pct, Some(0));

    let out = login(&mut db, &ids, "chu", T0);
    let actor = auth_code(&mut db, &ids, &out.session_token, T0).unwrap();
    assert_eq!(actor.permissions.len(), 30);
    assert_eq!(actor.discount_max_pct, Some(100));
}

#[test]
fn cashier_cannot_create_user() {
    let (mut db, ids) = seeded_db();
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let err = users::create_user(
        &mut db,
        &cashier,
        NewUser {
            username: "nv_moi".into(),
            display_name: "NV mới".into(),
            password: "matkhau123".into(),
            role_id: ids.cashier_role_id.clone(),
            pin: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "PERMISSION_DENIED");
    assert!(err.to_string().contains("system.users"));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM users"), 3);
}

#[test]
fn owner_role_locked_and_last_owner_protected() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let err = roles::update_role(
        &mut db,
        &owner,
        &ids.owner_role_id,
        None,
        Some(vec![PermissionGrant {
            permission: Permission::ProductView,
            value: None,
        }]),
    )
    .unwrap_err();
    assert_eq!(err.code(), "BUILTIN_ROLE_LOCKED");
    let err = roles::delete_role(&mut db, &owner, &ids.owner_role_id).unwrap_err();
    assert_eq!(err.code(), "BUILTIN_ROLE_LOCKED");
    let err = roles::delete_role(&mut db, &owner, &ids.cashier_role_id).unwrap_err();
    assert_eq!(err.code(), "BUILTIN_ROLE_LOCKED");

    let err = users::update_user(
        &mut db,
        &owner,
        &ids.owner_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "LAST_OWNER");
    let err = users::update_user(
        &mut db,
        &owner,
        &ids.owner_user_id,
        UserPatch {
            role_id: Some(ids.cashier_role_id.clone()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "LAST_OWNER");

    // Có chủ thứ hai thì khoá được chủ thứ nhất.
    let second = users::create_user(
        &mut db,
        &owner,
        NewUser {
            username: "chu2".into(),
            display_name: "Chủ 2".into(),
            password: "matkhau123".into(),
            role_id: ids.owner_role_id.clone(),
            pin: None,
        },
    )
    .unwrap();
    users::update_user(
        &mut db,
        &owner,
        &ids.owner_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let owner2 = actor_for(&db, &second.id);
    let err = users::update_user(
        &mut db,
        &owner2,
        &second.id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "LAST_OWNER");
}

#[test]
fn custom_role_grants_apply_after_relogin() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let role = roles::create_role(
        &mut db,
        &owner,
        "Quản lý ca",
        vec![
            PermissionGrant {
                permission: Permission::ReportSales,
                value: None,
            },
            PermissionGrant {
                permission: Permission::SaleDiscount,
                value: Some(30),
            },
        ],
    )
    .unwrap();
    assert!(!role.is_builtin);
    assert_eq!(role.permissions.len(), 2);

    let old = login(&mut db, &ids, "thu_kho", T0);
    assert!(!old.permissions.contains(&Permission::ReportSales));
    let info = users::update_user(
        &mut db,
        &owner,
        &ids.warehouse_user_id,
        UserPatch {
            role_id: Some(role.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(info.role_name, "Quản lý ca");
    assert_eq!(
        auth_code(&mut db, &ids, &old.session_token, T0).unwrap_err(),
        "UNAUTHENTICATED"
    );
    let new = login(&mut db, &ids, "thu_kho", T0);
    assert!(new.permissions.contains(&Permission::ReportSales));
    let actor = auth_code(&mut db, &ids, &new.session_token, T0).unwrap();
    assert_eq!(actor.discount_max_pct, Some(30));

    // Đổi quyền của vai trò huỷ phiên đang dùng nó.
    let updated = roles::update_role(
        &mut db,
        &owner,
        &role.id,
        Some("Quản lý ca 2".into()),
        Some(vec![PermissionGrant {
            permission: Permission::ProductView,
            value: None,
        }]),
    )
    .unwrap();
    assert_eq!(updated.name, "Quản lý ca 2");
    assert_eq!(updated.permissions.len(), 1);
    assert_eq!(
        auth_code(&mut db, &ids, &new.session_token, T0).unwrap_err(),
        "UNAUTHENTICATED"
    );
    let again = login(&mut db, &ids, "thu_kho", T0);
    assert_eq!(again.permissions, vec![Permission::ProductView]);

    // Xoá vai trò còn người dùng → VALIDATION_FAILED; hết người dùng thì xoá được.
    let err = roles::delete_role(&mut db, &owner, &role.id).unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
    users::update_user(
        &mut db,
        &owner,
        &ids.warehouse_user_id,
        UserPatch {
            role_id: Some(ids.warehouse_role_id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    roles::delete_role(&mut db, &owner, &role.id).unwrap();
    assert_eq!(roles::list_roles(&db, &owner).unwrap().len(), 3);
    for action in ["role.create", "role.update", "role.delete", "user.update"] {
        assert!(
            count(
                &db,
                &format!("SELECT COUNT(*) FROM audit_log WHERE action = '{action}'")
            ) >= 1,
            "thiếu audit {action}"
        );
    }
}

#[test]
fn builtin_rename_rules_follow_role_code() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let renamed = roles::update_role(
        &mut db,
        &owner,
        &ids.cashier_role_id,
        Some("Bán hàng".into()),
        None,
    )
    .unwrap();
    assert_eq!(renamed.name, "Bán hàng");
    assert!(renamed.is_builtin);
    // Đổi tên vai trò dựng sẵn không làm mất nhận diện chủ cửa hàng (khoá theo code, không theo tên).
    let err = roles::update_role(
        &mut db,
        &owner,
        &ids.owner_role_id,
        Some("Sếp".into()),
        None,
    )
    .unwrap_err();
    assert_eq!(err.code(), "BUILTIN_ROLE_LOCKED");
    let err = roles::delete_role(&mut db, &owner, &ids.cashier_role_id).unwrap_err();
    assert_eq!(err.code(), "BUILTIN_ROLE_LOCKED");
    // Vai trò tự tạo không mang code, nên không thể giả danh chủ cửa hàng bằng cách đặt tên.
    let fake = roles::create_role(&mut db, &owner, "Sếp", vec![]).unwrap();
    let fake_user = users::create_user(
        &mut db,
        &owner,
        NewUser {
            username: "nv_sep".into(),
            display_name: "Sếp giả".into(),
            password: "matkhau123".into(),
            role_id: fake.id,
            pin: None,
        },
    )
    .unwrap();
    let err = users::update_user(
        &mut db,
        &owner,
        &ids.owner_user_id,
        UserPatch {
            role_id: Some(ids.warehouse_role_id.clone()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code(), "LAST_OWNER");
    assert_eq!(fake_user.role_name, "Sếp");
}

#[test]
fn authenticate_does_not_churn_change_log() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    let before = count(&db, "SELECT COUNT(*) FROM change_log");
    for i in 1..=3 {
        auth_code(&mut db, &ids, &out.session_token, T0 + i * MIN).unwrap();
    }
    assert_eq!(count(&db, "SELECT COUNT(*) FROM change_log"), before);
}

#[test]
fn login_locks_after_five_failures_and_recovers() {
    let (mut db, ids) = seeded_db();
    let bad = || Credential::Password("sai-mat-khau".into());
    for _ in 0..5 {
        let err = session::login(&mut db, &ids.device_token, "chu", bad(), T0).unwrap_err();
        assert_eq!(err.code(), "INVALID_CREDENTIALS");
    }
    // Đang khoá: mật khẩu đúng cũng bị từ chối, trả thời gian chờ.
    let err = session::login(&mut db, &ids.device_token, "chu", pw(), T0 + MIN).unwrap_err();
    assert_eq!(err.code(), "LOGIN_LOCKED");
    assert_eq!(
        err,
        pos_core::error::CoreError::LoginLocked {
            retry_after_secs: 240
        }
    );
    // Người khác trên cùng thiết bị không bị ảnh hưởng.
    session::login(&mut db, &ids.device_token, "thu_ngan", pw(), T0 + MIN).unwrap();
    // Hết 5 phút kể từ lần sai thứ 5 thì đăng nhập lại được và bộ đếm về 0.
    let out = session::login(&mut db, &ids.device_token, "chu", pw(), T0 + 5 * MIN + 1000);
    assert!(out.is_ok());
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM login_attempts WHERE username = 'chu'"
        ),
        0
    );
}

#[test]
fn login_counts_unknown_usernames_and_resets_on_success() {
    let (mut db, ids) = seeded_db();
    for _ in 0..5 {
        let _ = session::login(&mut db, &ids.device_token, "ghost", pw(), T0);
    }
    let err = session::login(&mut db, &ids.device_token, "ghost", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "LOGIN_LOCKED");

    // 4 lần sai rồi đúng thì reset; thêm 4 lần sai nữa vẫn chưa khoá.
    for _ in 0..4 {
        let _ = session::login(
            &mut db,
            &ids.device_token,
            "thu_kho",
            Credential::Password("sai-mat-khau".into()),
            T0,
        );
    }
    login(&mut db, &ids, "thu_kho", T0);
    for _ in 0..4 {
        let err = session::login(
            &mut db,
            &ids.device_token,
            "thu_kho",
            Credential::Password("sai-mat-khau".into()),
            T0,
        )
        .unwrap_err();
        assert_eq!(err.code(), "INVALID_CREDENTIALS");
    }
}

#[test]
fn oversized_credentials_rejected_without_hashing() {
    let (mut db, ids) = seeded_db();
    let err = session::login(
        &mut db,
        &ids.device_token,
        "chu",
        Credential::Password("a".repeat(10_000)),
        T0,
    )
    .unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
    let err = session::login(
        &mut db,
        &ids.device_token,
        "chu",
        Credential::Pin("1234567".into()),
        T0,
    )
    .unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
    let owner = actor_for(&db, &ids.owner_user_id);
    let err =
        users::set_password(&mut db, &owner, &ids.cashier_user_id, &"a".repeat(129)).unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
    users::set_password(&mut db, &owner, &ids.cashier_user_id, &"a".repeat(128)).unwrap();
}

/// Tạo vai trò "Quản lý" có `system.users` (không phải chủ) và gán cho `thu_kho`.
fn manager_actor(db: &mut Db, ids: &SeedIds, discount: Option<i64>) -> Actor {
    let owner = actor_for(db, &ids.owner_user_id);
    // Có `system.users` và đủ quyền của vai trò thu ngân (trừ giảm giá), nhưng không có
    // `report.profit`.
    let mut grants: Vec<PermissionGrant> = [
        Permission::SystemUsers,
        Permission::ProductView,
        Permission::SaleSell,
        Permission::SaleReturn,
        Permission::PartnerView,
        Permission::PartnerEdit,
        Permission::CashShift,
    ]
    .into_iter()
    .map(|permission| PermissionGrant {
        permission,
        value: None,
    })
    .collect();
    if let Some(v) = discount {
        grants.push(PermissionGrant {
            permission: Permission::SaleDiscount,
            value: Some(v),
        });
    }
    let role = roles::create_role(db, &owner, "Quản lý", grants).unwrap();
    users::update_user(
        db,
        &owner,
        &ids.warehouse_user_id,
        UserPatch {
            role_id: Some(role.id),
            ..Default::default()
        },
    )
    .unwrap();
    actor_for(db, &ids.warehouse_user_id)
}

fn denied_users(r: Result<impl std::fmt::Debug, pos_core::error::CoreError>) {
    let err = r.unwrap_err();
    assert_eq!(err.code(), "PERMISSION_DENIED");
    assert!(err.to_string().contains("system.users"), "{err}");
}

#[test]
fn non_owner_with_system_users_cannot_escalate() {
    let (mut db, ids) = seeded_db();
    let mgr = manager_actor(&mut db, &ids, Some(10));

    denied_users(users::set_password(
        &mut db,
        &mgr,
        &ids.owner_user_id,
        "matkhaumoi1",
    ));
    denied_users(users::set_pin(
        &mut db,
        &mgr,
        &ids.owner_user_id,
        Some("1234".into()),
    ));
    denied_users(users::update_user(
        &mut db,
        &mgr,
        &ids.owner_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    ));
    denied_users(users::update_user(
        &mut db,
        &mgr,
        &ids.cashier_user_id,
        UserPatch {
            role_id: Some(ids.owner_role_id.clone()),
            ..Default::default()
        },
    ));
    denied_users(users::create_user(
        &mut db,
        &mgr,
        NewUser {
            username: "chu_gia".into(),
            display_name: "Chủ giả".into(),
            password: "matkhau123".into(),
            role_id: ids.owner_role_id.clone(),
            pin: None,
        },
    ));
    // Quyền mà người quản lý không có.
    denied_users(roles::create_role(
        &mut db,
        &mgr,
        "Xem lãi",
        vec![PermissionGrant {
            permission: Permission::ReportProfit,
            value: None,
        }],
    ));
    // Mức giảm giá vượt mức của họ (10%); "không giới hạn" (None) bị từ chối ở bước kiểm tra giá trị.
    let disc = |v| {
        vec![PermissionGrant {
            permission: Permission::SaleDiscount,
            value: v,
        }]
    };
    denied_users(roles::create_role(&mut db, &mgr, "Giảm 20", disc(Some(20))));
    denied_users(roles::update_role(
        &mut db,
        &mgr,
        &ids.cashier_role_id,
        None,
        Some(vec![PermissionGrant {
            permission: Permission::ReportProfit,
            value: None,
        }]),
    ));
    // Chủ vẫn nguyên vẹn.
    login(&mut db, &ids, "chu", T0);

    // Việc thuộc phạm vi người không phải chủ thì làm được.
    roles::create_role(&mut db, &mgr, "Giảm 10", disc(Some(10))).unwrap();
    let created = users::create_user(
        &mut db,
        &mgr,
        NewUser {
            username: "nv_ban".into(),
            display_name: "NV bán".into(),
            password: "matkhau123".into(),
            role_id: ids.cashier_role_id.clone(),
            pin: None,
        },
    )
    .unwrap();
    users::set_password(&mut db, &mgr, &created.id, "matkhaumoi1").unwrap();
    users::set_password(&mut db, &mgr, &ids.cashier_user_id, "matkhaumoi1").unwrap();
    users::update_user(
        &mut db,
        &mgr,
        &ids.cashier_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn non_owner_cannot_assign_role_beyond_own_permissions() {
    let (mut db, ids) = seeded_db();
    let mgr = manager_actor(&mut db, &ids, Some(10));
    let owner = actor_for(&db, &ids.owner_user_id);
    let grant = |permission, value| PermissionGrant { permission, value };
    let profit = roles::create_role(
        &mut db,
        &owner,
        "Xem lãi",
        vec![grant(Permission::ReportProfit, None)],
    )
    .unwrap();
    let big_discount = roles::create_role(
        &mut db,
        &owner,
        "Giảm 50",
        vec![grant(Permission::SaleDiscount, Some(50))],
    )
    .unwrap();
    for role in [&profit, &big_discount] {
        denied_users(users::update_user(
            &mut db,
            &mgr,
            &ids.cashier_user_id,
            UserPatch {
                role_id: Some(role.id.clone()),
                ..Default::default()
            },
        ));
        denied_users(users::update_user(
            &mut db,
            &mgr,
            mgr.user_id.as_deref().unwrap(),
            UserPatch {
                role_id: Some(role.id.clone()),
                ..Default::default()
            },
        ));
        denied_users(users::create_user(
            &mut db,
            &mgr,
            NewUser {
                username: "nv_moi".into(),
                display_name: "NV".into(),
                password: "matkhau123".into(),
                role_id: role.id.clone(),
                pin: None,
            },
        ));
    }
    // Vai trò chỉ gồm quyền người quản lý có thì gán được.
    let ok = roles::create_role(
        &mut db,
        &owner,
        "Chỉ xem hàng",
        vec![grant(Permission::ProductView, None)],
    )
    .unwrap();
    users::update_user(
        &mut db,
        &mgr,
        &ids.cashier_user_id,
        UserPatch {
            role_id: Some(ok.id),
            ..Default::default()
        },
    )
    .unwrap();
    // Chủ không bị giới hạn.
    users::update_user(
        &mut db,
        &owner,
        &ids.cashier_user_id,
        UserPatch {
            role_id: Some(profit.id),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn user_validation_rules() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let new = |username: &str, pin: Option<&str>| NewUser {
        username: username.into(),
        display_name: "NV".into(),
        password: "matkhau123".into(),
        role_id: ids.cashier_role_id.clone(),
        pin: pin.map(String::from),
    };
    for bad in ["ab", "Viet Hoa", "CHU_HOA", "co-gach"] {
        let err = users::create_user(&mut db, &owner, new(bad, None)).unwrap_err();
        assert_eq!(err.code(), "VALIDATION_FAILED", "{bad}");
    }
    let err = users::create_user(&mut db, &owner, new("chu", None)).unwrap_err();
    assert_eq!(err.code(), "VALIDATION_FAILED");
    for bad_pin in ["123", "1234567", "12a4"] {
        let err = users::create_user(&mut db, &owner, new("nv_pin", Some(bad_pin))).unwrap_err();
        assert_eq!(err.code(), "VALIDATION_FAILED", "{bad_pin}");
        let err = users::set_pin(
            &mut db,
            &owner,
            &ids.cashier_user_id,
            Some(bad_pin.to_string()),
        )
        .unwrap_err();
        assert_eq!(err.code(), "VALIDATION_FAILED");
    }
    let mut short = new("nv_ngan", None);
    short.password = "ngan123".into();
    assert!(users::create_user(&mut db, &owner, short).is_err());
    let created = users::create_user(&mut db, &owner, new("nv.moi_1", Some("654321"))).unwrap();
    assert!(created.has_pin && created.active);
    assert_eq!(users::list_users(&db, &owner).unwrap().len(), 4);
    users::set_pin(&mut db, &owner, &created.id, None).unwrap();
    let list = users::list_users(&db, &owner).unwrap();
    assert!(!list.iter().find(|u| u.id == created.id).unwrap().has_pin);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'user.create'"
        ),
        1
    );
}

/// Người quản lý riêng (không phải `thu_kho`): có `system.users` nhưng không có
/// `product.view_cost`.
fn separate_manager(db: &mut Db, ids: &SeedIds) -> Actor {
    let owner = actor_for(db, &ids.owner_user_id);
    let mut grants: Vec<PermissionGrant> = [
        Permission::SystemUsers,
        Permission::ProductView,
        Permission::SaleSell,
        Permission::SaleReturn,
        Permission::PartnerView,
        Permission::PartnerEdit,
        Permission::CashShift,
    ]
    .into_iter()
    .map(|permission| PermissionGrant {
        permission,
        value: None,
    })
    .collect();
    grants.push(PermissionGrant {
        permission: Permission::SaleDiscount,
        value: Some(10),
    });
    let role = roles::create_role(db, &owner, "Quản lý riêng", grants).unwrap();
    let u = users::create_user(
        db,
        &owner,
        NewUser {
            username: "quan_ly".into(),
            display_name: "Quản lý".into(),
            password: "matkhau123".into(),
            role_id: role.id,
            pin: None,
        },
    )
    .unwrap();
    actor_for(db, &u.id)
}

#[test]
fn non_owner_cannot_take_over_user_with_wider_role() {
    let (mut db, ids) = seeded_db();
    let mgr = separate_manager(&mut db, &ids);

    // thu_kho có quyền xem giá vốn mà quản lý không có.
    denied_users(users::set_password(
        &mut db,
        &mgr,
        &ids.warehouse_user_id,
        "matkhaumoi1",
    ));
    denied_users(users::set_pin(
        &mut db,
        &mgr,
        &ids.warehouse_user_id,
        Some("1234".into()),
    ));
    denied_users(users::update_user(
        &mut db,
        &mgr,
        &ids.warehouse_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    ));
    // Người dùng trong phạm vi (thu ngân) thì được.
    users::set_password(&mut db, &mgr, &ids.cashier_user_id, "matkhaumoi1").unwrap();
    users::set_pin(&mut db, &mgr, &ids.cashier_user_id, Some("1234".into())).unwrap();
    users::update_user(
        &mut db,
        &mgr,
        &ids.cashier_user_id,
        UserPatch {
            active: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn set_pin_revokes_target_sessions() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let out = login(&mut db, &ids, "thu_ngan", T0);
    assert!(auth_code(&mut db, &ids, &out.session_token, T0 + 1).is_ok());
    users::set_pin(&mut db, &owner, &ids.cashier_user_id, Some("4321".into())).unwrap();
    assert_eq!(
        auth_code(&mut db, &ids, &out.session_token, T0 + 2).unwrap_err(),
        "UNAUTHENTICATED"
    );
}

#[test]
fn sale_discount_grant_requires_value() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let grant = |value| {
        vec![PermissionGrant {
            permission: Permission::SaleDiscount,
            value,
        }]
    };
    for bad in [None, Some(101), Some(-1)] {
        let e = roles::create_role(&mut db, &owner, "Giảm giá", grant(bad)).unwrap_err();
        assert_eq!(e.code(), "VALIDATION_FAILED", "{bad:?}");
    }
    let e = roles::update_role(
        &mut db,
        &owner,
        &ids.cashier_role_id,
        None,
        Some(grant(None)),
    )
    .unwrap_err();
    assert_eq!(e.code(), "VALIDATION_FAILED");
    roles::create_role(&mut db, &owner, "Giảm giá", grant(Some(100))).unwrap();
}

#[test]
fn authenticate_throttles_writes_to_once_per_minute() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    let state = |db: &Db| -> (String, String) {
        let exp: String = db
            .conn()
            .query_row("SELECT expires_at FROM sessions", [], |r| r.get(0))
            .unwrap();
        let seen: String = db
            .conn()
            .query_row(
                "SELECT last_seen_at FROM device_presence WHERE device_id = ?1",
                [&ids.device_id],
                |r| r.get(0),
            )
            .unwrap();
        (exp, seen)
    };
    let at_login = state(&db);

    // Trong vòng 60 giây: không ghi lại gì.
    auth_code(&mut db, &ids, &out.session_token, T0 + 30_000).unwrap();
    auth_code(&mut db, &ids, &out.session_token, T0 + 59_000).unwrap();
    assert_eq!(state(&db), at_login);

    // Quá 60 giây: phiên và hiện diện trượt theo.
    auth_code(&mut db, &ids, &out.session_token, T0 + 61_000).unwrap();
    let after = state(&db);
    assert_ne!(after.0, at_login.0);
    assert_ne!(after.1, at_login.1);
    // Và hạn mới thực sự là now + 12h (phiên vẫn sống ở mốc 12h sau lần gọi này).
    auth_code(&mut db, &ids, &out.session_token, T0 + 61_000 + 11 * HOUR).unwrap();
}

// ===== Đăng nhập ba pha (argon2 ngoài khoá DB) =====

fn failures(db: &Db, user: &str) -> i64 {
    db.conn()
        .query_row(
            "SELECT COALESCE(MAX(failures), 0) FROM login_attempts WHERE username = ?1",
            [user],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn login_finish_rejects_if_password_changed_between_phases() {
    let (mut db, ids) = seeded_db();
    let cred = pw();
    let ch = session::login_begin(&db, &ids.device_token, "thu_ngan", &cred, T0).unwrap();
    // Trong lúc argon2 đang chạy (ngoài khoá), chủ đổi mật khẩu của thu ngân.
    let owner = actor_for(&db, &ids.owner_user_id);
    users::set_password(&mut db, &owner, &ids.cashier_user_id, "matkhau456").unwrap();
    assert!(session::login_verify(&ch, &cred));
    let sessions_before = count(&db, "SELECT COUNT(*) FROM sessions");
    let err = session::login_finish(&mut db, ch, true, T0).unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM sessions"), sessions_before);
    assert_eq!(failures(&db, "thu_ngan"), 0);
    // Mật khẩu mới đăng nhập được.
    session::login(
        &mut db,
        &ids.device_token,
        "thu_ngan",
        Credential::Password("matkhau456".into()),
        T0,
    )
    .unwrap();
}

#[test]
fn login_finish_rejects_user_locked_between_phases() {
    let (mut db, ids) = seeded_db();
    let cred = pw();
    let ch = session::login_begin(&db, &ids.device_token, "thu_ngan", &cred, T0).unwrap();
    let owner = actor_for(&db, &ids.owner_user_id);
    users::update_user(
        &mut db,
        &owner,
        &ids.cashier_user_id,
        UserPatch {
            active: Some(false),
            ..UserPatch::default()
        },
    )
    .unwrap();
    let verified = session::login_verify(&ch, &cred);
    let err = session::login_finish(&mut db, ch, verified, T0).unwrap_err();
    assert_eq!(err.code(), "INVALID_CREDENTIALS");
    assert_eq!(failures(&db, "thu_ngan"), 0);
}

#[test]
fn login_finish_rechecks_lock() {
    let (mut db, ids) = seeded_db();
    let cred = pw();
    let ch = session::login_begin(&db, &ids.device_token, "chu", &cred, T0).unwrap();
    // Trong lúc đó, 5 lần sai khác cùng (thiết bị, tên đăng nhập).
    for _ in 0..5 {
        let _ = session::login(
            &mut db,
            &ids.device_token,
            "chu",
            Credential::Password("sai-mat-khau".into()),
            T0,
        );
    }
    let err = session::login_finish(&mut db, ch, true, T0 + 1000).unwrap_err();
    assert_eq!(err.code(), "LOGIN_LOCKED");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM sessions"), 0);
}

#[test]
fn failures_counted_via_finish() {
    let (mut db, ids) = seeded_db();
    let bad = Credential::Password("sai-mat-khau".into());
    for i in 0..5 {
        let ch = session::login_begin(&db, &ids.device_token, "thu_kho", &bad, T0).unwrap();
        let verified = session::login_verify(&ch, &bad);
        assert!(!verified);
        let err = session::login_finish(&mut db, ch, verified, T0).unwrap_err();
        assert_eq!(err.code(), "INVALID_CREDENTIALS");
        assert_eq!(failures(&db, "thu_kho"), i + 1);
    }
    let err = session::login_begin(&db, &ids.device_token, "thu_kho", &pw(), T0).unwrap_err();
    assert_eq!(err.code(), "LOGIN_LOCKED");
}

#[test]
fn login_begin_writes_nothing_and_verify_handles_missing_hash() {
    let (mut db, ids) = seeded_db();
    // PIN chưa đặt, user không tồn tại, đầu vào quá dài: verify luôn false.
    for (user, cred) in [
        ("thu_ngan", Credential::Pin("1234".into())),
        ("ghost", pw()),
        ("chu", Credential::Password("a".repeat(129))),
    ] {
        let ch = session::login_begin(&db, &ids.device_token, user, &cred, T0).unwrap();
        assert!(!session::login_verify(&ch, &cred), "{user}");
    }
    assert_eq!(count(&db, "SELECT COUNT(*) FROM login_attempts"), 0);
    let err = session::login_begin(&db, "token-sai", "chu", &pw(), T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    // Đúng mật khẩu: finish tạo phiên dùng được.
    let ch = session::login_begin(&db, &ids.device_token, "chu", &pw(), T0).unwrap();
    assert!(session::login_verify(&ch, &pw()));
    let out = session::login_finish(&mut db, ch, true, T0).unwrap();
    assert!(auth_code(&mut db, &ids, &out.session_token, T0).is_ok());
}

// ===== M4: thu hồi thiết bị, phiên dùng từ thiết bị khác =====

#[test]
fn authenticate_rejects_revoked_device() {
    let (mut db, ids) = seeded_db();
    let (d, token) = add_paired_device(&mut db, "Quầy 1");
    let s = session::login(&mut db, &token, "thu_ngan", pw(), T0)
        .unwrap()
        .session_token;
    session::authenticate(&mut db, &token, &s, T0).unwrap();
    let owner = actor_for(&db, &ids.owner_user_id);
    revoke_device(&mut db, &owner, &d, T0).unwrap();
    let err = session::authenticate(&mut db, &token, &s, T0 + MIN).unwrap_err();
    assert_eq!(err.code(), "DEVICE_REVOKED");
    let err = session::login(&mut db, &token, "thu_ngan", pw(), T0 + MIN).unwrap_err();
    assert_eq!(err.code(), "DEVICE_REVOKED");
    // Máy chính không bị ảnh hưởng.
    let main = login(&mut db, &ids, "chu", T0 + MIN);
    assert!(auth_code(&mut db, &ids, &main.session_token, T0 + MIN).is_ok());
}

#[test]
fn session_from_other_device_is_rejected() {
    let (mut db, _ids) = seeded_db();
    let (_, t1) = add_paired_device(&mut db, "Quầy 1");
    let (_, t2) = add_paired_device(&mut db, "Quầy 2");
    let s = session::login(&mut db, &t1, "thu_ngan", pw(), T0)
        .unwrap()
        .session_token;
    let err = session::authenticate(&mut db, &t2, &s, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    // Phiên không bị xoá và vẫn dùng được trên thiết bị gốc.
    let hash = sha256_hex(&s);
    assert_eq!(
        count(
            &db,
            &format!("SELECT COUNT(*) FROM sessions WHERE token_hash = '{hash}'")
        ),
        1
    );
    session::authenticate(&mut db, &t1, &s, T0 + MIN).unwrap();
}

#[test]
fn session_status_is_read_only() {
    let (mut db, ids) = seeded_db();
    let out = login(&mut db, &ids, "chu", T0);
    let hash = sha256_hex(&out.session_token);
    let snapshot = |db: &Db| -> (String, String) {
        let expires: String = db
            .conn()
            .query_row(
                "SELECT expires_at FROM sessions WHERE token_hash = ?1",
                [&hash],
                |r| r.get(0),
            )
            .unwrap();
        let seen: String = db
            .conn()
            .query_row(
                "SELECT last_seen_at FROM device_presence WHERE device_id = ?1",
                [&ids.device_id],
                |r| r.get(0),
            )
            .unwrap();
        (expires, seen)
    };
    let before = snapshot(&db);
    session::session_status(&db, &ids.device_id, &hash, T0 + 2 * HOUR).unwrap();
    assert_eq!(snapshot(&db), before);
    // Thiết bị lạ hoặc phiên lạ.
    let err = session::session_status(&db, "khong-co", &hash, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    let err = session::session_status(&db, &ids.device_id, "abc", T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    // Hết hạn (12 giờ không gia hạn) → UNAUTHENTICATED, phiên không bị xoá.
    let err = session::session_status(&db, &ids.device_id, &hash, T0 + 13 * HOUR).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    assert_eq!(snapshot(&db), before);

    let (d, token) = add_paired_device(&mut db, "Quầy 1");
    let s = session::login(&mut db, &token, "thu_ngan", pw(), T0)
        .unwrap()
        .session_token;
    let s_hash = sha256_hex(&s);
    session::session_status(&db, &d, &s_hash, T0).unwrap();
    // Phiên của quầy không hợp lệ trên máy chính.
    let err = session::session_status(&db, &ids.device_id, &s_hash, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    let owner = actor_for(&db, &ids.owner_user_id);
    revoke_device(&mut db, &owner, &d, T0).unwrap();
    let err = session::session_status(&db, &d, &s_hash, T0).unwrap_err();
    assert_eq!(err.code(), "DEVICE_REVOKED");
}
