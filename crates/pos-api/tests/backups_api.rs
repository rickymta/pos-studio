//! Sao lưu tay / tự động qua HTTP (M7 Task 4) trên server thật (`serve`, thư mục tạm, CSDL file).

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Router;
use axum::http::{Method, StatusCode};
use chrono::{NaiveDate, NaiveTime};
use pos_api::backup_worker::{daily_covers, daily_due};
use pos_api::{SafetyConfig, ServerConfig, ServerHandle, serve};
use pos_core::backup::{BackupKind, list_backups};
use pos_core::db::Db;
use pos_core::testing::{SEED_PASSWORD, SeedIds, actor_for, add_paired_device, seeded_db_at};
use serde_json::{Value, json};

use common::{TestApp, Tokens, send};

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

/// Server trên thư mục tạm đã seed (`seed` chạy thêm trên CSDL trước khi serve).
async fn start_seeded(safety: SafetyConfig, seed: impl FnOnce(&mut Db, &SeedIds)) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (mut db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    seed(&mut db, &ids);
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

async fn start(safety: SafetyConfig) -> Server {
    start_seeded(safety, |_, _| {}).await
}

impl Server {
    fn backups_dir(&self) -> PathBuf {
        self.dir.path().join("backups")
    }

    async fn login_on(&self, device_token: &str, username: &str) -> Tokens {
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
        Tokens {
            device_token: device_token.to_string(),
            session_token: body["session_token"].as_str().unwrap().to_string(),
        }
    }

    async fn login(&self, username: &str) -> Tokens {
        let token = self.ids.device_token.clone();
        self.login_on(&token, username).await
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        t: &Tokens,
    ) -> (StatusCode, Value) {
        call(&self.router, method, path, body, t).await
    }

    async fn stop(self) {
        self.handle.shutdown_and_wait(Duration::from_secs(5)).await;
    }
}

async fn call(
    router: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    t: &Tokens,
) -> (StatusCode, Value) {
    send(
        router,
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

/// Kind của các gói đọc được trong `dir`.
fn kinds_in(dir: &Path) -> Vec<BackupKind> {
    list_backups(dir)
        .unwrap()
        .into_iter()
        .filter_map(|b| b.manifest.ok().map(|m| m.kind))
        .collect()
}

/// Chờ tới khi `dir` có đúng `n` gói kind `kind` (tối đa 10 s).
async fn wait_for(dir: &Path, kind: BackupKind, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = kinds_in(dir).into_iter().filter(|k| *k == kind).count();
        if got == n {
            return;
        }
        assert!(Instant::now() < deadline, "chờ {n} bản {kind:?}, có {got}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn manual_backup_creates_archive_and_lists() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let (status, body) = s
        .call(Method::POST, "/api/v1/backups", Some(json!({})), &chu)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["kind"], "manual");
    assert_eq!(body["images_included"], false);
    let file_name = body["file_name"].as_str().unwrap().to_string();
    assert!(s.backups_dir().join(&file_name).is_file());

    let (status, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{all}");
    assert_eq!(items[0]["kind"], "manual");
    assert_eq!(items[0]["file_name"], file_name.as_str());
    assert_eq!(items[0]["store_name"], "Tạp hoá Test");
    assert_eq!(all["status"]["last_ok"]["file_name"], file_name.as_str());
    assert_eq!(all["status"]["last_ok"]["kind"], "manual");
    assert_eq!(all["status"]["running"], false);
    assert!(all["status"]["last_error"].is_null());
    // Thư mục mặc định nằm trong thư mục dữ liệu: cảnh báo cùng ổ.
    assert_eq!(all["status"]["dir_warning"], "same_disk_as_data");
    assert_eq!(all["settings"]["keep"], 30);
    assert_eq!(all["settings"]["daily_at"], "22:00");

    // Kèm ảnh.
    let (status, body) = s
        .call(
            Method::POST,
            "/api/v1/backups",
            Some(json!({"include_images": true})),
            &chu,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["images_included"], true);
    s.stop().await;
}

#[tokio::test]
async fn backup_routes_require_system_backup() {
    let app = TestApp::new();
    let ngan = app.login("thu_ngan").await;
    let settings = json!({
        "enabled": true, "dir": null, "keep": 30, "daily_at": "22:00", "on_shift_close": true
    });
    for (method, path, body) in [
        (Method::GET, "/api/v1/backups", None),
        (Method::PUT, "/api/v1/backups/settings", Some(settings)),
        (Method::POST, "/api/v1/backups", Some(json!({}))),
        (Method::GET, "/api/v1/integrity", None),
        (Method::POST, "/api/v1/integrity/repair", None),
    ] {
        let (status, body) = app.call(method.clone(), path, body, Some(&ngan)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body}");
        assert_eq!(body["code"], "PERMISSION_DENIED");
    }
}

#[tokio::test]
async fn settings_dir_change_requires_main_device() {
    let app = TestApp::new();
    let (_, counter_token) = {
        let mut db = app.db.lock().unwrap();
        add_paired_device(&mut db, "Quầy 1")
    };
    let chu_main = app.login("chu").await;
    let chu_counter = {
        let (status, body) = send(
            &app.router,
            Method::POST,
            "/api/v1/auth/login",
            Some(json!({"username": "chu", "password": SEED_PASSWORD})),
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", counter_token.clone()),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        Tokens {
            device_token: counter_token,
            session_token: body["session_token"].as_str().unwrap().to_string(),
        }
    };
    let (status, all) = call(
        &app.router,
        Method::GET,
        "/api/v1/backups",
        None,
        &chu_counter,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let mut settings = all["settings"].clone();

    // Quầy phụ: đổi số bản giữ được.
    settings["keep"] = json!(7);
    let (status, body) = call(
        &app.router,
        Method::PUT,
        "/api/v1/backups/settings",
        Some(settings.clone()),
        &chu_counter,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["keep"], 7);

    // Quầy phụ: đổi thư mục → MAIN_DEVICE_REQUIRED.
    let target = tempfile::tempdir().unwrap();
    let target_str = target.path().display().to_string();
    settings["dir"] = json!(target_str);
    let (status, body) = call(
        &app.router,
        Method::PUT,
        "/api/v1/backups/settings",
        Some(settings.clone()),
        &chu_counter,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "MAIN_DEVICE_REQUIRED");

    // Máy chính: được.
    let (status, body) = call(
        &app.router,
        Method::PUT,
        "/api/v1/backups/settings",
        Some(settings.clone()),
        &chu_main,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["dir"], target_str.as_str());
    // Quầy phụ gửi lại đúng thư mục đang có (chỉ đổi keep) vẫn được.
    settings["keep"] = json!(9);
    let (status, body) = call(
        &app.router,
        Method::PUT,
        "/api/v1/backups/settings",
        Some(settings.clone()),
        &chu_counter,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Thư mục không dùng được → 400 field dir.
    for bad in [
        target.path().join("khong-co").display().to_string(),
        "tuong-doi/backups".to_string(),
    ] {
        settings["dir"] = json!(bad);
        let (status, body) = call(
            &app.router,
            Method::PUT,
            "/api/v1/backups/settings",
            Some(settings.clone()),
            &chu_main,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        assert_eq!(body["details"]["field"], "dir");
    }
}

#[tokio::test]
async fn shift_close_triggers_backup_debounced() {
    let s = start(SafetyConfig {
        shift_backup_debounce: Duration::from_millis(500),
        ..SafetyConfig::for_test()
    })
    .await;
    let ngan = s.login("thu_ngan").await;
    let cycle = || async {
        let (status, shift) = s
            .call(
                Method::POST,
                "/api/v1/shifts",
                Some(json!({"opening_cash": 0})),
                &ngan,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{shift}");
        let id = shift["id"].as_str().unwrap().to_string();
        let (status, body) = s
            .call(
                Method::POST,
                &format!("/api/v1/shifts/{id}/close"),
                Some(json!({"counted_cash": 0})),
                &ngan,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    };
    cycle().await;
    cycle().await;
    let dir = s.backups_dir();
    wait_for(&dir, BackupKind::ShiftClose, 1).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        kinds_in(&dir),
        vec![BackupKind::ShiftClose],
        "chốt 2 ca liền → 1 bản"
    );
    cycle().await;
    wait_for(&dir, BackupKind::ShiftClose, 2).await;
    s.stop().await;
}

#[test]
fn daily_due_cases() {
    let at = NaiveTime::from_hms_opt(22, 0, 0).unwrap();
    let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let t = |d: u32, h: u32, m: u32| day(d).and_hms_opt(h, m, 0).unwrap();
    // Hôm qua đã có: chưa tới giờ → chưa; tới giờ → có.
    assert!(!daily_due(t(2, 21, 59), at, Some(day(1))));
    assert!(daily_due(t(2, 22, 0), at, Some(day(1))));
    assert!(daily_due(t(2, 23, 30), at, Some(day(1))));
    // Hôm nay đã có (kể cả bản chạy bù sáng nay) → không.
    assert!(!daily_due(t(2, 22, 30), at, Some(day(2))));
    // Máy bật 08:00 hôm sau, bản của hôm qua chưa có → chạy bù ngay.
    assert!(daily_due(t(3, 8, 0), at, Some(day(1))));
    // Chưa từng có bản nào → chạy ngay.
    assert!(daily_due(t(3, 8, 0), at, None));
    // Qua năm mới.
    let jan1 = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    assert!(!daily_due(
        jan1.and_hms_opt(7, 0, 0).unwrap(),
        at,
        Some(day(31))
    ));
    assert!(daily_due(
        jan1.and_hms_opt(7, 0, 0).unwrap(),
        at,
        Some(day(30))
    ));
    // Ngày ở tương lai (giờ máy từng chạy nhanh rồi chỉnh lại) không chặn mãi.
    assert!(daily_due(t(2, 22, 0), at, Some(day(20))));
    assert!(daily_due(t(2, 8, 0), at, Some(day(20))));
}

/// Cửa hàng mở 08:00–20:00, giờ sao lưu 22:00: mỗi sáng chạy bù bản của hôm qua, và bản chạy
/// bù không chặn bản của hôm nay (trước đây chỉ có bản cách ngày).
#[test]
fn catch_up_daily_covers_yesterday() {
    let at = NaiveTime::from_hms_opt(22, 0, 0).unwrap();
    let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let t = |d: u32, h: u32| day(d).and_hms_opt(h, 0, 0).unwrap();
    assert_eq!(daily_covers(t(3, 8), Some(at)), day(2));
    assert_eq!(daily_covers(t(3, 22), Some(at)), day(3));
    assert_eq!(daily_covers(t(3, 8), None), day(3));

    let mut last = Some(day(1));
    let mut runs = Vec::new();
    for d in 2..=6u32 {
        for h in 8..20u32 {
            if daily_due(t(d, h), at, last) {
                runs.push(d);
                last = Some(daily_covers(t(d, h), Some(at)));
            }
        }
    }
    // Ngày 2 đã có bản của ngày 1; từ ngày 3 mỗi sáng một bản (của hôm trước), không cách ngày.
    assert_eq!(runs, vec![3, 4, 5, 6], "mỗi ngày một bản");
}

/// Ghi một gói giả (chỉ `manifest.json` + `pos.db` vài byte): đủ cho danh sách / dọn bản cũ.
fn write_fake_archive(path: &Path, kind: &str, created_at: &str) {
    use std::io::Write;
    let manifest = json!({
        "format": 1,
        "app_version": "test",
        "schema_version": 8,
        "store_id": null,
        "store_name": null,
        "generation": "g",
        "main_epoch": 1,
        "kind": kind,
        "created_at": created_at,
        "db_size": 3,
        "db_sha256": "x",
        "images": [],
        "images_included": false,
    });
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", o).unwrap();
    z.write_all(manifest.to_string().as_bytes()).unwrap();
    z.start_file("pos.db", o).unwrap();
    z.write_all(b"abc").unwrap();
    z.finish().unwrap();
}

/// Giờ máy lùi so với các bản đã có: bản vừa tạo xếp cuối nhưng không bị dọn mất, và trạng thái
/// báo `clock_behind` để giao diện nhắc chỉnh giờ.
#[tokio::test]
async fn backup_survives_clock_jump_backwards() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let dir = s.backups_dir();
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..10 {
        write_fake_archive(
            &dir.join(format!("posbak-future-{i:02}.posbak")),
            "manual",
            &format!("2099-01-{:02}T10:00:00.000Z", i + 1),
        );
    }
    let (status, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all["status"]["clock_behind"], true, "{all}");

    let (status, body) = s
        .call(Method::POST, "/api/v1/backups", Some(json!({})), &chu)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let made = body["file_name"].as_str().unwrap().to_string();
    assert!(dir.join(&made).is_file(), "bản vừa tạo bị dọn mất: {made}");
    let (_, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    assert_eq!(all["status"]["last_ok"]["file_name"], made.as_str());
    assert!(
        all["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["file_name"] == made.as_str())
    );
    s.stop().await;
}

/// RF6: sao lưu chạy trên kết nối đọc riêng; quầy vẫn thanh toán được trong lúc đó.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backup_does_not_block_checkout() {
    use pos_core::import::{PerfSales, load_sample, perf_sales};
    let s = start_seeded(SafetyConfig::for_test(), |db, ids| {
        let owner = actor_for(db, &ids.owner_user_id);
        load_sample(db, &owner, chrono::Local::now().date_naive()).expect("dữ liệu mẫu");
        perf_sales(
            db,
            &PerfSales {
                days: 4,
                invoices_per_day: 500,
                lines_per_invoice: 4,
                return_pct: 2.0,
                cancel_pct: 0.5,
            },
        )
        .expect("bán hàng thử");
    })
    .await;
    let chu = s.login("chu").await;
    // Hàng thường (không cân, không lô) + tồn + ca mở.
    let (product_id, unit_id) = {
        let db = s.handle.db_for_test();
        let mut db = db.lock().unwrap();
        let (product_id, unit_id): (String, String) = db
            .conn()
            .query_row(
                "SELECT p.id, u.id FROM products p JOIN product_units u ON u.product_id = p.id \
                 WHERE p.is_weighed = 0 AND p.track_lot = 0 AND p.active = 1 \
                 AND p.deleted_at IS NULL AND u.deleted_at IS NULL AND u.for_sale = 1 \
                 AND u.factor_milli = 1000 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let system = pos_core::auth::Actor::system(s.ids.device_id.clone());
        pos_core::testing::post_for_test(
            &mut db,
            &system,
            pos_core::inventory::ledger::Movement {
                product_id: &product_id,
                lot: pos_core::inventory::ledger::LotRef::None,
                qty_delta_milli: 1_000_000,
                kind: pos_core::inventory::ledger::MovementKind::Opening,
                ref_type: "test",
                ref_id: "opening-rf6",
                ref_line_id: None,
                amount: Some(1_000_000),
            },
        );
        (product_id, unit_id)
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

    let service = s.handle.backups_for_test();
    let backup = {
        let router = s.router.clone();
        let chu = chu.clone();
        tokio::spawn(async move {
            call(
                &router,
                Method::POST,
                "/api/v1/backups",
                Some(json!({})),
                &chu,
            )
            .await
        })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !service.is_running() {
        assert!(Instant::now() < deadline, "bản sao lưu không bắt đầu");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let mut during = 0;
    let mut slowest = Duration::ZERO;
    while service.is_running() {
        let body = json!({
            "id": pos_core::ids::new_id(),
            "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": 1_000}],
            "paid_cash": 10_000_000,
            "paid_transfer": 0,
        });
        let started = Instant::now();
        let (status, inv) = s
            .call(Method::POST, "/api/v1/invoices", Some(body), &chu)
            .await;
        let took = started.elapsed();
        assert_eq!(status, StatusCode::CREATED, "{inv}");
        slowest = slowest.max(took);
        during += 1;
    }
    let (status, body) = backup.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body}");
    println!("thanh toán trong lúc sao lưu: {during} lần, chậm nhất {slowest:?}");
    assert!(during >= 1, "sao lưu xong trước khi kịp thanh toán");
    assert!(
        slowest < Duration::from_millis(200),
        "thanh toán chậm {slowest:?} khi đang sao lưu"
    );
    s.stop().await;
}

/// Vỏ sao lưu `pre_update` trước khi cài bản cập nhật (Task 10): chạy trong tiến trình, chờ xong.
#[tokio::test]
async fn backup_now_writes_pre_update_archive() {
    let s = start(SafetyConfig::for_test()).await;
    let job = s.handle.backup_now(BackupKind::PreUpdate);
    let info = job.await.unwrap();
    assert!(s.backups_dir().join(&info.file_name).is_file());
    assert_eq!(kinds_in(&s.backups_dir()), vec![BackupKind::PreUpdate]);
    s.stop().await;
}

#[tokio::test]
async fn serve_backs_up_before_migrating() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut db = Db::open_at_version_for_test(&dir.path().join("pos.db"), 7).unwrap();
        db.close().unwrap();
    }
    let handle = serve(config(dir.path(), SafetyConfig::for_test()))
        .await
        .unwrap();
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
    let backups = dir.path().join("backups");
    let all = list_backups(&backups).unwrap();
    assert_eq!(all.len(), 1);
    let m = all[0].manifest.as_ref().unwrap();
    assert_eq!(m.kind, BackupKind::PreMigrate);
    assert_eq!(m.schema_version, 7);

    // Đã ở bản mới: không sao lưu thêm.
    let handle = serve(config(dir.path(), SafetyConfig::for_test()))
        .await
        .unwrap();
    handle.shutdown_and_wait(Duration::from_secs(5)).await;
    assert_eq!(list_backups(&backups).unwrap().len(), 1);
}

#[tokio::test]
async fn unusable_dir_falls_back_with_warning() {
    let s = start(SafetyConfig::for_test()).await;
    let chu = s.login("chu").await;
    let target = tempfile::tempdir().unwrap();
    let (_, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    let mut settings = all["settings"].clone();
    settings["dir"] = json!(target.path().display().to_string());
    let (status, body) = s
        .call(
            Method::PUT,
            "/api/v1/backups/settings",
            Some(settings),
            &chu,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Thư mục còn: bản vào đó.
    let (status, body) = s
        .call(Method::POST, "/api/v1/backups", Some(json!({})), &chu)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(kinds_in(target.path()), vec![BackupKind::Manual]);

    // Thư mục bị xoá (USB rút): bản vào <data_dir>/backups, có cảnh báo.
    let gone = target.path().to_path_buf();
    target.close().unwrap();
    assert!(!gone.exists());
    let (status, body) = s
        .call(Method::POST, "/api/v1/backups", Some(json!({})), &chu)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(kinds_in(&s.backups_dir()), vec![BackupKind::Manual]);
    let (status, all) = s.call(Method::GET, "/api/v1/backups", None, &chu).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(all["status"]["dir_warning"], "unavailable");
    assert_eq!(all["status"]["clock_behind"], false);
    assert_eq!(
        PathBuf::from(all["status"]["dir_effective"].as_str().unwrap()),
        s.backups_dir()
    );
    assert_eq!(all["items"].as_array().unwrap().len(), 1);
    s.stop().await;
}
