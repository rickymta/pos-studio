mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn warehouse_can_edit_cashier_cannot() {
    let app = TestApp::new();
    let kho = app.login("thu_kho").await;
    let ngan = app.login("thu_ngan").await;

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/industries",
            Some(json!({"name": "Đồ uống"})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["name"], "Đồ uống");
    let industry_id = body["id"].as_str().unwrap().to_string();

    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/industries",
            Some(json!({"name": "Bánh"})),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "PERMISSION_DENIED");

    // Thu ngân xem được.
    let (status, body) = app
        .call(Method::GET, "/api/v1/industries", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().unwrap().len(), 1);

    // Danh mục: tạo, đưa về gốc bằng null, xoá ngành còn danh mục -> 409.
    let (status, root) = app
        .call(
            Method::POST,
            "/api/v1/categories",
            Some(json!({"industry_id": industry_id, "name": "Bia"})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{root}");
    let (status, child) = app
        .call(
            Method::POST,
            "/api/v1/categories",
            Some(json!({"industry_id": industry_id, "parent_id": root["id"], "name": "Bia lon"})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{child}");
    let child_path = format!("/api/v1/categories/{}", child["id"].as_str().unwrap());
    let (status, body) = app
        .call(
            Method::PATCH,
            &child_path,
            Some(json!({"parent_id": null})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["parent_id"].is_null());
    // Vắng parent_id thì giữ nguyên.
    let (_, body) = app
        .call(
            Method::PATCH,
            &child_path,
            Some(json!({"name": "Bia lon 330"})),
            Some(&kho),
        )
        .await;
    assert_eq!(body["name"], "Bia lon 330");

    let (status, body) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/categories/{}", root["id"].as_str().unwrap()),
            Some(json!({"parent_id": child["id"]})),
            Some(&kho),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "root chưa là cha của child nữa: {body}"
    );

    let (status, body) = app
        .call(
            Method::PATCH,
            &child_path,
            Some(json!({"parent_id": root["id"]})),
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], "parent_id");

    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/categories?industry_id={industry_id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().unwrap().len(), 2);

    let (status, body) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/industries/{industry_id}"),
            None,
            Some(&kho),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "CATEGORY_NOT_EMPTY");
}

#[tokio::test]
async fn suppliers_paginate_with_cursor() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    for i in 0..120 {
        let (status, body) = app
            .call(
                Method::POST,
                "/api/v1/suppliers",
                Some(json!({"name": format!("NCC số {i}")})),
                Some(&chu),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }

    let mut cursor: Option<String> = None;
    let mut sizes = Vec::new();
    let mut codes = Vec::new();
    loop {
        let path = match &cursor {
            Some(c) => format!("/api/v1/suppliers?limit=50&cursor={c}"),
            None => "/api/v1/suppliers?limit=50".to_string(),
        };
        let (status, body) = app.call(Method::GET, &path, None, Some(&chu)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let items = body["items"].as_array().unwrap();
        sizes.push(items.len());
        codes.extend(
            items
                .iter()
                .map(|i| i["code"].as_str().unwrap().to_string()),
        );
        match body["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(sizes, vec![50, 50, 20]);
    assert_eq!(codes.len(), 120);
    assert_eq!(codes[0], "NCC000001");
    assert_eq!(codes[119], "NCC000120");
    let mut sorted = codes.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted, codes);

    // Mặc định 50; limit vượt trần bị kẹp về 200.
    let (_, body) = app
        .call(Method::GET, "/api/v1/suppliers", None, Some(&chu))
        .await;
    assert_eq!(body["items"].as_array().unwrap().len(), 50);
    let (_, body) = app
        .call(Method::GET, "/api/v1/suppliers?limit=999", None, Some(&chu))
        .await;
    assert_eq!(body["items"].as_array().unwrap().len(), 120);
    assert!(body["next_cursor"].is_null());

    // Cursor sai và limit không phải số -> 400.
    let (status, body) = app
        .call(
            Method::GET,
            "/api/v1/suppliers?cursor=abc",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["details"]["field"], "cursor");
    let (status, body) = app
        .call(Method::GET, "/api/v1/suppliers?limit=abc", None, Some(&chu))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "VALIDATION_FAILED");

    // Tìm kiếm, chi tiết, sửa, xoá.
    let (_, body) = app
        .call(
            Method::GET,
            "/api/v1/suppliers?q=s%E1%BB%91%20119",
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    let id = body["items"][0]["id"].as_str().unwrap().to_string();
    let path = format!("/api/v1/suppliers/{id}");
    let (status, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"tax_code": "0123", "phone": "0909"})),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["tax_code"], "0123");
    let (_, body) = app
        .call(
            Method::PATCH,
            &path,
            Some(json!({"tax_code": null})),
            Some(&chu),
        )
        .await;
    assert!(body["tax_code"].is_null());
    assert_eq!(body["phone"], "0909");
    assert_eq!(body["debt_balance"], 0);
    let (status, _) = app.call(Method::DELETE, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

fn product_body(name: &str, barcode: &str) -> serde_json::Value {
    json!({
        "name": name,
        "base_unit": "chai",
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
async fn cashier_does_not_see_purchase_price() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let (status, created) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước suối", "8930000000011")),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["sku"], "SP000001");
    let path = format!("/api/v1/products/{}", created["id"].as_str().unwrap());

    let (status, as_owner) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(as_owner["units"][0]["last_purchase_price"], 7000);

    let (status, as_cashier) = app.call(Method::GET, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::OK);
    let unit = as_cashier["units"][0].as_object().unwrap();
    assert!(!unit.contains_key("last_purchase_price"), "{unit:?}");
    assert_eq!(unit["sale_price"], 10000);

    // Thu ngân không được tạo / sửa / xoá.
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("X", "1")),
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn warehouse_edit_keeps_purchase_price_and_price_edit_is_forbidden() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let kho = app.login("thu_kho").await;
    let (_, created) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Nước", "8930000000028")),
            Some(&chu),
        )
        .await;
    let path = format!("/api/v1/products/{}", created["id"].as_str().unwrap());
    let unit_id = created["units"][0]["id"].clone();

    // Đổi giá bán: thủ kho bị từ chối với PERMISSION_DENIED.
    let mut body = product_body("Nước", "8930000000028");
    body["units"][0]["id"] = unit_id.clone();
    body["units"][0]["sale_price"] = json!(12000);
    let (status, err) = app.call(Method::PUT, &path, Some(body), Some(&kho)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{err}");
    assert_eq!(err["code"], "PERMISSION_DENIED");
    assert_eq!(err["details"]["permission"], "product.edit_price");

    // Sửa tên, không gửi giá nhập: giá nhập cũ được giữ.
    let mut body = product_body("Nước tinh khiết", "8930000000028");
    body["units"][0]["id"] = unit_id;
    body["units"][0]
        .as_object_mut()
        .unwrap()
        .remove("last_purchase_price");
    let (status, updated) = app.call(Method::PUT, &path, Some(body), Some(&kho)).await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Nước tinh khiết");
    assert_eq!(updated["units"][0]["last_purchase_price"], 7000);
}

#[tokio::test]
async fn products_search_barcode_and_conflicts() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let (_, a) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Sữa Ông Thọ", "036000291452")),
            Some(&chu),
        )
        .await;

    // Trùng mã vạch -> 409 kèm chủ sở hữu.
    let (status, err) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(product_body("Khác", "0036000291452")),
            Some(&chu),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(err["code"], "DUPLICATE_BARCODE");
    assert_eq!(err["details"]["product_id"], a["id"]);
    assert_eq!(err["details"]["product_name"], "Sữa Ông Thọ");

    // Tìm không dấu, theo tiền tố; thu ngân cũng tìm được.
    let (status, page) = app
        .call(
            Method::GET,
            "/api/v1/products?q=sua%20ong",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["default_sale_unit_name"], "chai");
    assert!(page["next_cursor"].is_null());

    // Tra mã vạch bằng cả hai dạng UPC/EAN.
    for code in ["036000291452", "0036000291452"] {
        let (status, hit) = app
            .call(
                Method::GET,
                &format!("/api/v1/barcodes/{code}"),
                None,
                Some(&ngan),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{hit}");
        assert_eq!(hit["product_id"], a["id"]);
        assert_eq!(hit["factor_milli"], 1000);
    }

    let (status, page) = app
        .call(
            Method::GET,
            "/api/v1/products?cursor=%21%21",
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{page}");
    assert_eq!(page["details"]["field"], "cursor");

    // Xoá: thu ngân bị từ chối, chủ xoá được, sau đó 404.
    let path = format!("/api/v1/products/{}", a["id"].as_str().unwrap());
    let (status, _) = app.call(Method::DELETE, &path, None, Some(&ngan)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.call(Method::DELETE, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app.call(Method::GET, &path, None, Some(&chu)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn barcode_endpoint_404_when_unknown() {
    let app = TestApp::new();
    let ngan = app.login("thu_ngan").await;
    let (status, body) = app
        .call(Method::GET, "/api/v1/barcodes/0000", None, Some(&ngan))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "NOT_FOUND");
}

#[tokio::test]
async fn supplier_debt_balance_omitted_without_view_cost() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let kho = app.login("thu_kho").await;
    let (status, sup) = app
        .call(
            Method::POST,
            "/api/v1/suppliers",
            Some(json!({"name": "Công ty Nước Mát"})),
            Some(&ngan),
        )
        .await;
    // Thu ngân có `partner.edit` nên tạo được; phản hồi cũng không lộ công nợ.
    assert_eq!(status, StatusCode::CREATED, "{sup}");
    assert!(!sup.as_object().unwrap().contains_key("debt_balance"));
    let id = sup["id"].as_str().unwrap();

    let (status, body) = app
        .call(
            Method::GET,
            &format!("/api/v1/suppliers/{id}"),
            None,
            Some(&ngan),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body.as_object().unwrap().contains_key("debt_balance"));
    let (_, body) = app
        .call(Method::GET, "/api/v1/suppliers", None, Some(&ngan))
        .await;
    assert!(
        !body["items"][0]
            .as_object()
            .unwrap()
            .contains_key("debt_balance")
    );
    // Người có `product.view_cost` vẫn thấy.
    for t in [&chu, &kho] {
        let (_, body) = app
            .call(
                Method::GET,
                &format!("/api/v1/suppliers/{id}"),
                None,
                Some(t),
            )
            .await;
        assert_eq!(body["debt_balance"], 0);
    }
}
