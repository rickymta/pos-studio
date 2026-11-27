//! Test dùng bộ đếm `hash_calls_for_test` (dùng chung cả tiến trình): để riêng một file để không
//! có test khác băm song song trong cùng tiến trình.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use pos_core::auth::password::hash_calls_for_test;
use serde_json::json;

#[tokio::test]
async fn create_user_denied_before_hashing() {
    let app = TestApp::new();
    let ngan = app.login("thu_ngan").await;
    let chu = app.login("chu").await;
    let before = hash_calls_for_test();

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": "moi",
                "display_name": "Mới",
                "password": "matkhau123",
                "role_id": app.ids.cashier_role_id,
                "pin": "1234"
            })),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let path = format!("/api/v1/users/{}/password", app.ids.warehouse_user_id);
    let (status, _) = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"password": "matkhau999"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let path = format!("/api/v1/users/{}/pin", app.ids.warehouse_user_id);
    let (status, _) = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"pin": "1234"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(hash_calls_for_test(), before);

    // Chủ: mật khẩu sai định dạng bị từ chối mà không băm; hợp lệ thì băm mật khẩu và PIN.
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": "moi",
                "display_name": "Mới",
                "password": "ngan",
                "role_id": app.ids.cashier_role_id
            })),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "password");
    assert_eq!(hash_calls_for_test(), before);
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": "moi",
                "display_name": "Mới",
                "password": "matkhau123",
                "role_id": app.ids.cashier_role_id,
                "pin": "1234"
            })),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["has_pin"], true);
    assert_eq!(hash_calls_for_test(), before + 2);
}
