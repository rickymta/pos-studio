mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::testing::{actor_for, post_for_test};
use serde_json::json;

fn product_input(name: &str) -> ProductInput {
    ProductInput {
        sku: None,
        name: name.into(),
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

/// Tạo một sản phẩm có tồn 10 chai, giá trị 50.000 đ; trả id.
fn seed_stock(app: &TestApp) -> String {
    let mut db = app.db.lock().unwrap();
    let owner = actor_for(&db, &app.ids.owner_user_id);
    let id = products::create(&mut db, &owner, product_input("Nước suối"))
        .unwrap()
        .id;
    post_for_test(
        &mut db,
        &owner,
        Movement {
            product_id: &id,
            lot: LotRef::None,
            qty_delta_milli: 10_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "r1",
            ref_line_id: None,
            amount: Some(50_000),
        },
    );
    id
}

#[tokio::test]
async fn stock_endpoints_filter_cost_fields() {
    let app = TestApp::new();
    let id = seed_stock(&app);
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app
        .call(Method::GET, "/api/v1/stock", None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = &body["items"][0];
    assert_eq!(row["product_id"], id);
    assert_eq!(row["qty_milli"], 10_000);
    assert_eq!(row["value"], 50_000);
    assert_eq!(row["unit_cost"], 5_000);
    assert_eq!(row["display_units"][0]["name"], "chai");
    assert_eq!(row["display_units"][0]["factor_milli"], 1000);

    let (status, body) = app
        .call(Method::GET, "/api/v1/stock", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row = body["items"][0].as_object().unwrap();
    assert_eq!(row["qty_milli"], 10_000);
    assert!(!row.contains_key("value"));
    assert!(!row.contains_key("unit_cost"));

    // Thẻ kho: thu ngân không thấy value_delta.
    let path = format!("/api/v1/stock/{id}/ledger");
    let (status, body) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0]["value_delta"], 50_000);
    assert_eq!(body["items"][0]["balance_after_milli"], 10_000);
    let (_, body) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert!(
        !body["items"][0]
            .as_object()
            .unwrap()
            .contains_key("value_delta")
    );
}

#[tokio::test]
async fn stock_lots_expiring_verify_and_unknown_product() {
    let app = TestApp::new();
    let id = seed_stock(&app);
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/stock/{id}/lots"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body[0]["lot_id"], serde_json::Value::Null);
    assert_eq!(body[0]["status"], "ok");

    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/stock/0190a5e0-7b3c-7000-8000-000000000000/lots",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/stock/expiring?include_expired=true&within_days=30",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 0);
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/stock/expiring?within_days=-5",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = app
        .call(Method::GET, "/api/v1/stock/verify", None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body.as_array().unwrap().len(), 0);
    let (status, body) = app
        .call(Method::GET, "/api/v1/stock/verify", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn inventory_settings_endpoints() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let kho = app.login("thu_kho").await;

    let (status, body) = app
        .call(Method::GET, "/api/v1/settings/inventory", None, Some(&kho))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["expiry_warning_days"], 30);
    assert_eq!(body["block_expired_sale"], true);

    let new = json!({"expiry_warning_days": 14, "block_expired_sale": false});
    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/inventory",
            Some(new.clone()),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/inventory",
            Some(json!({"expiry_warning_days": 0, "block_expired_sale": true})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "expiry_warning_days");
    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/inventory",
            Some(new.clone()),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, new);
    let (_, body) = app
        .call(Method::GET, "/api/v1/settings/inventory", None, Some(&kho))
        .await;
    assert_eq!(body, new);
}

#[tokio::test]
async fn purchase_flow_over_http() {
    let app = TestApp::new();
    let product_id = {
        let mut db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        let mut input = product_input("Nước suối");
        input.units[0].barcodes = vec!["8938500000017".into()];
        products::create(&mut db, &owner, input).unwrap().id
    };
    let chu = app.login("chu").await;
    let kho = app.login("thu_kho").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/purchases",
            Some(json!({})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["code"], "PN000001");
    assert_eq!(body["status"], "draft");
    let path = format!("/api/v1/purchases/{id}");

    // Quét hai lần cùng mã: gộp thành một dòng; mã lạ trả 404.
    let scans = format!("{path}/scans");
    let scan = json!({"barcode": "8938500000017", "qty_milli": 2000});
    let (status, body) = app
        .call(Method::POST, &scans, Some(scan.clone()), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = app.call(Method::POST, &scans, Some(scan), Some(&chu)).await;
    assert_eq!(body["lines"].as_array().unwrap().len(), 1);
    assert_eq!(body["lines"][0]["qty_milli"], 4000);
    assert_eq!(body["lines"][0]["unit_price"], 5_000);
    let line_id = body["lines"][0]["id"].as_str().unwrap().to_string();
    let (status, body) = app
        .call(
            Method::POST,
            &scans,
            Some(json!({"barcode": "0000000000000", "qty_milli": 1000})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    // Sửa dòng, thêm dòng bằng id, đặt chiết khấu và số đã trả.
    let (status, body) = app
        .call(
            Method::PATCH,
            &format!("{path}/lines/{line_id}"),
            Some(json!({"qty_milli": 10_000})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["subtotal"], 50_000);
    let (status, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"discount": 5_000, "paid": 20_000, "paid_method": "transfer"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["total"].clone(), body["debt"].clone()),
        (json!(45_000), json!(25_000))
    );
    assert_eq!(body["paid_method"], "transfer");

    // Thủ kho đọc được (có view_cost) nhưng không được hoàn thành; thu ngân không đọc được phiếu.
    let (status, body) = app.call(Method::GET, &path, None, Some(&kho)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["subtotal"].is_number(), "thủ kho có product.view_cost");
    let (status, _) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = app
        .call(Method::POST, &format!("{path}/complete"), None, Some(&kho))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Còn nợ mà chưa có NCC: lỗi ở trường `supplier_id`.
    let (status, body) = app
        .call(Method::POST, &format!("{path}/complete"), None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "supplier_id");
    let (_, sup) = app
        .call(
            Method::POST,
            "/api/v1/suppliers",
            Some(json!({"name": "Công ty Nước Mát"})),
            Some(&chu),
        )
        .await;
    let (status, _) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"supplier_id": sup["id"]})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = app
        .call(Method::POST, &format!("{path}/complete"), None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "completed");

    // Phiếu đã hoàn thành không sửa được.
    let (status, body) = app
        .call(
            Method::PATCH,
            &format!("{path}/lines/{line_id}"),
            Some(json!({"qty_milli": 1000})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "status");

    // Tồn kho phản ánh: 10 chai, giá trị 45.000 (sau chiết khấu).
    let (_, body) = app
        .call(Method::GET, "/api/v1/stock", None, Some(&chu))
        .await;
    let row = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["product_id"] == product_id)
        .unwrap();
    assert_eq!(row["qty_milli"], 10_000);
    assert_eq!(row["value"], 45_000);

    // Danh sách và huỷ phiếu đã hoàn thành: tồn về 0.
    let (_, body) = app
        .call(
            Method::GET,
            "/api/v1/purchases?status=completed",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(body["items"][0]["total"], 45_000);
    assert_eq!(body["items"][0]["supplier_name"], "Công ty Nước Mát");
    let (status, body) = app
        .call(Method::POST, &format!("{path}/cancel"), None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "cancelled");
    let (_, body) = app
        .call(Method::GET, "/api/v1/stock", None, Some(&chu))
        .await;
    assert_eq!(body["items"][0]["qty_milli"], 0);
}

#[tokio::test]
async fn purchase_money_fields_omitted_without_view_cost() {
    let app = TestApp::new();
    let product_id = {
        let mut db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        products::create(&mut db, &owner, product_input("Nước suối"))
            .unwrap()
            .id
    };
    let chu = app.login("chu").await;
    // Vai trò có `purchase.create` nhưng không có `product.view_cost`.
    let (status, role) = app
        .call(
            Method::POST,
            "/api/v1/roles",
            Some(json!({
                "name": "Nhập hàng mù giá",
                "permissions": [
                    {"permission": "product.view"},
                    {"permission": "purchase.create"},
                ]
            })),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/users",
            Some(json!({
                "username": "mu_gia",
                "display_name": "Mù giá",
                "password": "matkhau123",
                "role_id": role["id"],
            })),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let mu = app.login("mu_gia").await;

    let (_, order) = app
        .call(
            Method::POST,
            "/api/v1/purchases",
            Some(json!({})),
            Some(&mu),
        )
        .await;
    let id = order["id"].as_str().unwrap();
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/purchases/{id}/lines"),
            Some(json!({"product_id": product_id, "qty_milli": 1000})),
            Some(&mu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let obj = body.as_object().unwrap();
    for k in ["subtotal", "discount", "total", "paid", "debt"] {
        assert!(!obj.contains_key(k), "{k} phải bị bỏ");
    }
    let line = body["lines"][0].as_object().unwrap();
    for k in ["unit_price", "discount", "line_total"] {
        assert!(!line.contains_key(k), "{k} phải bị bỏ");
    }
    assert_eq!(line["qty_milli"], 1000);
}

#[tokio::test]
async fn purchase_return_and_supplier_debt_over_http() {
    let app = TestApp::new();
    let product_id = {
        let mut db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        products::create(&mut db, &owner, product_input("Nước suối"))
            .unwrap()
            .id
    };
    let chu = app.login("chu").await;
    let kho = app.login("thu_kho").await;
    let ngan = app.login("thu_ngan").await;

    let (status, sup) = app
        .call(
            Method::POST,
            "/api/v1/suppliers",
            Some(json!({"name": "Công ty Nước Mát"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sup}");
    let sup_id = sup["id"].as_str().unwrap().to_string();

    // Nhập 10 chai x 5.000 = 50.000, ghi nợ toàn bộ.
    let (_, order) = app
        .call(
            Method::POST,
            "/api/v1/purchases",
            Some(json!({"supplier_id": sup_id})),
            Some(&chu),
        )
        .await;
    let order_id = order["id"].as_str().unwrap().to_string();
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/purchases/{order_id}/lines"),
            Some(json!({"product_id": product_id, "qty_milli": 10_000})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let unit_id = body["lines"][0]["unit_id"].as_str().unwrap().to_string();
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/purchases/{order_id}/complete"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Thu ngân không trả hàng được.
    let req = json!({
        "supplier_id": sup_id,
        "purchase_order_id": order_id,
        "refund_method": "debt",
        "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": 4000, "unit_price": 6_000}],
    });
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/purchase-returns",
            Some(req.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, ret) = app
        .call(
            Method::POST,
            "/api/v1/purchase-returns",
            Some(req.clone()),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ret}");
    assert_eq!(ret["code"], "TN000001");
    assert_eq!(ret["status"], "completed");
    assert_eq!(ret["total"], 24_000);
    assert_eq!(ret["refund_method"], "debt");
    assert_eq!(ret["purchase_order_code"], "PN000001");
    let ret_id = ret["id"].as_str().unwrap().to_string();

    // Vượt số đã nhập trừ đã trả: 6 chai còn lại, trả thêm 7.
    let mut over = req.clone();
    over["lines"][0]["qty_milli"] = json!(7000);
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/purchase-returns",
            Some(over),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "qty_milli");

    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/purchase-returns/{ret_id}"),
            None,
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["lines"][0]["unit_price"], 6_000);
    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/purchase-returns?supplier_id={sup_id}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1);

    // Công nợ: 50.000 - 24.000 = 26.000; trả 10.000 còn 16.000.
    let pay_path = format!("/api/v1/suppliers/{sup_id}/payments");
    let pay = json!({"amount": 10_000, "method": "cash", "note": "Trả bớt"});
    let (status, body) = app
        .call(Method::POST, &pay_path, Some(pay.clone()), Some(&kho))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = app
        .call(Method::POST, &pay_path, Some(pay), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["category"], "supplier_payment");
    assert_eq!(body["kind"], "payment");
    assert!(body["code"].as_str().unwrap().starts_with("PC"));
    let (status, body) = app
        .call(
            Method::POST,
            &pay_path,
            Some(json!({"amount": 0, "method": "cash"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "amount");

    let debt_path = format!("/api/v1/suppliers/{sup_id}/debt");
    let (status, body) = app.call(Method::GET, &debt_path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body["items"].as_array().unwrap();
    let kinds: Vec<(&str, i64)> = rows
        .iter()
        .map(|r| {
            (
                r["kind"].as_str().unwrap(),
                r["balance_after"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("payment", 16_000),
            ("purchase_return", 26_000),
            ("purchase", 50_000)
        ]
    );
    assert!(rows[1]["ref_code"].as_str().unwrap().starts_with("TN"));
    let (status, body) = app.call(Method::GET, &debt_path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Huỷ phiếu trả: thủ kho không có purchase.complete.
    let cancel_path = format!("/api/v1/purchase-returns/{ret_id}/cancel");
    let (status, body) = app.call(Method::POST, &cancel_path, None, Some(&kho)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = app.call(Method::POST, &cancel_path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "cancelled");
    let (status, body) = app.call(Method::POST, &cancel_path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "status");
    let (_, body) = app.call(Method::GET, &debt_path, None, Some(&chu)).await;
    assert_eq!(body["items"][0]["kind"], "purchase_return_cancel");
    assert_eq!(body["items"][0]["balance_after"], 40_000);
    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/suppliers/{sup_id}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["debt_balance"], 40_000);
}

#[tokio::test]
async fn stocktake_dto_omits_system_qty_for_counter_role() {
    let app = TestApp::new();
    let product_id = seed_stock(&app);
    let chu = app.login("chu").await;
    let kho = app.login("thu_kho").await;
    let ngan = app.login("thu_ngan").await;

    // Thủ kho (chỉ có stocktake.count) tạo phiếu và quét 8 chai.
    let (status, st) = app
        .call(
            Method::POST,
            "/api/v1/stocktakes",
            Some(json!({"scope_note": "Kiểm cuối ngày"})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{st}");
    assert!(st["code"].as_str().unwrap().starts_with("KK"));
    let id = st["id"].as_str().unwrap().to_string();
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/stocktakes/{id}/scans"),
            Some(json!({"product_id": product_id, "qty_milli": 8000})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let line = body["lines"][0].as_object().unwrap();
    assert_eq!(line["counted_qty_milli"], 8000);
    assert!(!line.contains_key("system_qty_milli"));
    assert!(!line.contains_key("diff_milli"));
    let line_id = line["id"].as_str().unwrap().to_string();

    // GET cũng đếm mù; chủ thấy đủ.
    let path = format!("/api/v1/stocktakes/{id}");
    let (_, body) = app.call(Method::GET, &path, None, Some(&kho)).await;
    assert!(
        !body["lines"][0]
            .as_object()
            .unwrap()
            .contains_key("system_qty_milli")
    );
    let (_, body) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(body["lines"][0]["system_qty_milli"], 10_000);
    assert_eq!(body["lines"][0]["diff_milli"], -2000);

    // Thu ngân không có quyền; thủ kho không cân bằng được.
    let (status, _) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .call(Method::POST, &format!("{path}/balance"), None, Some(&kho))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Đặt lại số đếm, danh sách, cân bằng, rồi phiếu đã khoá.
    let (status, body) = app
        .call(
            Method::PATCH,
            &format!("{path}/lines/{line_id}"),
            Some(json!({"counted_qty_milli": 9000})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["lines"][0]["counted_qty_milli"], 9000);
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/stocktakes?status=counting",
            None,
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0]["counted_count"], 1);
    assert_eq!(body["items"][0]["scope_note"], "Kiểm cuối ngày");
    let (status, body) = app
        .call(Method::POST, &format!("{path}/balance"), None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "balanced");
    let (status, body) = app
        .call(
            Method::POST,
            &format!("{path}/scans"),
            Some(json!({"product_id": product_id})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "status", "{body}");
    let (_, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/stock/{product_id}/ledger"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(body["items"][0]["qty_delta_milli"], -1000);
}

#[tokio::test]
async fn stocktake_patch_requires_explicit_count_and_field_names() {
    let app = TestApp::new();
    let product_id = seed_stock(&app);
    let kho = app.login("thu_kho").await;
    let (_, st) = app
        .call(
            Method::POST,
            "/api/v1/stocktakes",
            Some(json!({})),
            Some(&kho),
        )
        .await;
    let id = st["id"].as_str().unwrap();
    let (_, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/stocktakes/{id}/scans"),
            Some(json!({"product_id": product_id, "qty_milli": 3000})),
            Some(&kho),
        )
        .await;
    let line = body["lines"][0]["id"].as_str().unwrap();
    let path = format!("/api/v1/stocktakes/{id}/lines/{line}");

    // Vắng khoá hoặc gõ sai khoá: không được xoá số đếm.
    for bad in [json!({}), json!({"counted_qty": 5})] {
        let (status, body) = app.call(Method::PATCH, &path, Some(bad), Some(&kho)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["details"]["field"], "counted_qty_milli", "{body}");
    }
    let (_, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/stocktakes/{id}"),
            None,
            Some(&kho),
        )
        .await;
    assert_eq!(body["lines"][0]["counted_qty_milli"], 3000);

    let (status, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"counted_qty_milli": -5})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "counted_qty_milli");
    let (status, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"counted_qty_milli": 7000})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["lines"][0]["counted_qty_milli"], 7000);
    let (status, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"counted_qty_milli": null})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["lines"][0]["counted_qty_milli"].is_null());

    // Scan: lô sai trường nào báo đúng trường đó.
    for (req, field) in [
        (json!({"product_id": product_id, "lot_id": "x"}), "lot_id"),
        (
            json!({"product_id": product_id, "expiry_date": "2027-01-01"}),
            "expiry_date",
        ),
        (
            json!({"product_id": product_id, "lot_no": "L1"}),
            "expiry_date",
        ),
        (
            json!({"product_id": product_id, "lot_id": "x", "expiry_date": "2027-01-01"}),
            "lot_id",
        ),
    ] {
        let (status, body) = app
            .call(
                Method::POST,
                &format!("/api/v1/stocktakes/{id}/scans"),
                Some(req),
                Some(&kho),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["details"]["field"], field, "{body}");
    }
}

/// V17: trả nợ NCC gửi lại cùng `id` → 200 `replayed`, số dư nợ chỉ đổi một lần.
#[tokio::test]
async fn supplier_payment_replay_returns_200() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let (status, sup) = app
        .call(
            Method::POST,
            "/api/v1/suppliers",
            Some(json!({"name": "Công ty Nước Mát"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{sup}");
    let sup_id = sup["id"].as_str().unwrap().to_string();
    let debt = || {
        app.db
            .lock()
            .unwrap()
            .conn()
            .query_row(
                "SELECT debt_balance FROM suppliers WHERE id = ?1",
                [&sup_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    let pay_path = format!("/api/v1/suppliers/{sup_id}/payments");
    let id = pos_core::ids::new_id();
    let pay = json!({"id": id, "amount": 10_000, "method": "cash"});
    let (status, first) = app
        .call(Method::POST, &pay_path, Some(pay.clone()), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["id"], id);
    assert_eq!(first["replayed"], false);
    assert_eq!(debt(), -10_000);

    let (status, again) = app
        .call(Method::POST, &pay_path, Some(pay), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["code"], first["code"]);
    assert_eq!(debt(), -10_000);

    let (status, body) = app
        .call(
            Method::POST,
            &pay_path,
            Some(json!({"id": "abc", "amount": 1, "method": "cash"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "id");
}
