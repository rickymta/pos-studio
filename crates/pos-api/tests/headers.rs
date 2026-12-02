//! Mọi route (trừ ngoại lệ công khai) phải đòi header phiên bản / thiết bị / phiên.

mod common;

use axum::http::{Method, StatusCode};
use common::{TestApp, send};
use serde_json::json;

/// Route công khai có chủ đích (không cần header nào).
const PUBLIC: &[(&str, &str)] = &[
    ("GET", "/api/v1/health"),
    ("GET", "/api/v1/images/{image_id}"),
];

/// Route chỉ cần header phiên bản (không cần thiết bị / phiên).
const NO_SESSION: &[&str] = &[
    "/api/v1/setup",
    "/api/v1/setup/restore",
    "/api/v1/auth/login",
    "/api/v1/devices/pair",
    "/api/v1/devices/prove",
];

/// Route WebSocket: luôn nhận nâng cấp, lỗi báo bằng tin nhắn + mã đóng (test riêng trong
/// `events_ws.rs`, `replica_api.rs`), không theo luật header của HTTP.
const WEBSOCKET: &[&str] = &["/api/v1/events", "/api/v1/replica/stream"];

const DUMMY_ID: &str = "0190a5e0-7b3c-7000-8000-000000000000";

/// Mọi (method, path) trong hợp đồng, đã thay `{param}` bằng id mẫu.
fn operations() -> Vec<(Method, String, String)> {
    let doc = serde_json::to_value(pos_api::openapi()).unwrap();
    let mut out = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (m, _) in item.as_object().unwrap() {
            let method = m.to_uppercase();
            if PUBLIC.contains(&(method.as_str(), path.as_str()))
                || WEBSOCKET.contains(&path.as_str())
            {
                continue;
            }
            let concrete = path
                .split('/')
                .map(|seg| if seg.starts_with('{') { DUMMY_ID } else { seg })
                .collect::<Vec<_>>()
                .join("/");
            out.push((method.parse().unwrap(), concrete, path.clone()));
        }
    }
    assert!(out.len() >= 16, "bảng route quá ngắn: {}", out.len());
    out
}

fn body_for(m: &Method) -> Option<serde_json::Value> {
    (m != Method::GET && m != Method::DELETE).then(|| json!({}))
}

#[tokio::test]
async fn every_route_rejects_missing_or_wrong_version() {
    let app = TestApp::new();
    for (method, path, template) in operations() {
        for headers in [vec![], vec![("x-pos-api-version", "2".to_string())]] {
            let (status, body) = send(
                &app.router,
                method.clone(),
                &path,
                body_for(&method),
                &headers,
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{method} {template}: {body}");
            assert_eq!(body["code"], "API_VERSION_MISMATCH", "{method} {template}");
            assert_eq!(body["details"]["server"], "1");
        }
    }
}

#[tokio::test]
async fn every_route_but_setup_and_login_requires_session() {
    let app = TestApp::new();
    for (method, path, template) in operations() {
        if NO_SESSION.contains(&template.as_str()) {
            continue;
        }
        // Chỉ có header phiên bản.
        let v = ("x-pos-api-version", "1".to_string());
        let (status, body) = send(
            &app.router,
            method.clone(),
            &path,
            body_for(&method),
            std::slice::from_ref(&v),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {template}: {body}"
        );
        assert_eq!(body["code"], "UNAUTHENTICATED", "{method} {template}");
        // Có thiết bị nhưng thiếu token phiên.
        let headers = [v, ("x-device-token", app.ids.device_token.clone())];
        let (status, body) = send(
            &app.router,
            method.clone(),
            &path,
            body_for(&method),
            &headers,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {template}: {body}"
        );
        assert_eq!(body["code"], "UNAUTHENTICATED", "{method} {template}");
    }
}

fn v1() -> (&'static str, String) {
    ("x-pos-api-version", "1".to_string())
}

fn setup_body() -> serde_json::Value {
    json!({
        "store_name": "Tạp hoá", "owner_username": "chu", "owner_display_name": "Chủ",
        "owner_password": "matkhau123", "device_name": "Máy chính"
    })
}

#[tokio::test]
async fn setup_requires_version_header_only() {
    let app = common::router_for(pos_core::db::Db::open_in_memory().unwrap());
    for headers in [vec![], vec![("x-pos-api-version", "2".to_string())]] {
        let (status, body) = send(
            &app,
            Method::POST,
            "/api/v1/setup",
            Some(setup_body()),
            &headers,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], "API_VERSION_MISMATCH");
    }
    // Không cần device/session token.
    let (status, body) = send(
        &app,
        Method::POST,
        "/api/v1/setup",
        Some(setup_body()),
        &[v1()],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn login_header_requirements() {
    let app = TestApp::new();
    let creds = json!({"username": "chu", "password": "matkhau123"});
    let login = |headers: Vec<(&'static str, String)>| {
        let router = app.router.clone();
        let creds = creds.clone();
        async move {
            send(
                &router,
                Method::POST,
                "/api/v1/auth/login",
                Some(creds),
                &headers,
            )
            .await
        }
    };

    // Thiếu header phiên bản (dù có device token).
    let (s, b) = login(vec![("x-device-token", app.ids.device_token.clone())]).await;
    assert_eq!(
        (s, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("API_VERSION_MISMATCH"))
    );

    // Thiếu device token.
    let (s, b) = login(vec![v1()]).await;
    assert_eq!(
        (s, b["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("UNAUTHENTICATED"))
    );

    // Device token sai: DEVICE_UNKNOWN (quầy phải ghép nối lại, không kẹt ở màn đăng nhập).
    let (s, b) = login(vec![v1(), ("x-device-token", "khong-ton-tai".into())]).await;
    assert_eq!(
        (s, b["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("DEVICE_UNKNOWN"))
    );

    // Thiết bị bị thu hồi: login và route có phiên đều trả DEVICE_REVOKED.
    let tokens = app.login("chu").await;
    {
        let db = app.db.lock().unwrap();
        db.conn()
            .execute(
                "UPDATE devices SET revoked_at = '2026-11-26T00:00:00.000Z' WHERE id = ?1",
                [&app.ids.device_id],
            )
            .unwrap();
    }
    let (s, b) = login(vec![v1(), ("x-device-token", app.ids.device_token.clone())]).await;
    assert_eq!(
        (s, b["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("DEVICE_REVOKED"))
    );
    let (s, b) = app
        .call(Method::GET, "/api/v1/auth/me", None, Some(&tokens))
        .await;
    assert_eq!(
        (s, b["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("DEVICE_REVOKED"))
    );
}

/// Preflight CORS từ `origin`; trả header `access-control-allow-origin` (nếu có).
async fn preflight(router: &axum::Router, origin: &str) -> Option<String> {
    let (_, headers, _) = common::send_full(
        router,
        Method::OPTIONS,
        "/api/v1/auth/login",
        None,
        &[
            ("origin", origin.to_string()),
            ("access-control-request-method", "POST".into()),
            (
                "access-control-request-headers",
                "x-pos-api-version,x-device-token,content-type".into(),
            ),
        ],
    )
    .await;
    headers
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap().to_string())
}

#[tokio::test]
async fn dev_cors_origin_allowed_only_when_configured() {
    const PHONE: &str = "http://192.168.1.5:1420";
    let app = TestApp::new();
    assert_eq!(
        preflight(&app.router, PHONE).await,
        None,
        "mặc định từ chối"
    );
    assert_eq!(
        preflight(&app.router, "http://tauri.localhost")
            .await
            .as_deref(),
        Some("http://tauri.localhost")
    );

    let (db, _) = pos_core::testing::seeded_db();
    let mut state = pos_api::AppState::new(db, std::env::temp_dir());
    state.dev_cors_origins = vec![PHONE.to_string()];
    let router = pos_api::build_router(state);
    assert_eq!(preflight(&router, PHONE).await.as_deref(), Some(PHONE));
    assert_eq!(
        preflight(&router, "http://localhost:1420").await.as_deref(),
        Some("http://localhost:1420"),
        "danh sách cố định vẫn còn"
    );
    assert_eq!(preflight(&router, "http://192.168.1.6:1420").await, None);
}

#[test]
fn validate_cors_origin_accepts_only_scheme_host_port() {
    use pos_api::validate_cors_origin as check;
    for ok in [
        "http://192.168.1.5:1420",
        "https://may-dev.local",
        "http://localhost:5173",
        "http://[fe80::1]:1420",
    ] {
        assert_eq!(check(ok).as_deref(), Ok(ok), "{ok}");
    }
    for bad in [
        "",
        "192.168.1.5:1420",
        "ftp://x",
        "http://",
        "http://x/",
        "http://x:0",
        "http://x:99999",
        "http://x/path",
        "http://a b",
        "http://user@x",
        "http://[::1]junk",
        "*",
    ] {
        assert!(check(bad).is_err(), "{bad}");
    }
}
