//! Mã vạch nội bộ và dữ liệu tem qua HTTP (M6 Task 6).

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode};
use pos_api::hub::EventHub;
use pos_api::{AppState, build_router};
use pos_core::catalog::products::{self, Product, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::sales::scale::ean13_check_digit;
use pos_core::testing::{SEED_PASSWORD, SeedIds, actor_for, seeded_db};
use serde_json::{Value, json};

use common::send;

struct App {
    router: Router,
    db: Arc<Mutex<Db>>,
    hub: Arc<EventHub>,
    ids: SeedIds,
    _dir: tempfile::TempDir,
}

impl App {
    fn new() -> App {
        let (db, ids) = seeded_db();
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(db, dir.path().to_path_buf());
        App {
            db: Arc::clone(&state.db),
            hub: Arc::clone(&state.hub),
            router: build_router(state),
            ids,
            _dir: dir,
        }
    }

    async fn login(&self, username: &str) -> String {
        let (status, body) = send(
            &self.router,
            Method::POST,
            "/api/v1/auth/login",
            Some(json!({"username": username, "password": SEED_PASSWORD})),
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", self.ids.device_token.clone()),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["session_token"].as_str().unwrap().to_string()
    }

    async fn post(&self, path: &str, body: Option<Value>, session: &str) -> (StatusCode, Value) {
        send(
            &self.router,
            Method::POST,
            path,
            body,
            &[
                ("x-pos-api-version", "1".to_string()),
                ("x-device-token", self.ids.device_token.clone()),
                ("authorization", format!("Bearer {session}")),
            ],
        )
        .await
    }

    fn product(&self, name: &str, weighed: bool, units: &[(&str, i64, i64, &[&str])]) -> Product {
        let mut db = self.db.lock().unwrap();
        let owner = actor_for(&db, &self.ids.owner_user_id);
        products::create(
            &mut db,
            &owner,
            ProductInput {
                sku: None,
                name: name.into(),
                category_id: None,
                brand: None,
                base_unit: units[0].0.into(),
                track_lot: false,
                is_weighed: weighed,
                scale_plu: weighed.then(|| "00777".into()),
                min_stock_milli: 0,
                description: None,
                active: true,
                units: units
                    .iter()
                    .map(|(n, factor, price, codes)| ProductUnitInput {
                        id: None,
                        name: (*n).into(),
                        factor_milli: *factor,
                        sale_price: *price,
                        last_purchase_price: None,
                        for_purchase: true,
                        for_sale: true,
                        is_default_purchase: *factor == 1000,
                        is_default_sale: *factor == 1000,
                        barcodes: codes.iter().map(|c| c.to_string()).collect(),
                    })
                    .collect(),
            },
        )
        .unwrap()
    }
}

fn valid_ean13(code: &str) -> bool {
    code.len() == 13
        && code.starts_with("2900")
        && ean13_check_digit(&code[..12]) == Some(code.as_bytes()[12] - b'0')
}

#[tokio::test]
async fn internal_barcode_routes() {
    let app = App::new();
    let candy = app.product("Kẹo", false, &[("gói", 1000, 2_000, &[])]);
    let meat = app.product("Thịt", true, &[("kg", 1000, 120_000, &[])]);
    let kho = app.login("thu_kho").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app.post("/api/v1/barcodes/internal/next", None, &kho).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let reserved = body["barcode"].as_str().unwrap().to_string();
    assert!(valid_ean13(&reserved), "{reserved}");

    let seq = app.hub.last_seq();
    let (status, body) = app
        .post(
            "/api/v1/barcodes/internal",
            Some(json!({"unit_ids": [candy.units[0].id, meat.units[0].id]})),
            &kho,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let code = body["assigned"][0]["barcode"].as_str().unwrap();
    assert!(valid_ean13(code) && code != reserved, "{body}");
    assert_eq!(body["assigned"][0]["product_id"], candy.id);
    assert_eq!(body["assigned"][0]["unit_id"], candy.units[0].id);
    assert_eq!(
        body["skipped"],
        json!([{"unit_id": meat.units[0].id, "reason": "hàng cân dùng tem của cân"}])
    );
    // Ghi product_barcodes → sự kiện product.changed được phát.
    assert!(app.hub.last_seq() > seq);
    {
        let db = app.db.lock().unwrap();
        let owner = actor_for(&db, &app.ids.owner_user_id);
        let p = products::get(&db, &owner, &candy.id).unwrap();
        assert_eq!(p.units[0].barcodes, [code.to_string()]);
    }

    for path in [
        "/api/v1/barcodes/internal/next",
        "/api/v1/barcodes/internal",
    ] {
        let (status, body) = app.post(path, Some(json!({"unit_ids": []})), &ngan).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {body}");
        assert_eq!(body["details"]["permission"], "product.edit", "{body}");
    }
    let many: Vec<String> = (0..501).map(|i| format!("u{i}")).collect();
    let (status, body) = app
        .post(
            "/api/v1/barcodes/internal",
            Some(json!({ "unit_ids": many })),
            &kho,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "unit_ids", "{body}");

    // Tiền tố nội bộ trùng mã cân (cài đặt cũ): 400 field scale.prefixes.
    let chu = app.login("chu").await;
    let (status, body) = send(
        &app.router,
        Method::PUT,
        "/api/v1/settings/sales",
        Some(json!({
            "allow_sell_beyond_stock": true,
            "scale": {"enabled": true, "prefixes": ["20", "29"], "plu_len": 5,
                      "value_kind": "weight", "value_decimals": 3},
            "vietqr": null,
            "receipt": {"footer": "", "show_barcode": true, "show_transfer_qr": false}
        })),
        &[
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", app.ids.device_token.clone()),
            ("authorization", format!("Bearer {chu}")),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "scale.prefixes", "{body}");
    assert_eq!(
        body["details"]["reason"],
        "tiền tố 29 đang dành cho mã nội bộ"
    );
}

#[tokio::test]
async fn label_items_keep_order_and_need_product_view() {
    let app = App::new();
    let coca = app.product(
        "Coca lon",
        false,
        &[
            ("lon", 1000, 10_000, &["8935049500011"]),
            ("thùng", 24_000, 220_000, &[]),
        ],
    );
    let candy = app.product("Kẹo", false, &[("gói", 1000, 2_000, &[])]);
    let ngan = app.login("thu_ngan").await;
    let (status, body) = app
        .post(
            "/api/v1/labels/items",
            Some(json!({"unit_ids": [coca.units[1].id, "khong-co", candy.units[0].id, coca.units[0].id]})),
            &ngan,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 3, "{body}");
    assert_eq!(rows[0]["unit_name"], "thùng");
    assert_eq!(rows[0]["barcode"], Value::Null);
    assert_eq!(rows[0]["factor_milli"], 24_000);
    assert_eq!(rows[0]["sale_price"], 220_000);
    assert_eq!(rows[1]["product_name"], "Kẹo");
    assert_eq!(rows[1]["barcode"], Value::Null);
    assert_eq!(rows[2]["barcode"], "8935049500011");
    assert_eq!(rows[2]["sku"], coca.sku);
    assert_eq!(rows[2]["is_weighed"], false);
    assert_eq!(rows[2]["active"], true);
    assert_eq!(rows[2]["for_sale"], true);

    // Vai trò không có product.view: 403.
    let chu = app.login("chu").await;
    let hdr = |s: &str| {
        vec![
            ("x-pos-api-version", "1".to_string()),
            ("x-device-token", app.ids.device_token.clone()),
            ("authorization", format!("Bearer {s}")),
        ]
    };
    let (status, role) = send(
        &app.router,
        Method::POST,
        "/api/v1/roles",
        Some(json!({"name": "Không xem hàng", "permissions": [{"permission": "sale.sell"}]})),
        &hdr(&chu),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    let (status, user) = send(
        &app.router,
        Method::POST,
        "/api/v1/users",
        Some(
            json!({"username": "ban_hang", "display_name": "An", "password": "matkhau123",
                    "role_id": role["id"]}),
        ),
        &hdr(&chu),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    let an = app.login("ban_hang").await;
    let (status, body) = app
        .post(
            "/api/v1/labels/items",
            Some(json!({"unit_ids": [coca.units[0].id]})),
            &an,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["details"]["permission"], "product.view", "{body}");
}
