//! Chặn hai máy chính và nâng máy dự phòng (M7 Task 8, V11–V12) trên server thật (`serve`, thư
//! mục tạm, CSDL file): kỷ nguyên máy chính, file đánh dấu, tự chuyển "bị thay" khi đang chạy,
//! nâng bị từ chối khi máy chính còn sống, token quầy còn hiệu lực sau khi nâng.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::{Method, StatusCode};
use futures_util::{SinkExt, StreamExt};
use pos_api::guard::{GuardOutcome, MARKER_FILE, OwnIdentity, PeerHealth, decide, read_marker};
use pos_api::promote::{
    MAIN_STILL_RUNNING, NO_REPLICA, PromoteError, PromoteRequest, Promoted, promote_standby,
};
use pos_api::replica::ReplicaConfig;
use pos_api::replica::client::{ReplicaRunState, ReplicaStatus, ReplicatorConfig, spawn};
use pos_api::{GateState, GuardMode, SafetyConfig, ServeError, ServerConfig, ServerHandle, serve};
use pos_core::auth::Actor;
use pos_core::db::Connection;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::replica::{head_seq, open_source};
use pos_core::testing::{SEED_PASSWORD, SeedIds, add_paired_device, post_for_test, seeded_db_at};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

use common::{Tokens, send};

fn safety(guard: GuardMode) -> SafetyConfig {
    SafetyConfig {
        guard,
        guard_every: Duration::from_millis(200),
        guard_timeout: Duration::from_millis(500),
        replica: ReplicaConfig {
            poll_every: Duration::from_millis(200),
            ..ReplicaConfig::default()
        },
        ..SafetyConfig::for_test()
    }
}

fn config(dir: &Path, port: u16, guard: GuardMode) -> ServerConfig {
    ServerConfig {
        data_dir: dir.to_path_buf(),
        bind: format!("127.0.0.1:{port}").parse().unwrap(),
        advertise: false,
        dev_cors_origins: Vec::new(),
        safety: safety(guard),
    }
}

fn url_of(h: &ServerHandle) -> String {
    format!("http://{}", h.local_addr)
}

/// Cổng trống (đóng ngay; dùng lại ngay sau trong test).
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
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

async fn health(router: &Router) -> Value {
    let (status, body) = send(router, Method::GET, "/api/v1/health", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    body
}

/// Thư mục dữ liệu đã setup (`chu`, `thu_ngan`, `thu_kho`), CSDL đã đóng.
fn seeded_dir() -> (tempfile::TempDir, SeedIds) {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    drop(db);
    (dir, ids)
}

/// Chép CSDL đã đóng sang thư mục khác (cùng cửa hàng, cùng kỷ nguyên, cùng `main_device_id`).
fn copy_db(from: &Path, to: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let src = from.join(format!("pos.db{suffix}"));
        if src.exists() {
            std::fs::copy(&src, to.join(format!("pos.db{suffix}"))).unwrap();
        }
    }
}

/// Đặt thẳng kỷ nguyên máy chính trong CSDL đã đóng (giả lập máy đã được nâng).
fn set_epoch(db: &Path, epoch: i64) {
    let conn = Connection::open(db).unwrap();
    let n = conn
        .execute(
            "UPDATE settings SET value_json = ?1 WHERE key = 'main_epoch'",
            [json!({"epoch": epoch, "device_id": "may-moi"}).to_string()],
        )
        .unwrap();
    assert_eq!(n, 1);
}

fn serve_err(r: Result<ServerHandle, pos_api::BoxError>) -> ServeError {
    match r {
        Ok(_) => panic!("server không được chạy"),
        Err(e) => e
            .downcast_ref::<ServeError>()
            .unwrap_or_else(|| panic!("lỗi không phải ServeError: {e}"))
            .clone(),
    }
}

// ===== Máy chính + máy dự phòng =====

struct Main {
    handle: ServerHandle,
    router: Router,
    ids: SeedIds,
    dir: tempfile::TempDir,
}

impl Main {
    async fn start(guard: GuardMode) -> Main {
        let (dir, ids) = seeded_dir();
        let handle = serve(config(dir.path(), 0, guard)).await.unwrap();
        let router = handle.router_for_test();
        Main {
            handle,
            router,
            ids,
            dir,
        }
    }

    fn url(&self) -> String {
        url_of(&self.handle)
    }

    async fn login(&self, username: &str) -> Tokens {
        login_on(&self.router, &self.ids.device_token, username).await
    }

    fn pair_counter(&self, name: &str) -> (String, String) {
        let db = self.handle.db_for_test();
        let mut db = db.lock().unwrap();
        add_paired_device(&mut db, name)
    }

    fn head(&self) -> i64 {
        head_seq(&open_source(&self.dir.path().join("pos.db")).unwrap()).unwrap()
    }

    /// Hàng có tồn + ca mở; trả `(product_id, unit_id)`.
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
                    ref_id: "opening-guard",
                    ref_line_id: None,
                    amount: Some(1_000_000),
                },
            );
            (product.id.clone(), product.units[0].id.clone())
        };
        open_shift(&self.router, t).await;
        ids
    }

    async fn stop(self) -> (tempfile::TempDir, SeedIds) {
        self.handle.shutdown_and_wait(Duration::from_secs(5)).await;
        (self.dir, self.ids)
    }
}

async fn open_shift(router: &Router, t: &Tokens) {
    let (status, shift) = send(
        router,
        Method::POST,
        "/api/v1/shifts",
        Some(json!({"opening_cash": 0})),
        &headers(t),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");
}

/// Bán một chai; trả mã hoá đơn.
async fn sell(router: &Router, t: &Tokens, item: &(String, String)) -> String {
    let body = json!({
        "id": pos_core::ids::new_id(),
        "lines": [{"product_id": item.0, "unit_id": item.1, "qty_milli": 1_000}],
        "paid_cash": 10_000_000,
        "paid_transfer": 0,
    });
    let (status, inv) = send(
        router,
        Method::POST,
        "/api/v1/invoices",
        Some(body),
        &headers(t),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    inv["code"].as_str().unwrap().to_string()
}

fn water() -> pos_core::catalog::products::ProductInput {
    use pos_core::catalog::products::{ProductInput, ProductUnitInput};
    ProductInput {
        sku: None,
        name: "Nước suối nâng máy".into(),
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

/// Máy dự phòng của `main`: ghép quầy, chỉ định, `Replicator` vào `<standby>/standby` theo kịp.
struct Standby {
    device: (String, String),
    dir: tempfile::TempDir,
    handle: pos_api::replica::client::ReplicatorHandle,
}

impl Standby {
    async fn follow(main: &Main) -> Standby {
        let owner = main.login("chu").await;
        let device = main.pair_counter("Quầy dự phòng");
        let (status, body) = send(
            &main.router,
            Method::PUT,
            "/api/v1/replica/standby",
            Some(json!({"device_id": device.0})),
            &headers(&owner),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let dir = tempfile::tempdir().unwrap();
        let handle = spawn(replicator(
            &main.url(),
            &device,
            &dir.path().join("standby"),
        ));
        let s = Standby {
            device,
            dir,
            handle,
        };
        s.catch_up(main).await;
        s
    }

    async fn catch_up(&self, main: &Main) {
        let head = main.head();
        let mut rx = self.handle.status.clone();
        wait_for(
            &mut rx,
            Duration::from_secs(15),
            "bản sao theo kịp",
            |st| st.state == ReplicaRunState::Streaming && st.last_seq == Some(head),
        )
        .await;
    }

    fn data_dir(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    fn standby_dir(&self) -> PathBuf {
        self.dir.path().join("standby")
    }

    fn request(&self, store_id: &str, username: &str, password: &str) -> PromoteRequest {
        promote_request(self.dir.path(), &self.device, store_id, username, password)
    }
}

/// Yêu cầu nâng bản sao `<data_dir>/standby` của thiết bị `device`.
fn promote_request(
    data_dir: &Path,
    device: &(String, String),
    store_id: &str,
    username: &str,
    password: &str,
) -> PromoteRequest {
    PromoteRequest {
        data_dir: data_dir.to_path_buf(),
        standby_dir: data_dir.join("standby"),
        main_url: None,
        store_id: store_id.to_string(),
        device_id: device.0.clone(),
        username: username.to_string(),
        password: password.to_string(),
        guard: GuardMode::Off,
    }
}

/// Nâng (dừng `Replicator` qua future); trả cả cờ "đã gọi dừng".
async fn promote(
    req: PromoteRequest,
    handle: pos_api::replica::client::ReplicatorHandle,
) -> (Result<Promoted, PromoteError>, bool) {
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stopped);
    let r = promote_standby(req, async move {
        handle.stop().await;
        flag.store(true, Ordering::SeqCst);
    })
    .await;
    (r, stopped.load(Ordering::SeqCst))
}

// ===== Test =====

fn peer(url: &str, store: Option<&str>, epoch: i64, superseded: bool) -> PeerHealth {
    PeerHealth {
        url: url.to_string(),
        store_id: store.map(str::to_string),
        epoch,
        main_device_id: Some("d-khac".into()),
        superseded,
    }
}

#[test]
fn decide_guard_cases() {
    let own = OwnIdentity {
        store_id: "s".into(),
        epoch: 2,
        device_id: "d".into(),
        port: 47999,
    };
    // TEST-NET-3: không phải địa chỉ của máy này.
    let other = "http://203.0.113.9:47615";
    let clear = |peers: &[PeerHealth]| assert_eq!(decide(&own, peers), GuardOutcome::Clear);
    clear(&[]);
    // Khác cửa hàng / chưa thiết lập.
    clear(&[peer(other, Some("s-khac"), 9, false)]);
    clear(&[peer(other, None, 9, false)]);
    // Chính mình: địa chỉ của máy này + đúng cổng đang lắng nghe (kể cả cùng main_device_id).
    clear(&[peer("http://127.0.0.1:47999", Some("s"), 9, false)]);
    // Đã "bị thay": bỏ qua dù kỷ nguyên cao.
    clear(&[peer(other, Some("s"), 9, true)]);
    // Cao hơn → bị thay (lấy kỷ nguyên cao nhất).
    assert_eq!(
        decide(
            &own,
            &[
                peer("http://203.0.113.8:1", Some("s"), 3, false),
                peer(other, Some("s"), 4, false),
                peer("http://203.0.113.7:1", Some("s"), 2, false),
            ]
        ),
        GuardOutcome::Superseded {
            url: other.into(),
            epoch: 4
        }
    );
    // Bằng → xung đột (cổng khác trên chính máy này vẫn là máy khác).
    assert_eq!(
        decide(&own, &[peer("http://127.0.0.1:48000", Some("s"), 2, false)]),
        GuardOutcome::Conflict {
            url: "http://127.0.0.1:48000".into(),
            epoch: 2
        }
    );
    // Thấp hơn → máy kia là máy chính cũ; có cả bằng thì xung đột thắng.
    assert_eq!(
        decide(&own, &[peer(other, Some("s"), 1, false)]),
        GuardOutcome::OtherIsStale {
            url: other.into(),
            epoch: 1
        }
    );
    assert!(matches!(
        decide(
            &own,
            &[
                peer(other, Some("s"), 1, false),
                peer("http://203.0.113.8:1", Some("s"), 2, false)
            ]
        ),
        GuardOutcome::Conflict { .. }
    ));
    // Cổng 0 (chưa lắng nghe): không địa chỉ nào là chính mình.
    let starting = OwnIdentity { port: 0, ..own };
    assert!(matches!(
        decide(
            &starting,
            &[peer("http://127.0.0.1:47999", Some("s"), 2, false)]
        ),
        GuardOutcome::Conflict { .. }
    ));
}

#[tokio::test]
async fn second_main_same_store_refuses_to_start() {
    let (dir_a, ids) = seeded_dir();
    let dir_b = tempfile::tempdir().unwrap();
    copy_db(dir_a.path(), dir_b.path());
    let a = serve(config(dir_a.path(), 0, GuardMode::Off))
        .await
        .unwrap();
    let router_a = a.router_for_test();
    let h = health(&router_a).await;
    assert_eq!(h["main_epoch"], 1, "{h}");
    assert_eq!(h["main_device_id"], ids.device_id.as_str(), "{h}");
    assert_eq!(h["status"], "ok", "{h}");

    let err = serve_err(serve(config(dir_b.path(), 0, GuardMode::Peers(vec![url_of(&a)]))).await);
    assert_eq!(
        err,
        ServeError::AnotherMainRunning { url: url_of(&a) },
        "{err}"
    );
    assert_eq!(err.code(), "ANOTHER_MAIN_RUNNING");
    assert!(
        !dir_b.path().join(MARKER_FILE).exists(),
        "không ghi file đánh dấu"
    );
    // B không giữ CSDL: chạy được khi không dò (máy A tắt / không thấy).
    let b = serve(config(dir_b.path(), 0, GuardMode::Off))
        .await
        .unwrap();
    b.shutdown_and_wait(Duration::from_secs(5)).await;
    a.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn old_main_superseded_after_promotion_refuses_and_marks() {
    let a = Main::start(GuardMode::Off).await;
    let standby = Standby::follow(&a).await;
    let a_url = a.url();
    let (dir_a, ids) = a.stop().await;

    let req = standby.request(&ids.store_id, "chu", SEED_PASSWORD);
    let req = PromoteRequest {
        main_url: Some(a_url),
        ..req
    };
    let device = standby.device.clone();
    let data_dir = standby.data_dir();
    let (promoted, stopped) = promote(req, standby.handle).await;
    let promoted = promoted.unwrap();
    assert!(stopped);
    assert_eq!(promoted.report.epoch, 2);
    let p = serve(config(&data_dir, 0, GuardMode::Off)).await.unwrap();
    let h = health(&p.router_for_test()).await;
    assert_eq!(h["main_epoch"], 2, "{h}");
    assert_eq!(h["main_device_id"], device.0.as_str(), "{h}");

    let err = serve_err(serve(config(dir_a.path(), 0, GuardMode::Peers(vec![url_of(&p)]))).await);
    assert_eq!(
        err,
        ServeError::MainSuperseded {
            url: Some(url_of(&p)),
            epoch: 2
        }
    );
    let marker = read_marker(dir_a.path()).expect("có file đánh dấu");
    assert_eq!(marker.epoch, 2);
    assert_eq!(marker.store_id, ids.store_id);
    assert_eq!(marker.by_device_id.as_deref(), Some(device.0.as_str()));

    // Không cần mạng: dò tắt, máy chính mới cũng tắt → vẫn từ chối.
    p.shutdown_and_wait(Duration::from_secs(5)).await;
    let err = serve_err(serve(config(dir_a.path(), 0, GuardMode::Off)).await);
    assert!(
        matches!(err, ServeError::MainSuperseded { epoch: 2, .. }),
        "{err}"
    );
    drop(standby.dir);
}

#[tokio::test]
async fn running_main_demotes_itself_when_higher_epoch_appears() {
    let (dir_a, ids) = seeded_dir();
    let dir_p = tempfile::tempdir().unwrap();
    copy_db(dir_a.path(), dir_p.path());
    set_epoch(&dir_p.path().join("pos.db"), 2);
    let port_p = free_port();
    let url_p = format!("http://127.0.0.1:{port_p}");
    let a = serve(config(
        dir_a.path(),
        0,
        GuardMode::Peers(vec![url_p.clone()]),
    ))
    .await
    .unwrap();
    let router_a = a.router_for_test();
    let owner = login_on(&router_a, &ids.device_token, "chu").await;

    // Kênh sự kiện của chủ trên A.
    let ws_url = format!("ws://{}/api/v1/events?api_version=1", a.local_addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();
    ws.send(Message::Text(
        json!({"type": "hello", "device_token": owner.device_token, "session_token": owner.session_token})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) if t.as_str().contains("\"ready\"") => break,
            Ok(Some(Ok(_))) => continue,
            other => panic!("chờ ready: {other:?}"),
        }
    }
    // Vài nhịp dò không thấy ai: A vẫn chạy.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(a.gate_state(), GateState::Open);

    let p = serve(config(dir_p.path(), port_p, GuardMode::Off))
        .await
        .unwrap();
    // WS của A nhận error MAIN_SUPERSEDED rồi đóng 4410.
    let mut got_error = false;
    let close = loop {
        match tokio::time::timeout(Duration::from_secs(10), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                if v["kind"] == "error" {
                    assert_eq!(v["code"], "MAIN_SUPERSEDED", "{v}");
                    got_error = true;
                }
            }
            Ok(Some(Ok(Message::Close(frame)))) => break frame.map(|f| u16::from(f.code)),
            Ok(Some(Ok(_))) => continue,
            other => panic!("chờ đóng 4410: {other:?}"),
        }
    };
    assert!(got_error);
    assert_eq!(close, Some(4410));
    assert_eq!(a.gate_state(), GateState::Superseded);

    let (status, body) = send(
        &router_a,
        Method::GET,
        "/api/v1/auth/me",
        None,
        &headers(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code"], "MAIN_SUPERSEDED");
    let h = health(&router_a).await;
    assert_eq!(h["status"], "superseded", "{h}");
    let marker = read_marker(dir_a.path()).expect("có file đánh dấu");
    assert_eq!(marker.epoch, 2);
    assert_eq!(marker.url, url_p);
    // P vẫn là máy chính bình thường.
    assert_eq!(health(&p.router_for_test()).await["status"], "ok");

    p.shutdown_and_wait(Duration::from_secs(5)).await;
    a.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// Máy giả mạo trong LAN tự nhận "cùng cửa hàng, kỷ nguyên cao hơn" qua `/health` nhưng không
/// có CSDL thật (không chứng minh được token thiết bị): máy chính **không** tự tắt, không ghi
/// file đánh dấu, chỉ báo xung đột; khởi động lại thì từ chối như hai máy chính (không đánh dấu).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn spoofed_higher_epoch_does_not_supersede() {
    let (dir_a, ids) = seeded_dir();
    let dir_p = tempfile::tempdir().unwrap();
    copy_db(dir_a.path(), dir_p.path());
    set_epoch(&dir_p.path().join("pos.db"), 2);
    {
        let conn = Connection::open(dir_p.path().join("pos.db")).unwrap();
        conn.execute("UPDATE devices SET token_hash = 'gia-mao-' || id", [])
            .unwrap();
    }
    let port_p = free_port();
    let url_p = format!("http://127.0.0.1:{port_p}");
    // A chạy trước (lúc khởi động chưa thấy ai), máy giả mạo xuất hiện sau.
    let a = serve(config(
        dir_a.path(),
        0,
        GuardMode::Peers(vec![url_p.clone()]),
    ))
    .await
    .unwrap();
    let p = serve(config(dir_p.path(), port_p, GuardMode::Off))
        .await
        .unwrap();
    let router_a = a.router_for_test();
    let owner = login_on(&router_a, &ids.device_token, "chu").await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let conflict = loop {
        let (status, body) = send(
            &router_a,
            Method::GET,
            "/api/v1/replica/status",
            None,
            &headers(&owner),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if !body["conflict"].is_null() {
            break body["conflict"].clone();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "không thấy xung đột"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(conflict["kind"], "another_main", "{conflict}");
    assert_eq!(conflict["url"], url_p.as_str());
    assert_eq!(a.gate_state(), GateState::Open);
    assert!(read_marker(dir_a.path()).is_none());
    a.shutdown_and_wait(Duration::from_secs(5)).await;

    let err = serve_err(
        serve(config(
            dir_a.path(),
            0,
            GuardMode::Peers(vec![url_p.clone()]),
        ))
        .await,
    );
    assert_eq!(err, ServeError::AnotherMainRunning { url: url_p }, "{err}");
    assert!(read_marker(dir_a.path()).is_none());
    p.shutdown_and_wait(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn promote_refuses_while_main_reachable() {
    let a = Main::start(GuardMode::Off).await;
    let standby = Standby::follow(&a).await;
    let ids = a.ids.clone();

    // Địa chỉ máy chính đang theo còn trả lời.
    let req = PromoteRequest {
        main_url: Some(a.url()),
        ..standby.request(&ids.store_id, "chu", SEED_PASSWORD)
    };
    let device = standby.device.clone();
    let data_dir = standby.data_dir();
    let standby_dir = standby.standby_dir();
    let (r, stopped) = promote(req, standby.handle).await;
    let err = r.unwrap_err();
    assert_eq!(err.code, MAIN_STILL_RUNNING, "{err}");
    assert!(stopped, "Replicator đã dừng trước khi hỏi máy chính");
    // Bản sao không bị đụng: chưa sao lưu, chưa dời.
    assert!(standby_dir.join("pos.db").is_file());
    assert!(!data_dir.join("pos.db").exists());
    assert!(!data_dir.join("backups").exists());

    // Replicator chạy lại được, nối tiếp không chụp lại.
    let handle = spawn(replicator(&a.url(), &device, &standby_dir));
    let mut rx = handle.status.clone();
    let head = a.head();
    let st = wait_for(&mut rx, Duration::from_secs(10), "nối lại", |st| {
        st.state == ReplicaRunState::Streaming && st.last_seq == Some(head)
    })
    .await;
    assert_eq!(st.snapshots, 0, "nối tiếp từ vị trí cũ");

    // Không có địa chỉ, chỉ dò (`--guard-peer`) thấy máy chính → cũng từ chối.
    let req = PromoteRequest {
        guard: GuardMode::Peers(vec![a.url()]),
        ..promote_request(&data_dir, &device, &ids.store_id, "chu", SEED_PASSWORD)
    };
    let (r, _) = promote(req, handle).await;
    assert_eq!(r.unwrap_err().code, MAIN_STILL_RUNNING);
    a.stop().await;
}

#[tokio::test]
async fn promote_rejects_wrong_password_and_cashier() {
    let a = Main::start(GuardMode::Off).await;
    let standby = Standby::follow(&a).await;
    let ids = a.ids.clone();
    a.stop().await;

    for (user, pass, code) in [
        ("chu", "sai-mat-khau", "INVALID_CREDENTIALS"),
        ("khong-co", SEED_PASSWORD, "INVALID_CREDENTIALS"),
        ("thu_ngan", SEED_PASSWORD, "PERMISSION_DENIED"),
    ] {
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let r = promote_standby(standby.request(&ids.store_id, user, pass), async move {
            flag.store(true, Ordering::SeqCst);
        })
        .await;
        let err = r.unwrap_err();
        assert_eq!(err.code, code, "{user}: {err}");
        assert!(
            !stopped.load(Ordering::SeqCst),
            "chưa dừng Replicator khi sai chủ"
        );
    }
    assert!(standby.standby_dir().join("pos.db").is_file());
    assert!(
        !standby.data_dir().join("pos.db").exists(),
        "không dời file"
    );
    assert!(!standby.data_dir().join("backups").exists());
    standby.handle.stop().await;

    // Thư mục không có bản sao.
    let empty = tempfile::tempdir().unwrap();
    let req = promote_request(
        empty.path(),
        &standby.device,
        &ids.store_id,
        "chu",
        SEED_PASSWORD,
    );
    let err = promote_standby(req, async {}).await.unwrap_err();
    assert_eq!(err.code, NO_REPLICA);
}

#[tokio::test]
async fn promote_end_to_end_counter_token_still_valid() {
    let a = Main::start(GuardMode::Off).await;
    let counter = a.pair_counter("Quầy 2");
    let owner = a.login("chu").await;
    let item = a.ready_to_sell(&owner).await;
    let mut last = String::new();
    for _ in 0..3 {
        last = sell(&a.router, &owner, &item).await;
    }
    let standby = Standby::follow(&a).await;
    standby.catch_up(&a).await;
    let a_url = a.url();
    let (_dir_a, ids) = a.stop().await;

    let req = PromoteRequest {
        main_url: Some(a_url),
        ..standby.request(&ids.store_id, "chu", SEED_PASSWORD)
    };
    let device = standby.device.clone();
    let data_dir = standby.data_dir();
    let (r, _) = promote(req, standby.handle).await;
    let promoted = r.unwrap();
    assert!(promoted.pre_promote.path.is_file(), "có bản pre_promote");
    assert!(
        promoted
            .pre_promote
            .path
            .starts_with(data_dir.join("backups"))
    );
    assert_eq!(promoted.db_path, data_dir.join("pos.db"));
    assert!(!data_dir.join("standby").join("pos.db").exists());
    assert!(
        promoted.report.integrity.ok,
        "{:?}",
        promoted.report.integrity
    );

    let p = serve(config(&data_dir, 0, GuardMode::Off)).await.unwrap();
    let router_p = p.router_for_test();
    let h = health(&router_p).await;
    assert_eq!(h["main_epoch"], 2, "{h}");
    assert_eq!(h["main_device_id"], device.0.as_str(), "{h}");
    assert_eq!(h["store_id"], ids.store_id.as_str());

    // Quầy Q: máy mới chứng minh được token cũ, Q đăng nhập được bằng token cũ.
    assert!(
        pos_api::proof::verify_server(&url_of(&p), &counter.0, &counter.1, Duration::from_secs(3))
            .await
            .unwrap()
    );
    let on_q = login_on(&router_p, &counter.1, "chu").await;
    // Máy chính cũ bị thu hồi.
    let (status, body) = send(
        &router_p,
        Method::POST,
        "/api/v1/auth/login",
        Some(json!({"username": "chu", "password": SEED_PASSWORD})),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", ids.device_token.clone()),
        ],
    )
    .await;
    assert_ne!(status, StatusCode::OK, "token máy chính cũ: {body}");

    // Hoá đơn kế tiếp nhảy +100 so với mã cuối đã sao.
    open_shift(&router_p, &on_q).await;
    let next = sell(&router_p, &on_q, &item).await;
    let num = |code: &str| {
        code.trim_start_matches(|c: char| !c.is_ascii_digit())
            .parse::<i64>()
            .unwrap()
    };
    assert_eq!(num(&next), num(&last) + 101, "{last} → {next}");
    // Token của chính máy dự phòng nay là token máy chính.
    let _ = login_on(&router_p, &device.1, "chu").await;
    p.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// Nâng bị ngắt sau khi đã ghi kỷ nguyên mới (bước cuối / dời file chưa chạy): bản sao không
/// còn `replica_state`, nhưng nâng lại làm tiếp được (không `NO_REPLICA`), dãy số vẫn nhảy +100,
/// `Replicator` không được chạy lên bản đã nâng.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn interrupted_promotion_can_be_resumed() {
    let a = Main::start(GuardMode::Off).await;
    let owner = a.login("chu").await;
    let item = a.ready_to_sell(&owner).await;
    let mut last = String::new();
    for _ in 0..2 {
        last = sell(&a.router, &owner, &item).await;
    }
    let standby = Standby::follow(&a).await;
    let (_dir_a, ids) = a.stop().await;
    let Standby {
        device,
        dir: standby_tmp,
        handle,
    } = standby;
    handle.stop().await;
    let data_dir = standby_tmp.path().to_path_buf();
    let standby_dir = data_dir.join("standby");

    // Lần nâng đầu: ghi xong kỷ nguyên mới rồi "mất điện".
    pos_core::replica::promote::promote_commit_only(
        &standby_dir.join("pos.db"),
        pos_core::replica::PromoteInput {
            this_device_id: &device.0,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    let summary = pos_api::promote::replica_summary(&standby_dir)
        .unwrap()
        .expect("vẫn thấy bản sao");
    assert!(summary.promoted);
    assert_eq!(summary.store_id.as_deref(), Some(ids.store_id.as_str()));
    assert!(pos_api::promote::standby_promoted(&standby_dir));

    // Thiết bị khác không làm tiếp được bản nâng dở của thiết bị này.
    let other = (pos_core::ids::new_id(), "x".to_string());
    let err = promote_standby(
        promote_request(&data_dir, &other, &ids.store_id, "chu", SEED_PASSWORD),
        async {},
    )
    .await
    .unwrap_err();
    assert_ne!(err.code, NO_REPLICA, "{err}");
    // Sai mật khẩu vẫn bị chặn khi làm tiếp.
    let req = |pass: &str| promote_request(&data_dir, &device, &ids.store_id, "chu", pass);
    let err = promote_standby(req("sai"), async {}).await.unwrap_err();
    assert_eq!(err.code, "INVALID_CREDENTIALS");

    let promoted = promote_standby(req(SEED_PASSWORD), async {}).await.unwrap();
    assert!(promoted.resumed);
    assert_eq!(promoted.report.epoch, 2);
    assert!(promoted.pre_promote.path.is_file());
    assert!(promoted.images_error.is_none());
    assert_eq!(promoted.db_path, data_dir.join("pos.db"));
    assert!(!standby_dir.join("pos.db").exists());
    assert!(!pos_api::promote::standby_promoted(&standby_dir));

    let p = serve(config(&data_dir, 0, GuardMode::Off)).await.unwrap();
    let h = health(&p.router_for_test()).await;
    assert_eq!(h["main_epoch"], 2, "{h}");
    {
        let db = p.db_for_test();
        let db = db.lock().unwrap();
        let next: i64 = db
            .conn()
            .query_row(
                "SELECT next_value FROM doc_sequences WHERE prefix = 'HD'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let num = last
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .parse::<i64>()
            .unwrap();
        assert_eq!(next, num + 101, "{last}");
    }
    p.shutdown_and_wait(Duration::from_secs(5)).await;
}

/// Tên các chỉ mục UNIQUE và trigger `change_log` của một CSDL.
fn schema_objects(conn: &Connection) -> (Vec<String>, Vec<String>) {
    let names = |sql: &str| -> Vec<String> {
        let mut stmt = conn.prepare(sql).unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    (
        names(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL \
             AND upper(substr(ltrim(sql), 1, 19)) = 'CREATE UNIQUE INDEX' ORDER BY name",
        ),
        names(
            "SELECT name FROM sqlite_master WHERE type = 'trigger' \
             AND (name LIKE '%\\_cl\\_ins' ESCAPE '\\' OR name LIKE '%\\_cl\\_upd' ESCAPE '\\') \
             ORDER BY name",
        ),
    )
}

/// Bản `pre_promote` chụp từ **bản sao** (chỉ mục UNIQUE và trigger `change_log` đã gỡ, có
/// `replica_state`): khôi phục nó phải ra một CSDL máy chính đầy đủ — đủ chỉ mục UNIQUE và
/// trigger, không còn `replica_state`, số chứng từ nhảy như khi nâng.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pre_promote_backup_restores_to_full_main_db() {
    let a = Main::start(GuardMode::Off).await;
    let owner = a.login("chu").await;
    let item = a.ready_to_sell(&owner).await;
    let mut last = String::new();
    for _ in 0..2 {
        last = sell(&a.router, &owner, &item).await;
    }
    let expected = schema_objects(&open_source(&a.dir.path().join("pos.db")).unwrap());
    assert!(!expected.0.is_empty() && !expected.1.is_empty());
    let standby = Standby::follow(&a).await;
    let (_dir_a, ids) = a.stop().await;

    let req = standby.request(&ids.store_id, "chu", SEED_PASSWORD);
    let (r, _) = promote(req, standby.handle).await;
    let pre_promote = r.unwrap().pre_promote.path;

    // Máy mới chưa thiết lập: khôi phục bản pre_promote.
    let fresh = tempfile::tempdir().unwrap();
    let handle = serve(config(fresh.path(), 0, GuardMode::Off))
        .await
        .unwrap();
    let router = handle.router_for_test();
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v1/setup/restore",
        Some(json!({"path": pre_promote.display().to_string()})),
        &[("x-pos-api-version", "1".to_string())],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    {
        let db = handle.db_for_test();
        let db = db.lock().unwrap();
        let conn = db.conn();
        assert_eq!(schema_objects(conn), expected, "chỉ mục UNIQUE / trigger");
        let replica_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM replica_state", [], |r| r.get(0))
            .unwrap();
        assert_eq!(replica_rows, 0);
        let next: i64 = conn
            .query_row(
                "SELECT next_value FROM doc_sequences WHERE prefix = 'HD'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let num = last
            .trim_start_matches(|c: char| !c.is_ascii_digit())
            .parse::<i64>()
            .unwrap();
        assert_eq!(next, num + 101, "{last}");
        // Ràng buộc UNIQUE có hiệu lực: trùng tên đăng nhập bị chặn.
        let dup = conn.execute(
            "INSERT INTO users(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, username, display_name, password_hash, role_id) \
             SELECT 'u-trung', store_id, created_at, updated_at, row_version, updated_by_device, \
             'CHU', 'Trùng', password_hash, role_id FROM users WHERE username = 'chu'",
            [],
        );
        assert!(dup.is_err(), "users_username_uq phải có");
    }
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
    drop(standby.dir);
}
