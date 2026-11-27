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
