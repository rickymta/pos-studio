use serde_json::Value;

#[test]
fn contract_is_up_to_date() {
    let generated = serde_json::to_value(pos_api::openapi()).unwrap();
    let file: Value = serde_json::from_str(include_str!("../../../contract/openapi.json")).unwrap();
    assert_eq!(
        generated, file,
        "chạy `pnpm gen:contract` để cập nhật contract/openapi.json"
    );
}

#[test]
fn contract_lists_every_endpoint() {
    let v = serde_json::to_value(pos_api::openapi()).unwrap();
    let paths = v["paths"].as_object().unwrap();
    for p in [
        "/api/v1/health",
        "/api/v1/setup",
        "/api/v1/auth/login",
        "/api/v1/auth/logout",
        "/api/v1/auth/me",
        "/api/v1/users",
        "/api/v1/users/{id}",
        "/api/v1/users/{id}/password",
        "/api/v1/users/{id}/pin",
        "/api/v1/roles",
        "/api/v1/roles/{id}",
        "/api/v1/permissions",
        "/api/v1/settings/store",
    ] {
        assert!(paths.contains_key(p), "thiếu path {p}");
    }
}

fn param_in(doc: &Value, path: &str, method: &str, name: &str) -> Option<String> {
    doc["paths"][path][method]["parameters"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == name)
        .and_then(|p| p["in"].as_str().map(str::to_string))
}

#[test]
fn query_params_are_declared_as_query() {
    let doc = serde_json::to_value(pos_api::openapi()).unwrap();
    assert_eq!(
        param_in(&doc, "/api/v1/images/{image_id}", "get", "size").as_deref(),
        Some("query")
    );
    assert_eq!(
        param_in(&doc, "/api/v1/images/{image_id}", "get", "image_id").as_deref(),
        Some("path")
    );
    for path in ["/api/v1/products", "/api/v1/suppliers"] {
        assert_eq!(
            param_in(&doc, path, "get", "q").as_deref(),
            Some("query"),
            "{path}"
        );
    }
}

/// RF8: mọi operation khai báo phản hồi lỗi chung (V19).
#[test]
fn every_operation_documents_common_errors() {
    let doc = serde_json::to_value(pos_api::openapi()).unwrap();
    let mut checked = 0;
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let responses = op["responses"].as_object().unwrap();
            let schemes: Vec<&str> = op["security"]
                .as_array()
                .map(|reqs| {
                    reqs.iter()
                        .filter_map(|r| r.as_object())
                        .flat_map(|o| o.keys().map(String::as_str))
                        .collect()
                })
                .unwrap_or_default();
            let at = format!("{method} {path}");
            if schemes.iter().any(|s| *s == "device" || *s == "session") {
                assert!(responses.contains_key("401"), "{at} thiếu 401");
            }
            if schemes.contains(&"api_version") {
                assert!(responses.contains_key("409"), "{at} thiếu 409");
            }
            if path != "/api/v1/health" {
                assert!(responses.contains_key("503"), "{at} thiếu 503");
                assert!(
                    responses["503"]["description"]
                        .as_str()
                        .unwrap()
                        .contains("SERVER_MAINTENANCE"),
                    "{at}"
                );
            }
            for code in ["401", "409", "503"] {
                if let Some(r) = responses.get(code) {
                    assert!(
                        !r["description"].as_str().unwrap_or("").is_empty(),
                        "{at} {code} không có mô tả"
                    );
                }
            }
            checked += 1;
        }
    }
    assert!(checked > 100, "chỉ có {checked} operation");
    let login = &doc["paths"]["/api/v1/auth/login"]["post"]["responses"];
    assert!(
        login["429"]["headers"]["Retry-After"].is_object(),
        "{login}"
    );
    // Mô tả đã có của route không bị ghi đè.
    assert!(
        login["401"]["description"]
            .as_str()
            .unwrap()
            .starts_with("INVALID_CREDENTIALS")
    );
    // Route công khai không bị thêm 401 / 503.
    let health = &doc["paths"]["/api/v1/health"]["get"]["responses"];
    assert!(health.get("401").is_none() && health.get("503").is_none());
}
