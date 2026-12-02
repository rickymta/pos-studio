mod common;

use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use common::TestApp;
use pos_api::error::ApiError;
use pos_core::error::CoreError;
use serde_json::json;

fn settings_body(plu_len: u8) -> serde_json::Value {
    json!({
        "allow_sell_beyond_stock": false,
        "scale": {
            "enabled": true,
            "prefixes": ["21", "22"],
            "plu_len": plu_len,
            "value_kind": "price",
            "value_decimals": 0
        },
        "vietqr": {"bank_bin": "970436", "account_no": "0123456789", "account_name": "NGUYEN VAN A"},
        "receipt": {"footer": "Cảm ơn quý khách", "show_barcode": true, "show_transfer_qr": true}
    })
}

#[tokio::test]
async fn sales_settings_endpoints() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;

    let (status, body) = app
        .call(Method::GET, "/api/v1/settings/sales", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["allow_sell_beyond_stock"], true);
    assert_eq!(body["scale"]["plu_len"], 5);
    assert_eq!(body["scale"]["value_kind"], "weight");
    assert_eq!(body["scale"]["prefixes"].as_array().unwrap().len(), 9);
    assert_eq!(body["internal_prefix"], "29");
    assert_eq!(body["vietqr"], serde_json::Value::Null);
    assert_eq!(body["receipt"]["show_barcode"], true);

    // Thủ kho không bán hàng, không có system.settings.
    let (status, body) = app
        .call(Method::GET, "/api/v1/settings/sales", None, Some(&kho))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "sale.sell");

    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/sales",
            Some(settings_body(5)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "system.settings");

    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/sales",
            Some(settings_body(9)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "scale.plu_len");

    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/settings/sales",
            Some(settings_body(4)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Không gửi `internal_prefix` (client cũ): giữ mặc định `29`.
    let mut expected = settings_body(4);
    expected["internal_prefix"] = json!("29");
    // Không gửi `show_logo` (client cũ): mặc định bật.
    expected["receipt"]["show_logo"] = json!(true);
    assert_eq!(body, expected);
    let (_, body) = app
        .call(Method::GET, "/api/v1/settings/sales", None, Some(&ngan))
        .await;
    assert_eq!(body, expected);
}

#[tokio::test]
async fn printer_settings_endpoints() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let path = "/api/v1/settings/printer";

    let default = json!({
        "kind": "none", "address": "", "system_name": "", "paper": "mm80",
        "auto_print": true, "open_drawer": false, "copies": 1
    });
    let (status, body) = app.call(Method::GET, path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, default);

    let net = json!({
        "kind": "network", "address": "192.168.1.50", "system_name": "", "paper": "mm58",
        "auto_print": false, "open_drawer": true, "copies": 2
    });
    let (status, body) = app
        .call(Method::PUT, path, Some(net.clone()), Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "system.settings");

    let mut bad = net.clone();
    bad["address"] = json!("abc");
    let (status, body) = app.call(Method::PUT, path, Some(bad), Some(&chu)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "address");

    let (status, body) = app.call(Method::PUT, path, Some(net), Some(&chu)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["address"], "192.168.1.50:9100");
    let (_, got) = app.call(Method::GET, path, None, Some(&ngan)).await;
    assert_eq!(got, body);
    // Dùng thẳng được cho lệnh in.
    let setup: pos_print::PrinterSetup = serde_json::from_value(got).unwrap();
    assert_eq!(
        setup.target().unwrap(),
        pos_print::Target::Network("192.168.1.50:9100".into())
    );
}

/// Mọi trường của `ReceiptDto` (kể cả các `Option` có giá trị) đọc được thành
/// `pos_print::ReceiptData` và ghi lại ra đúng JSON cũ.
#[test]
fn receipt_dto_roundtrips_into_print_data() {
    use pos_core::sales::invoices::{Receipt, ReceiptLine};
    let receipt = Receipt {
        store_name: "Tạp hoá".into(),
        store_address: "12 Nguyễn Trãi".into(),
        store_phone: "0901".into(),
        code: "HD000009".into(),
        created_at: "2026-11-28T07:05:00.000Z".into(),
        cashier_name: "Thu ngân".into(),
        customer_name: Some("Chị Hằng".into()),
        customer_phone: Some("0912".into()),
        lines: vec![ReceiptLine {
            name: "Nước suối".into(),
            unit_name: "chai".into(),
            qty_milli: 2_000,
            unit_price: 15_000,
            discount: 1_000,
            line_total: 29_000,
        }],
        subtotal: 29_000,
        discount: 1_000,
        total: 28_000,
        paid_cash: 10_000,
        paid_transfer: 8_000,
        change_amount: 0,
        debt_amount: 10_000,
        footer: "Cảm ơn".into(),
        show_barcode: true,
        transfer_qr: Some("000201".into()),
        cancelled: true,
        logo: Some("iVBORw0KGgo=".into()),
    };
    let json = serde_json::to_value(pos_api::dto::ReceiptDto::from(receipt)).unwrap();
    let data: pos_print::ReceiptData = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(data.customer_name.as_deref(), Some("Chị Hằng"));
    assert_eq!(data.lines[0].discount, 1_000);
    assert!(data.cancelled);
    assert_eq!(data.logo.as_deref(), Some("iVBORw0KGgo="));
    assert_eq!(serde_json::to_value(&data).unwrap(), json);
}

/// PNG 300 × 100 đen trên nền trong suốt.
fn logo_png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(300, 100, |x, _| {
        image::Rgba([0, 0, 0, if x < 150 { 255 } else { 0 }])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// `GET /invoices/{id}/receipt` mang logo (khi có logo và bật `show_logo`); JSON đọc thẳng
/// thành `pos_print::ReceiptData`, ghi ra lại đúng JSON, và hoá đơn in ra cao hơn.
#[tokio::test]
async fn receipt_json_with_logo_reads_into_receipt_data() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let (status, p) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước suối", "8930000000011", true)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let product_id = p["id"].as_str().unwrap().to_string();
    let unit_id = p["units"][0]["id"].as_str().unwrap().to_string();
    {
        let mut db = app.db.lock().unwrap();
        let system = pos_core::auth::Actor::system(app.ids.device_id.clone());
        pos_core::testing::post_for_test(
            &mut db,
            &system,
            pos_core::inventory::ledger::Movement {
                product_id: &product_id,
                lot: pos_core::inventory::ledger::LotRef::None,
                qty_delta_milli: 24_000,
                kind: pos_core::inventory::ledger::MovementKind::Opening,
                ref_type: "test",
                ref_id: "opening",
                ref_line_id: None,
                amount: Some(168_000),
            },
        );
        let owner = pos_core::testing::actor_for(&db, &app.ids.owner_user_id);
        pos_core::store::set_logo(&mut db, &owner, &logo_png()).unwrap();
    }
    let (status, _) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, inv) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(json!({
                "id": pos_core::ids::new_id(),
                "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": 1_000}],
                "paid_cash": 10_000,
                "paid_transfer": 0,
            })),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    let path = format!("/api/v1/invoices/{}/receipt", inv["id"].as_str().unwrap());

    let (status, r) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert!(
        r["logo"].as_str().unwrap().starts_with("iVBORw0KGgo"),
        "{r}"
    );
    let data: pos_print::ReceiptData = serde_json::from_value(r.clone()).expect("ReceiptData");
    assert_eq!(serde_json::to_value(&data).unwrap(), r);
    let without_logo = pos_print::ReceiptData {
        logo: None,
        ..data.clone()
    };
    assert!(
        pos_print::render(&data, pos_print::Paper::Mm80).height()
            > pos_print::render(&without_logo, pos_print::Paper::Mm80).height()
    );

    // Tắt `show_logo` → không còn logo.
    let (_, mut s) = app
        .call(Method::GET, "/api/v1/settings/sales", None, Some(&chu))
        .await;
    assert_eq!(s["receipt"]["show_logo"], true);
    s["receipt"]["show_logo"] = json!(false);
    let (status, body) = app
        .call(Method::PUT, "/api/v1/settings/sales", Some(s), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["receipt"]["show_logo"], false);
    let (_, r) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(r["logo"], serde_json::Value::Null);
}

async fn error_json(e: CoreError) -> (StatusCode, serde_json::Value) {
    let resp = ApiError::from(e).into_response();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn stock_errors_map_to_conflict_with_details() {
    let (status, body) = error_json(CoreError::StockInsufficient {
        product_id: "p1".into(),
        product_name: "Sữa".into(),
        available_milli: 7_000,
        requested_milli: 9_000,
    })
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "STOCK_INSUFFICIENT");
    assert_eq!(
        body["details"],
        json!({"product_id": "p1", "product_name": "Sữa", "available_milli": 7000,
               "requested_milli": 9000})
    );
    let (status, body) = error_json(CoreError::LotExpired {
        product_id: "p1".into(),
        product_name: "Sữa".into(),
    })
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "LOT_EXPIRED");
    assert_eq!(
        body["details"],
        json!({"product_id": "p1", "product_name": "Sữa"})
    );
    assert!(body["message"].as_str().unwrap().contains("Sữa"));
    let (status, body) = error_json(CoreError::PriceChanged {
        expected_total: 90_000,
        actual_total: 100_000,
    })
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "PRICE_CHANGED");
    assert_eq!(
        body["details"],
        json!({"expected_total": 90000, "actual_total": 100000})
    );
}

#[tokio::test]
async fn customer_endpoints() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;

    // Thu ngân có partner.edit (vai trò dựng sẵn).
    let (status, a) = app
        .call(
            Method::POST,
            "/api/v1/customers",
            Some(json!({"name": "Nguyễn Văn A", "phone": "0909 123 456"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    assert_eq!(a["code"], "KH000001");
    assert_eq!(a["debt_balance"], 0);
    let id = a["id"].as_str().unwrap().to_string();
    let (status, b) = app
        .call(
            Method::POST,
            "/api/v1/customers",
            Some(json!({"name": "Lê Thị B", "phone": "0812 000 999"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{b}");

    let (status, page) = app
        .call(Method::GET, "/api/v1/customers?q=0909", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id.as_str());
    let (_, page) = app
        .call(
            Method::GET,
            "/api/v1/customers?q=le%20thi",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(page["items"][0]["id"], b["id"]);

    let (status, upd) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/customers/{id}"),
            Some(json!({"address": "1 Lê Lợi"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{upd}");
    assert_eq!(upd["address"], "1 Lê Lợi");
    assert_eq!(upd["phone"], "0909 123 456");

    // Thu nợ cần partner.debt.
    let pay_id = pos_core::ids::new_id();
    let pay = json!({"id": pay_id, "amount": 50000, "method": "cash", "source": "store_fund",
                     "note": "Ứng trước"});
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/customers/{id}/payments"),
            Some(pay.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "partner.debt");
    let (status, body) = app
        .call(
            Method::POST,
            &format!("/api/v1/customers/{id}/payments"),
            Some(json!({"amount": 1, "method": "cash", "source": "shift"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "source");
    let (status, entry) = app
        .call(
            Method::POST,
            &format!("/api/v1/customers/{id}/payments"),
            Some(pay.clone()),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{entry}");
    assert_eq!(entry["id"], pay_id.as_str());
    assert_eq!(entry["replayed"], false);
    assert_eq!(entry["category"], "customer_payment");
    assert_eq!(entry["shift_id"], serde_json::Value::Null);
    // Gửi lại cùng id: 200, phiếu cũ, công nợ không trừ lần hai.
    let (status, again) = app
        .call(
            Method::POST,
            &format!("/api/v1/customers/{id}/payments"),
            Some(pay),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["code"], entry["code"]);

    let (status, debt) = app
        .call(
            Method::GET,
            &format!("/api/v1/customers/{id}/debt"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{debt}");
    let rows = debt["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "payment");
    assert_eq!(rows[0]["balance_after"], -50000);
    assert_eq!(rows[0]["ref_code"], entry["code"]);

    let (_, one) = app
        .call(
            Method::GET,
            &format!("/api/v1/customers/{id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(one["debt_balance"], -50000);
    let (_, with_debt) = app
        .call(
            Method::GET,
            "/api/v1/customers?with_debt_only=true",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(with_debt["items"].as_array().unwrap().len(), 1);

    let (status, body) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/customers/{id}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "debt_balance");
    let (status, _) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/customers/{}", b["id"].as_str().unwrap()),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

fn product_body(name: &str, barcode: &str, active: bool) -> serde_json::Value {
    json!({
        "name": name,
        "base_unit": "chai",
        "active": active,
        "units": [{
            "name": "chai",
            "factor_milli": 1000,
            "sale_price": 10000,
            "last_purchase_price": 7000,
            "for_purchase": true,
            "for_sale": true,
            "is_default_purchase": true,
            "is_default_sale": true,
            "barcodes": [barcode],
        }],
    })
}

#[tokio::test]
async fn sale_lookup_endpoint() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;

    let (status, p) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước suối", "8930000000011", true)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let product_id = p["id"].as_str().unwrap().to_string();
    // Ảnh chính: ghi thẳng một dòng `product_images` (luồng tải ảnh có test riêng).
    {
        let db = app.db.lock().unwrap();
        db.conn()
            .execute(
                "INSERT INTO product_images(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, product_id, file_name, sort) \
                 VALUES ('img-1', 's', 't', 't', 'v', 'd', ?1, 'img-1.webp', 0)",
                [&product_id],
            )
            .unwrap();
    }

    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/sales/lookup?code=8930000000011",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["product_id"], product_id.as_str());
    assert_eq!(body["primary_image_id"], "img-1");
    assert_eq!(body["unit"]["name"], "chai");
    assert_eq!(body["unit"]["sale_price"], 10000);
    assert_eq!(body["units"].as_array().unwrap().len(), 1);
    assert_eq!(body["stock_qty_milli"], 0);
    assert_eq!(body["scale"], serde_json::Value::Null);
    assert!(body.get("cost_value").is_none());

    let unit_id = body["unit"]["unit_id"].as_str().unwrap().to_string();
    let (status, by_id) = app
        .call(
            Method::GET,
            &format!("/api/v1/sales/lookup?product_id={product_id}&unit_id={unit_id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{by_id}");
    assert_eq!(by_id["unit"]["unit_id"], unit_id.as_str());

    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/sales/lookup?code=8930000000099",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, _) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Bánh cũ", "8930000000028", false)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/sales/lookup?code=8930000000028",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "product_id");

    // Mã cân (mặc định tiền tố 20–29) không có hàng cân PLU 00123.
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/sales/lookup?code=2000123012346",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "code");

    for bad in [
        "/api/v1/sales/lookup",
        "/api/v1/sales/lookup?code=1&product_id=2",
        "/api/v1/sales/lookup?code=1&unit_id=2",
    ] {
        let (status, body) = app.call(Method::GET, bad, None, Some(&ngan)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        assert_eq!(body["details"]["field"], "code");
    }

    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/sales/lookup?code=8930000000011",
            None,
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "sale.sell");
}

#[tokio::test]
async fn vietqr_endpoint_returns_payload_and_svg() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let id = pos_core::ids::new_id();
    let body = json!({"invoice_id": id, "amount": 137000});

    // Chưa cài VietQR.
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/sales/vietqr",
            Some(body.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "vietqr");

    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/settings/sales",
            Some(settings_body(5)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, qr) = app
        .call(
            Method::POST,
            "/api/v1/sales/vietqr",
            Some(body.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{qr}");
    assert_eq!(qr["code"], "HD000001");
    assert_eq!(qr["invoice_id"], id.as_str());
    assert_eq!(qr["amount"], 137000);
    assert_eq!(qr["account_name"], "NGUYEN VAN A");
    let payload = qr["payload"].as_str().unwrap();
    assert!(payload.contains("HD000001"), "{payload}");
    assert!(payload.starts_with("000201010212"));
    let svg = qr["svg"].as_str().unwrap();
    assert!(svg.starts_with("<svg"), "{svg:.60}");

    // Gọi lại cùng id: cùng mã.
    let (_, again) = app
        .call(
            Method::POST,
            "/api/v1/sales/vietqr",
            Some(body),
            Some(&ngan),
        )
        .await;
    assert_eq!(again["code"], "HD000001");

    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/sales/vietqr",
            Some(json!({"invoice_id": "9b2f4c1e-3a5d-4e7f-8a9b-0c1d2e3f4a5b", "amount": 1})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "invoice_id");

    let kho = app.login("thu_kho").await;
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/sales/vietqr",
            Some(json!({"invoice_id": pos_core::ids::new_id(), "amount": 1})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");
    assert_eq!(err["details"]["permission"], "sale.sell");
}

// ===== Task 7: thanh toán hoá đơn qua HTTP =====

#[tokio::test]
async fn checkout_over_http() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;

    let (status, p) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước suối", "8930000000011", true)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let product_id = p["id"].as_str().unwrap().to_string();
    let unit_id = p["units"][0]["id"].as_str().unwrap().to_string();
    {
        let mut db = app.db.lock().unwrap();
        let system = pos_core::auth::Actor::system(app.ids.device_id.clone());
        pos_core::testing::post_for_test(
            &mut db,
            &system,
            pos_core::inventory::ledger::Movement {
                product_id: &product_id,
                lot: pos_core::inventory::ledger::LotRef::None,
                qty_delta_milli: 24_000,
                kind: pos_core::inventory::ledger::MovementKind::Opening,
                ref_type: "test",
                ref_id: "opening",
                ref_line_id: None,
                amount: Some(168_000),
            },
        );
    }
    let body = |id: &str, qty: i64, cash: i64| {
        json!({
            "id": id,
            "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": qty}],
            "paid_cash": cash,
            "paid_transfer": 0,
        })
    };
    let id = pos_core::ids::new_id();

    // Chưa mở ca.
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(body(&id, 2_000, 20_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "shift");
    let (status, shift) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{shift}");

    let (status, inv) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(body(&id, 2_000, 50_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    assert_eq!(inv["code"], "HD000001");
    assert_eq!(inv["replayed"], false);
    assert_eq!(inv["status"], "completed");
    assert_eq!(inv["total"], 20_000);
    assert_eq!(inv["change_amount"], 30_000);
    assert_eq!(inv["shift_id"], shift["id"]);
    assert!(inv["lines"][0].get("cost_value").is_none(), "{inv}");

    // Gửi lại cùng id (khác số lượng): 200, cùng mã, không ghi thêm.
    let (status, again) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(body(&id, 9_000, 90_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["code"], "HD000001");
    assert_eq!(again["lines"][0]["qty_milli"], 2_000);

    // Tổng quầy hiện khác tổng máy chính (giá đổi lúc hoá đơn chờ): 409, không ghi gì.
    let mut stale = body(&pos_core::ids::new_id(), 1_000, 10_000);
    stale["expected_total"] = json!(9_000);
    let (status, err) = app
        .call(Method::POST, "/api/v1/invoices", Some(stale), Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(err["code"], "PRICE_CHANGED");
    assert_eq!(err["details"]["expected_total"], 9_000);
    assert_eq!(err["details"]["actual_total"], 10_000);

    // Thu ngân không bán vượt tồn: 409 kèm tồn còn lại.
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(body(&pos_core::ids::new_id(), 30_000, 300_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(err["code"], "STOCK_INSUFFICIENT");
    assert_eq!(err["details"]["available_milli"], 22_000);
    assert_eq!(err["details"]["requested_milli"], 30_000);
    assert_eq!(err["details"]["product_id"], product_id.as_str());

    // Giảm giá: phần trăm ngoài 0..=100 là lỗi field của dòng; vượt trần là 403.
    let mut bad = body(&pos_core::ids::new_id(), 1_000, 10_000);
    bad["lines"][0]["discount"] = json!({"kind": "percent", "value": 150});
    let (status, err) = app
        .call(Method::POST, "/api/v1/invoices", Some(bad), Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "lines[0].discount");
    let mut over = body(&pos_core::ids::new_id(), 1_000, 10_000);
    over["discount"] = json!({"kind": "amount", "value": 1_001});
    let (status, err) = app
        .call(Method::POST, "/api/v1/invoices", Some(over), Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");
    assert_eq!(err["details"]["permission"], "sale.discount");
    let mut ok = body(&pos_core::ids::new_id(), 1_000, 9_000);
    ok["discount"] = json!({"kind": "percent", "value": 10});
    let (status, second) = app
        .call(Method::POST, "/api/v1/invoices", Some(ok), Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    assert_eq!(second["discount"], 1_000);
    assert_eq!(second["discount_pct"], 10);
    assert_eq!(second["total"], 9_000);

    // Chi tiết: thu ngân không thấy khoá `cost_value`, chủ thấy.
    let path = format!("/api/v1/invoices/{id}");
    let (status, got) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["replayed"], false);
    let line = &got["lines"][0];
    assert!(line.get("cost_value").is_none(), "{got}");
    assert!(line["lots"][0].get("cost_value").is_none(), "{got}");
    assert_eq!(line["lots"][0]["qty_milli_base"], 2_000);
    assert!(!got.to_string().contains("cost_value"), "{got}");
    let (status, got) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["lines"][0]["cost_value"], 14_000);
    assert_eq!(got["lines"][0]["lots"][0]["cost_value"], 14_000);
    let (status, err) = app.call(Method::GET, &path, None, Some(&kho)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");
    let (status, _) = app
        .call(Method::GET, "/api/v1/invoices/khong-co", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Danh sách, lọc theo trạng thái và mã.
    let (status, page) = app
        .call(Method::GET, "/api/v1/invoices", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["code"], "HD000002");
    assert_eq!(items[1]["cashier_name"], "Thu ngân");
    let (_, page) = app
        .call(
            Method::GET,
            "/api/v1/invoices?q=HD000001&status=completed",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    let (_, page) = app
        .call(Method::GET, "/api/v1/invoices?limit=1", None, Some(&ngan))
        .await;
    let cursor = page["next_cursor"].as_str().unwrap().to_string();
    let (_, page) = app
        .call(
            Method::GET,
            &format!("/api/v1/invoices?limit=1&cursor={cursor}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(page["items"][0]["code"], "HD000001");
    assert_eq!(page["next_cursor"], serde_json::Value::Null);
    let (status, err) = app
        .call(
            Method::GET,
            "/api/v1/invoices?status=foo",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "status");

    // Dữ liệu in.
    let (status, r) = app
        .call(Method::GET, &format!("{path}/receipt"), None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["code"], "HD000001");
    assert_eq!(r["store_name"], "Tạp hoá Test");
    assert_eq!(r["lines"][0]["name"], "Nước suối");
    assert_eq!(r["total"], 20_000);
    assert_eq!(r["transfer_qr"], serde_json::Value::Null);
    assert_eq!(r["cancelled"], false);
    // JSON này được truyền nguyên vào lệnh in của Tauri.
    let data: pos_print::ReceiptData = serde_json::from_value(r.clone()).expect("ReceiptData");
    assert_eq!(data.code, "HD000001");
    assert_eq!(serde_json::to_value(&data).unwrap(), r);
    let (status, _) = app
        .call(Method::GET, &format!("{path}/receipt"), None, Some(&kho))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Sổ kho cân sau các lần bán.
    let db = app.db.lock().unwrap();
    let owner = pos_core::testing::actor_for(&db, &app.ids.owner_user_id);
    assert!(
        pos_core::inventory::ledger::verify_balances(&db, &owner)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn returns_and_cancel_over_http() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;

    let (status, p) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước suối", "8930000000011", true)),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{p}");
    let product_id = p["id"].as_str().unwrap().to_string();
    let unit_id = p["units"][0]["id"].as_str().unwrap().to_string();
    {
        let mut db = app.db.lock().unwrap();
        let system = pos_core::auth::Actor::system(app.ids.device_id.clone());
        pos_core::testing::post_for_test(
            &mut db,
            &system,
            pos_core::inventory::ledger::Movement {
                product_id: &product_id,
                lot: pos_core::inventory::ledger::LotRef::None,
                qty_delta_milli: 24_000,
                kind: pos_core::inventory::ledger::MovementKind::Opening,
                ref_type: "test",
                ref_id: "opening",
                ref_line_id: None,
                amount: Some(168_000),
            },
        );
    }
    let (status, _) = app
        .call(
            Method::POST,
            "/api/v1/shifts",
            Some(json!({"opening_cash": 0})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, inv) = app
        .call(
            Method::POST,
            "/api/v1/invoices",
            Some(json!({
                "id": pos_core::ids::new_id(),
                "lines": [{"product_id": product_id, "unit_id": unit_id, "qty_milli": 3_000}],
                "paid_cash": 30_000,
                "paid_transfer": 0,
            })),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{inv}");
    let invoice_id = inv["id"].as_str().unwrap().to_string();
    let line_id = inv["lines"][0]["id"].as_str().unwrap().to_string();

    let return_id = pos_core::ids::new_id();
    let body = |qty: i64| {
        json!({
            "id": return_id,
            "invoice_id": invoice_id,
            "lines": [{"invoice_line_id": line_id, "qty_milli": qty}],
            "refund_method": "cash",
        })
    };
    let (status, r) = app
        .call(
            Method::POST,
            "/api/v1/sale-returns",
            Some(body(1_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{r}");
    assert_eq!(r["code"], "TH000001");
    assert_eq!(r["replayed"], false);
    assert_eq!(r["status"], "completed");
    assert_eq!(r["refund_method"], "cash");
    assert_eq!(r["total"], 10_000);
    assert_eq!(r["invoice_code"], inv["code"]);
    assert!(!r.to_string().contains("cost_value"), "{r}");
    // Gửi lại cùng id (khác số lượng): 200, phiếu cũ.
    let (status, again) = app
        .call(
            Method::POST,
            "/api/v1/sale-returns",
            Some(body(2_000)),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["code"], "TH000001");
    assert_eq!(again["lines"][0]["qty_milli"], 1_000);
    // Trả vượt: 400 trường của dòng.
    let mut over = body(5_000);
    over["id"] = json!(pos_core::ids::new_id());
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/sale-returns",
            Some(over),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "lines[0].qty_milli");
    // Thủ kho không trả hàng.
    let mut other = body(1_000);
    other["id"] = json!(pos_core::ids::new_id());
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/sale-returns",
            Some(other),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");

    // Chi tiết và danh sách.
    let path = format!("/api/v1/sale-returns/{return_id}");
    let (status, got) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert!(got["lines"][0].get("cost_value").is_none(), "{got}");
    let (_, got) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(got["lines"][0]["cost_value"], 7_000);
    let (status, page) = app
        .call(
            Method::GET,
            &format!("/api/v1/sale-returns?invoice_id={invoice_id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["code"], "TH000001");
    assert_eq!(page["next_cursor"], serde_json::Value::Null);
    let (status, _) = app
        .call(
            Method::GET,
            "/api/v1/sale-returns/khong-co",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Huỷ hoá đơn khi còn phiếu trả: 400 trường status; thu ngân: 403.
    let cancel_path = format!("/api/v1/invoices/{invoice_id}/cancel");
    let reason = json!({"reason": "Khách đổi ý"});
    let (status, err) = app
        .call(Method::POST, &cancel_path, Some(reason.clone()), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "status");
    let (status, err) = app
        .call(
            Method::POST,
            &cancel_path,
            Some(reason.clone()),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");
    assert_eq!(err["details"]["permission"], "sale.cancel");
    let (status, err) = app
        .call(Method::POST, &format!("{path}/cancel"), None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");

    let (status, cancelled) = app
        .call(Method::POST, &format!("{path}/cancel"), None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["status"], "cancelled");
    let (status, err) = app
        .call(
            Method::POST,
            &cancel_path,
            Some(json!({"reason": ""})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert_eq!(err["details"]["field"], "reason");
    let (status, done) = app
        .call(Method::POST, &cancel_path, Some(reason), Some(&chu))
        .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "cancelled");
    assert_eq!(done["cancel_reason"], "Khách đổi ý");
    assert_eq!(done["active_return_count"], 0);

    let db = app.db.lock().unwrap();
    let owner = pos_core::testing::actor_for(&db, &app.ids.owner_user_id);
    assert!(
        pos_core::inventory::ledger::verify_balances(&db, &owner)
            .unwrap()
            .is_empty()
    );
}
