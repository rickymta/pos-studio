//! WebSocket `/api/v1/events` trên server thật (cổng tạm) với client `tokio-tungstenite`;
//! HTTP đi qua `ServerHandle::router_for_test()` (cùng `AppState` với server).

mod common;

use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use pos_api::hub::HubConfig;
use pos_api::{ServerConfig, ServerHandle, serve_with_hub};
use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::events::{DomainEvent, EventKind};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::testing::{SEED_PASSWORD, SeedIds, actor_for, add_paired_device, post_for_test};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::send;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const WAIT: Duration = Duration::from_secs(3);

struct Server {
    handle: ServerHandle,
    router: Router,
    ids: SeedIds,
    /// `(device_id, device_token)` của hai quầy đã ghép nối.
    a: (String, String),
    b: (String, String),
    product_id: String,
    unit_id: String,
    _dir: tempfile::TempDir,
}

fn product_input() -> ProductInput {
    ProductInput {
        sku: None,
        name: "Nước suối".into(),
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

async fn start_with(hub: HubConfig) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (mut db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    let a = add_paired_device(&mut db, "Quầy A");
    let b = add_paired_device(&mut db, "Quầy B");
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = products::create(&mut db, &owner, product_input()).unwrap();
    post_for_test(
        &mut db,
        &Actor::system(ids.device_id.clone()),
        Movement {
            product_id: &p.id,
            lot: LotRef::None,
            qty_delta_milli: 50_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(250_000),
        },
    );
    drop(db);
    let handle = serve_with_hub(
        ServerConfig {
            data_dir: dir.path().to_path_buf(),
            bind: "127.0.0.1:0".parse().unwrap(),
            advertise: false,
            dev_cors_origins: Vec::new(),
            safety: pos_api::SafetyConfig::for_test(),
        },
        hub,
    )
    .await
    .unwrap();
    let router = handle.router_for_test();
    Server {
        handle,
        router,
        ids,
        a,
        b,
        product_id: p.id.clone(),
        unit_id: p.units[0].id.clone(),
        _dir: dir,
    }
}

async fn start() -> Server {
    start_with(HubConfig::default()).await
}

impl Server {
    async fn login(&self, device_token: &str, username: &str) -> String {
        let (status, body) = send(
            &self.router,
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
        body["session_token"].as_str().unwrap().to_string()
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        device_token: &str,
        session: &str,
    ) -> (StatusCode, Value) {
        send(
            &self.router,
            method,
            path,
            body,
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", device_token.to_string()),
                ("authorization", format!("Bearer {session}")),
            ],
        )
        .await
    }

    async fn connect_with(&self, query: &str) -> Ws {
        let url = format!("ws://{}/api/v1/events{query}", self.handle.local_addr);
        let (ws, _) = tokio_tungstenite::connect_async(url).await.expect("nối WS");
        ws
    }

    async fn connect(&self) -> Ws {
        self.connect_with("?api_version=1").await
    }

    /// Nối, gửi `hello` và chờ `ready`.
    async fn open(&self, device_token: &str, session: &str) -> (Ws, Value) {
        let mut ws = self.connect().await;
        hello(&mut ws, device_token, session, Some("0.1.0")).await;
        let ready = expect_kind(&mut ws, "ready").await;
        (ws, ready)
    }

    async fn devices(&self, main_session: &str) -> Vec<Value> {
        let (status, body) = self
            .call(
                Method::GET,
                "/api/v1/devices",
                None,
                &self.ids.device_token,
                main_session,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }
}

async fn hello(ws: &mut Ws, device_token: &str, session: &str, app_version: Option<&str>) {
    let mut msg = json!({"type": "hello", "device_token": device_token, "session_token": session});
    if let Some(v) = app_version {
        msg["app_version"] = json!(v);
    }
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .unwrap();
}

#[derive(Debug)]
enum Got {
    Json(Value),
    Close(Option<u16>),
    End,
}

async fn next(ws: &mut Ws, wait: Duration) -> Got {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("chờ tin WS quá lâu");
        match msg {
            Some(Ok(Message::Text(t))) => {
                return Got::Json(serde_json::from_str(t.as_str()).unwrap());
            }
            Some(Ok(Message::Close(frame))) => return Got::Close(frame.map(|f| u16::from(f.code))),
            Some(Ok(_)) => continue,
            Some(Err(_)) | None => return Got::End,
        }
    }
}

/// Đọc tới tin có `kind` (bỏ qua tin khác); panic nếu kết nối đóng trước.
async fn expect_kind(ws: &mut Ws, kind: &str) -> Value {
    loop {
        match next(ws, WAIT).await {
            Got::Json(v) if v["kind"] == kind => return v,
            Got::Json(_) => continue,
            other => panic!("chờ {kind}, kết nối đóng: {other:?}"),
        }
    }
}

/// Bỏ mọi tin tới trong `wait`.
async fn drain(ws: &mut Ws, wait: Duration) {
    while let Ok(Some(Ok(_))) = tokio::time::timeout(wait, ws.next()).await {}
}

/// Đọc tới khung Close (bỏ qua tin khác) và trả mã đóng.
async fn expect_close(ws: &mut Ws) -> u16 {
    loop {
        match next(ws, WAIT).await {
            Got::Json(_) => continue,
            Got::Close(code) => return code.expect("khung Close có mã"),
            Got::End => panic!("kết nối đóng mà không có khung Close"),
        }
    }
}

#[tokio::test]
async fn hello_then_ready_and_presence_recorded() {
    let s = start().await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let (_ws, ready) = s.open(&s.ids.device_token, &chu).await;
    assert_eq!(ready["device_id"], s.ids.device_id.as_str());
    assert_eq!(ready["server_app_version"], env!("CARGO_PKG_VERSION"));
    assert!(ready["seq"].as_i64().unwrap() > 0, "{ready}");

    let devices = s.devices(&chu).await;
    let main = devices
        .iter()
        .find(|d| d["id"] == s.ids.device_id.as_str())
        .unwrap();
    assert_eq!(main["online"], true, "{main}");
    assert_eq!(main["app_version"], "0.1.0");
    assert_eq!(main["last_ip"], "127.0.0.1");
    let a = devices.iter().find(|d| d["id"] == s.a.0.as_str()).unwrap();
    assert_eq!(a["online"], false, "{a}");
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn login_records_app_version_header_and_ip() {
    let s = start().await;
    let (status, _, body) = common::send_from(
        &s.router,
        ([192, 168, 1, 23], 50000).into(),
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "thu_ngan", "password": SEED_PASSWORD})),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-pos-app-version", "0.1.7".to_string()),
            ("x-device-token", s.a.1.clone()),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let chu = s.login(&s.ids.device_token, "chu").await;
    let devices = s.devices(&chu).await;
    let a = devices.iter().find(|d| d["id"] == s.a.0.as_str()).unwrap();
    assert_eq!(a["app_version"], "0.1.7", "{a}");
    assert_eq!(a["last_ip"], "192.168.1.23", "{a}");
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn bad_hello_closes_with_codes() {
    let s = start_with(HubConfig {
        hello_timeout: Duration::from_millis(300),
        ..HubConfig::default()
    })
    .await;
    let chu = s.login(&s.ids.device_token, "chu").await;

    // Không gửi gì: quá hạn hello.
    let mut ws = s.connect().await;
    assert_eq!(expect_close(&mut ws).await, 4400);

    // `hello` hỏng.
    let mut ws = s.connect().await;
    ws.send(Message::Text("{\"type\":\"hi\"}".into()))
        .await
        .unwrap();
    assert_eq!(expect_close(&mut ws).await, 4400);

    // Sai phiên bản API (kể cả thiếu tham số).
    for query in ["?api_version=2", ""] {
        let mut ws = s.connect_with(query).await;
        let err = expect_kind(&mut ws, "error").await;
        assert_eq!(err["code"], "API_VERSION_MISMATCH");
        assert_eq!(err["details"]["server"], "1");
        assert_eq!(
            err["details"]["server_app_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(expect_close(&mut ws).await, 4409);
    }

    // Phiên sai.
    let mut ws = s.connect().await;
    hello(&mut ws, &s.ids.device_token, "khong-phai-phien", None).await;
    expect_kind(&mut ws, "session.revoked").await;
    assert_eq!(expect_close(&mut ws).await, 4401);

    // Phiên của thiết bị khác.
    let mut ws = s.connect().await;
    hello(&mut ws, &s.a.1, &chu, None).await;
    expect_kind(&mut ws, "session.revoked").await;
    assert_eq!(expect_close(&mut ws).await, 4401);

    // Token thiết bị lạ: đóng 4404 (khác phiên sai), không có tin nào.
    let mut ws = s.connect().await;
    hello(&mut ws, "token-la", &chu, None).await;
    match next(&mut ws, WAIT).await {
        Got::Close(code) => assert_eq!(code, Some(4404)),
        other => panic!("chờ đóng 4404, nhận {other:?}"),
    }
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn sale_on_a_reaches_b() {
    let s = start().await;
    let ngan_a = s.login(&s.a.1, "thu_ngan").await;
    let chu_b = s.login(&s.b.1, "chu").await;
    let (mut ws_b, _) = s.open(&s.b.1, &chu_b).await;

    let (status, body) = s
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            &s.a.1,
            &ngan_a,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    expect_kind(&mut ws_b, "shift.changed").await;
    drain(&mut ws_b, Duration::from_millis(200)).await;

    let started = Instant::now();
    let inv_id = pos_core::ids::new_id();
    let (status, inv) = s
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(json!({
                "id": inv_id,
                "lines": [{"product_id": s.product_id, "unit_id": s.unit_id, "qty_milli": 2_000}],
                "paid_cash": 20_000,
                "paid_transfer": 0,
            })),
            &s.a.1,
            &ngan_a,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");

    let mut seen = std::collections::BTreeMap::new();
    while seen.len() < 3 {
        let Got::Json(v) = next(&mut ws_b, Duration::from_secs(1)).await else {
            panic!("kết nối B đóng");
        };
        let kind = v["kind"].as_str().unwrap().to_string();
        if ["invoice.changed", "stock.changed", "cash.changed"].contains(&kind.as_str()) {
            seen.insert(kind, v);
        }
    }
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(seen["invoice.changed"]["ids"], json!([inv_id]));
    assert!(
        seen["stock.changed"]["ids"]
            .as_array()
            .unwrap()
            .contains(&json!(s.product_id)),
        "{}",
        seen["stock.changed"]
    );
    for v in seen.values() {
        assert_eq!(v["origin_device_id"], s.a.0.as_str(), "{v}");
        assert!(v["seq"].as_i64().unwrap() > 0);
        assert!(v["at"].as_str().unwrap().ends_with('Z'));
    }
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn revoke_pushes_device_revoked_and_closes_ws() {
    let s = start().await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let chu_a = s.login(&s.a.1, "chu").await;
    let chu_b = s.login(&s.b.1, "chu").await;
    let (mut ws_a, _) = s.open(&s.a.1, &chu_a).await;
    let (mut ws_b, _) = s.open(&s.b.1, &chu_b).await;

    let started = Instant::now();
    let (status, body) = s
        .call(
            Method::POST,
            &format!("/api/v1/devices/{}/revoke", s.b.0),
            None,
            &s.ids.device_token,
            &chu,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // B: device.changed (mọi thiết bị) rồi device.revoked + 4403.
    let revoked = loop {
        match next(&mut ws_b, Duration::from_secs(1)).await {
            Got::Json(v) if v["kind"] == "device.revoked" => break v,
            Got::Json(v) => assert_eq!(v["kind"], "device.changed", "{v}"),
            other => panic!("B chờ device.revoked, nhận {other:?}"),
        }
    };
    assert_eq!(revoked["ids"], json!([s.b.0]));
    assert_eq!(expect_close(&mut ws_b).await, 4403);
    assert!(started.elapsed() < Duration::from_secs(1));

    // A: chỉ device.changed của B (B online lúc nối, thu hồi, B offline), không bị đóng.
    let changed = expect_kind(&mut ws_a, "device.changed").await;
    assert_eq!(changed["ids"], json!([s.b.0]));
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    while let Ok(m) = tokio::time::timeout_at(deadline, ws_a.next()).await {
        match m {
            Some(Ok(Message::Text(t))) => {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                assert_eq!(v["kind"], "device.changed", "{v}");
                assert_eq!(v["ids"], json!([s.b.0]), "{v}");
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            other => panic!("A không được bị đóng: {other:?}"),
        }
    }

    // B không còn online (gỡ khỏi hub ngay sau khi đóng).
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let devices = s.devices(&chu).await;
        let b = devices.iter().find(|d| d["id"] == s.b.0.as_str()).unwrap();
        let a = devices.iter().find(|d| d["id"] == s.a.0.as_str()).unwrap();
        assert_eq!(a["online"], true);
        if b["online"] == false {
            assert!(b["revoked_at"].is_string());
            break;
        }
        assert!(Instant::now() < deadline, "B vẫn online: {b}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Token B đã thu hồi: hello nhận device.revoked + 4403.
    let mut ws = s.connect().await;
    hello(&mut ws, &s.b.1, &chu_b, None).await;
    expect_kind(&mut ws, "device.revoked").await;
    assert_eq!(expect_close(&mut ws).await, 4403);
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn locking_user_revokes_their_ws_session() {
    let s = start().await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let ngan_a = s.login(&s.a.1, "thu_ngan").await;
    let chu_b = s.login(&s.b.1, "chu").await;
    let (mut ws_a, _) = s.open(&s.a.1, &ngan_a).await;
    let (mut ws_b, _) = s.open(&s.b.1, &chu_b).await;

    let (status, body) = s
        .call(
            Method::PATCH,
            &format!("/api/v1/users/{}", s.ids.cashier_user_id),
            Some(json!({"active": false})),
            &s.ids.device_token,
            &chu,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    expect_kind(&mut ws_a, "session.revoked").await;
    assert_eq!(expect_close(&mut ws_a).await, 4401);

    // Chủ trên B vẫn nối (chỉ nhận user.changed).
    expect_kind(&mut ws_b, "user.changed").await;

    // Đăng xuất chủ trên B: WS của B đóng 4401.
    let (status, body) = s
        .call(Method::POST, "/api/v1/auth/logout", None, &s.b.1, &chu_b)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    expect_kind(&mut ws_b, "session.revoked").await;
    assert_eq!(expect_close(&mut ws_b).await, 4401);
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn heartbeat_every_10s() {
    let defaults = HubConfig::default();
    assert_eq!(defaults.heartbeat, Duration::from_secs(10));
    assert_eq!(defaults.ping, Duration::from_secs(15));
    assert_eq!(defaults.hello_timeout, Duration::from_secs(5));

    let s = start_with(HubConfig {
        heartbeat: Duration::from_millis(200),
        ..HubConfig::default()
    })
    .await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let (mut ws, ready) = s.open(&s.ids.device_token, &chu).await;
    let started = Instant::now();
    for _ in 0..2 {
        match next(&mut ws, Duration::from_secs(2)).await {
            Got::Json(v) => {
                assert_eq!(v["kind"], "heartbeat", "{v}");
                assert_eq!(v["ids"], json!([]));
                assert_eq!(v["seq"], ready["seq"]);
                assert_eq!(v["origin_device_id"], Value::Null);
            }
            other => panic!("chờ heartbeat, nhận {other:?}"),
        }
    }
    assert!(started.elapsed() >= Duration::from_millis(350));
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn unanswered_pings_drop_connection() {
    let s = start_with(HubConfig {
        ping: Duration::from_millis(100),
        ..HubConfig::default()
    })
    .await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let (ws, _) = s.open(&s.ids.device_token, &chu).await;
    // Client không đọc nên không trả Pong: sau 2 Ping server bỏ kết nối.
    let hub = s.handle.hub_for_test();
    let deadline = Instant::now() + Duration::from_secs(2);
    while !hub.online_device_ids().is_empty() {
        assert!(
            Instant::now() < deadline,
            "kết nối không trả Pong vẫn online"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(ws);
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// Hiện diện không có trong `change_log`: hub phát `device.changed` khi thiết bị có kết nối đầu
/// tiên / đóng kết nối cuối cùng, để trang Thiết bị cập nhật "Đang kết nối".
#[tokio::test]
async fn presence_changes_emit_device_changed() {
    let s = start().await;
    let chu_b = s.login(&s.b.1, "chu").await;
    let ngan_a = s.login(&s.a.1, "thu_ngan").await;
    let (mut ws_b, _) = s.open(&s.b.1, &chu_b).await;

    // A nối: B nhận device.changed{[A]}; A không nhận tin hiện diện của chính nó.
    let (mut ws_a, _) = s.open(&s.a.1, &ngan_a).await;
    let ev = expect_kind(&mut ws_b, "device.changed").await;
    assert_eq!(ev["ids"], json!([s.a.0.as_str()]), "{ev}");
    assert_eq!(ev["origin_device_id"], s.a.0.as_str());
    match tokio::time::timeout(Duration::from_millis(300), ws_a.next()).await {
        Err(_) => {}
        Ok(m) => panic!("A không được nhận tin nào, nhận {m:?}"),
    }

    // Kết nối thứ hai của A: không phát lại (A vẫn online).
    let (mut ws_a2, _) = s.open(&s.a.1, &ngan_a).await;
    let _ = ws_a2.close(None).await;
    drop(ws_a2);
    // A còn một kết nối: không có device.changed.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(400);
    while let Ok(Some(Ok(m))) = tokio::time::timeout_at(deadline, ws_b.next()).await {
        if let Message::Text(t) = m {
            let v: Value = serde_json::from_str(t.as_str()).unwrap();
            assert_ne!(v["kind"], "device.changed", "A vẫn online: {v}");
        }
    }
    // Đóng kết nối cuối → B nhận device.changed{[A]}.
    let _ = ws_a.close(None).await;
    drop(ws_a);
    let ev = expect_kind(&mut ws_b, "device.changed").await;
    assert_eq!(ev["ids"], json!([s.a.0.as_str()]), "{ev}");
    let chu = s.login(&s.ids.device_token, "chu").await;
    let devices = s.devices(&chu).await;
    let a = devices.iter().find(|d| d["id"] == s.a.0.as_str()).unwrap();
    assert_eq!(a["online"], false, "{a}");
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn lagged_client_gets_resync() {
    let s = start_with(HubConfig {
        capacity: 4,
        ..HubConfig::default()
    })
    .await;
    let chu = s.login(&s.ids.device_token, "chu").await;
    let (mut ws, _) = s.open(&s.ids.device_token, &chu).await;
    let hub = s.handle.hub_for_test();
    // Runtime một luồng: tác vụ của kết nối không chạy xen giữa 50 lần phát.
    for i in 0..50 {
        hub.publish(
            vec![DomainEvent {
                kind: EventKind::ProductChanged,
                ids: vec![format!("p{i}")],
                truncated: false,
                seq: 10_000 + i,
                origin_device_id: s.ids.device_id.clone(),
            }],
            false,
        );
    }
    let resync = expect_kind(&mut ws, "resync").await;
    assert_eq!(resync["ids"], json!([]));
    // Đi tiếp: các tin còn trong kênh vẫn tới.
    expect_kind(&mut ws, "product.changed").await;

    // Hộp thư `Db` tràn cũng thành resync.
    hub.publish(Vec::new(), true);
    let mut got_resync = false;
    while !got_resync {
        match next(&mut ws, WAIT).await {
            Got::Json(v) if v["kind"] == "resync" => got_resync = true,
            Got::Json(v) => assert_eq!(v["kind"], "product.changed", "{v}"),
            other => panic!("chờ resync, nhận {other:?}"),
        }
    }
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn non_upgrade_request_is_rejected() {
    let s = start().await;
    let (status, body) = send(&s.router, Method::GET, "/api/v1/events", None, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "VALIDATION_FAILED");
    s.handle.shutdown_and_wait(Duration::from_secs(5)).await;
}
