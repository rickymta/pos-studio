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
    assert_eq!(body["scale"]["prefixes"].as_array().unwrap().len(), 10);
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
    assert_eq!(body, settings_body(4));
    let (_, body) = app
        .call(Method::GET, "/api/v1/settings/sales", None, Some(&ngan))
        .await;
    assert_eq!(body, settings_body(4));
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
    let pay =
        json!({"amount": 50000, "method": "cash", "source": "store_fund", "note": "Ứng trước"});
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
            Some(pay),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{entry}");
    assert_eq!(entry["category"], "customer_payment");
    assert_eq!(entry["shift_id"], serde_json::Value::Null);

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
