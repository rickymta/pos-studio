//! Nhập / xuất Excel qua API: multipart, báo cáo lỗi, quyền, giới hạn kích thước.

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use common::{TestApp, Tokens};
use rust_xlsxwriter::Workbook;
use serde_json::{Value, json};
use tower::ServiceExt;

const BOUNDARY: &str = "----posstudioboundary";
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

fn multipart_body(field: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; \
             filename=\"a.xlsx\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn raw(
    app: &TestApp,
    method: Method,
    path: &str,
    body: Option<Vec<u8>>,
    tokens: &Tokens,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("x-pos-api-version", "1")
        .header("x-device-token", &tokens.device_token)
        .header("authorization", format!("Bearer {}", tokens.session_token));
    let body = match body {
        Some(body) => {
            b = b.header(
                "content-type",
                format!("multipart/form-data; boundary={BOUNDARY}"),
            );
            Body::from(body)
        }
        None => Body::empty(),
    };
    let resp = app
        .router
        .clone()
        .oneshot(b.body(body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, bytes)
}

fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

/// File nhỏ: 1 ngành, 1 danh mục, 1 NCC có nợ, 2 hàng (1 theo lô), tồn đầu kỳ.
/// `bad_last_row` thêm một dòng hàng thiếu đơn vị cơ bản.
fn sample_file(bad_last_row: bool) -> Vec<u8> {
    let mut wb = Workbook::new();
    let sheets: Vec<(&str, Vec<Vec<&str>>)> = vec![
        (
            "DanhMuc",
            vec![
                vec!["Ngành hàng", "Danh mục cha", "Danh mục"],
                vec!["Thực phẩm", "", "Đồ uống"],
            ],
        ),
        (
            "NhaCungCap",
            vec![
                vec!["Mã NCC", "Tên NCC", "Nợ đầu kỳ"],
                vec!["NCC01", "Công ty A", "500000"],
            ],
        ),
        ("HangHoa", {
            let mut rows = vec![
                vec![
                    "Mã hàng",
                    "Tên hàng",
                    "Ngành hàng",
                    "Danh mục",
                    "Đơn vị cơ bản",
                    "Giá bán",
                    "Giá nhập",
                    "Theo lô (C/K)",
                ],
                vec![
                    "SP1",
                    "Coca",
                    "Thực phẩm",
                    "Đồ uống",
                    "chai",
                    "10000",
                    "7000",
                    "C",
                ],
                vec![
                    "SP2",
                    "Nước suối",
                    "Thực phẩm",
                    "Đồ uống",
                    "chai",
                    "5000",
                    "3000",
                    "K",
                ],
            ];
            if bad_last_row {
                rows.push(vec!["SP3", "Hàng lỗi", "", "", "", "", "", ""]);
            }
            rows
        }),
        (
            "TonDauKy",
            vec![
                vec![
                    "Mã hàng",
                    "Số lô",
                    "Hạn dùng",
                    "Số lượng (đơn vị cơ bản)",
                    "Giá vốn / đơn vị cơ bản",
                ],
                vec!["SP1", "L1", "31/12/2027", "24", "7000"],
                vec!["SP2", "", "", "10", "3000"],
            ],
        ),
    ];
    for (name, rows) in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(name).unwrap();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !cell.is_empty() {
                    ws.write_string(r as u32, c as u16, *cell).unwrap();
                }
            }
        }
    }
    wb.save_to_buffer().unwrap()
}

async fn product_count(app: &TestApp, tokens: &Tokens) -> usize {
    let (s, b) = app
        .call(Method::GET, "/api/v1/products", None, Some(tokens))
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["items"].as_array().unwrap().len()
}

#[tokio::test]
async fn import_endpoints_multipart_and_report() {
    let app = TestApp::new();
    let owner = app.login("chu").await;

    // File mẫu tải được, đúng content-type và tên file.
    let (s, h, bytes) = raw(
        &app,
        Method::GET,
        "/api/v1/imports/template.xlsx",
        None,
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], XLSX);
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .contains("filename=\"mau-nhap-hang-hoa.xlsx\"")
    );
    assert_eq!(&bytes[..2], b"PK", "xlsx là file zip");

    // Preview: báo cáo đúng và không ghi gì.
    let file = sample_file(false);
    let (s, h, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/preview",
        Some(multipart_body("file", &file)),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    assert!(h["content-type"].to_str().unwrap().contains("json"));
    let report = json_of(&b);
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["counts"]["products_created"], 2);
    assert_eq!(report["counts"]["opening_stock_rows"], 2);
    assert_eq!(report["counts"]["opening_debt_rows"], 1);
    assert_eq!(report["errors"], json!([]));
    assert_eq!(product_count(&app, &owner).await, 0);

    // File có lỗi: ok=false, lỗi theo sheet / dòng / cột, và commit không ghi gì.
    let bad = sample_file(true);
    for path in ["/api/v1/imports/preview", "/api/v1/imports/commit"] {
        let (s, _, b) = raw(
            &app,
            Method::POST,
            path,
            Some(multipart_body("file", &bad)),
            &owner,
        )
        .await;
        assert_eq!(s, StatusCode::OK);
        let report = json_of(&b);
        assert_eq!(report["ok"], false, "{report}");
        let first = &report["errors"][0];
        assert_eq!(first["sheet"], "HangHoa");
        assert_eq!(first["row"], 4);
        assert_eq!(first["column"], "Đơn vị cơ bản");
    }
    assert_eq!(product_count(&app, &owner).await, 0);

    // Commit ghi thật.
    let (s, _, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/commit",
        Some(multipart_body("file", &file)),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["ok"], true);
    assert_eq!(product_count(&app, &owner).await, 2);

    // Xuất rồi tải về: đúng content-type, có tên file.
    let (s, h, bytes) = raw(
        &app,
        Method::GET,
        "/api/v1/exports/products.xlsx",
        None,
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], XLSX);
    let disposition = h["content-disposition"].to_str().unwrap();
    assert!(
        disposition.contains("hang-hoa-") && disposition.contains(".xlsx"),
        "{disposition}"
    );
    // File vừa xuất kiểm tra lại được (tồn đầu kỳ không nằm trong file xuất).
    let (s, _, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/preview",
        Some(multipart_body("file", &bytes)),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let report = json_of(&b);
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["counts"]["products_updated"], 2);
}

#[tokio::test]
async fn import_rejects_bad_input_and_enforces_limits() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let keeper = app.login("thu_kho").await;

    // Không phải xlsx: 400 VALIDATION_FAILED, field "file".
    let (s, _, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/preview",
        Some(multipart_body("file", b"hello")),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let body = json_of(&b);
    assert_eq!(body["code"], "VALIDATION_FAILED");
    assert_eq!(body["details"]["field"], "file");

    // Thiếu field file.
    let (s, _, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/commit",
        Some(multipart_body("other", b"x")),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(json_of(&b)["details"]["field"], "file");

    // Thủ kho không có product.import: cả bốn endpoint nhập đều 403, xuất thì được (product.view).
    let file = sample_file(false);
    for (method, path, body) in [
        (Method::GET, "/api/v1/imports/template.xlsx", None),
        (
            Method::POST,
            "/api/v1/imports/preview",
            Some(multipart_body("file", &file)),
        ),
        (
            Method::POST,
            "/api/v1/imports/commit",
            Some(multipart_body("file", &file)),
        ),
    ] {
        let (s, _, b) = raw(&app, method, path, body, &keeper).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(json_of(&b)["code"], "PERMISSION_DENIED");
    }
    let (s, h, _) = raw(
        &app,
        Method::GET,
        "/api/v1/exports/products.xlsx",
        None,
        &keeper,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], XLSX);

    // Quá 10 MB + 64 KB: 413 và thân là JSON.
    let big = vec![b'x'; 10 * 1024 * 1024 + 128 * 1024];
    let (s, h, b) = raw(
        &app,
        Method::POST,
        "/api/v1/imports/commit",
        Some(multipart_body("file", &big)),
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(h["content-type"].to_str().unwrap().contains("json"));
    assert_eq!(json_of(&b)["code"], "FILE_TOO_LARGE");
}

#[tokio::test]
async fn sample_endpoint_owner_only() {
    let app = TestApp::new();
    let owner = app.login("chu").await;
    let keeper = app.login("thu_kho").await;

    // File dữ liệu mẫu: cần product.import.
    let (s, h, bytes) = raw(
        &app,
        Method::GET,
        "/api/v1/imports/sample.xlsx",
        None,
        &owner,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], XLSX);
    assert!(
        h["content-disposition"]
            .to_str()
            .unwrap()
            .contains("filename=\"du-lieu-mau.xlsx\"")
    );
    assert_eq!(&bytes[..2], b"PK");
    let (s, _, b) = raw(
        &app,
        Method::GET,
        "/api/v1/imports/sample.xlsx",
        None,
        &keeper,
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(json_of(&b)["code"], "PERMISSION_DENIED");

    // Nạp: chỉ chủ cửa hàng.
    let (s, b) = app
        .call(Method::POST, "/api/v1/imports/sample", None, Some(&keeper))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{b}");
    assert_eq!(b["code"], "PERMISSION_DENIED");
    assert_eq!(product_count(&app, &owner).await, 0);

    let (s, b) = app
        .call(Method::POST, "/api/v1/imports/sample", None, Some(&owner))
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["ok"], true, "{b}");
    assert_eq!(b["errors"], json!([]));
    assert!(b["counts"]["products_created"].as_u64().unwrap() >= 200);
    assert_eq!(b["counts"]["suppliers_created"], 8);
    assert!(product_count(&app, &owner).await > 0);

    // Lần hai: cửa hàng đã có hàng hoá.
    let (s, b) = app
        .call(Method::POST, "/api/v1/imports/sample", None, Some(&owner))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["code"], "VALIDATION_FAILED");
    assert_eq!(b["details"]["field"], "catalog");
}
