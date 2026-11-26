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
