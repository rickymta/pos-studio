//! Hạ tầng test dùng chung: dựng router trên DB mẫu và gọi bằng `oneshot`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use pos_api::{AppState, build_router};
use pos_core::db::Db;
use pos_core::testing::{SEED_PASSWORD, SeedIds, seeded_db};
use serde_json::Value;
use tower::ServiceExt;

#[derive(Debug, Clone)]
pub struct Tokens {
    pub device_token: String,
    pub session_token: String,
}

pub struct TestApp {
    /// Thư mục dữ liệu riêng của từng test (có `images/`); xoá khi `TestApp` bị drop.
    pub data_dir: tempfile::TempDir,
    pub router: Router,
    pub db: Arc<Mutex<Db>>,
    pub ids: SeedIds,
}

pub fn router_for(db: Db) -> Router {
    build_router(AppState {
        db: Arc::new(Mutex::new(db)),
        data_dir: std::env::temp_dir(),
    })
}

/// Gửi một request với đúng các header cho trước; trả mã trạng thái và JSON (hoặc `Null`).
pub async fn send(
    router: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, String)],
) -> (StatusCode, Value) {
    let (status, _, json) = send_full(router, method, path, body, headers).await;
    (status, json)
}

pub async fn send_full(
    router: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, String)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    send_from(
        router,
        ([127, 0, 0, 1], 50000).into(),
        method,
        path,
        body,
        headers,
    )
    .await
}

/// Như `send_full` nhưng giả lập địa chỉ ngang hàng (`ConnectInfo`) của kết nối.
pub async fn send_from(
    router: &Router,
    peer: std::net::SocketAddr,
    method: Method,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, String)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    for (k, v) in headers {
        builder = builder.header(*k, v);
    }
    let req = match body {
        Some(b) => builder
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request");
    let mut req = req;
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(peer));
    let resp = router.clone().oneshot(req).await.expect("response");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, json)
}

impl TestApp {
    pub fn new() -> TestApp {
        let (db, ids) = seeded_db();
        let shared = Arc::new(Mutex::new(db));
        let data_dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(data_dir.path().join("images")).expect("images dir");
        TestApp {
            router: build_router(AppState {
                db: Arc::clone(&shared),
                data_dir: data_dir.path().to_path_buf(),
            }),
            data_dir,
            db: shared,
            ids,
        }
    }

    /// Đăng nhập bằng mật khẩu mẫu trên thiết bị chính.
    pub async fn login(&self, username: &str) -> Tokens {
        let (status, body) = send(
            &self.router,
            Method::POST,
            "/api/v1/auth/login",
            Some(serde_json::json!({"username": username, "password": SEED_PASSWORD})),
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", self.ids.device_token.clone()),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "đăng nhập {username}: {body}");
        Tokens {
            device_token: self.ids.device_token.clone(),
            session_token: body["session_token"].as_str().expect("token").to_string(),
        }
    }

    /// Gọi API; có `tokens` thì gửi đủ 3 header, không thì chỉ gửi header phiên bản.
    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        tokens: Option<&Tokens>,
    ) -> (StatusCode, Value) {
        let mut headers = vec![("x-pos-api-version", "1".to_string())];
        if let Some(t) = tokens {
            headers.push(("x-device-token", t.device_token.clone()));
            headers.push(("authorization", format!("Bearer {}", t.session_token)));
        }
        send(&self.router, method, path, body, &headers).await
    }
}
