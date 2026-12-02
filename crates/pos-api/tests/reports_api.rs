//! Báo cáo qua HTTP (M6): số liệu khớp lõi, trường giá vốn / lợi nhuận vắng hẳn khi thiếu quyền,
//! quyền theo từng route, lỗi tham số, kết nối đọc riêng không chặn bán hàng, tóm tắt chốt ca.
//!
//! Route dựng `ReportClock::local_now()` (giờ máy chạy test), nên fixture lùi chứng từ về giữa
//! tháng 11/2026 và báo cáo lấy cả khoảng 01/11–10/11: mọi chứng từ nằm trong khoảng với mọi múi giờ.

mod common;

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use common::{TestApp, Tokens};
use pos_api::{AppState, build_router};
use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::{Db, ReadDb};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::reports::sales::{SalesQuery, sales_report};
use pos_core::reports::{DateRange, Group, ReportClock, SalesFilter};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine, DiscountInput};
use pos_core::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use pos_core::testing::{
    Doc, actor_for, actor_on, add_device, backdate_doc, open_shift_for_test, post_for_test,
    seeded_db_at, vn,
};
use serde_json::{Value, json};

const RANGE: &str = "from=2026-11-01&to=2026-11-10";

/// `(id hàng, [id đơn vị lon, thùng])`.
struct Coca {
    id: String,
    units: Vec<String>,
}

/// Coca lon (10.000, thùng 24 lon 220.000) có 48 lon tồn đầu, giá vốn 7.000/lon.
fn coca(db: &mut Db, owner: &Actor) -> Coca {
    let unit = |name: &str, factor: i64, price: i64| ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: price,
        last_purchase_price: None,
        for_purchase: true,
        for_sale: true,
        is_default_purchase: factor == 1000,
        is_default_sale: factor == 1000,
        barcodes: vec![],
    };
    let p = products::create(
        db,
        owner,
        ProductInput {
            sku: None,
            name: "Coca lon".into(),
            category_id: None,
            brand: None,
            base_unit: "lon".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![unit("lon", 1000, 10_000), unit("thùng", 24_000, 220_000)],
        },
    )
    .unwrap();
    post_for_test(
        db,
        owner,
        Movement {
            product_id: &p.id,
            lot: LotRef::None,
            qty_delta_milli: 48_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(336_000),
        },
    );
    Coca {
        id: p.id,
        units: p.units.into_iter().map(|u| u.id).collect(),
    }
}

fn line(c: &Coca, unit: usize, qty_milli: i64) -> CheckoutLine {
    CheckoutLine {
        product_id: c.id.clone(),
        unit_id: c.units[unit].clone(),
        qty_milli,
        unit_price: None,
        discount: None,
        scale_code: None,
    }
}

fn sale(lines: Vec<CheckoutLine>, paid_cash: i64, paid_transfer: i64) -> Checkout {
    Checkout {
        id: pos_core::ids::new_id(),
        customer_id: None,
        lines,
        discount: None,
        paid_cash,
        paid_transfer,
        note: String::new(),
        expected_total: None,
    }
}

/// Fixture "Coca" của lõi (trừ hoá đơn huỷ), chủ bán trên máy chính:
/// HD1 03/11: 2 lon + 1 thùng (giảm dòng 10.000), giảm cả đơn 23.000 → 207.000, giá vốn 182.000;
/// HD3 04/11: 1 lon chuyển khoản 10.000, giá vốn 7.000; TH1 05/11: trả 1 lon của HD1 → 9.000,
/// giá vốn 7.000. Thuần 208.000, lợi nhuận 26.000. Trả id ca.
fn coca_fixture(app: &TestApp) -> String {
    let mut db = app.db.lock().unwrap();
    let owner = actor_for(&db, &app.ids.owner_user_id);
    let c = coca(&mut db, &owner);
    let shift = open_shift_for_test(&mut db, &owner, 0);
    backdate_doc(&db, Doc::Shift, &shift, &vn("2026-11-03 07:00"));
    let mut thung = line(&c, 1, 1_000);
    thung.discount = Some(DiscountInput::Amount(10_000));
    let hd1 = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            discount: Some(DiscountInput::Amount(23_000)),
            ..sale(vec![line(&c, 0, 2_000), thung], 210_000, 0)
        },
    )
    .unwrap()
    .invoice;
    backdate_doc(&db, Doc::Invoice, &hd1.id, &vn("2026-11-03 10:00"));
    let hd3 = invoices::checkout(&mut db, &owner, sale(vec![line(&c, 0, 1_000)], 0, 10_000))
        .unwrap()
        .invoice;
    backdate_doc(&db, Doc::Invoice, &hd3.id, &vn("2026-11-04 12:00"));
    let (th1, _) = returns::create(
        &mut db,
        &owner,
        NewSaleReturn {
            id: pos_core::ids::new_id(),
            invoice_id: hd1.id.clone(),
            lines: vec![NewSaleReturnLine {
                invoice_line_id: hd1.lines[0].id.clone(),
                qty_milli: 1_000,
            }],
            refund_method: SaleRefundMethod::Cash,
            note: String::new(),
        },
    )
    .unwrap();
    backdate_doc(&db, Doc::SaleReturn, &th1.id, &vn("2026-11-05 09:00"));
    shift
}

/// Có khoá `key` ở bất kỳ mức nào của `v`.
fn has_key(v: &Value, key: &str) -> bool {
    match v {
        Value::Object(m) => m.contains_key(key) || m.values().any(|x| has_key(x, key)),
        Value::Array(a) => a.iter().any(|x| has_key(x, key)),
        _ => false,
    }
}

/// Tạo người dùng `username` (mật khẩu mẫu) với vai trò chỉ có `perms`, rồi đăng nhập.
async fn login_with(app: &TestApp, chu: &Tokens, username: &str, perms: &[&str]) -> Tokens {
    let grants: Vec<Value> = perms.iter().map(|p| json!({"permission": p})).collect();
    let (status, role) = app
        .call(
            Method::POST,
            "/api/v1/roles",
            Some(json!({"name": format!("Vai trò {username}"), "permissions": grants})),
            Some(chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let (status, user) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": username, "display_name": username, "password": "matkhau123",
                "role_id": role["id"]
            })),
            Some(chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    app.login(username).await
}

async fn get(app: &TestApp, path: &str, t: &Tokens) -> (StatusCode, Value) {
    app.call(Method::GET, path, None, Some(t)).await
}

fn assert_denied(status: StatusCode, body: &Value, permission: &str) {
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "PERMISSION_DENIED", "{body}");
    assert_eq!(body["details"]["permission"], permission, "{body}");
}

#[tokio::test]
async fn sales_report_over_http_matches_core() {
    let app = TestApp::new();
    coca_fixture(&app);
    let chu = app.login("chu").await;
    let (status, r) = get(&app, &format!("/api/v1/reports/sales?{RANGE}"), &chu).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["from"], "2026-11-01");
    assert_eq!(r["to"], "2026-11-10");
    assert_eq!(r["group"], "day");
    let t = &r["totals"];
    assert_eq!(t["invoice_count"], 2);
    assert_eq!(t["gross"], 250_000);
    assert_eq!(t["discount"], 33_000);
    assert_eq!(t["sales"], 217_000);
    assert_eq!(t["return_count"], 1);
    assert_eq!(t["returns"], 9_000);
    assert_eq!(t["net"], 208_000);
    assert_eq!(t["cogs"], 182_000);
    assert_eq!(t["profit"], 26_000);
    let series = r["series"].as_array().unwrap();
    assert_eq!(series.len(), 10);
    assert_eq!(series[0]["period"]["key"], "2026-11-01");
    assert_eq!(series[0]["period"]["label"], "01/11");
    assert_eq!(series[9]["period"]["end"], "2026-11-10");
    let net: i64 = series
        .iter()
        .map(|s| s["totals"]["net"].as_i64().unwrap())
        .sum();
    assert_eq!(net, 208_000);
    assert_eq!(r["payments"]["cash"], 207_000, "{r}");
    assert_eq!(r["payments"]["transfer"], 10_000, "{r}");

    // Cùng số với lõi trên cùng đồng hồ.
    let core = {
        let db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        let clock = ReportClock::local_now();
        let range = DateRange::parse(Some("2026-11-01"), Some("2026-11-10"), &clock).unwrap();
        sales_report(
            db.conn(),
            &owner,
            &clock,
            &SalesQuery {
                range,
                group: Group::Day,
                filter: SalesFilter::default(),
            },
        )
        .unwrap()
    };
    assert_eq!(t["net"], core.totals.net);
    assert_eq!(t["profit"], core.totals.profit.unwrap());
    for (row, c) in series.iter().zip(&core.series) {
        assert_eq!(row["period"]["key"], c.period.key.as_str());
        assert_eq!(row["totals"]["sales"], c.totals.sales);
        assert_eq!(row["totals"]["returns"], c.totals.returns);
    }

    // Tuần / tháng.
    let (status, r) = get(
        &app,
        &format!("/api/v1/reports/sales?{RANGE}&group=week"),
        &chu,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["series"][1]["period"]["label"], "02/11–08/11");
    let (status, r) = get(
        &app,
        &format!("/api/v1/reports/sales?{RANGE}&group=month"),
        &chu,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["series"][0]["period"]["label"], "11/2026");
    assert_eq!(r["series"][0]["totals"]["net"], 208_000);

    // Khoảng qua năm mới: nhãn ngày / tuần có năm.
    let (status, r) = get(
        &app,
        "/api/v1/reports/sales?from=2025-12-29&to=2026-01-04&group=day",
        &chu,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["series"][2]["period"]["label"], "31/12/2025");
    assert_eq!(r["series"][3]["period"]["label"], "01/01/2026");
    let (status, r) = get(
        &app,
        "/api/v1/reports/sales?from=2025-12-29&to=2026-01-04&group=week",
        &chu,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["series"][0]["period"]["label"], "29/12/2025–04/01/2026");
}

#[tokio::test]
async fn profit_fields_absent_in_json_without_report_profit() {
    let app = TestApp::new();
    coca_fixture(&app);
    let chu = app.login("chu").await;
    let xem = login_with(&app, &chu, "xem_bao_cao", &["report.sales"]).await;

    for path in [
        format!("/api/v1/reports/sales?{RANGE}"),
        format!("/api/v1/reports/sales?{RANGE}&group=month"),
        format!("/api/v1/reports/products?{RANGE}"),
        format!("/api/v1/reports/products?{RANGE}&group=category&sort=qty"),
    ] {
        let (status, body) = get(&app, &path, &xem).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        for key in ["cogs", "profit", "margin_bp"] {
            assert!(!has_key(&body, key), "{path} có {key}: {body}");
        }
        // Chủ thì có.
        let (status, body) = get(&app, &path, &chu).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert!(has_key(&body, "profit"), "{path}: {body}");
    }
    let (status, body) = get(&app, &format!("/api/v1/reports/sales?{RANGE}"), &xem).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["totals"]["net"], 208_000);
    let (status, body) = get(
        &app,
        &format!("/api/v1/reports/products?{RANGE}&sort=profit"),
        &xem,
    )
    .await;
    assert_denied(status, &body, "report.profit");
    // Tổng quan: hôm nay có doanh thu nhưng không có lợi nhuận.
    let (status, body) = get(&app, "/api/v1/reports/overview", &xem).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("today").is_some(), "{body}");
    assert_eq!(body["last_30_days"].as_array().unwrap().len(), 30);
    assert!(
        !has_key(&body, "profit") && !has_key(&body, "cogs"),
        "{body}"
    );
    // Không có `product.view` / `cash.*`: các phần đó vắng hẳn.
    for key in ["low_stock", "expiring", "open_shifts"] {
        assert!(body.get(key).is_none(), "{key}: {body}");
    }
}

#[tokio::test]
async fn report_permissions_per_route() {
    let app = TestApp::new();
    coca_fixture(&app);
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;

    for path in ["sales", "products", "shifts"] {
        let (status, body) = get(&app, &format!("/api/v1/reports/{path}?{RANGE}"), &ngan).await;
        let permission = if path == "shifts" {
            "cash.view_all_shifts"
        } else {
            "report.sales"
        };
        assert_denied(status, &body, permission);
    }

    // Thu ngân xem được xuất nhập tồn (product.view) nhưng không có giá trị.
    let (status, body) = get(
        &app,
        &format!("/api/v1/reports/stock-movement?{RANGE}"),
        &ngan,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1, "{body}");
    assert!(!has_key(&body, "value"), "{body}");
    assert!(!has_key(&body, "cost_adjust"), "{body}");
    assert_eq!(body["totals"]["sale"]["qty_milli"], 27_000, "{body}");
    assert_eq!(body["totals"]["sale_return"]["qty_milli"], 1_000, "{body}");

    // Công nợ khách: partner.view; NCC cần thêm product.view_cost.
    let (status, body) = get(&app, &format!("/api/v1/reports/debts?{RANGE}"), &ngan).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["party"], "customer");
    let (status, body) = get(
        &app,
        &format!("/api/v1/reports/debts?{RANGE}&party=supplier"),
        &ngan,
    )
    .await;
    assert_denied(status, &body, "product.view_cost");

    // Tổng quan: không có doanh thu, có hàng thiếu / lô hết hạn / ca của két này.
    let (status, body) = get(&app, "/api/v1/reports/overview", &ngan).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for key in ["today", "yesterday", "last_30_days"] {
        assert!(body.get(key).is_none(), "{key}: {body}");
    }
    assert_eq!(body["low_stock"]["count"], 0, "{body}");
    assert!(body["expiring"]["threshold_days"].is_i64(), "{body}");
    assert_eq!(body["open_shifts"].as_array().unwrap().len(), 1, "{body}");

    // Thủ kho có giá vốn: xuất nhập tồn có giá trị; công nợ NCC được; không có ca.
    let (status, body) = get(
        &app,
        &format!("/api/v1/reports/stock-movement?{RANGE}"),
        &kho,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(has_key(&body, "value"), "{body}");
    let (status, body) = get(
        &app,
        &format!("/api/v1/reports/debts?{RANGE}&party=supplier"),
        &kho,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["party"], "supplier");
    let (status, body) = get(&app, "/api/v1/reports/overview", &kho).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("open_shifts").is_none(), "{body}");
    assert!(body.get("today").is_none(), "{body}");
    assert!(body.get("low_stock").is_some(), "{body}");

    // Chưa đăng nhập.
    let (status, _) = app
        .call(Method::GET, "/api/v1/reports/overview", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

#[tokio::test]
async fn xlsx_routes_headers_and_permissions() {
    let app = TestApp::new();
    coca_fixture(&app);
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let headers = |t: &Tokens| {
        vec![
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", t.device_token.clone()),
            ("authorization", format!("Bearer {}", t.session_token)),
            ("origin", "http://tauri.localhost".to_string()),
        ]
    };
    let range = "from=2026-11-03&to=2026-11-05";
    for (path, file) in [
        ("sales.xlsx", "doanh-thu_2026-11-03_2026-11-05.xlsx"),
        ("products.xlsx", "hang-ban-chay_2026-11-03_2026-11-05.xlsx"),
        (
            "stock-movement.xlsx",
            "xuat-nhap-ton_2026-11-03_2026-11-05.xlsx",
        ),
        ("debts.xlsx", "cong-no-khach_2026-11-03_2026-11-05.xlsx"),
        (
            "debts.xlsx?party=supplier",
            "cong-no-ncc_2026-11-03_2026-11-05.xlsx",
        ),
        ("shifts.xlsx", "ca-lam-viec_2026-11-03_2026-11-05.xlsx"),
    ] {
        let sep = if path.contains('?') { '&' } else { '?' };
        let (status, h, body) = common::send_full(
            &app.router,
            Method::GET,
            &format!("/api/v1/reports/{path}{sep}{range}"),
            None,
            &headers(&chu),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        assert_eq!(h["content-type"], XLSX, "{path}");
        assert_eq!(
            h["content-disposition"].to_str().unwrap(),
            format!("attachment; filename=\"{file}\""),
            "{path}"
        );
        assert_eq!(h["cache-control"], "no-store", "{path}");
        // Giao diện (origin khác) đọc được tên file.
        let exposed = h["access-control-expose-headers"].to_str().unwrap();
        assert!(
            exposed.to_ascii_lowercase().contains("content-disposition"),
            "{exposed}"
        );
    }

    // Cùng quyền với bản JSON.
    for (path, permission) in [
        ("sales.xlsx", "report.sales"),
        ("products.xlsx", "report.sales"),
        ("shifts.xlsx", "cash.view_all_shifts"),
        ("debts.xlsx?party=supplier", "product.view_cost"),
    ] {
        let sep = if path.contains('?') { '&' } else { '?' };
        let (status, body) = get(&app, &format!("/api/v1/reports/{path}{sep}{range}"), &ngan).await;
        assert_denied(status, &body, permission);
    }
    let (status, h, _) = common::send_full(
        &app.router,
        Method::GET,
        &format!("/api/v1/reports/stock-movement.xlsx?{range}"),
        None,
        &headers(&ngan),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h["content-type"], XLSX);
    let (status, body) = get(
        &app,
        "/api/v1/reports/sales.xlsx?from=2026-11-05&to=2026-11-03",
        &chu,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "to", "{body}");
}

#[tokio::test]
async fn bad_params_are_validation_errors() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    for (path, field) in [
        ("/api/v1/reports/sales?from=abc", "from"),
        ("/api/v1/reports/sales?to=2026-13-01", "to"),
        ("/api/v1/reports/sales?from=2026-11-10&to=2026-11-01", "to"),
        ("/api/v1/reports/sales?group=year", "group"),
        ("/api/v1/reports/products?group=brand", "group"),
        ("/api/v1/reports/products?sort=name", "sort"),
        ("/api/v1/reports/debts?party=x", "party"),
        ("/api/v1/reports/shifts?from=hom-qua", "from"),
        ("/api/v1/reports/stock-movement?cursor=xyz", "cursor"),
    ] {
        let (status, body) = get(&app, path, &chu).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
        assert_eq!(body["code"], "VALIDATION_FAILED", "{path}: {body}");
        assert_eq!(body["details"]["field"], field, "{path}: {body}");
    }
}

/// Test RF4: báo cáo chạy trên kết nối đọc riêng; giữ khoá kết nối đọc (như một báo cáo nặng)
/// không làm chậm thanh toán, còn báo cáo thì chờ tới khi nhả.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn report_does_not_block_checkout() {
    let data_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(data_dir.path().join("images")).unwrap();
    let path = data_dir.path().join("pos.db");
    let (db, ids) = seeded_db_at(&path);
    let reader = ReadDb::open(&path).unwrap();
    let state = AppState::new(db, data_dir.path().to_path_buf()).with_reader(reader);
    let app = TestApp {
        router: build_router(state.clone()),
        db: Arc::clone(&state.db),
        data_dir,
        ids,
    };
    let (product_id, unit_id) = {
        let mut db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        let c = coca(&mut db, &owner);
        open_shift_for_test(&mut db, &owner, 0);
        (c.id, c.units[0].clone())
    };
    let chu = app.login("chu").await;
    let checkout = |qty: i64| {
        json!({
            "id": pos_core::ids::new_id(),
            "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": qty}],
            "paid_cash": qty * 10,
            "paid_transfer": 0,
        })
    };
    // Khởi động (biên dịch câu lệnh, cache) trước khi đo.
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(checkout(1_000)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, _) = get(&app, "/api/v1/reports/sales", &chu).await;
    assert_eq!(status, StatusCode::OK);

    let held = Duration::from_secs(2);
    let (locked_tx, locked_rx) = mpsc::channel();
    let reader = Arc::clone(state.reader.as_ref().unwrap());
    let holder = std::thread::spawn(move || {
        let _guard = reader.lock().unwrap();
        locked_tx.send(Instant::now()).unwrap();
        std::thread::sleep(held);
    });
    let locked_at = locked_rx.recv().unwrap();

    let report = {
        let router = app.router.clone();
        let chu = chu.clone();
        tokio::spawn(async move {
            let headers = [
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", chu.device_token.clone()),
                ("authorization", format!("Bearer {}", chu.session_token)),
            ];
            let (status, body) = common::send(
                &router,
                Method::GET,
                "/api/v1/reports/sales",
                None,
                &headers,
            )
            .await;
            (status, body, Instant::now())
        })
    };

    let started = Instant::now();
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(checkout(2_000)),
            Some(&chu),
        )
        .await;
    let took = started.elapsed();
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(took < Duration::from_millis(500), "thanh toán mất {took:?}");
    assert!(
        !report.is_finished(),
        "báo cáo không được xong khi kết nối đọc đang bị giữ"
    );

    let (status, body, done_at) = report.await.unwrap();
    holder.join().unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        done_at.duration_since(locked_at) >= held - Duration::from_millis(50),
        "báo cáo xong sau {:?}",
        done_at.duration_since(locked_at)
    );
    // Kết nối đọc thấy cả hai hoá đơn đã commit trên kết nối ghi.
    assert_eq!(body["totals"]["invoice_count"], 2, "{body}");
    assert_eq!(body["totals"]["sales"], 30_000, "{body}");
}

#[tokio::test]
async fn shift_summary_route_and_visibility() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;
    let other = {
        let mut db = app.db.lock().unwrap();
        let dev2 = add_device(&mut db, "Quầy 2");
        let owner2 = actor_on(&db, &app.ids.owner_user_id, &dev2);
        open_shift_for_test(&mut db, &owner2, 0)
    };
    let (status, shift) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 100_000})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");
    let mine = shift["id"].as_str().unwrap().to_string();

    let (status, s) = get(&app, &format!("/api/v1/shifts/{mine}/summary"), &ngan).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["shift"]["id"], mine.as_str());
    assert_eq!(s["shift"]["opening_cash"], 100_000);
    assert_eq!(s["sales"]["invoice_count"], 0);
    assert!(!has_key(&s["sales"], "cogs") && !has_key(&s["sales"], "profit"));
    assert_eq!(s["cash_lines"], json!([]));
    assert!(s["store_name"].is_string(), "{s}");
    assert!(s["store_address"].is_string() && s["store_phone"].is_string());

    // Ca của quầy khác: thu ngân thiếu cash.view_all_shifts (như GET /shifts/{id}).
    let (status, body) = get(&app, &format!("/api/v1/shifts/{other}/summary"), &ngan).await;
    assert_denied(status, &body, "cash.view_all_shifts");
    let (status, body) = get(&app, &format!("/api/v1/shifts/{mine}/summary"), &kho).await;
    assert_denied(status, &body, "cash.shift");
    for id in [&mine, &other] {
        let (status, body) = get(&app, &format!("/api/v1/shifts/{id}/summary"), &chu).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, body) = get(&app, "/api/v1/shifts/khong-co/summary", &chu).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // Báo cáo ca: chủ thấy cả hai ca (mở hôm nay).
    let (status, body) = get(&app, "/api/v1/reports/shifts", &chu).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut ids: Vec<&str> = body["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["shift"]["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    let mut want = vec![mine.as_str(), other.as_str()];
    want.sort_unstable();
    assert_eq!(ids, want, "{body}");
    assert_eq!(body["rows"][0]["net"], 0);
}
