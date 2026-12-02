//! Thiết bị: mã ghép nối, ghép nối / ghép lại, thu hồi, cấp lại token máy chính, hiện diện.

use pos_core::auth::Actor;
use pos_core::auth::devices::{
    self, DeviceKind, PairInput, Paired, cancel_pairing_code, check_main_token, issue_pairing_code,
    list_devices, pair, record_presence, reissue_main_token, rename_device, revoke_device,
};
use pos_core::auth::session::{self, Credential};
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::auth::token::sha256_hex;
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::sales::printer::{self, Paper, PrinterConfig, PrinterKind};
use pos_core::testing::{SEED_PASSWORD, SeedIds, actor_for, actor_on, seeded_db};

const T0: i64 = 1_800_000_000_000;
const SEC: i64 = 1000;
const MIN: i64 = 60 * SEC;

fn pw() -> Credential {
    Credential::Password(SEED_PASSWORD.into())
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// `(field, reason)` của lỗi `VALIDATION_FAILED`; lỗi khác thì panic.
fn invalid(e: CoreError) -> (String, String) {
    match e {
        CoreError::ValidationFailed { field, reason } => (field, reason),
        other => panic!("mong đợi VALIDATION_FAILED, nhận {other:?}"),
    }
}

fn owner(db: &Db, ids: &SeedIds) -> Actor {
    actor_for(db, &ids.owner_user_id)
}

fn issue(db: &mut Db, ids: &SeedIds, replace: Option<&str>, now: i64) -> String {
    let actor = owner(db, ids);
    issue_pairing_code(db, &actor, replace, now).unwrap().code
}

fn input(code: &str, name: &str) -> PairInput {
    PairInput {
        code: code.into(),
        name: name.into(),
        kind: DeviceKind::Counter,
    }
}

fn pair_new(db: &mut Db, ids: &SeedIds, name: &str, now: i64) -> Paired {
    let code = issue(db, ids, None, now);
    pair(db, input(&code, name), now).unwrap()
}

/// Một mã 6 số khác `code`.
fn wrong(code: &str) -> String {
    let n: u32 = code.parse().unwrap();
    format!("{:06}", (n + 1) % 1_000_000)
}

fn failures(db: &Db) -> i64 {
    count(db, "SELECT COALESCE(MAX(failures), 0) FROM pairing_codes")
}

#[test]
fn pair_with_valid_code_creates_counter_device_and_token_works() {
    let (mut db, ids) = seeded_db();
    let code = issue(&mut db, &ids, None, T0);
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    let p = pair(&mut db, input(&code, "  Quầy 1 "), T0 + SEC).unwrap();
    assert_eq!(p.name, "Quầy 1");
    assert_eq!(p.kind, DeviceKind::Counter);
    assert!(!p.replaced);
    assert_eq!(p.store_id, ids.store_id);
    assert_eq!(p.store_name, "Tạp hoá Test");
    session::login(&mut db, &p.device_token, "thu_ngan", pw(), T0 + SEC).unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM devices"), 2);
    let stored: String = db
        .conn()
        .query_row(
            "SELECT token_hash FROM devices WHERE id = ?1",
            [&p.device_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(stored, p.device_token);
    assert_eq!(stored, sha256_hex(&p.device_token));
    let info = devices::device_info(&db, &p.device_id).unwrap();
    assert_eq!(info.kind, DeviceKind::Counter);
    assert_eq!(info.revoked_at, None);
    // Mã đã bị xoá sau khi dùng.
    let (field, reason) = invalid(pair(&mut db, input(&code, "Quầy 2"), T0 + SEC).unwrap_err());
    assert_eq!(field, "code");
    assert!(reason.contains("chưa có mã"), "{reason}");
    // Audit ghi người tạo mã, không ghi mã.
    let (user, after): (Option<String>, String) = db
        .conn()
        .query_row(
            "SELECT user_id, after_json FROM audit_log WHERE action = 'device.pair'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(user.as_deref(), Some(ids.owner_user_id.as_str()));
    assert!(!after.contains(&code));
    let issued: String = db
        .conn()
        .query_row(
            "SELECT COALESCE(after_json, '') FROM audit_log WHERE action = 'device.pairing_code'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!issued.contains(&code), "{issued}");
}

#[test]
fn pairing_code_expires_after_5_minutes() {
    let (mut db, ids) = seeded_db();
    let code = issue(&mut db, &ids, None, T0);
    let (field, reason) =
        invalid(pair(&mut db, input(&code, "Quầy 1"), T0 + 5 * MIN + 1).unwrap_err());
    assert_eq!(field, "code");
    assert!(reason.contains("hết hạn"), "{reason}");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM pairing_codes"), 0);

    let code = issue(&mut db, &ids, None, T0);
    pair(&mut db, input(&code, "Quầy 1"), T0 + 4 * MIN + 59 * SEC).unwrap();
}

#[test]
fn pairing_code_burns_after_five_failures() {
    let (mut db, ids) = seeded_db();
    let code = issue(&mut db, &ids, None, T0);
    let bad = wrong(&code);
    for i in 1..=4 {
        let (field, reason) = invalid(pair(&mut db, input(&bad, "Quầy 1"), T0).unwrap_err());
        assert_eq!(field, "code");
        assert!(reason.contains("không đúng"), "{reason}");
        // Lần sai đã được commit dù pair trả lỗi.
        assert_eq!(failures(&db), i);
    }
    let (_, reason) = invalid(pair(&mut db, input(&bad, "Quầy 1"), T0).unwrap_err());
    assert!(reason.contains("nhập sai quá 5 lần"), "{reason}");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM pairing_codes"), 0);
    let (_, reason) = invalid(pair(&mut db, input(&code, "Quầy 1"), T0).unwrap_err());
    assert!(reason.contains("chưa có mã"), "{reason}");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM devices"), 1);
}

#[test]
fn issuing_new_code_invalidates_old() {
    let (mut db, ids) = seeded_db();
    let a = issue(&mut db, &ids, None, T0);
    let mut b = issue(&mut db, &ids, None, T0);
    while b == a {
        b = issue(&mut db, &ids, None, T0);
    }
    assert_eq!(count(&db, "SELECT COUNT(*) FROM pairing_codes"), 1);
    let (_, reason) = invalid(pair(&mut db, input(&a, "Quầy 1"), T0).unwrap_err());
    assert!(reason.contains("không đúng"), "{reason}");
    pair(&mut db, input(&b, "Quầy 1"), T0).unwrap();
}

#[test]
fn malformed_code_and_bad_name_kind_rejected_without_counting() {
    let (mut db, ids) = seeded_db();
    let code = issue(&mut db, &ids, None, T0);
    for bad in ["12345", "12a456", "1234567", ""] {
        let (field, reason) = invalid(pair(&mut db, input(bad, "Quầy 1"), T0).unwrap_err());
        assert_eq!(field, "code", "{bad}");
        assert_eq!(reason, "mã gồm 6 chữ số");
    }
    assert_eq!(failures(&db), 0);
    for name in ["", "   ", "a".repeat(51).as_str()] {
        let (field, _) = invalid(pair(&mut db, input(&code, name), T0).unwrap_err());
        assert_eq!(field, "name", "{name:?}");
    }
    let main = PairInput {
        kind: DeviceKind::Main,
        ..input(&code, "Máy 2")
    };
    let (field, _) = invalid(pair(&mut db, main, T0).unwrap_err());
    assert_eq!(field, "kind");
    assert_eq!(failures(&db), 0);
    // Tên đúng 50 ký tự vẫn nhận; mã vẫn còn.
    pair(&mut db, input(&code, &"ầ".repeat(50)), T0).unwrap();
}

#[test]
fn issue_needs_system_devices() {
    let (mut db, ids) = seeded_db();
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let err = issue_pairing_code(&mut db, &cashier, None, T0).unwrap_err();
    assert_eq!(
        err,
        CoreError::PermissionDenied {
            permission: "system.devices".into()
        }
    );
    for err in [
        cancel_pairing_code(&mut db, &cashier).unwrap_err(),
        list_devices(&db, &cashier).unwrap_err(),
        rename_device(&mut db, &cashier, &ids.device_id, "X").unwrap_err(),
        revoke_device(&mut db, &cashier, &ids.device_id, T0).unwrap_err(),
    ] {
        assert_eq!(err.code(), "PERMISSION_DENIED");
    }
    // Không ghép lại được máy chính hay thiết bị không có.
    let owner = owner(&db, &ids);
    for target in [ids.device_id.as_str(), "khong-co"] {
        let (field, _) =
            invalid(issue_pairing_code(&mut db, &owner, Some(target), T0).unwrap_err());
        assert_eq!(field, "replace_device_id");
    }
}

#[test]
fn cancel_removes_active_code() {
    let (mut db, ids) = seeded_db();
    let code = issue(&mut db, &ids, None, T0);
    let actor = owner(&db, &ids);
    cancel_pairing_code(&mut db, &actor).unwrap();
    let (_, reason) = invalid(pair(&mut db, input(&code, "Quầy 1"), T0).unwrap_err());
    assert!(reason.contains("chưa có mã"), "{reason}");
}

#[test]
fn repair_replaces_token_keeps_device_id_and_unrevokes() {
    let (mut db, ids) = seeded_db();
    let first = pair_new(&mut db, &ids, "Quầy 1", T0);
    let d = first.device_id.clone();
    let old_session = session::login(&mut db, &first.device_token, "thu_ngan", pw(), T0)
        .unwrap()
        .session_token;
    let actor = owner(&db, &ids);
    revoke_device(&mut db, &actor, &d, T0).unwrap();

    let code = issue(&mut db, &ids, Some(&d), T0);
    let again = pair(&mut db, input(&code, "Quầy 1 mới"), T0 + SEC).unwrap();
    assert_eq!(again.device_id, d);
    assert!(again.replaced);
    let info = devices::device_info(&db, &d).unwrap();
    assert_eq!(info.revoked_at, None);
    assert_eq!(info.name, "Quầy 1 mới");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM devices"), 2);
    let err = session::login(&mut db, &first.device_token, "thu_ngan", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    let err = session::authenticate(&mut db, &again.device_token, &old_session, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    let s2 = session::login(&mut db, &again.device_token, "thu_ngan", pw(), T0)
        .unwrap()
        .session_token;

    // Ghép lại khi chưa thu hồi: phiên đang có của thiết bị cũng bị xoá.
    let code = issue(&mut db, &ids, Some(&d), T0);
    let third = pair(&mut db, input(&code, "Quầy 1"), T0 + 2 * SEC).unwrap();
    assert_eq!(third.device_id, d);
    assert_eq!(
        count(
            &db,
            &format!("SELECT COUNT(*) FROM sessions WHERE device_id = '{d}'")
        ),
        0
    );
    let err = session::authenticate(&mut db, &third.device_token, &s2, T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");

    // Ghép lại phải đúng loại thiết bị; lỗi thì mã còn nguyên.
    let code = issue(&mut db, &ids, Some(&d), T0);
    let mobile = PairInput {
        kind: DeviceKind::Mobile,
        ..input(&code, "Điện thoại")
    };
    let (field, _) = invalid(pair(&mut db, mobile, T0).unwrap_err());
    assert_eq!(field, "kind");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM pairing_codes"), 1);
}

#[test]
fn revoke_deletes_sessions_not_main_not_self() {
    let (mut db, ids) = seeded_db();
    let d = pair_new(&mut db, &ids, "Quầy 1", T0);
    session::login(&mut db, &d.device_token, "thu_ngan", pw(), T0).unwrap();
    session::login(&mut db, &d.device_token, "chu", pw(), T0).unwrap();
    let on_main = owner(&db, &ids);
    let on_d = actor_on(&db, &ids.owner_user_id, &d.device_id);

    let (field, _) = invalid(revoke_device(&mut db, &on_main, &ids.device_id, T0).unwrap_err());
    assert_eq!(field, "id");
    let (field, _) = invalid(revoke_device(&mut db, &on_d, &d.device_id, T0).unwrap_err());
    assert_eq!(field, "id");
    assert_eq!(
        revoke_device(&mut db, &on_main, "khong-co", T0).unwrap_err(),
        CoreError::NotFound
    );

    // Mã ghép lại đang trỏ tới thiết bị bị huỷ theo.
    issue(&mut db, &ids, Some(&d.device_id), T0);
    let info = revoke_device(&mut db, &on_main, &d.device_id, T0).unwrap();
    assert!(info.revoked_at.is_some());
    let sql = format!(
        "SELECT COUNT(*) FROM sessions WHERE device_id = '{}'",
        d.device_id
    );
    assert_eq!(count(&db, &sql), 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM pairing_codes"), 0);
    let updated = |db: &Db| -> String {
        db.conn()
            .query_row(
                "SELECT updated_at || row_version FROM devices WHERE id = ?1",
                [&d.device_id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let before = updated(&db);
    let again = revoke_device(&mut db, &on_main, &d.device_id, T0 + MIN).unwrap();
    assert_eq!(again.revoked_at, info.revoked_at);
    assert_eq!(updated(&db), before);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device.revoke'"
        ),
        1
    );
    // Thiết bị bị thu hồi vẫn hiện trong danh sách.
    assert_eq!(list_devices(&db, &on_main).unwrap().len(), 2);
}

#[test]
fn rename_device_validates_and_audits() {
    let (mut db, ids) = seeded_db();
    let d = pair_new(&mut db, &ids, "Quầy 1", T0);
    let actor = owner(&db, &ids);
    let info = rename_device(&mut db, &actor, &d.device_id, " Quầy thu ngân ").unwrap();
    assert_eq!(info.name, "Quầy thu ngân");
    let (field, _) = invalid(rename_device(&mut db, &actor, &d.device_id, "").unwrap_err());
    assert_eq!(field, "name");
    assert_eq!(
        rename_device(&mut db, &actor, "khong-co", "X").unwrap_err(),
        CoreError::NotFound
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device.rename'"
        ),
        1
    );
}

#[test]
fn reissue_main_token_keeps_device_id_and_printer_config() {
    let (mut db, ids) = seeded_db();
    let on_main = owner(&db, &ids);
    let cfg = PrinterConfig {
        kind: PrinterKind::Network,
        address: "192.168.1.50:9100".into(),
        system_name: String::new(),
        paper: Paper::Mm80,
        auto_print: true,
        open_drawer: false,
        copies: 1,
    };
    printer::set_for_device(&mut db, &on_main, cfg.clone()).unwrap();

    let (device_id, token) = reissue_main_token(&mut db, T0).unwrap();
    assert_eq!(device_id, ids.device_id);
    assert_ne!(token, ids.device_token);
    let err = session::login(&mut db, &ids.device_token, "chu", pw(), T0).unwrap_err();
    assert_eq!(err.code(), "UNAUTHENTICATED");
    let s = session::login(&mut db, &token, "chu", pw(), T0)
        .unwrap()
        .session_token;
    let actor = session::authenticate(&mut db, &token, &s, T0).unwrap();
    assert_eq!(actor.device_id, ids.device_id);
    assert_eq!(printer::get_for_device(&db, &actor), cfg);
    assert!(check_main_token(&db, &token));
    assert!(!check_main_token(&db, &ids.device_token));
    // Token quầy không phải token máy chính.
    let d = pair_new(&mut db, &ids, "Quầy 1", T0);
    assert!(!check_main_token(&db, &d.device_token));
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device.reissue_token'"
        ),
        1
    );

    let mut empty = Db::open_in_memory().unwrap();
    assert_eq!(
        reissue_main_token(&mut empty, T0).unwrap_err(),
        CoreError::SetupRequired
    );
}

#[test]
fn list_devices_has_presence_fields() {
    let (mut db, ids) = seeded_db();
    let d = pair_new(&mut db, &ids, "Quầy 1", T0);
    let d2 = pair_new(&mut db, &ids, "Quầy 2", T0 + MIN);
    record_presence(
        &mut db,
        &d.device_id,
        Some("192.168.1.21"),
        Some("0.1.0"),
        T0,
    )
    .unwrap();
    // `None` giữ giá trị đã lưu; bản ứng dụng bị cắt còn 32 ký tự.
    record_presence(&mut db, &d.device_id, None, Some(&"9".repeat(40)), T0 + MIN).unwrap();
    let list = list_devices(&db, &owner(&db, &ids)).unwrap();
    let order: Vec<&str> = list.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(
        order,
        [
            ids.device_id.as_str(),
            d.device_id.as_str(),
            d2.device_id.as_str()
        ]
    );
    assert_eq!(list[0].kind, DeviceKind::Main);
    let row = &list[1];
    assert_eq!(row.name, "Quầy 1");
    assert_eq!(row.last_ip.as_deref(), Some("192.168.1.21"));
    assert_eq!(row.app_version.as_deref(), Some("9".repeat(32).as_str()));
    assert!(row.last_seen_at.as_deref().unwrap().starts_with("2027-"));
    assert_eq!(list[2].last_ip, None);
}

#[test]
fn migration_5_adds_pairing_and_presence_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    {
        let mut db = Db::open_at_version_for_test(&path, 4).unwrap();
        assert_eq!(db.schema_version(), 4);
        setup_store(
            &mut db,
            SetupInput {
                store_name: "Tạp hoá".into(),
                owner_username: "chu".into(),
                owner_display_name: "Chủ".into(),
                owner_password: SEED_PASSWORD.into(),
                device_name: "Máy chính".into(),
            },
        )
        .unwrap();
    }
    let before_cl = {
        let db = Db::open_at_version_for_test(&path, 4).unwrap();
        count(&db, "SELECT COUNT(*) FROM change_log")
    };
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), 8);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM devices WHERE paired_at IS NULL OR paired_at <> created_at"
        ),
        0
    );
    // Điền cột mới không sinh change_log thừa.
    assert_eq!(count(&db, "SELECT COUNT(*) FROM change_log"), before_cl);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' \
             AND tbl_name = 'pairing_codes'"
        ),
        0
    );
    for col in ["last_ip", "app_version"] {
        assert_eq!(
            count(
                &db,
                &format!(
                    "SELECT COUNT(*) FROM pragma_table_info('device_presence') WHERE name = '{col}'"
                )
            ),
            1
        );
    }
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE '%\\_cl\\_ins' ESCAPE '\\'"
        ),
        33
    );
    // Trigger của `devices` có cột mới.
    let sql: String = db
        .conn()
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'devices_cl_upd'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(sql.contains("paired_at"));
}

/// V18 (A4): actor trên điện thoại bị gỡ bán / ca / báo cáo / hệ thống / công nợ, kể cả chủ.
#[test]
fn mobile_actor_loses_sales_cash_reports_system() {
    use pos_core::auth::Permission as P;
    let (mut db, _ids) = seeded_db();
    let (mobile_id, mobile_token) =
        pos_core::testing::add_paired_device_kind(&mut db, "Điện thoại", DeviceKind::Mobile);
    let out = session::login(&mut db, &mobile_token, "chu", pw(), T0).unwrap();
    let actor = session::authenticate(&mut db, &mobile_token, &out.session_token, T0).unwrap();
    assert_eq!(actor.device_id, mobile_id);
    assert_eq!(actor.device_kind, Some(DeviceKind::Mobile));
    for p in [
        P::SaleSell,
        P::SaleReturn,
        P::CashShift,
        P::CashEntry,
        P::ReportSales,
        P::ReportProfit,
        P::SystemBackup,
        P::SystemSettings,
        P::PartnerDebt,
    ] {
        assert!(!actor.permissions.contains(&p), "{p:?} phải bị gỡ");
        assert!(!out.permissions.contains(&p), "đăng nhập trả {p:?}");
    }
    for p in [
        P::ProductView,
        P::ProductEdit,
        P::ProductViewCost,
        P::PurchaseCreate,
        P::PurchaseComplete,
        P::StocktakeCount,
        P::PartnerView,
    ] {
        assert!(actor.permissions.contains(&p), "{p:?} phải còn");
    }
    assert!(matches!(
        actor.require(P::SaleSell).unwrap_err(),
        CoreError::PermissionDenied { .. }
    ));

    // Cùng chủ trên quầy phụ vẫn đủ quyền.
    let (_, counter_token) = pos_core::testing::add_paired_device(&mut db, "Quầy 1");
    let out = session::login(&mut db, &counter_token, "chu", pw(), T0).unwrap();
    let actor = session::authenticate(&mut db, &counter_token, &out.session_token, T0).unwrap();
    assert_eq!(actor.device_kind, Some(DeviceKind::Counter));
    for p in [
        P::SaleSell,
        P::CashShift,
        P::ReportSales,
        P::SystemBackup,
        P::PartnerDebt,
    ] {
        assert!(actor.permissions.contains(&p), "{p:?} trên quầy");
    }
}
