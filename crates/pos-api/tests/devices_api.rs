//! API thiết bị: mã ghép nối, ghép nối từ LAN, danh sách, đổi tên, thu hồi; bắt tay phiên bản.

mod common;

use axum::http::{Method, StatusCode};
use common::{TestApp, Tokens, send, send_from, send_full};
use pos_core::db::Db;
use pos_core::testing::SEED_PASSWORD;
use serde_json::{Value, json};

fn v1() -> (&'static str, String) {
    ("x-pos-api-version", "1".to_string())
}

const LAN_PEER: ([u8; 4], u16) = ([192, 168, 1, 21], 51000);

/// Đăng nhập `username` trên thiết bị có token `device_token`.
async fn login_on(app: &TestApp, device_token: &str, username: &str) -> (StatusCode, Value) {
    send(
        &app.router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": username, "password": SEED_PASSWORD})),
        &[v1(), ("x-device-token", device_token.to_string())],
    )
    .await
}

async fn tokens_on(app: &TestApp, device_token: &str, username: &str) -> Tokens {
    let (status, body) = login_on(app, device_token, username).await;
    assert_eq!(status, StatusCode::OK, "đăng nhập {username}: {body}");
    Tokens {
        device_token: device_token.to_string(),
        session_token: body["session_token"].as_str().unwrap().to_string(),
    }
}

/// Chủ tạo mã trên máy chính, rồi một quầy ở LAN ghép nối bằng mã đó; trả JSON `PairResponse`.
async fn pair_counter(app: &TestApp, owner: &Tokens, name: &str) -> Value {
    let (status, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({})),
            Some(owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{code}");
    let (status, _, body) = send_from(
        &app.router,
        LAN_PEER.into(),
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": code["code"], "name": name, "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn pair_flow_over_http_from_lan() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let (status, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{code}");
    let digits = code["code"].as_str().unwrap();
    assert_eq!(digits.len(), 6);
    assert!(digits.bytes().all(|b| b.is_ascii_digit()));
    assert!(code["expires_at"].is_string());
    assert_eq!(code["addresses"], json!([]));

    let (status, _, paired) = send_from(
        &app.router,
        LAN_PEER.into(),
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": digits, "name": "Quầy 1", "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paired}");
    let token = paired["device_token"].as_str().unwrap().to_string();
    assert!(!token.is_empty());
    assert_eq!(paired["kind"], "counter");
    assert_eq!(paired["name"], "Quầy 1");
    assert_eq!(paired["replaced"], false);
    assert_eq!(paired["store_name"], "Tạp hoá Test");

    let (status, health) = send(&app.router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(paired["store_id"], health["store_id"]);

    let cashier = tokens_on(&app, &token, "thu_ngan").await;
    let (status, me) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&cashier))
        .await;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["device"]["kind"], "counter");
    assert_eq!(me["device"]["name"], "Quầy 1");
    assert_eq!(me["device"]["id"], paired["device_id"]);
}

#[tokio::test]
async fn pair_endpoint_needs_only_version_header() {
    let app = TestApp::new();
    let body = json!({"code": "123456", "name": "Quầy 1", "kind": "counter"});
    // Thiếu header phiên bản.
    let (status, b) = send(
        &app.router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(body.clone()),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["code"], "API_VERSION_MISMATCH");

    // Có header phiên bản (không thiết bị / phiên): mã sai → 400 field code.
    let owner = app.login("chu").await;
    let (status, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let wrong = if code["code"] == "123456" {
        "654321"
    } else {
        "123456"
    };
    let (status, b) = send(
        &app.router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": wrong, "name": "Quầy 1", "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["code"], "VALIDATION_FAILED");
    assert_eq!(b["details"]["field"], "code");
    // Lần sai đã được đếm (commit dù request lỗi).
    let failures: i64 = app
        .db
        .lock()
        .unwrap()
        .conn()
        .query_row("SELECT failures FROM pairing_codes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(failures, 1);

    // JSON hỏng → 400.
    let (status, b) = send(
        &app.router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": 123})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["code"], "VALIDATION_FAILED");

    // Kind "main" không ghép được.
    let (status, b) = send(
        &app.router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": code["code"], "name": "Máy 2", "kind": "main"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "kind");
}

#[tokio::test]
async fn pair_before_setup_is_409() {
    let router = common::router_for(Db::open_in_memory().unwrap());
    let (status, b) = send(
        &router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": "123456", "name": "Quầy 1", "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["code"], "SETUP_REQUIRED");
}

#[tokio::test]
async fn device_routes_need_system_devices() {
    let app = TestApp::new();
    let cashier = app.login("thu_ngan").await;
    let id = &app.ids.device_id;
    for (method, path, body) in [
        (Method::GET, "/api/v1/devices".to_string(), None),
        (
            Method::POST,
            "/api/v1/devices/pairing-codes".to_string(),
            Some(json!({})),
        ),
        (
            Method::DELETE,
            "/api/v1/devices/pairing-codes/current".to_string(),
            None,
        ),
        (
            Method::PATCH,
            format!("/api/v1/devices/{id}"),
            Some(json!({"name": "Máy mới"})),
        ),
        (
            Method::POST,
            format!("/api/v1/devices/{id}/revoke"),
            Some(json!({})),
        ),
    ] {
        let (status, b) = app.call(method.clone(), &path, body, Some(&cashier)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {b}");
        assert_eq!(b["code"], "PERMISSION_DENIED");
        assert_eq!(b["details"]["permission"], "system.devices");
    }
}

#[tokio::test]
async fn revoke_over_http_then_device_gets_device_revoked() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let paired = pair_counter(&app, &owner, "Quầy 1").await;
    let d_id = paired["device_id"].as_str().unwrap().to_string();
    let d_token = paired["device_token"].as_str().unwrap().to_string();
    let cashier = tokens_on(&app, &d_token, "thu_ngan").await;
    let (status, _) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&cashier))
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, dev) = app
        .call(
            Method::POST,
            &format!("/api/v1/devices/{d_id}/revoke"),
            None,
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert!(dev["revoked_at"].is_string(), "{dev}");
    assert_eq!(dev["id"], d_id.as_str());
    assert_eq!(dev["is_current"], false);

    let (status, b) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&cashier))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{b}");
    assert_eq!(b["code"], "DEVICE_REVOKED");
    let (status, b) = login_on(&app, &d_token, "thu_ngan").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{b}");
    assert_eq!(b["code"], "DEVICE_REVOKED");

    // Không thu hồi được máy chính.
    let (status, b) = app
        .call(
            Method::POST,
            &format!("/api/v1/devices/{}/revoke", app.ids.device_id),
            None,
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "id");

    // Thiết bị không có → 404.
    let (status, _) = app
        .call(
            Method::POST,
            "/api/v1/devices/0190a5e0-7b3c-7000-8000-000000000000/revoke",
            None,
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// "Ghép lại" một thiết bị đang hoạt động sang máy khác: token cũ không còn khớp thiết bị nào,
/// nên máy cũ nhận `DEVICE_UNKNOWN` (không phải `UNAUTHENTICATED`) cả khi đăng nhập lẫn khi gọi
/// route có phiên, để quầy bỏ token và về màn ghép nối thay vì kẹt ở màn đăng nhập.
#[tokio::test]
async fn token_replaced_by_repair_gets_device_unknown() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let paired = pair_counter(&app, &owner, "Quầy 1").await;
    let d_id = paired["device_id"].as_str().unwrap().to_string();
    let old_token = paired["device_token"].as_str().unwrap().to_string();
    let cashier = tokens_on(&app, &old_token, "thu_ngan").await;

    let (status, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({"replace_device_id": d_id})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{code}");
    let (status, _, body) = send_from(
        &app.router,
        LAN_PEER.into(),
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": code["code"], "name": "Quầy 1 mới", "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device_id"], d_id.as_str());

    let (status, b) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&cashier))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{b}");
    assert_eq!(b["code"], "DEVICE_UNKNOWN");
    let (status, b) = login_on(&app, &old_token, "thu_ngan").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{b}");
    assert_eq!(b["code"], "DEVICE_UNKNOWN");

    // Thiết bị đúng nhưng phiên sai vẫn là UNAUTHENTICATED.
    let new_token = body["device_token"].as_str().unwrap().to_string();
    let wrong = Tokens {
        device_token: new_token,
        session_token: "khong-phai-phien".into(),
    };
    let (status, b) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&wrong))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{b}");
    assert_eq!(b["code"], "UNAUTHENTICATED");
}

#[tokio::test]
async fn list_marks_current_device() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let paired = pair_counter(&app, &owner, "Quầy 1").await;
    let (status, list) = app
        .call(Method::GET, "/api/v1/devices", None, Some(&owner))
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["id"], app.ids.device_id.as_str());
    assert_eq!(list[0]["kind"], "main");
    assert_eq!(list[0]["is_current"], true);
    assert_eq!(list[0]["online"], false);
    assert_eq!(list[1]["id"], paired["device_id"]);
    assert_eq!(list[1]["kind"], "counter");
    assert_eq!(list[1]["is_current"], false);
    assert!(list[1]["revoked_at"].is_null());
    assert!(list[1]["paired_at"].is_string());

    // Đổi tên.
    let (status, dev) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/devices/{}", paired["device_id"].as_str().unwrap()),
            Some(json!({"name": "  Quầy thu ngân  "})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{dev}");
    assert_eq!(dev["name"], "Quầy thu ngân");
    let (status, b) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/devices/{}", paired["device_id"].as_str().unwrap()),
            Some(json!({"name": ""})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "name");

    // Huỷ mã đang hiệu lực → 204, ghép bằng mã cũ không được nữa.
    let (_, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({"replace_device_id": paired["device_id"]})),
            Some(&owner),
        )
        .await;
    assert_eq!(code["replace_device_id"], paired["device_id"]);
    let (status, _) = app
        .call(
            Method::DELETE,
            "/api/v1/devices/pairing-codes/current",
            None,
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, b) = send(
        &app.router,
        Method::POST,
        "/api/v1/devices/pair",
        Some(json!({"code": code["code"], "name": "Quầy 1", "kind": "counter"})),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "code");
}

#[tokio::test]
async fn version_mismatch_details_have_server_app_version() {
    let app = TestApp::new();
    let (status, b) = send(
        &app.router,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &[("x-pos-api-version", "0".to_string())],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(b["code"], "API_VERSION_MISMATCH");
    assert_eq!(b["details"]["server"], "1");
    assert_eq!(
        b["details"]["server_app_version"],
        env!("CARGO_PKG_VERSION")
    );
}

#[tokio::test]
async fn health_has_store_id_after_setup() {
    let router = common::router_for(Db::open_in_memory().unwrap());
    let (status, b) = send(&router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b["setup_required"], true);
    assert!(b.get("store_id").is_none(), "{b}");

    let app = TestApp::new();
    let (status, b) = send(&app.router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(b["store_id"], app.ids.store_id.as_str());
}

#[tokio::test]
async fn cors_allows_app_version_header() {
    let app = TestApp::new();
    let (status, headers, _) = send_full(
        &app.router,
        Method::OPTIONS,
        "/api/v1/devices/pair",
        None,
        &[
            ("origin", "http://localhost:1420".into()),
            ("access-control-request-method", "POST".into()),
            (
                "access-control-request-headers",
                "x-pos-api-version,x-pos-app-version,content-type".into(),
            ),
        ],
    )
    .await;
    assert!(status.is_success(), "{status}");
    assert_eq!(
        headers.get("access-control-allow-origin").unwrap(),
        "http://localhost:1420"
    );
    let allowed = headers
        .get("access-control-allow-headers")
        .unwrap()
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    assert!(allowed.contains("x-pos-app-version"), "{allowed}");
}

fn server_config(dir: &std::path::Path) -> pos_api::ServerConfig {
    pos_api::ServerConfig {
        data_dir: dir.to_path_buf(),
        bind: "127.0.0.1:0".parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    }
}

async fn login_status(router: &axum::Router, device_token: &str) -> StatusCode {
    send(
        router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": SEED_PASSWORD})),
        &[v1(), ("x-device-token", device_token.to_string())],
    )
    .await
    .0
}

#[tokio::test]
async fn ensure_main_token_before_setup_is_none() {
    let dir = tempfile::tempdir().unwrap();
    let server = pos_api::serve(server_config(dir.path())).await.unwrap();
    assert_eq!(server.ensure_main_token(None).await.unwrap(), None);
    assert_eq!(server.ensure_main_token(Some("rác")).await.unwrap(), None);
    server
        .shutdown_and_wait(std::time::Duration::from_secs(2))
        .await;
}

#[tokio::test]
async fn ensure_main_token_keeps_valid_and_reissues_missing() {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let server = pos_api::serve(server_config(dir.path())).await.unwrap();
    let router = server.router_for_test();

    // Token đã lưu còn hợp lệ → trả nguyên, không cấp lại.
    let kept = server
        .ensure_main_token(Some(&ids.device_token))
        .await
        .unwrap()
        .expect("đã setup");
    assert_eq!(
        kept,
        (
            ids.device_id.clone(),
            ids.device_token.clone(),
            ids.store_id.clone()
        )
    );
    assert_eq!(
        login_status(&router, &ids.device_token).await,
        StatusCode::OK
    );

    // Mất token → cấp lại cho đúng thiết bị máy chính cũ; token seed hết dùng.
    let (device_id, token, store_id) = server.ensure_main_token(None).await.unwrap().unwrap();
    assert_eq!(device_id, ids.device_id);
    assert_eq!(store_id, ids.store_id);
    assert_ne!(token, ids.device_token);
    assert_eq!(
        login_status(&router, &ids.device_token).await,
        StatusCode::UNAUTHORIZED,
        "token cũ hết dùng"
    );
    assert_eq!(login_status(&router, &token).await, StatusCode::OK);

    // Token rác → cấp token mới, vẫn cùng thiết bị.
    let (again_id, again, _) = server
        .ensure_main_token(Some("rác"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again_id, ids.device_id);
    assert_ne!(again, token);
    assert_eq!(login_status(&router, &again).await, StatusCode::OK);

    // Token của quầy phụ không phải token máy chính → cấp lại token máy chính, quầy vẫn dùng được.
    let (_, counter_token) = {
        let db = server.db_for_test();
        let mut guard = db.lock().unwrap();
        pos_core::testing::add_paired_device(&mut guard, "Quầy 1")
    };
    let (main_id, main_token, _) = server
        .ensure_main_token(Some(&counter_token))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(main_id, ids.device_id);
    assert_ne!(main_token, counter_token);
    assert_eq!(login_status(&router, &counter_token).await, StatusCode::OK);
    server
        .shutdown_and_wait(std::time::Duration::from_secs(2))
        .await;
}

async fn prove(app: &TestApp, host: &str, device_id: &str, nonce: &str) -> (StatusCode, Value) {
    send(
        &app.router,
        Method::POST,
        "/api/v1/devices/prove",
        Some(json!({"device_id": device_id, "nonce": nonce})),
        &[v1(), ("host", host.to_string())],
    )
    .await
}

/// `POST /devices/prove`: bằng chứng thật chỉ khi thiết bị còn hoạt động và `Host` là địa chỉ
/// của máy chính; mọi trường hợp khác vẫn 200 với bằng chứng sai (không dò được id).
#[tokio::test]
async fn prove_returns_real_proof_only_for_active_device_and_own_host() {
    use pos_core::auth::token::{device_proof, sha256_hex};
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let paired = pair_counter(&app, &owner, "Quầy 1").await;
    let id = paired["device_id"].as_str().unwrap().to_string();
    let token = paired["device_token"].as_str().unwrap().to_string();
    let nonce = "nonce-ngau-nhien-0123456789";
    let host = "127.0.0.1:47615";
    let real = device_proof(&sha256_hex(&token), &id, nonce, host);

    let (status, b) = prove(&app, host, &id, nonce).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(b["proof"], real.as_str());

    // Máy giả mạo chuyển tiếp câu hỏi với `Host` của nó: máy chính thật không trả bằng chứng thật.
    let relay_host = "203.0.113.9:47615";
    let (status, b) = prove(&app, relay_host, &id, nonce).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_ne!(
        b["proof"],
        device_proof(&sha256_hex(&token), &id, nonce, relay_host).as_str()
    );

    // Thiết bị không có: 200, bằng chứng ổn định nhưng sai (trông như thiết bị có thật).
    let ghost = "0190a5e0-7b3c-7000-8000-000000000000";
    let (status, a) = prove(&app, host, ghost, nonce).await;
    assert_eq!(status, StatusCode::OK, "{a}");
    let (_, again) = prove(&app, host, ghost, nonce).await;
    assert_eq!(a["proof"], again["proof"]);
    assert_eq!(a["proof"].as_str().unwrap().len(), 64);

    // Không cần token thiết bị / phiên; đầu vào hỏng → 400.
    let (status, b) = prove(&app, host, &id, "ngan").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "nonce");

    // Thiết bị bị thu hồi: bằng chứng sai.
    let (status, _) = app
        .call(
            Method::POST,
            &format!("/api/v1/devices/{id}/revoke"),
            None,
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, b) = prove(&app, host, &id, nonce).await;
    assert_ne!(b["proof"], real.as_str());
}

/// Quầy phụ (vỏ Tauri) dùng `pos_api::proof::verify_server` trên server thật: đúng token → khớp;
/// sai token / thiết bị lạ → không khớp; không có máy chính ở địa chỉ đó → lỗi mạng.
#[tokio::test]
async fn verify_server_against_real_server() {
    use pos_api::proof::verify_server;
    let dir = tempfile::tempdir().unwrap();
    let (db, _) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let server = pos_api::serve(server_config(dir.path())).await.unwrap();
    let (id, token) = {
        let db = server.db_for_test();
        let mut guard = db.lock().unwrap();
        pos_core::testing::add_paired_device(&mut guard, "Quầy 1")
    };
    let url = format!("http://{}", server.local_addr);
    let wait = std::time::Duration::from_secs(3);
    assert!(verify_server(&url, &id, &token, wait).await.unwrap());
    assert!(!verify_server(&url, &id, "token-khac", wait).await.unwrap());
    assert!(
        !verify_server(&url, "0190a5e0-7b3c-7000-8000-000000000000", &token, wait)
            .await
            .unwrap()
    );
    // https / URL lạ: không hỏi, không khớp.
    assert!(
        !verify_server("https://127.0.0.1:1", &id, &token, wait)
            .await
            .unwrap()
    );
    let port = server.local_addr.port();
    server
        .shutdown_and_wait(std::time::Duration::from_secs(2))
        .await;
    // Máy chính đã tắt: lỗi kết nối, không coi là khớp.
    assert!(
        verify_server(&format!("http://127.0.0.1:{port}"), &id, &token, wait)
            .await
            .is_err()
    );
}

/// Tách `posstudio://pair?…` thành các cặp (khoá, giá trị) theo đúng thứ tự.
fn qr_params(payload: &str) -> Vec<(String, String)> {
    let query = payload
        .strip_prefix("posstudio://pair?")
        .unwrap_or_else(|| panic!("tiền tố lạ: {payload}"));
    query
        .split('&')
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect()
}

#[tokio::test]
async fn pairing_code_has_qr_payload_and_svg() {
    // Server thật (có cổng) để `addresses` là địa chỉ LAN thật của máy chạy test.
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let server = pos_api::serve(server_config(dir.path())).await.unwrap();
    let router = server.router_for_test();
    let (status, login) = send(
        &router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": SEED_PASSWORD})),
        &[v1(), ("x-device-token", ids.device_token.clone())],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{login}");
    let session = login["session_token"].as_str().unwrap();
    let (status, code) = send(
        &router,
        Method::POST,
        "/api/v1/devices/pairing-codes",
        Some(json!({})),
        &[
            v1(),
            ("x-device-token", ids.device_token.clone()),
            ("authorization", format!("Bearer {session}")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{code}");

    let payload = code["qr_payload"].as_str().unwrap();
    assert!(payload.starts_with("posstudio://pair?v=1&"), "{payload}");
    assert!(payload.len() <= 300, "QR quá dài: {}", payload.len());
    let params = qr_params(payload);
    let get = |k: &str| -> Vec<&str> {
        params
            .iter()
            .filter(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
            .collect()
    };
    assert_eq!(get("v"), ["1"]);
    assert_eq!(get("s"), [ids.store_id.as_str()]);
    assert_eq!(get("c"), [code["code"].as_str().unwrap()]);
    let expected: Vec<String> = code["addresses"]
        .as_array()
        .unwrap()
        .iter()
        .take(4)
        .map(|a| format!("http://{}", a.as_str().unwrap()))
        .collect();
    assert_eq!(get("u"), expected, "mỗi u là một địa chỉ, giữ thứ tự");
    assert!(code["qr_svg"].as_str().unwrap().starts_with("<svg"));
    server
        .shutdown_and_wait(std::time::Duration::from_secs(2))
        .await;

    // Router không qua `serve` (không biết cổng): QR không có địa chỉ.
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let (status, code) = app
        .call(
            Method::POST,
            "/api/v1/devices/pairing-codes",
            Some(json!({})),
            Some(&owner),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{code}");
    let params = qr_params(code["qr_payload"].as_str().unwrap());
    assert!(params.iter().all(|(k, _)| k != "u"), "{params:?}");
}
