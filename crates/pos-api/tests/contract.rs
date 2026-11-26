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
