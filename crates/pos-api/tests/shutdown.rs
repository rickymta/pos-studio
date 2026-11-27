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
