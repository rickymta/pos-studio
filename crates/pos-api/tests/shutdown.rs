//! `shutdown_and_wait` phải nhả DB để server mới mở lại được cùng thư mục dữ liệu.

mod common;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use pos_api::{AppState, ServerConfig, build_router, serve};
use pos_core::testing::seeded_db;

use common::send;

#[tokio::test]
async fn serve_again_on_same_data_dir_after_shutdown_and_wait() {
    let dir = tempfile::tempdir().unwrap();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let config = ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind,
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    };

    let first = serve(config.clone()).await.unwrap();
    first.shutdown_and_wait(Duration::from_secs(5)).await;

    let second = serve(config).await.expect("mở lại cùng data_dir");
    second.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_timeout_still_releases_db() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind: "127.0.0.1:0".parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    };
    let first = serve(config.clone()).await.unwrap();
    let addr = first.local_addr;
    let db = first.db_for_test();

    // Một việc khác giữ khoá DB 1,5 s.
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let holder = {
        let db = Arc::clone(&db);
        std::thread::spawn(move || {
            let _guard = db.lock().unwrap();
            locked_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
        })
    };
    locked_rx.recv().unwrap();
    let held_since = Instant::now();

    // Request HTTP thật bị kẹt chờ khoá DB trong spawn_blocking.
    let client = std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .write_all(
                b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        let mut buf = Vec::new();
        let _ = stream.read_to_end(&mut buf);
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    first.shutdown_and_wait(Duration::from_millis(300)).await;
    assert!(
        held_since.elapsed() >= Duration::from_millis(1400),
        "shutdown_and_wait phải chờ tới khi khoá DB được nhả"
    );
    holder.join().unwrap();
    assert!(db.lock().unwrap().is_closed(), "DB phải được đóng");
    drop(db);
    client.join().unwrap();

    // Windows: đổi tên được nghĩa là file không còn bị mở.
    let path = dir.path().join("pos.db");
    let moved = dir.path().join("pos.db.bak");
    std::fs::rename(&path, &moved).expect("đổi tên pos.db sau khi tắt");
    std::fs::rename(&moved, &path).unwrap();

    let second = serve(ServerConfig {
        data_dir: config.data_dir.clone(),
        bind: addr,
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    })
    .await
    .expect("mở lại cùng cổng và cùng data_dir");
    second.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn requests_after_closing_get_503() {
    let (db, ids) = seeded_db();
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new(db, dir.path().to_path_buf());
    state.closing.store(true, Ordering::SeqCst);
    let router = build_router(state);
    let (status, body) = send(
        &router,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", ids.device_token.clone()),
            ("authorization", "Bearer x".to_string()),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code"], "SERVER_SHUTTING_DOWN");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_with_open_ws_is_fast() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = pos_core::testing::seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    let config = ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind: "127.0.0.1:0".parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    };
    let server = serve(config.clone()).await.unwrap();
    let addr = server.local_addr;
    let router = server.router_for_test();
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v1/auth/login",
        Some(serde_json::json!({"username": "chu", "password": pos_core::testing::SEED_PASSWORD})),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", ids.device_token.clone()),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = body["session_token"].as_str().unwrap().to_string();

    // Hai WS đã `ready`; mỗi client đọc tới khi bị đóng, trả các kind đã nhận + mã đóng.
    let mut clients = Vec::new();
    for _ in 0..2 {
        let url = format!("ws://{addr}/api/v1/events?api_version=1");
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let hello = serde_json::json!({
            "type": "hello", "device_token": ids.device_token, "session_token": session
        });
        ws.send(Message::Text(hello.to_string().into()))
            .await
            .unwrap();
        let Some(Ok(Message::Text(t))) = ws.next().await else {
            panic!("chờ ready");
        };
        let ready: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
        assert_eq!(ready["kind"], "ready");
        clients.push(tokio::spawn(async move {
            let mut kinds = Vec::new();
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(t) => {
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                        kinds.push(v["kind"].as_str().unwrap().to_string());
                    }
                    Message::Close(frame) => return (kinds, frame.map(|f| u16::from(f.code))),
                    _ => {}
                }
            }
            (kinds, None)
        }));
    }

    let started = Instant::now();
    server.shutdown_and_wait(Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "tắt server có WS mở mất {:?}",
        started.elapsed()
    );
    for c in clients {
        let (kinds, code) = c.await.unwrap();
        assert_eq!(kinds, vec!["server.shutdown".to_string()]);
        assert_eq!(code, Some(1001));
    }

    // Mở lại cùng cổng, cùng thư mục; WS nối được vào server mới.
    let again = serve(ServerConfig {
        data_dir: config.data_dir.clone(),
        bind: addr,
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: pos_api::SafetyConfig::for_test(),
    })
    .await
    .expect("mở lại cùng cổng");
    let url = format!("ws://{addr}/api/v1/events?api_version=1");
    assert!(tokio_tungstenite::connect_async(url).await.is_ok());
    again.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn applied_requests_are_pruned_periodically_and_pruner_stops_on_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let server = pos_api::serve_with_hub(
        ServerConfig {
            data_dir: dir.path().to_path_buf(),
            bind: "127.0.0.1:0".parse().unwrap(),
            advertise: false,
            dev_cors_origins: Vec::new(),
            safety: pos_api::SafetyConfig::for_test(),
        },
        pos_api::hub::HubConfig {
            prune_every: Duration::from_millis(50),
            ..pos_api::hub::HubConfig::default()
        },
    )
    .await
    .unwrap();
    let db = server.db_for_test();
    // Ghi sau lần dọn lúc khởi động: một id quá 7 ngày, một id mới.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    db.lock()
        .unwrap()
        .conn()
        .execute(
            "INSERT INTO applied_requests(id, kind, doc_id, created_at) VALUES \
             ('0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c', 'stocktake.scan', 'st1', '2020-01-01T00:00:00.000Z'), \
             ('1b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c', 'stocktake.scan', 'st1', ?1)",
            [&now],
        )
        .unwrap();
    let ids = || -> Vec<String> {
        let guard = db.lock().unwrap();
        let mut stmt = guard
            .conn()
            .prepare("SELECT id FROM applied_requests ORDER BY id")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while ids().len() == 2 {
        assert!(Instant::now() < deadline, "applied_requests chưa được dọn");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        ids(),
        vec!["1b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c".to_string()]
    );

    // Tác vụ dọn dừng theo hub: tắt server không phải chờ hết `timeout`.
    let started = Instant::now();
    server.shutdown_and_wait(Duration::from_secs(5)).await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}
