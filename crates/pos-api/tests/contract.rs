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
