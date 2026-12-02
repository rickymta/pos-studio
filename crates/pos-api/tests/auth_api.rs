mod common;

use axum::http::{Method, StatusCode};
use common::{TestApp, router_for, send, send_full};
use pos_core::db::Db;
use serde_json::json;

fn v1() -> (&'static str, String) {
    ("x-pos-api-version", "1".to_string())
}

#[tokio::test]
async fn health_reports_setup_required_on_fresh_db() {
    let router = router_for(Db::open_in_memory().unwrap());
    let (status, body) = send(&router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["setup_required"], true);
    assert_eq!(body["api_version"], "1");
    assert!(body.get("store_name").is_none() || body["store_name"].is_null());
}

#[tokio::test]
async fn health_reports_store_name_after_setup() {
    let app = TestApp::new();
    let (status, body) = send(&app.router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["setup_required"], false);
    assert_eq!(body["store_name"], "Tạp hoá Test");
    assert_eq!(body["app_version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn setup_then_login_then_me() {
    let router = router_for(Db::open_in_memory().unwrap());
    let setup = json!({
        "store_name": "Tạp hoá Mới",
        "owner_username": "chu",
        "owner_display_name": "Chủ",
        "owner_password": "matkhau123",
        "device_name": "Máy chính"
    });
    let (status, out) = send(
        &router,
        Method::POST,
        "/api/v1/setup",
        Some(setup.clone()),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    let device_token = out["device_token"].as_str().unwrap().to_string();

    let (status, again) = send(&router, Method::POST, "/api/v1/setup", Some(setup), &[v1()]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(again["code"], "SETUP_ALREADY_DONE");

    let (status, login) = send(
        &router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": "matkhau123"})),
        &[v1(), ("x-device-token", device_token.clone())],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let session = login["session_token"].as_str().unwrap().to_string();

    let (status, me) = send(
        &router,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &[
            v1(),
            ("x-device-token", device_token),
            ("authorization", format!("Bearer {session}")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["permissions"].as_array().unwrap().len(), 30);
    assert_eq!(me["user"]["username"], "chu");
    assert_eq!(me["discount_max_pct"], 100);
}

#[tokio::test]
async fn login_by_pin_works() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let (status, _) = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{}/pin", app.ids.cashier_user_id),
            Some(json!({"pin": "1234"})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "thu_ngan", "pin": "1234"})),
        &[v1(), ("x-device-token", app.ids.device_token.clone())],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn missing_version_header_is_409() {
    let app = TestApp::new();
    let (status, body) = send(&app.router, Method::GET, "/api/v1/auth/me", None, &[]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "API_VERSION_MISMATCH");
    assert_eq!(body["details"]["server"], "1");

    let (status, body) = send(
        &app.router,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &[("x-pos-api-version", "2".to_string())],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "API_VERSION_MISMATCH");
}

#[tokio::test]
async fn missing_session_is_401() {
    let app = TestApp::new();
    let (status, body) = app.call(Method::GET, "/api/v1/auth/me", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn protected_route_before_setup_is_setup_required() {
    let router = router_for(Db::open_in_memory().unwrap());
    let (status, body) = send(
        &router,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &[
            v1(),
            ("x-device-token", "x".into()),
            ("authorization", "Bearer y".into()),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "SETUP_REQUIRED");
}

#[tokio::test]
async fn cashier_gets_403_on_create_user() {
    let app = TestApp::new();
    let cashier = app.login("thu_ngan").await;
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": "moi", "display_name": "Mới", "password": "matkhau123",
                "role_id": app.ids.cashier_role_id
            })),
            Some(&cashier),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "PERMISSION_DENIED");
}

#[tokio::test]
async fn errors_are_vietnamese_json() {
    let app = TestApp::new();
    let (status, body) = send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": "sai-mat-khau"})),
        &[v1(), ("x-device-token", app.ids.device_token.clone())],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "INVALID_CREDENTIALS");
    assert!(!body["message"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn login_lockout_is_429_with_retry_after() {
    let app = TestApp::new();
    let headers = [v1(), ("x-device-token", app.ids.device_token.clone())];
    let bad = json!({"username": "chu", "password": "sai-mat-khau"});
    for _ in 0..5 {
        let (status, _) = send(
            &app.router,
            Method::POST,
            "/api/v1/auth/login",
            Some(bad.clone()),
            &headers,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, h, body) = send_full(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(bad),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "LOGIN_LOCKED");
    let secs = body["details"]["retry_after_secs"].as_i64().unwrap();
    assert!(secs > 0);
    assert_eq!(
        h.get("retry-after").unwrap().to_str().unwrap(),
        secs.to_string()
    );
}

#[tokio::test]
async fn bad_json_body_is_400_validation_failed() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({"username": 5})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "VALIDATION_FAILED");
}

#[tokio::test]
async fn logout_invalidates_session() {
    let app = TestApp::new();
    let t = app.login("chu").await;
    let (status, _) = app
        .call(Method::POST, "/api/v1/auth/logout", None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn users_roles_permissions_store_flow() {
    let app = TestApp::new();
    let t = app.login("chu").await;

    let (status, users) = app.call(Method::GET, "/api/v1/users", None, Some(&t)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(users.as_array().unwrap().len(), 3);

    let (status, perms) = app
        .call(Method::GET, "/api/v1/permissions", None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::OK);
    let perms = perms.as_array().unwrap();
    assert_eq!(perms.len(), 30);
    let cost = perms
        .iter()
        .find(|p| p["key"] == "product.view_cost")
        .unwrap();
    assert_eq!(cost["label"], "Xem giá vốn");

    let (status, role) = app
        .call(
            Method::POST,
            "/api/v1/roles",
            Some(json!({"name": "Giữ xe", "permissions": [{"permission": "product.view"}]})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let rid = role["id"].as_str().unwrap().to_string();
    let (status, role) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/roles/{rid}"),
            Some(json!({"name": "Bảo vệ"})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{role}");
    assert_eq!(role["name"], "Bảo vệ");

    let (status, user) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({"username": "baove", "display_name": "Bảo vệ", "password": "matkhau123", "role_id": rid})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    let uid = user["id"].as_str().unwrap().to_string();
    let (status, user) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/users/{uid}"),
            Some(json!({"active": false})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{user}");
    assert_eq!(user["active"], false);
    let (status, _) = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{uid}/password"),
            Some(json!({"password": "matkhau456"})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/roles/{rid}"),
            None,
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/roles/{}", app.ids.cashier_role_id),
            None,
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, store) = app
        .call(
            Method::PATCH,
            "/api/v1/settings/store",
            Some(json!({"phone": "0900000000"})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{store}");
    let (status, store) = app
        .call(Method::GET, "/api/v1/settings/store", None, Some(&t))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(store["phone"], "0900000000");
    assert_eq!(store["name"], "Tạp hoá Test");
}

#[tokio::test]
async fn unknown_route_is_json_404() {
    let app = TestApp::new();
    let (status, body) = app.call(Method::GET, "/api/v1/nope", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "NOT_FOUND");
}

#[tokio::test]
async fn cors_allows_tauri_origin() {
    let app = TestApp::new();
    let (status, headers, _) = send_full(
        &app.router,
        Method::OPTIONS,
        "/api/v1/auth/me",
        None,
        &[
            ("origin", "http://tauri.localhost".into()),
            ("access-control-request-method", "GET".into()),
            (
                "access-control-request-headers",
                "x-pos-api-version,x-device-token,authorization".into(),
            ),
        ],
    )
    .await;
    assert!(status.is_success(), "{status}");
    assert_eq!(
        headers.get("access-control-allow-origin").unwrap(),
        "http://tauri.localhost"
    );
}

#[tokio::test]
async fn roles_expose_builtin_code_and_null_for_custom() {
    let app = TestApp::new();
    let t = app.login("chu").await;
    let (status, created) = app
        .call(
            Method::POST,
            "/api/v1/roles",
            Some(json!({"name": "Giữ xe", "permissions": []})),
            Some(&t),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(created["code"].is_null(), "{created}");

    let (status, roles) = app.call(Method::GET, "/api/v1/roles", None, Some(&t)).await;
    assert_eq!(status, StatusCode::OK);
    let code_of = |name: &str| {
        roles
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("thiếu vai trò {name}"))["code"]
            .clone()
    };
    assert_eq!(code_of("Chủ cửa hàng"), "owner");
    assert_eq!(code_of("Thu ngân"), "cashier");
    assert_eq!(code_of("Thủ kho"), "warehouse");
    assert!(code_of("Giữ xe").is_null());
}

#[tokio::test]
async fn setup_rejected_from_non_loopback_peer() {
    let router = router_for(Db::open_in_memory().unwrap());
    let setup = json!({
        "store_name": "Tạp hoá Mới",
        "owner_username": "chu",
        "owner_display_name": "Chủ",
        "owner_password": "matkhau123",
        "device_name": "Máy chính"
    });
    for peer in ["192.168.1.20:5000", "[2001:db8::1]:5000"] {
        let (status, _, body) = common::send_from(
            &router,
            peer.parse().unwrap(),
            Method::POST,
            "/api/v1/setup",
            Some(setup.clone()),
            &[v1()],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{peer}");
        assert_eq!(body["code"], "PERMISSION_DENIED");
        assert_eq!(body["details"]["permission"], "setup.local_only");
    }
    // Chưa thiết lập được gì.
    let (_, health) = send(&router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(health["setup_required"], true);
    // Từ loopback thì được.
    let (status, _) = send(&router, Method::POST, "/api/v1/setup", Some(setup), &[v1()]).await;
    assert_eq!(status, StatusCode::OK);
}

// Cố ý giữ khoá DB qua `await`: chính là điều test cần chứng minh verify không cần khoá.
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn login_verifies_without_holding_db_mutex() {
    use pos_core::auth::session::{Credential, login_begin};
    use pos_core::testing::SEED_PASSWORD;

    let app = TestApp::new();
    let state = pos_api::AppState {
        db: std::sync::Arc::clone(&app.db),
        data_dir: app.data_dir.path().to_path_buf(),
        closing: Default::default(),
        hub: Default::default(),
        port: None,
        proof_secret: "bi-mat-test".into(),
        dev_cors_origins: Vec::new(),
        reader: None,
        db_path: None,
        backups: std::sync::Arc::new(pos_api::backup_worker::BackupService::new(
            std::sync::Arc::clone(&app.db),
            app.data_dir.path().to_path_buf(),
            None,
            &pos_api::SafetyConfig::for_test(),
        )),
        gate: Default::default(),
        replica: Default::default(),
        restore_faults: Default::default(),
        guard_mode: pos_api::GuardMode::Off,
        guard_timeout: std::time::Duration::from_millis(500),
    };
    let cred = Credential::Password(SEED_PASSWORD.into());
    let (token, begin_cred) = (app.ids.device_token.clone(), cred.clone());
    let ch = state
        .db(move |db| login_begin(db, &token, "chu", &begin_cred, pos_api::now_ms()))
        .await
        .unwrap();
    // Giữ khoá DB trong suốt lúc kiểm tra mật khẩu: nếu verify cần khoá thì sẽ treo.
    let guard = app.db.lock().unwrap();
    let verified = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        pos_api::auth_flow::verify(ch.clone(), cred),
    )
    .await
    .expect("verify không được chờ khoá DB")
    .unwrap();
    assert!(verified);
    let wrong = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        pos_api::auth_flow::verify(ch, Credential::Password("sai-mat-khau".into())),
    )
    .await
    .expect("verify không được chờ khoá DB")
    .unwrap();
    assert!(!wrong);
    drop(guard);
}

#[tokio::test]
async fn login_password_and_pin_still_work_over_http() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let (status, me) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["user"]["username"], "chu");

    let (status, _) = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{}/pin", app.ids.cashier_user_id),
            Some(json!({"pin": "1234"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let headers = [v1(), ("x-device-token", app.ids.device_token.clone())];
    let (status, body) = send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "thu_ngan", "pin": "1234"})),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["session_token"].as_str().is_some());
    assert_eq!(body["user"]["username"], "thu_ngan");

    // PIN sai, mật khẩu sai: 401 như cũ; đổi mật khẩu qua API thì mật khẩu mới đăng nhập được.
    let (status, body) = send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "thu_ngan", "pin": "9999"})),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["code"], "INVALID_CREDENTIALS");
    let (status, _) = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{}/password", app.ids.cashier_user_id),
            Some(json!({"password": "matkhau456"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "thu_ngan", "password": "matkhau456"})),
        &headers,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// V18 (A4): điện thoại không bán, không mở ca; `/auth/me` không có các quyền đó; quầy phụ vẫn
/// được.
#[tokio::test]
async fn mobile_device_cannot_checkout_or_open_shift() {
    use pos_core::auth::DeviceKind;
    let app = common::TestApp::new();
    let (_, mobile_token) = {
        let mut db = app.db.lock().unwrap();
        pos_core::testing::add_paired_device_kind(&mut db, "Điện thoại", DeviceKind::Mobile)
    };
    let (_, counter_token) = {
        let mut db = app.db.lock().unwrap();
        pos_core::testing::add_paired_device(&mut db, "Quầy 1")
    };
    let login_on = |device_token: String| {
        let router = app.router.clone();
        async move {
            let (status, body) = send(
                &router,
                Method::POST,
                "/api/v1/auth/login",
                Some(json!({"username": "chu", "password": pos_core::testing::SEED_PASSWORD})),
                &[v1(), ("x-device-token", device_token.clone())],
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            common::Tokens {
                device_token,
                session_token: body["session_token"].as_str().unwrap().to_string(),
            }
        }
    };
    let mobile = login_on(mobile_token).await;
    let counter = login_on(counter_token).await;

    let (status, me) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&mobile))
        .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    let perms: Vec<&str> = me["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    for p in [
        "sale.sell",
        "cash.shift",
        "report.sales",
        "system.backup",
        "partner.debt",
    ] {
        assert!(!perms.contains(&p), "{p} trên điện thoại");
    }
    assert!(perms.contains(&"product.view") && perms.contains(&"purchase.create"));

    let open = json!({"opening_cash": 0});
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(open.clone()),
            Some(&mobile),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let checkout = json!({
        "id": pos_core::ids::new_id(),
        "lines": [],
        "paid_cash": 0,
        "paid_transfer": 0,
    });
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(checkout),
            Some(&mobile),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "PERMISSION_DENIED");

    // Quầy phụ: mở ca được.
    let (status, body) = app
        .call(Method::POST, "/api/v1/shifts", Some(open), Some(&counter))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}
