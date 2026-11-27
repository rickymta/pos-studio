//! `request_id` (gửi lại an toàn) và `merge` qua HTTP (A10).

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::testing::actor_for;
use serde_json::json;

const CODE: &str = "8930000000011";
const RID_A: &str = "0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c";
const RID_B: &str = "1c7a6e4f-9d4b-4a8f-8e3b-2d5f6a7b8c9d";

/// Hàng "Nước suối" (chai, mã [`CODE`], nhập 5.000); trả id.
fn seed_product(app: &TestApp) -> String {
    let mut db = app.db.lock().unwrap();
    let owner = actor_for(&db, &app.ids.owner_user_id);
    let input = ProductInput {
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
            barcodes: vec![CODE.into()],
        }],
    };
    products::create(&mut db, &owner, input).unwrap().id
}

#[tokio::test]
async fn stocktake_scan_request_id_over_http() {
    let app = TestApp::new();
    seed_product(&app);
    let kho = app.login("thu_kho").await;
    let (status, st) = app
        .call(
            Method::POST,
            "/api/v1/stocktakes",
            Some(json!({})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{st}");
    let scans = format!("/api/v1/stocktakes/{}/scans", st["id"].as_str().unwrap());
    let scan = json!({"barcode": CODE, "request_id": RID_A});
    let (status, first) = app
        .call(Method::POST, &scans, Some(scan.clone()), Some(&kho))
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, replay) = app.call(Method::POST, &scans, Some(scan), Some(&kho)).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay, first, "gửi lại trả đúng phiếu hiện tại");
    assert_eq!(replay["lines"][0]["counted_qty_milli"], 1000);

    let (status, body) = app
        .call(
            Method::POST,
            &scans,
            Some(json!({"barcode": CODE, "request_id": "abc"})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "VALIDATION_FAILED");
    assert_eq!(body["details"]["field"], "request_id");
}

#[tokio::test]
async fn add_line_merge_over_http() {
    let app = TestApp::new();
    let product_id = seed_product(&app);
    let chu = app.login("chu").await;
    let (status, o) = app
        .call(
            Method::POST,
            "/api/v1/purchases",
            Some(json!({})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{o}");
    let lines = format!("/api/v1/purchases/{}/lines", o["id"].as_str().unwrap());
    let mut body = json!({});
    for rid in [RID_A, RID_B] {
        let (status, b) = app
            .call(
                Method::POST,
                &lines,
                Some(json!({
                    "product_id": product_id,
                    "qty_milli": 1000,
                    "merge": true,
                    "request_id": rid,
                })),
                Some(&chu),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{b}");
        body = b;
    }
    assert_eq!(body["lines"].as_array().unwrap().len(), 1, "{body}");
    assert_eq!(body["lines"][0]["qty_milli"], 2000);

    // Gửi lại id cũ: không cộng thêm.
    let (status, replay) = app
        .call(
            Method::POST,
            &lines,
            Some(json!({"product_id": product_id, "qty_milli": 1000, "merge": true, "request_id": RID_B})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["lines"][0]["qty_milli"], 2000);

    // Quét nhập hàng: cùng id gửi lại không cộng; id đã dùng cho thao tác khác bị từ chối.
    let scans = format!("/api/v1/purchases/{}/scans", o["id"].as_str().unwrap());
    let rid_c = "2d8b7f5a-ae5c-4b9a-9f4c-3e6a7b8c9dae";
    for _ in 0..2 {
        let (status, b) = app
            .call(
                Method::POST,
                &scans,
                Some(json!({"barcode": CODE, "qty_milli": 1000, "request_id": rid_c})),
                Some(&chu),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{b}");
        assert_eq!(b["lines"][0]["qty_milli"], 3000, "{b}");
    }
    let (status, b) = app
        .call(
            Method::POST,
            &scans,
            Some(json!({"barcode": CODE, "qty_milli": 1000, "request_id": RID_A})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["details"]["field"], "request_id");
}
