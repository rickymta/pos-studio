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
