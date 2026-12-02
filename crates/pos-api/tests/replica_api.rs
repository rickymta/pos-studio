//! Máy dự phòng (M7 Task 7) trên server thật (`serve`, thư mục tạm, CSDL file): chỉ định máy dự
//! phòng, luồng `GET /api/v1/replica/stream`, `Replicator` theo máy chính (khởi động lại, khôi
//! phục), trạng thái độ trễ, ghép nối từ dòng lệnh.

mod common;

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{Method, StatusCode};
use chrono::{TimeZone, Utc};
use futures_util::{SinkExt, StreamExt};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use pos_api::hub::HubConfig;
use pos_api::replica::client::{ReplicaRunState, ReplicaStatus, ReplicatorConfig, spawn};
use pos_api::replica::{
    PeerView, ReplicaConfig, StandbyState, Thresholds, load_credentials, pair_device, standby_state,
};
use pos_api::{SafetyConfig, ServerConfig, ServerHandle, serve, serve_with_hub};
use pos_core::auth::{Actor, DeviceKind};
use pos_core::catalog::images::{self, ImageSize, image_path};
use pos_core::db::Connection;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::replica::{head_seq, open_source};
use pos_core::testing::{
    SEED_PASSWORD, SeedIds, actor_for, add_paired_device, add_paired_device_kind, post_for_test,
    seeded_db_at, synced_tables, table_digest,
};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

use common::{Tokens, send};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn replica_config() -> ReplicaConfig {
    ReplicaConfig {
        poll_every: Duration::from_millis(200),
        ..ReplicaConfig::default()
    }
}

fn safety(replica: ReplicaConfig) -> SafetyConfig {
    SafetyConfig {
        replica,
        ..SafetyConfig::for_test()
    }
}

fn config(dir: &Path, port: u16, safety: SafetyConfig) -> ServerConfig {
    ServerConfig {
        data_dir: dir.to_path_buf(),
        bind: format!("127.0.0.1:{port}").parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety,
    }
}

struct Server {
    handle: ServerHandle,
    router: Router,
    ids: SeedIds,
    dir: tempfile::TempDir,
}

/// Máy chính trên CSDL đã setup (`chu`, `thu_ngan`, `thu_kho`); `prepare` chạy trên DB trước khi
/// server mở.
async fn start_with(
    replica: ReplicaConfig,
    hub: HubConfig,
    prepare: impl FnOnce(&mut pos_core::db::Db, &SeedIds),
) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (mut db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    prepare(&mut db, &ids);
    drop(db);
    let handle = serve_with_hub(config(dir.path(), 0, safety(replica)), hub)
        .await
        .unwrap();
    let router = handle.router_for_test();
    Server {
        handle,
        router,
        ids,
        dir,
    }
}

async fn start() -> Server {
    start_with(replica_config(), HubConfig::default(), |_, _| {}).await
}

fn headers(t: &Tokens) -> Vec<(&'static str, String)> {
    vec![
        ("x-pos-api-version", "1".to_string()),
        ("x-device-token", t.device_token.clone()),
        ("authorization", format!("Bearer {}", t.session_token)),
    ]
}

async fn login_on(router: &Router, device_token: &str, username: &str) -> Tokens {
    let (status, body) = send(
        router,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": username, "password": SEED_PASSWORD})),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", device_token.to_string()),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "đăng nhập {username}: {body}");
    Tokens {
        device_token: device_token.to_string(),
        session_token: body["session_token"].as_str().unwrap().to_string(),
    }
}

impl Server {
    fn url(&self) -> String {
        format!("http://{}", self.handle.local_addr)
    }

    fn db_path(&self) -> PathBuf {
        self.dir.path().join("pos.db")
    }

    async fn login(&self, username: &str) -> Tokens {
        login_on(&self.router, &self.ids.device_token, username).await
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

    /// Ghép một quầy phụ (luồng thật), trả `(id, token)`.
    fn pair_counter(&self, name: &str) -> (String, String) {
        let db = self.handle.db_for_test();
        let mut db = db.lock().unwrap();
        add_paired_device(&mut db, name)
    }

    async fn designate(&self, t: &Tokens, device_id: &str) -> (StatusCode, Value) {
        self.call(
            Method::PUT,
            "/api/v1/replica/standby",
            Some(json!({"device_id": device_id})),
            t,
        )
        .await
    }

    async fn status(&self, t: &Tokens) -> Value {
        let (status, body) = self
            .call(Method::GET, "/api/v1/replica/status", None, t)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// Hàng bán được (có tồn) + ca mở trên máy chính; trả `(product_id, unit_id)`.
    async fn ready_to_sell(&self, t: &Tokens) -> (String, String) {
        let ids = {
            let db = self.handle.db_for_test();
            let mut db = db.lock().unwrap();
            let actor = Actor::system(self.ids.device_id.clone());
            let product = pos_core::catalog::products::create(&mut db, &actor, water()).unwrap();
            post_for_test(
                &mut db,
                &actor,
                Movement {
                    product_id: &product.id,
                    lot: LotRef::None,
                    qty_delta_milli: 1_000_000,
                    kind: MovementKind::Opening,
                    ref_type: "test",
                    ref_id: "opening-replica",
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

    /// Thêm một ảnh cho `product_id` trên máy chính; trả id ảnh.
    fn add_image(&self, product_id: &str) -> String {
        let db = self.handle.db_for_test();
        let mut db = db.lock().unwrap();
        images::add_image(
            &mut db,
            &Actor::system(self.ids.device_id.clone()),
            &self.dir.path().join("images"),
            product_id,
            images::prepare(&png()).unwrap(),
        )
        .unwrap()
        .id
    }

    fn head(&self) -> i64 {
        head_seq(&open_source(&self.db_path()).unwrap()).unwrap()
    }

    async fn stop(self) -> tempfile::TempDir {
        self.handle.shutdown_and_wait(Duration::from_secs(5)).await;
        self.dir
    }
}

fn water() -> pos_core::catalog::products::ProductInput {
    use pos_core::catalog::products::{ProductInput, ProductUnitInput};
    ProductInput {
        sku: None,
        name: "Nước suối dự phòng".into(),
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

fn png() -> Vec<u8> {
    let img = RgbImage::from_fn(40, 30, |x, y| Rgb([(x * 6) as u8, (y * 8) as u8, 90]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn replicator(server_url: &str, device: &(String, String), dir: &Path) -> ReplicatorConfig {
    ReplicatorConfig {
        server_url: server_url.to_string(),
        device_id: device.0.clone(),
        device_token: device.1.clone(),
        dir: dir.to_path_buf(),
        app_version: "test".into(),
        backoff_max: Duration::from_millis(300),
    }
}

/// Chờ tới khi `pred(status)` đúng (tối đa `within`); trả trạng thái lúc đó.
async fn wait_for(
    rx: &mut watch::Receiver<ReplicaStatus>,
    within: Duration,
    what: &str,
    pred: impl Fn(&ReplicaStatus) -> bool,
) -> ReplicaStatus {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        {
            let s = rx.borrow_and_update();
            if pred(&s) {
                return s.clone();
            }
        }
        match tokio::time::timeout_at(deadline, rx.changed()).await {
            Ok(Ok(())) => {}
            _ => panic!("chờ {what} quá lâu; trạng thái: {:?}", *rx.borrow()),
        }
    }
}

/// Bản sao bằng máy chính: mọi bảng đồng bộ + `change_log`.
fn assert_same(main: &Path, replica_dir: &Path) {
    let main = open_source(main).unwrap();
    let rep = open_source(&replica_dir.join("pos.db")).unwrap();
    assert_same_conn(&main, &rep);
}

fn assert_same_conn(main: &Connection, rep: &Connection) {
    let mut tables = synced_tables(main);
    assert!(tables.len() >= 33, "{tables:?}");
    assert_eq!(tables, synced_tables(rep));
    tables.push("change_log".into());
    for t in tables {
        assert_eq!(table_digest(main, &t), table_digest(rep, &t), "bảng {t}");
    }
}

// ===== WebSocket thô =====

#[derive(Debug)]
enum Got {
    Json(Value),
    Binary,
    Close(Option<u16>),
    Gone,
}

async fn connect(addr: &str, api_version: &str) -> Ws {
    let url = format!("ws://{addr}/api/v1/replica/stream?api_version={api_version}");
    let (ws, _) = tokio_tungstenite::connect_async(url).await.expect("nối WS");
    ws
}

async fn send_json(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

async fn next(ws: &mut Ws) -> Got {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("chờ tin WS quá lâu");
        return match msg {
            Some(Ok(Message::Text(t))) => Got::Json(serde_json::from_str(t.as_str()).unwrap()),
            Some(Ok(Message::Binary(_))) => Got::Binary,
            Some(Ok(Message::Close(frame))) => Got::Close(frame.map(|f| u16::from(f.code))),
            Some(Ok(_)) => continue,
            Some(Err(_)) | None => Got::Gone,
        };
    }
}

/// Tin `error` (mã) rồi đóng với `close`.
async fn expect_error_close(ws: &mut Ws, code: &str, close: u16) {
    match next(ws).await {
        Got::Json(v) => {
            assert_eq!(v["type"], "error", "{v}");
            assert_eq!(v["code"], code, "{v}");
        }
        other => panic!("chờ error {code}: {other:?}"),
    }
    match next(ws).await {
        Got::Close(c) => assert_eq!(c, Some(close)),
        other => panic!("chờ đóng {close}: {other:?}"),
    }
}

fn hello(token: &str) -> Value {
    json!({"type": "hello", "device_token": token, "app_version": "test"})
}

// ===== Test =====

#[tokio::test]
async fn designate_standby_rules() {
    let s = start().await;
    let owner = s.login("chu").await;
    let cashier = s.login("thu_ngan").await;
    let counter = s.pair_counter("Quầy dự phòng");
    let other = s.pair_counter("Quầy 2");
    let mobile = {
        let db = s.handle.db_for_test();
        let mut db = db.lock().unwrap();
        add_paired_device_kind(&mut db, "Điện thoại", DeviceKind::Mobile)
    };

    // Kênh sự kiện của chủ: chờ `settings.changed` id `standby`.
    let mut events = {
        let url = format!("ws://{}/api/v1/events?api_version=1", s.handle.local_addr);
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        send_json(
            &mut ws,
            json!({"type": "hello", "device_token": owner.device_token, "session_token": owner.session_token}),
        )
        .await;
        loop {
            match next(&mut ws).await {
                Got::Json(v) if v["kind"] == "ready" => break ws,
                Got::Json(_) => continue,
                other => panic!("chờ ready: {other:?}"),
            }
        }
    };

    // Chưa chỉ định.
    assert_eq!(s.status(&owner).await["standby"], Value::Null);

    // Điện thoại, máy chính, id lạ → 400 field device_id.
    for id in [mobile.0.as_str(), s.ids.device_id.as_str(), "khong-co"] {
        let (status, body) = s.designate(&owner, id).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{id}: {body}");
        assert_eq!(body["details"]["field"], "device_id", "{body}");
    }
    // Thu ngân không có `system.backup`.
    let (status, body) = s.designate(&cashier, &counter.0).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "PERMISSION_DENIED");

    let (status, body) = s.designate(&owner, &counter.0).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let st = &body["standby"];
    assert_eq!(st["device_id"], counter.0.as_str());
    assert_eq!(st["name"], "Quầy dự phòng");
    assert_eq!(st["state"], "never");
    assert_eq!(st["connected"], false);
    assert_eq!(st["lag_seconds"], Value::Null);
    // Chỉ định lại cùng máy: giữ `since`.
    let (_, again) = s.designate(&owner, &counter.0).await;
    assert_eq!(again["standby"]["since"], st["since"]);

    let (status, devices) = s.call(Method::GET, "/api/v1/devices", None, &owner).await;
    assert_eq!(status, StatusCode::OK);
    for d in devices.as_array().unwrap() {
        assert_eq!(
            d["is_standby"],
            d["id"] == counter.0.as_str(),
            "is_standby của {d}"
        );
    }

    // Mọi client nhận `settings.changed` id `standby`.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(
            Instant::now() < deadline,
            "không thấy settings.changed standby"
        );
        match next(&mut events).await {
            Got::Json(v)
                if v["kind"] == "settings.changed"
                    && v["ids"].as_array().unwrap().iter().any(|i| i == "standby") =>
            {
                break;
            }
            Got::Json(_) => continue,
            other => panic!("kênh sự kiện: {other:?}"),
        }
    }

    // Đổi sang máy khác.
    let (status, body) = s.designate(&owner, &other.0).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["standby"]["device_id"], other.0.as_str());

    // Bỏ chỉ định.
    let (status, _) = s
        .call(Method::DELETE, "/api/v1/replica/standby", None, &owner)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = s
        .call(Method::DELETE, "/api/v1/replica/standby", None, &owner)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "bỏ khi chưa có vẫn 204");
    assert_eq!(s.status(&owner).await["standby"], Value::Null);
    let (_, devices) = s.call(Method::GET, "/api/v1/devices", None, &owner).await;
    assert!(
        devices
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["is_standby"] == false)
    );

    // Quầy đã thu hồi không chỉ định được.
    let (status, body) = s
        .call(
            Method::POST,
            &format!("/api/v1/devices/{}/revoke", counter.0),
            None,
            &owner,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = s.designate(&owner, &counter.0).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "device_id");
    s.stop().await;
}

#[tokio::test]
async fn stream_rejects_non_standby_and_unknown() {
    let hub = HubConfig {
        hello_timeout: Duration::from_millis(300),
        ..HubConfig::default()
    };
    let s = start_with(replica_config(), hub, |_, _| {}).await;
    let owner = s.login("chu").await;
    let addr = s.handle.local_addr.to_string();
    let counter = s.pair_counter("Quầy chưa chỉ định");

    // Quầy chưa chỉ định → error NOT_STANDBY, 4403.
    let mut ws = connect(&addr, "1").await;
    send_json(&mut ws, hello(&counter.1)).await;
    expect_error_close(&mut ws, "NOT_STANDBY", 4403).await;

    // Token lạ → 4404 (không có tin kèm).
    let mut ws = connect(&addr, "1").await;
    send_json(&mut ws, hello("token-khong-ton-tai")).await;
    assert!(matches!(next(&mut ws).await, Got::Close(Some(4404))));

    // api_version khác → error API_VERSION_MISMATCH, 4409.
    let mut ws = connect(&addr, "2").await;
    expect_error_close(&mut ws, "API_VERSION_MISMATCH", 4409).await;

    // Không gửi hello → 4400 sau hello_timeout; hello hỏng → 4400.
    let mut ws = connect(&addr, "1").await;
    assert!(matches!(next(&mut ws).await, Got::Close(Some(4400))));
    let mut ws = connect(&addr, "1").await;
    send_json(&mut ws, json!({"type": "ack", "seq": 1})).await;
    assert!(matches!(next(&mut ws).await, Got::Close(Some(4400))));

    // Máy dự phòng được chỉ định nhưng app khác phiên bản CSDL → error SCHEMA_MISMATCH, 1000.
    let (status, _) = s.designate(&owner, &counter.0).await;
    assert_eq!(status, StatusCode::OK);
    let mut ws = connect(&addr, "1").await;
    let mut h = hello(&counter.1);
    h["schema_version"] = json!(pos_core::db::supported_schema_version() + 1);
    send_json(&mut ws, h).await;
    expect_error_close(&mut ws, "SCHEMA_MISMATCH", 1000).await;

    // Đúng máy dự phòng: ready rồi ảnh chụp (chưa có vị trí).
    let mut ws = connect(&addr, "1").await;
    send_json(&mut ws, hello(&counter.1)).await;
    match next(&mut ws).await {
        Got::Json(v) => {
            assert_eq!(v["type"], "ready", "{v}");
            assert_eq!(v["store_id"], s.ids.store_id.as_str());
            assert_eq!(v["main_epoch"], 1);
        }
        other => panic!("chờ ready: {other:?}"),
    }
    match next(&mut ws).await {
        Got::Json(v) => assert_eq!(v["type"], "snapshot_begin", "{v}"),
        other => panic!("chờ snapshot_begin: {other:?}"),
    }
    drop(ws);

    // Quầy bị thu hồi → 4403.
    let (status, _) = s
        .call(
            Method::POST,
            &format!("/api/v1/devices/{}/revoke", counter.0),
            None,
            &owner,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut ws = connect(&addr, "1").await;
    send_json(&mut ws, hello(&counter.1)).await;
    expect_error_close(&mut ws, "NOT_STANDBY", 4403).await;
    s.stop().await;
}

#[tokio::test]
async fn replicator_follows_main_end_to_end() {
    let s = start().await;
    let owner = s.login("chu").await;
    let counter = s.pair_counter("Quầy dự phòng");
    let (status, _) = s.designate(&owner, &counter.0).await;
    assert_eq!(status, StatusCode::OK);

    let standby = tempfile::tempdir().unwrap();
    let rep_dir = standby.path().join("standby");
    let h = spawn(replicator(&s.url(), &counter, &rep_dir));
    let mut rx = h.status.clone();
    wait_for(
        &mut rx,
        Duration::from_secs(10),
        "ảnh chụp đầu",
        |st| st.snapshots == 1 && st.state == ReplicaRunState::Streaming,
    )
    .await;
    assert_eq!(
        s.handle.replica_for_test().snapshots_sent(),
        1,
        "một ảnh chụp"
    );

    let item = s.ready_to_sell(&owner).await;
    for _ in 0..3 {
        s.sell(&owner, &item).await;
    }
    let image_id = s.add_image(&item.0);
    let head = s.head();
    let st = wait_for(&mut rx, Duration::from_secs(5), "theo kịp", |st| {
        st.last_seq == Some(head)
    })
    .await;
    assert_eq!(st.store_id.as_deref(), Some(s.ids.store_id.as_str()));
    assert_eq!(st.snapshots, 1, "theo lô, không chụp lại");
    assert_same(&s.db_path(), &rep_dir);

    // Ảnh xin về (nguyên tử) sau lô.
    let deadline = Instant::now() + Duration::from_secs(5);
    let images = rep_dir.join("images");
    while !(image_path(&images, &image_id, ImageSize::Full).is_file()
        && image_path(&images, &image_id, ImageSize::Thumb).is_file())
    {
        assert!(Instant::now() < deadline, "ảnh chưa về bản sao");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        std::fs::read(image_path(&images, &image_id, ImageSize::Full)).unwrap(),
        std::fs::read(image_path(
            &s.dir.path().join("images"),
            &image_id,
            ImageSize::Full
        ))
        .unwrap()
    );

    let body = s.status(&owner).await;
    let st = &body["standby"];
    assert_eq!(st["connected"], true, "{body}");
    assert_eq!(st["state"], "streaming", "{body}");
    assert_eq!(st["lag_rows"], 0, "{body}");
    assert_eq!(st["acked_seq"], head, "{body}");
    assert_eq!(st["head_seq"], head, "{body}");
    assert!(st["snapshot_at"].is_string(), "{body}");

    h.stop().await;
    assert_eq!(rx.borrow().state, ReplicaRunState::Idle);
    // Luồng đóng → máy chính ghi lúc ngắt.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let body = s.status(&owner).await;
        if body["standby"]["connected"] == false && body["standby"]["disconnected_at"].is_string() {
            break;
        }
        assert!(Instant::now() < deadline, "chưa ghi ngắt: {body}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.stop().await;
}

#[tokio::test]
async fn replicator_survives_main_restart() {
    let s = start().await;
    let owner = s.login("chu").await;
    let counter = s.pair_counter("Quầy dự phòng");
    assert_eq!(s.designate(&owner, &counter.0).await.0, StatusCode::OK);
    let item = s.ready_to_sell(&owner).await;
    s.sell(&owner, &item).await;

    let standby = tempfile::tempdir().unwrap();
    let rep_dir = standby.path().join("standby");
    let h = spawn(replicator(&s.url(), &counter, &rep_dir));
    let mut rx = h.status.clone();
    let head = s.head();
    wait_for(
        &mut rx,
        Duration::from_secs(10),
        "đồng bộ đầu",
        |st| st.snapshots == 1 && st.last_seq == Some(head),
    )
    .await;

    // Tắt máy chính, mở lại đúng cổng và thư mục.
    let port = s.handle.local_addr.port();
    let ids = s.ids.clone();
    let dir = s.stop().await;
    wait_for(&mut rx, Duration::from_secs(5), "mất kết nối", |st| {
        st.state == ReplicaRunState::Connecting
    })
    .await;
    let mut handle = None;
    for _ in 0..50 {
        match serve(config(dir.path(), port, safety(replica_config()))).await {
            Ok(h) => {
                handle = Some(h);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
    let handle = handle.expect("mở lại máy chính cùng cổng");
    let s = Server {
        router: handle.router_for_test(),
        handle,
        ids,
        dir,
    };
    let owner = s.login("chu").await;
    // Ca vẫn mở, hàng còn tồn: bán tiếp.
    s.sell(&owner, &item).await;
    let head = s.head();
    let st = wait_for(
        &mut rx,
        Duration::from_secs(10),
        "theo kịp sau khi mở lại",
        |st| st.last_seq == Some(head) && st.state == ReplicaRunState::Streaming,
    )
    .await;
    assert_eq!(st.snapshots, 1, "nối lại không chụp lại");
    assert_eq!(s.handle.replica_for_test().snapshots_sent(), 0);
    assert_same(&s.db_path(), &rep_dir);
    h.stop().await;
    s.stop().await;
}

#[tokio::test]
async fn replicator_resnapshots_after_restore() {
    let s = start().await;
    let owner = s.login("chu").await;
    let counter = s.pair_counter("Quầy dự phòng");
    assert_eq!(s.designate(&owner, &counter.0).await.0, StatusCode::OK);
    let item = s.ready_to_sell(&owner).await;
    s.sell(&owner, &item).await;
    let (status, backup) = s
        .call(Method::POST, "/api/v1/backups", Some(json!({})), &owner)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{backup}");
    let file_name = backup["file_name"].as_str().unwrap().to_string();
    s.sell(&owner, &item).await;

    let standby = tempfile::tempdir().unwrap();
    let rep_dir = standby.path().join("standby");
    let h = spawn(replicator(&s.url(), &counter, &rep_dir));
    let mut rx = h.status.clone();
    let head = s.head();
    wait_for(
        &mut rx,
        Duration::from_secs(10),
        "đồng bộ đầu",
        |st| st.snapshots == 1 && st.last_seq == Some(head),
    )
    .await;

    let (status, body) = s
        .call(
            Method::POST,
            "/api/v1/backups/restore",
            Some(json!({"file_name": file_name})),
            &owner,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Thế hệ mới → chụp lại; bản sao bằng CSDL đã khôi phục.
    let head = s.head();
    wait_for(
        &mut rx,
        Duration::from_secs(15),
        "chụp lại sau khôi phục",
        |st| {
            st.snapshots == 2 && st.last_seq == Some(head) && st.state == ReplicaRunState::Streaming
        },
    )
    .await;
    assert_same(&s.db_path(), &rep_dir);
    h.stop().await;
    s.stop().await;
}

#[tokio::test]
async fn undesignate_closes_stream() {
    let s = start().await;
    let owner = s.login("chu").await;
    let counter = s.pair_counter("Quầy dự phòng");
    assert_eq!(s.designate(&owner, &counter.0).await.0, StatusCode::OK);
    let standby = tempfile::tempdir().unwrap();
    let rep_dir = standby.path().join("standby");
    let h = spawn(replicator(&s.url(), &counter, &rep_dir));
    let mut rx = h.status.clone();
    wait_for(&mut rx, Duration::from_secs(10), "đang theo", |st| {
        st.snapshots == 1 && st.state == ReplicaRunState::Streaming
    })
    .await;

    let (status, _) = s
        .call(Method::DELETE, "/api/v1/replica/standby", None, &owner)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    wait_for(&mut rx, Duration::from_secs(5), "NotStandby", |st| {
        st.state == ReplicaRunState::NotStandby
    })
    .await;
    assert_eq!(s.handle.replica_for_test().session_count(), 0);

    // Chỉ định lại + refresh → nối ngay, theo lô (không chụp lại).
    assert_eq!(s.designate(&owner, &counter.0).await.0, StatusCode::OK);
    h.refresh();
    let head = s.head();
    let st = wait_for(&mut rx, Duration::from_secs(5), "nối lại", |st| {
        st.state == ReplicaRunState::Streaming && st.last_seq == Some(head)
    })
    .await;
    assert_eq!(st.snapshots, 1);
    h.stop().await;
    s.stop().await;
}

#[tokio::test]
async fn checkout_not_blocked_by_snapshot() {
    // ~5.000 hàng + ~2.000 hoá đơn; ảnh chụp gửi chậm (mỗi khung 1 MiB chờ 100 ms).
    let replica = ReplicaConfig {
        send_delay: Some(Duration::from_millis(100)),
        ..replica_config()
    };
    let s = start_with(replica, HubConfig::default(), |db, ids| {
        let owner = actor_for(db, &ids.owner_user_id);
        let perf = pos_core::import::commit_bytes(db, &owner, &pos_core::import::perf_xlsx(5_000))
            .unwrap();
        assert!(perf.ok, "{:?}", perf.errors);
        pos_core::import::perf_sales(
            db,
            &pos_core::import::PerfSales {
                days: 4,
                invoices_per_day: 500,
                lines_per_invoice: 4,
                return_pct: 0.0,
                cancel_pct: 0.0,
            },
        )
        .unwrap();
    })
    .await;
    let owner = s.login("chu").await;
    let counter = s.pair_counter("Quầy dự phòng");
    assert_eq!(s.designate(&owner, &counter.0).await.0, StatusCode::OK);
    let item = s.ready_to_sell(&owner).await;
    s.sell(&owner, &item).await; // khởi động (bộ đệm, kết nối)

    let standby = tempfile::tempdir().unwrap();
    let rep_dir = standby.path().join("standby");
    let h = spawn(replicator(&s.url(), &counter, &rep_dir));
    let mut rx = h.status.clone();
    let st = wait_for(
        &mut rx,
        Duration::from_secs(30),
        "đang nhận ảnh chụp",
        |st| matches!(st.state, ReplicaRunState::Snapshot { received, .. } if received > 0),
    )
    .await;
    let ReplicaRunState::Snapshot { total, .. } = st.state else {
        unreachable!()
    };
    assert!(
        total > 3 * 1024 * 1024,
        "CSDL thử phải lớn hơn 3 MiB: {total}"
    );

    let mut worst = Duration::ZERO;
    for _ in 0..3 {
        assert!(
            s.handle.replica_for_test().is_snapshotting(&counter.0),
            "checkout phải chạy trong lúc truyền ảnh chụp"
        );
        let t0 = Instant::now();
        s.sell(&owner, &item).await;
        worst = worst.max(t0.elapsed());
    }
    eprintln!("ảnh chụp {total} byte; checkout chậm nhất trong lúc truyền: {worst:?}");
    assert!(
        worst < Duration::from_millis(200),
        "checkout chậm trong lúc truyền ảnh chụp: {worst:?}"
    );

    let head = s.head();
    wait_for(
        &mut rx,
        Duration::from_secs(60),
        "theo kịp sau ảnh chụp",
        |st| st.last_seq == Some(head),
    )
    .await;
    h.stop().await;
    s.stop().await;
}

#[test]
fn standby_state_thresholds() {
    let t = Thresholds::default();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap();
    let ago = |secs: i64| now - chrono::Duration::seconds(secs);
    let never = PeerView::default();
    assert_eq!(
        standby_state(now, &never, 10, None, &t),
        StandbyState::Never
    );

    let online = PeerView {
        connected: true,
        ever_connected: true,
        ..PeerView::default()
    };
    assert_eq!(
        standby_state(now, &online, 10, None, &t),
        StandbyState::Streaming
    );
    assert_eq!(
        standby_state(now, &online, 10, Some(ago(59)), &t),
        StandbyState::Streaming
    );
    assert_eq!(
        standby_state(now, &online, 10, Some(ago(61)), &t),
        StandbyState::Lagging
    );
    let snap = PeerView {
        snapshotting: true,
        ..online.clone()
    };
    assert_eq!(
        standby_state(now, &snap, 10, Some(ago(3600)), &t),
        StandbyState::Snapshotting
    );

    let gone = |secs| PeerView {
        connected: false,
        snapshotting: false,
        ever_connected: true,
        disconnected_at: Some(ago(secs)),
    };
    assert_eq!(
        standby_state(now, &gone(11 * 60), 10, None, &t),
        StandbyState::Disconnected
    );
    // Ngắt chưa quá 10 phút: theo độ trễ.
    assert_eq!(
        standby_state(now, &gone(5 * 60), 10, None, &t),
        StandbyState::Streaming
    );
    assert_eq!(
        standby_state(now, &gone(5 * 60), 10, Some(ago(5 * 60)), &t),
        StandbyState::Lagging
    );
}

#[tokio::test]
async fn pair_cli_writes_device_json() {
    let s = start().await;
    let code = {
        let db = s.handle.db_for_test();
        let mut db = db.lock().unwrap();
        let owner = actor_for(&db, &s.ids.owner_user_id);
        pos_core::auth::devices::issue_pairing_code(&mut db, &owner, None, pos_api::now_ms())
            .unwrap()
            .code
    };
    let data = tempfile::tempdir().unwrap();

    let err = pair_device(&s.url(), "000000", "Máy dự phòng", data.path())
        .await
        .unwrap_err();
    assert!(err.contains("(400)"), "{err}");
    assert!(!data.path().join("device.json").exists());

    let creds = pair_device(&s.url(), &code, "Máy dự phòng", data.path())
        .await
        .unwrap();
    assert_eq!(creds.store_id, s.ids.store_id);
    // Định dạng vỏ đọc (`src-tauri/src/credentials.rs`): {device_token, device_id, store_id}.
    let raw: Value =
        serde_json::from_slice(&std::fs::read(data.path().join("device.json")).unwrap()).unwrap();
    let mut keys: Vec<_> = raw.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["device_id", "device_token", "store_id"]);
    assert_eq!(load_credentials(data.path()).unwrap(), creds);

    // Token dùng được và thiết bị là quầy phụ, chỉ định làm máy dự phòng được.
    let owner = s.login("chu").await;
    let (status, body) = s.designate(&owner, &creds.device_id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    login_on(&s.router, &creds.device_token, "chu").await;
    s.stop().await;
}
