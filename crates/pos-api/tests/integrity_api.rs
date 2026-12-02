//! Kiểm tra toàn vẹn / dựng lại số dư qua HTTP (M7 Task 4) trên server thật (`serve`, CSDL file,
//! kết nối đọc riêng).

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use pos_api::{SafetyConfig, ServerConfig, ServerHandle, serve};
use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::testing::{SEED_PASSWORD, SeedIds, actor_for, post_for_test, seeded_db_at};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::{Tokens, send};

struct Server {
    handle: ServerHandle,
    router: Router,
    ids: SeedIds,
    product_id: String,
    unit_id: String,
    _dir: tempfile::TempDir,
}

fn product_input() -> ProductInput {
    ProductInput {
        sku: None,
        name: "Nước suối Lavie".into(),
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

async fn start() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (mut db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = products::create(&mut db, &owner, product_input()).unwrap();
    post_for_test(
        &mut db,
        &Actor::system(ids.device_id.clone()),
        Movement {
            product_id: &p.id,
            lot: LotRef::None,
            qty_delta_milli: 100_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(500_000),
        },
    );
    drop(db);
    let handle = serve(ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind: "127.0.0.1:0".parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: SafetyConfig::for_test(),
    })
    .await
    .unwrap();
    let router = handle.router_for_test();
    Server {
        handle,
        router,
        ids,
        product_id: p.id.clone(),
        unit_id: p.units[0].id.clone(),
        _dir: dir,
    }
}

impl Server {
    async fn login(&self, username: &str) -> Tokens {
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
        assert_eq!(status, StatusCode::OK, "đăng nhập {username}: {body}");
        Tokens {
            device_token: self.ids.device_token.clone(),
            session_token: body["session_token"].as_str().unwrap().to_string(),
        }
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        t: &Tokens,
    ) -> (StatusCode, Value) {
        send(
            &self.router,
            method,
            path,
            body,
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", t.device_token.clone()),
                ("authorization", format!("Bearer {}", t.session_token)),
            ],
        )
        .await
    }

    /// Làm lệch số dư tồn (cache) so với sổ kho, thẳng trong CSDL.
    fn corrupt_stock(&self) {
        let db = self.handle.db_for_test();
        let db = db.lock().unwrap();
        db.conn()
            .execute(
                "UPDATE stock_lots SET qty_milli = qty_milli + 7000 WHERE product_id = ?1",
                [&self.product_id],
            )
            .unwrap();
    }

    async fn stop(self) {
        self.handle.shutdown_and_wait(Duration::from_secs(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integrity_over_http_matches_core_and_runs_on_reader() {
    let s = start().await;
    let chu = s.login("chu").await;
    let (status, report) = s.call(Method::GET, "/api/v1/integrity", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["quick"], true);
    assert_eq!(report["sqlite"], json!(["ok"]));

    s.corrupt_stock();
    let (status, report) = s
        .call(Method::GET, "/api/v1/integrity?quick=false", None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["ok"], false);
    assert_eq!(report["quick"], false);
    let stock = report["stock"].as_array().unwrap();
    assert!(!stock.is_empty(), "{report}");
    assert!(
        stock
            .iter()
            .all(|r| r["name"] == "Nước suối Lavie" && r["product_id"] == s.product_id.as_str())
    );
    assert!(
        stock
            .iter()
            .any(|r| r["expected_qty_milli"] == 100_000 && r["actual_qty_milli"] == 107_000)
    );

    // Cùng kết quả với lõi chạy trực tiếp.
    {
        let db = s.handle.db_for_test();
        let db = db.lock().unwrap();
        let actor = actor_for(&db, &s.ids.owner_user_id);
        let core = pos_core::integrity::check(db.conn(), &actor, false).unwrap();
        assert_eq!(core.stock.len(), stock.len());
        assert!(!core.ok);
    }

    // Kết nối đọc đang bị giữ (kiểm tra / báo cáo nặng): quầy vẫn thanh toán được.
    let reader = s.handle.reader_for_test().expect("có kết nối đọc");
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let holder = {
        let reader = Arc::clone(&reader);
        std::thread::spawn(move || {
            let _guard = reader.lock().unwrap();
            locked_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
        })
    };
    locked_rx.recv().unwrap();
    let blocked_check = {
        let router = s.router.clone();
        let chu = chu.clone();
        tokio::spawn(async move {
            send(
                &router,
                Method::GET,
                "/api/v1/integrity",
                None,
                &[
                    ("x-pos-api-version", "1".to_string()),
                    ("x-device-token", chu.device_token.clone()),
                    ("authorization", format!("Bearer {}", chu.session_token)),
                ],
            )
            .await
        })
    };
    let (status, shift) = s
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            &chu,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");
    let started = Instant::now();
    let (status, inv) = s
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(json!({
                "id": pos_core::ids::new_id(),
                "lines": [{"product_id": s.product_id, "unit_id": s.unit_id, "qty_milli": 1_000}],
                "paid_cash": 10_000,
                "paid_transfer": 0,
            })),
            &chu,
        )
        .await;
    let took = started.elapsed();
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    assert!(
        took < Duration::from_millis(1000),
        "thanh toán chờ kết nối đọc: {took:?}"
    );
    assert!(
        !blocked_check.is_finished(),
        "kiểm tra phải chờ kết nối đọc"
    );
    holder.join().unwrap();
    let (status, _) = blocked_check.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    s.stop().await;
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Đọc tới tin có `kind` (ghi mọi tin vào `seen`); hết 3 s hoặc WS đóng thì panic.
async fn wait_kind(ws: &mut Ws, kind: &str, seen: &mut Vec<Value>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .unwrap_or_else(|_| panic!("không nhận được {kind}: {seen:?}"));
        match msg {
            Some(Ok(Message::Text(t))) => {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                let hit = v["kind"] == kind;
                seen.push(v);
                if hit {
                    return;
                }
            }
            Some(Ok(_)) => {}
            _ => panic!("WS đóng trước khi nhận {kind}: {seen:?}"),
        }
    }
}

#[tokio::test]
async fn repair_over_http() {
    let s = start().await;
    let chu = s.login("chu").await;
    s.corrupt_stock();

    // Nghe sự kiện qua WebSocket thật.
    let url = format!("ws://{}/api/v1/events?api_version=1", s.handle.local_addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.expect("nối WS");
    let hello = json!({
        "type": "hello",
        "device_token": chu.device_token,
        "session_token": chu.session_token,
    });
    ws.send(Message::Text(hello.to_string().into()))
        .await
        .unwrap();
    let mut seen = Vec::new();
    wait_kind(&mut ws, "ready", &mut seen).await;

    let (status, body) = s
        .call(Method::POST, "/api/v1/integrity/repair", None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["stock_rows"].as_u64().unwrap() + body["cost_rows"].as_u64().unwrap() >= 1);
    wait_kind(&mut ws, "stock.changed", &mut seen).await;

    let (status, report) = s
        .call(Method::GET, "/api/v1/integrity?quick=false", None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["ok"], true, "{report}");

    // Lần hai: không còn gì để sửa.
    let (status, body) = s
        .call(Method::POST, "/api/v1/integrity/repair", None, &chu)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stock_rows"], 0);
    assert_eq!(body["cost_rows"], 0);
    let _ = ws.close(None).await;
    s.stop().await;
}
