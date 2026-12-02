//! Logo cửa hàng qua HTTP (M6 Task 10): `PUT` / `DELETE /api/v1/store/logo`.

mod common;

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use pos_api::hub::EventHub;
use pos_api::{AppState, build_router};
use pos_core::db::Db;
use pos_core::testing::{SEED_PASSWORD, SeedIds, seeded_db};
use serde_json::{Value, json};
use tower::ServiceExt;

use common::send;

const BOUNDARY: &str = "----posstudiologo";

struct App {
    router: Router,
    db: Arc<Mutex<Db>>,
    hub: Arc<EventHub>,
    ids: SeedIds,
    _dir: tempfile::TempDir,
}

impl App {
    fn new() -> App {
        let (db, ids) = seeded_db();
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(db, dir.path().to_path_buf());
        App {
            db: Arc::clone(&state.db),
            hub: Arc::clone(&state.hub),
            router: build_router(state),
            ids,
            _dir: dir,
        }
    }

    async fn login(&self, username: &str) -> String {
        let (status, body) = send(
            &self.router,
            Method::POST,
            "/api/v1/auth/login",
            Some(json!({"username": username, "password": SEED_PASSWORD})),
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", self.ids.device_token.clone()),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["session_token"].as_str().unwrap().to_string()
    }

    fn headers(&self, session: &str) -> Vec<(&'static str, String)> {
        vec![
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", self.ids.device_token.clone()),
            ("authorization", format!("Bearer {session}")),
        ]
    }

    async fn call(&self, method: Method, path: &str, session: &str) -> (StatusCode, Value) {
        send(&self.router, method, path, None, &self.headers(session)).await
    }

    async fn upload(&self, field: &str, data: &[u8], session: &str) -> (StatusCode, Value) {
        let mut body = Vec::new();
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; \
                 filename=\"logo.png\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let mut req = Request::builder()
            .method(Method::PUT)
            .uri("/api/v1/store/logo")
            .header(
                "content-type",
                format!("multipart/form-data; boundary={BOUNDARY}"),
            );
        for (k, v) in self.headers(session) {
            req = req.header(k, v);
        }
        let resp = self
            .router
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Khoá cài đặt của dòng `change_log` mới nhất.
    fn last_changed_setting(&self) -> String {
        let db = self.db.lock().unwrap();
        db.conn()
            .query_row(
                "SELECT s.key FROM change_log c JOIN settings s ON s.id = c.row_id \
                 WHERE c.table_name = 'settings' ORDER BY c.seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }
}

fn png_with_alpha(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, _| {
        image::Rgba([10, 20, 30, if x < w / 2 { 255 } else { 0 }])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn logo_upload_and_delete() {
    let app = App::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;

    let (status, info) = app.call(Method::GET, "/api/v1/settings/store", &ngan).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["logo_png"], Value::Null);

    // Thu ngân không có system.settings.
    let (status, body) = app.upload("file", &png_with_alpha(100, 50), &ngan).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "system.settings");
    // Kiểm quyền trước khi đọc thân: thân sai (thiếu field file) vẫn là 403, không phải 400.
    let (status, body) = app.upload("other", b"x", &ngan).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let seq = app.hub.last_seq();
    let (status, info) = app.upload("file", &png_with_alpha(1200, 300), &chu).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["name"], "Tạp hoá Test");
    let b64 = info["logo_png"].as_str().unwrap();
    assert!(b64.starts_with("iVBORw0KGgo"), "PNG base64");
    // Thu về khung 576 × 200 (giữ tỉ lệ 4 : 1 → 576 × 144).
    let png = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap()
    };
    let img = image::load_from_memory(&png).unwrap();
    assert_eq!((img.width(), img.height()), (576, 144));
    // Ghi `settings` khoá `store.logo` → `settings.changed` được phát.
    assert!(app.hub.last_seq() > seq);
    assert_eq!(app.last_changed_setting(), "store.logo");
    let (_, got) = app.call(Method::GET, "/api/v1/settings/store", &ngan).await;
    assert_eq!(got["logo_png"], info["logo_png"]);

    // File không phải ảnh / thiếu field file.
    let (status, body) = app.upload("file", b"khong phai anh", &chu).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "file");
    let (status, body) = app.upload("other", b"x", &chu).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "file");

    let (status, body) = app.call(Method::DELETE, "/api/v1/store/logo", &ngan).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let seq = app.hub.last_seq();
    let (status, info) = app.call(Method::DELETE, "/api/v1/store/logo", &chu).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["logo_png"], Value::Null);
    assert!(app.hub.last_seq() > seq);
    let (_, got) = app.call(Method::GET, "/api/v1/settings/store", &ngan).await;
    assert_eq!(got["logo_png"], Value::Null);
}
