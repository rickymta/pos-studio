//! Khôi phục bản sao lưu (M7 Task 5) trên server thật (`serve`, thư mục tạm, CSDL file):
//! tại chỗ (bảo trì, ngắt thiết bị, mở lại kết nối đọc), khi chưa thiết lập, `pos-server
//! --restore` (`restore_offline`).

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::Router;
use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use pos_api::restore::{RestoreFaults, RestorePause, restore_offline};
use pos_api::{SafetyConfig, ServerConfig, ServerHandle, serve};
use pos_core::backup::{BackupKind, extract_db, list_backups};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::testing::{SEED_PASSWORD, SeedIds, add_paired_device, post_for_test, seeded_db_at};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::{TestApp, Tokens, send, send_from};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Server {
    handle: ServerHandle,
    router: Router,
    ids: SeedIds,
    dir: tempfile::TempDir,
}

fn config(dir: &Path, safety: SafetyConfig) -> ServerConfig {
    ServerConfig {
        data_dir: dir.to_path_buf(),
        bind: "127.0.0.1:0".parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety,
    }
}

fn faults(f: RestoreFaults) -> SafetyConfig {
    SafetyConfig {
        restore_faults: f,
        ..SafetyConfig::for_test()
    }
}

async fn start(safety: SafetyConfig) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let handle = serve(config(dir.path(), safety)).await.unwrap();
    let router = handle.router_for_test();
    Server {
        handle,
        router,
        ids,
        dir,
    }
}

fn headers(t: &Tokens) -> Vec<(&'static str, String)> {
    vec![
        ("x-pos-api-version", "1".to_string()),
        ("x-device-token", t.device_token.clone()),
        ("authorization", format!("Bearer {}", t.session_token)),
    ]
}

async fn login_on(router: &Router, device_token: &str, username: &str) -> (StatusCode, Value) {
    send(
        router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": username, "password": SEED_PASSWORD})),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", device_token.to_string()),
        ],
    )
    .await
}

fn tokens(device_token: &str, body: &Value) -> Tokens {
    Tokens {
        device_token: device_token.to_string(),
        session_token: body["session_token"].as_str().unwrap().to_string(),
    }
}

impl Server {
    fn backups_dir(&self) -> PathBuf {
        self.dir.path().join("backups")
    }

    async fn login(&self, username: &str) -> Tokens {
        let (status, body) = login_on(&self.router, &self.ids.device_token, username).await;
        assert_eq!(status, StatusCode::OK, "đăng nhập {username}: {body}");
        tokens(&self.ids.device_token, &body)
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        t: &Tokens,
    ) -> (StatusCode, Value) {
        send(&self.router, method, path, body, &headers(t)).await
    }

    async fn backup(&self, t: &Tokens) -> String {
        let (status, body) = self
            .call(Method::POST, "/api/v1/backups", Some(json!({})), t)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["file_name"].as_str().unwrap().to_string()
    }

    /// Hàng bán được (có tồn) + ca mở; trả `(product_id, unit_id)`.
    async fn ready_to_sell(&self, t: &Tokens) -> (String, String) {
        let ids = {
            let db = self.handle.db_for_test();
            let mut db = db.lock().unwrap();
            let product = pos_core::catalog::products::create(
                &mut db,
                &pos_core::auth::Actor::system(self.ids.device_id.clone()),
                water(),
            )
            .unwrap();
            post_for_test(
                &mut db,
                &pos_core::auth::Actor::system(self.ids.device_id.clone()),
                Movement {
                    product_id: &product.id,
                    lot: LotRef::None,
                    qty_delta_milli: 1_000_000,
                    kind: MovementKind::Opening,
                    ref_type: "test",
                    ref_id: "opening-restore",
                    ref_line_id: None,
                    amount: Some(1_000_000),
                },
            );
            (product.id.clone(), product.units[0].id.clone())
        };
        let (status, shift) = self
            .call(
                Method::POST,
                "/api/v1/shifts",
                Some(json!({"opening_cash": 0})),
                t,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{shift}");
        ids
    }

    async fn sell(&self, t: &Tokens, item: &(String, String)) -> String {
        let body = json!({
            "id": pos_core::ids::new_id(),
            "lines": [{"product_id": item.0, "unit_id": item.1, "qty_milli": 1_000}],
            "paid_cash": 10_000_000,
            "paid_transfer": 0,
        });
        let (status, inv) = self
            .call(Method::POST, "/api/v1/invoices", Some(body), t)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{inv}");
        inv["id"].as_str().unwrap().to_string()
    }

    async fn restore(&self, t: &Tokens, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, "/api/v1/backups/restore", Some(body), t)
            .await
    }

    /// Số hoá đơn `id` đọc qua **kết nối đọc** của server (báo cáo).
    fn invoices_on_reader(&self, id: &str) -> i64 {
        let reader = self.handle.reader_for_test().expect("có kết nối đọc");
        let r = reader.lock().unwrap();
        r.conn()
            .query_row("SELECT COUNT(*) FROM invoices WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
    }

    async fn ws(&self, t: &Tokens) -> Ws {
        let url = format!(
            "ws://{}/api/v1/events?api_version=1",
            self.handle.local_addr
        );
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.expect("nối WS");
        let hello = json!({
            "type": "hello",
            "device_token": t.device_token,
            "session_token": t.session_token,
        });
        ws.send(Message::Text(hello.to_string().into()))
            .await
            .unwrap();
        loop {
            match next(&mut ws).await {
                Some(Ok(v)) if v["kind"] == "ready" => return ws,
                Some(Ok(_)) => continue,
                other => panic!("chờ ready: {other:?}"),
            }
        }
    }

    async fn stop(self) {
        self.handle.shutdown_and_wait(Duration::from_secs(5)).await;
    }
}

fn water() -> pos_core::catalog::products::ProductInput {
    use pos_core::catalog::products::{ProductInput, ProductUnitInput};
    ProductInput {
        sku: None,
        name: "Nước suối khôi phục".into(),
        category_id: None,
        brand: None,
        base_unit: "chai".into(),
        track_lot: false,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![ProductUnitInput {
            id: None,
            name: "chai".into(),
            factor_milli: 1000,
            sale_price: 10_000,
            last_purchase_price: Some(5_000),
            for_purchase: true,
            for_sale: true,
            is_default_purchase: true,
            is_default_sale: true,
            barcodes: vec![],
        }],
    }
}

/// Tin kế tiếp: `Some(Ok(json))`, `Some(Err(mã đóng))`, `None` khi kết nối hết.
async fn next(ws: &mut Ws) -> Option<Result<Value, Option<u16>>> {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("chờ tin WS quá lâu");
        match msg {
            Some(Ok(Message::Text(t))) => {
                return Some(Ok(serde_json::from_str(t.as_str()).unwrap()));
            }
            Some(Ok(Message::Close(frame))) => return Some(Err(frame.map(|f| u16::from(f.code)))),
            Some(Ok(_)) => continue,
            Some(Err(_)) | None => return None,
        }
    }
}

fn kinds_in(dir: &Path) -> Vec<BackupKind> {
    list_backups(dir)
        .unwrap()
        .into_iter()
        .filter_map(|b| b.manifest.ok().map(|m| m.kind))
        .collect()
}

fn before_restore_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.contains(".before-restore-") && !n.ends_with("-wal") && !n.ends_with("-shm"))
        .collect()
}

/// RF4: khôi phục thay dữ liệu, mọi phiên bị xoá, WS nhận `server.restarted` rồi đóng 1012,
/// kết nối đọc (báo cáo) thấy dữ liệu đã khôi phục.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restore_replaces_data_and_logs_everyone_out() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let item = s.ready_to_sell(&chu).await;
    let file = s.backup(&chu).await;
    let x = s.sell(&chu, &item).await;
    assert_eq!(s.invoices_on_reader(&x), 1);
    let mut ws = s.ws(&chu).await;

    let (status, body) = s.restore(&chu, json!({"file_name": file})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["restored"]["file_name"], file.as_str());
    assert_eq!(body["restored"]["kind"], "manual");
    assert_eq!(body["pre_restore"]["kind"], "pre_restore");
    assert_eq!(body["main_epoch"], 1);

    // WS: `server.restarted` rồi đóng 1012.
    let mut restarted = false;
    let code = loop {
        match next(&mut ws).await {
            Some(Ok(v)) => restarted |= v["kind"] == "server.restarted",
            Some(Err(code)) => break code,
            None => panic!("WS đóng không có khung Close"),
        }
    };
    assert!(restarted);
    assert_eq!(code, Some(1012));

    // Phiên cũ hết; thiết bị máy chính vẫn dùng được token cũ.
    let (status, body) = s.call(Method::GET, "/api/v1/auth/me", None, &chu).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let chu = s.login("chu").await;
    let (status, body) = s
        .call(Method::GET, &format!("/api/v1/invoices/{x}"), None, &chu)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    // Kết nối đọc đã mở lại trên file mới.
    assert_eq!(s.invoices_on_reader(&x), 0);
    let (status, body) = s
        .call(Method::GET, "/api/v1/reports/overview", None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Bán tiếp được trên dữ liệu đã khôi phục (ca mở có trong bản).
    s.sell(&chu, &item).await;
    // File cũ được giữ cạnh `pos.db`.
    assert_eq!(before_restore_files(s.dir.path()).len(), 1);
    assert!(
        !s.dir
            .path()
            .join("restore-tmp")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some())
    );
    s.stop().await;
}

/// Khôi phục tại chỗ một bản cũ hơn: không cấp lại số hoá đơn đã in sau lúc sao lưu, thiết bị
/// đã thu hồi sau lúc sao lưu vẫn bị thu hồi.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restore_keeps_issued_numbers_and_revocations() {
    let s = start(SafetyConfig::for_test()).await;
    let counter = {
        let db = s.handle.db_for_test();
        let mut db = db.lock().unwrap();
        add_paired_device(&mut db, "Quầy 1")
    };
    let chu = s.login("chu").await;
    let item = s.ready_to_sell(&chu).await;
    let file = s.backup(&chu).await;
    let mut printed = String::new();
    for _ in 0..3 {
        let id = s.sell(&chu, &item).await;
        let (_, inv) = s
            .call(Method::GET, &format!("/api/v1/invoices/{id}"), None, &chu)
            .await;
        printed = inv["code"].as_str().unwrap().to_string();
    }
    let (status, body) = s
        .call(
            Method::POST,
            &format!("/api/v1/devices/{}/revoke", counter.0),
            None,
            &chu,
        )
        .await;
    assert!(status.is_success(), "{body}");

    let (status, body) = s.restore(&chu, json!({"file_name": file})).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = login_on(&s.router, &counter.1, "chu").await;
    assert_ne!(
        status,
        StatusCode::OK,
        "thiết bị đã thu hồi đăng nhập lại được: {body}"
    );
    let chu = s.login("chu").await;
    let id = s.sell(&chu, &item).await;
    let (_, inv) = s
        .call(Method::GET, &format!("/api/v1/invoices/{id}"), None, &chu)
        .await;
    let num = |code: &str| {
        code.trim_start_matches(|c: char| !c.is_ascii_digit())
            .parse::<i64>()
            .unwrap()
    };
    let code = inv["code"].as_str().unwrap();
    assert!(
        num(code) > num(&printed),
        "cấp lại số {code} (đã in {printed})"
    );
    s.stop().await;
}

/// RF4: luôn có bản `pre_restore` chứa dữ liệu ngay trước khi khôi phục.
#[tokio::test]
async fn restore_keeps_pre_restore_backup() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let item = s.ready_to_sell(&chu).await;
    let file = s.backup(&chu).await;
    let x = s.sell(&chu, &item).await;
    let (status, body) = s.restore(&chu, json!({"file_name": file})).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let pre = list_backups(&s.backups_dir())
        .unwrap()
        .into_iter()
        .find(|b| {
            b.manifest
                .as_ref()
                .is_ok_and(|m| m.kind == BackupKind::PreRestore)
        })
        .expect("có bản pre_restore");
    assert_eq!(body["pre_restore"]["file_name"], pre.file_name.as_str());
    let out = s.dir.path().join("pre.db");
    extract_db(&pre.path, &out).unwrap();
    let conn = pos_core::db::Connection::open(&out).unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM invoices WHERE id = ?1", [&x], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        n, 1,
        "bản pre_restore có hoá đơn bán sau bản được khôi phục"
    );
    drop(conn);

    // Trạng thái sao lưu ghi nhận bản pre_restore (trong CSDL đã khôi phục).
    let chu = s.login("chu").await;
    let (status, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all["status"]["last_ok"]["kind"], "pre_restore");
    s.stop().await;
}

/// Khôi phục bản đặc biệt cũ nhất khi đã có 10 bản đặc biệt: bản `pre_restore` (thứ 11) không
/// được dọn mất gói đang khôi phục, cũng không dọn ảnh chỉ gói đó nhắc tới trong kho ảnh chung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restoring_oldest_of_ten_specials_keeps_archive_and_images() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let item = s.ready_to_sell(&chu).await;
    let images = s.dir.path().join("images");
    let image_id = pos_core::ids::new_id();
    {
        let db = s.handle.db_for_test();
        let db = db.lock().unwrap();
        db.conn()
            .execute(
                "INSERT INTO product_images(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, product_id, file_name, sort) \
                 SELECT ?1, store_id, created_at, updated_at, row_version, updated_by_device, \
                 id, 'a.jpg', 0 FROM products WHERE id = ?2",
                [&image_id, &item.0],
            )
            .unwrap();
    }
    let names = [format!("{image_id}.jpg"), format!("{image_id}_thumb.jpg")];
    for n in &names {
        std::fs::write(images.join(n), b"jpg").unwrap();
    }
    let oldest = s.backup(&chu).await;
    // Ảnh bị xoá sau bản cũ nhất: 9 bản sau không nhắc tới nó.
    {
        let db = s.handle.db_for_test();
        let db = db.lock().unwrap();
        db.conn()
            .execute(
                "UPDATE product_images SET deleted_at = updated_at WHERE id = ?1",
                [&image_id],
            )
            .unwrap();
    }
    for n in &names {
        std::fs::remove_file(images.join(n)).unwrap();
    }
    for _ in 0..9 {
        s.backup(&chu).await;
    }
    assert_eq!(kinds_in(&s.backups_dir()).len(), 10);

    let (status, body) = s.restore(&chu, json!({"file_name": oldest})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        s.backups_dir().join(&oldest).is_file(),
        "gói đang khôi phục bị dọn mất"
    );
    for n in &names {
        assert!(images.join(n).is_file(), "ảnh {n} không được lấy lại");
    }
    s.stop().await;
}

/// RF4: trong lúc khôi phục (đang giữ khoá CSDL), request khác nhận 503 `SERVER_MAINTENANCE`
/// ngay, không treo.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_during_restore_get_503_maintenance() {
    let pause = RestorePause::new();
    let s = start(faults(RestoreFaults {
        pause: Some(pause.clone()),
        ..Default::default()
    }))
    .await;
    let chu = s.login("chu").await;
    let file = s.backup(&chu).await;
    let restoring = {
        let router = s.router.clone();
        let h = headers(&chu);
        tokio::spawn(async move {
            send(
                &router,
                Method::POST,
                "/api/v1/backups/restore",
                Some(json!({"file_name": file})),
                &h,
            )
            .await
        })
    };
    tokio::time::timeout(Duration::from_secs(10), pause.reached())
        .await
        .expect("khôi phục không tới điểm dừng");

    for path in [
        "/api/v1/auth/me",
        "/api/v1/products",
        "/api/v1/reports/overview",
    ] {
        let (status, body) = tokio::time::timeout(
            Duration::from_secs(2),
            s.call(Method::GET, path, None, &chu),
        )
        .await
        .expect("request treo trong lúc khôi phục");
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {body}");
        assert_eq!(body["code"], "SERVER_MAINTENANCE", "{path}");
    }
    let (status, body) = login_on(&s.router, &s.ids.device_token, "chu").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    // `/health` vẫn trả lời (không có 503 trong hợp đồng).
    let health = tokio::spawn({
        let router = s.router.clone();
        async move { send(&router, Method::GET, "/api/v1/health", None, &[]).await }
    });

    pause.release();
    let (status, body) = restoring.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = health.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    // Hết bảo trì.
    let chu = s.login("chu").await;
    let (status, body) = s.call(Method::GET, "/api/v1/auth/me", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    s.stop().await;
}

/// RF1, RF4: lỗi khi mở CSDL đã khôi phục → 500 `RESTORE_FAILED`, file cũ về chỗ cũ, dữ liệu
/// còn nguyên, server vẫn bán được.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restore_failure_rolls_back() {
    let s = start(faults(RestoreFaults {
        fail_reopen: true,
        ..Default::default()
    }))
    .await;
    let chu = s.login("chu").await;
    let item = s.ready_to_sell(&chu).await;
    let file = s.backup(&chu).await;
    let x = s.sell(&chu, &item).await;

    let (status, body) = s.restore(&chu, json!({"file_name": file})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert_eq!(body["code"], "RESTORE_FAILED");

    // Phiên cũ còn (CSDL cũ không bị đụng), hoá đơn X còn, bán tiếp được.
    let (status, body) = s
        .call(Method::GET, &format!("/api/v1/invoices/{x}"), None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(s.invoices_on_reader(&x), 1);
    s.sell(&chu, &item).await;
    assert!(before_restore_files(s.dir.path()).is_empty());
    // Bản pre_restore vẫn được giữ.
    assert!(kinds_in(&s.backups_dir()).contains(&BackupKind::PreRestore));
    s.stop().await;
}

/// RF7: khôi phục chỉ từ thiết bị máy chính, cần `system.backup`, đường dẫn phải là `.posbak`.
#[tokio::test]
async fn restore_requires_main_device() {
    let app = TestApp::new();
    let (_, counter_token) = {
        let mut db = app.db.lock().unwrap();
        add_paired_device(&mut db, "Quầy 1")
    };
    let chu = app.login("chu").await;
    let (status, body) = login_on(&app.router, &counter_token, "chu").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let chu_counter = tokens(&counter_token, &body);
    let ngan = app.login("thu_ngan").await;
    let restore = |t: Tokens, body: Value| {
        let router = app.router.clone();
        async move {
            send(
                &router,
                Method::POST,
                "/api/v1/backups/restore",
                Some(body),
                &headers(&t),
            )
            .await
        }
    };
    let good = json!({"file_name": "posbak-x.posbak"});

    let (status, body) = restore(chu_counter, good.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "MAIN_DEVICE_REQUIRED");
    let (status, body) = restore(ngan, good.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "PERMISSION_DENIED");

    let not_posbak = app.data_dir.path().join("pos.txt");
    std::fs::write(&not_posbak, b"x").unwrap();
    for (body, field) in [
        (json!({"path": not_posbak.display().to_string()}), "path"),
        (json!({"path": "tuong-doi/a.posbak"}), "path"),
        (
            json!({"path": app.data_dir.path().join("khong-co.posbak").display().to_string()}),
            "path",
        ),
        (json!({"file_name": "../a.posbak"}), "file_name"),
        (json!({"file_name": "khong-co.posbak"}), "file_name"),
        (json!({}), "file_name"),
        (
            json!({"file_name": "a.posbak", "path": "C:/a.posbak"}),
            "file_name",
        ),
    ] {
        let (status, resp) = restore(chu.clone(), body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {resp}");
        assert_eq!(resp["details"]["field"], field, "{body}: {resp}");
    }
}

/// Khôi phục lên máy mới chưa thiết lập: chỉ từ loopback, kỷ nguyên + 1, cấp token máy chính.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setup_restore_only_when_not_setup_and_loopback() {
    // Máy cũ: có dữ liệu, một bản sao lưu.
    let old = start(SafetyConfig::for_test()).await;
    let chu = old.login("chu").await;
    let file = old.backup(&chu).await;
    let archive = old.backups_dir().join(&file);
    let store_id: String = {
        let db = old.handle.db_for_test();
        let db = db.lock().unwrap();
        db.store_id().unwrap()
    };
    let archive_copy = tempfile::tempdir().unwrap();
    let archive_path = archive_copy.path().join(&file);
    std::fs::copy(&archive, &archive_path).unwrap();
    old.stop().await;

    // Máy mới: chưa thiết lập.
    let dir = tempfile::tempdir().unwrap();
    let handle = serve(config(dir.path(), SafetyConfig::for_test()))
        .await
        .unwrap();
    let router = handle.router_for_test();
    let version = [("x-pos-api-version", "1".to_string())];
    let body = json!({"path": archive_path.display().to_string()});

    let (status, _, resp) = send_from(
        &router,
        ([192, 168, 1, 20], 50000).into(),
        Method::POST,
        "/api/v1/setup/restore",
        Some(body.clone()),
        &version,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{resp}");

    let (status, resp) = send(
        &router,
        Method::POST,
        "/api/v1/setup/restore",
        Some(body.clone()),
        &version,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["store_id"], store_id.as_str());
    assert_eq!(resp["restore"]["main_epoch"], 2);
    assert!(resp["restore"]["pre_restore"].is_null());
    let device_token = resp["device_token"].as_str().unwrap().to_string();

    let (status, health) = send(&router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["setup_required"], false);
    assert_eq!(health["store_id"], store_id.as_str());
    {
        let db = handle.db_for_test();
        let db = db.lock().unwrap();
        assert_eq!(pos_core::store::main_epoch(db.conn()).epoch, 2);
    }
    // Token máy chính mới dùng được.
    let (status, resp) = login_on(&router, &device_token, "chu").await;
    assert_eq!(status, StatusCode::OK, "{resp}");

    // Đã thiết lập → 409.
    let (status, resp) = send(
        &router,
        Method::POST,
        "/api/v1/setup/restore",
        Some(body),
        &version,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{resp}");
    assert_eq!(resp["code"], "SETUP_ALREADY_DONE");
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// Khôi phục lên máy mới khi máy chính cũ của cửa hàng **vẫn chạy** (dò thấy): 409
/// `MAIN_STILL_RUNNING`, máy mới vẫn chưa thiết lập (kỷ nguyên mới sẽ làm máy cũ tự tắt và dữ
/// liệu bán sau lúc sao lưu nằm lại ở đó). Máy cũ tắt rồi thì khôi phục được.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setup_restore_refused_while_old_main_alive() {
    let old = start(SafetyConfig::for_test()).await;
    let chu = old.login("chu").await;
    let file = old.backup(&chu).await;
    let archive_copy = tempfile::tempdir().unwrap();
    let archive_path = archive_copy.path().join(&file);
    std::fs::copy(old.backups_dir().join(&file), &archive_path).unwrap();
    let old_url = format!("http://{}", old.handle.local_addr);

    let dir = tempfile::tempdir().unwrap();
    let safety = SafetyConfig {
        guard: pos_api::GuardMode::Peers(vec![old_url.clone()]),
        guard_timeout: Duration::from_millis(500),
        ..SafetyConfig::for_test()
    };
    let handle = serve(config(dir.path(), safety)).await.unwrap();
    let router = handle.router_for_test();
    let version = [("x-pos-api-version", "1".to_string())];
    let body = json!({"path": archive_path.display().to_string()});
    let (status, resp) = send(
        &router,
        Method::POST,
        "/api/v1/setup/restore",
        Some(body.clone()),
        &version,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{resp}");
    assert_eq!(resp["code"], "MAIN_STILL_RUNNING");
    assert_eq!(resp["details"]["url"], old_url.as_str());
    let (_, health) = send(&router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(health["setup_required"], true, "{health}");
    assert!(
        !dir.path()
            .join("restore-tmp")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some())
    );

    // Máy cũ đã tắt → khôi phục được.
    old.stop().await;
    let (status, resp) = send(
        &router,
        Method::POST,
        "/api/v1/setup/restore",
        Some(body),
        &version,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resp}");
    assert_eq!(resp["restore"]["main_epoch"], 2);
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// `pos-server --restore`: khôi phục khi server tắt; chạy lại thấy dữ liệu của bản.
#[tokio::test]
async fn restore_offline_for_cli() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let file = s.backup(&chu).await;
    let item = s.ready_to_sell(&chu).await;
    let x = s.sell(&chu, &item).await;
    let Server {
        handle, ids, dir, ..
    } = s;
    handle.shutdown_and_wait(Duration::from_secs(5)).await;

    let archive = dir.path().join("backups").join(&file);
    let report = restore_offline(dir.path(), &archive).unwrap();
    assert_eq!(report.file_name, file);
    assert!(report.pre_restore.is_some());
    assert_eq!(report.main_epoch, 1);
    assert!(kinds_in(&dir.path().join("backups")).contains(&BackupKind::PreRestore));

    let handle = serve(config(dir.path(), SafetyConfig::for_test()))
        .await
        .unwrap();
    {
        let db = handle.db_for_test();
        let db = db.lock().unwrap();
        let n: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM invoices WHERE id = ?1", [&x], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(n, 0);
        let sessions: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sessions, 0);
    }
    let router = handle.router_for_test();
    let (status, body) = login_on(&router, &ids.device_token, "chu").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
}
