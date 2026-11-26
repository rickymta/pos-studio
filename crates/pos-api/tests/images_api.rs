//! Ảnh sản phẩm: tải lên, thu nhỏ, đọc công khai, xoá, sắp xếp.

mod common;

use std::io::Cursor;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use common::{TestApp, Tokens};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use tower::ServiceExt;

const BOUNDARY: &str = "----posstudioboundary";

fn multipart_body(field: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{field}\"; \
             filename=\"a.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n"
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
    content_type: Option<&str>,
    body: Vec<u8>,
    tokens: Option<&Tokens>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut b = Request::builder().method(method).uri(path);
    if let Some(t) = tokens {
        b = b
            .header("x-pos-api-version", "1")
            .header("x-device-token", &t.device_token)
            .header("authorization", format!("Bearer {}", t.session_token));
    }
    if let Some(ct) = content_type {
        b = b.header("content-type", ct);
    }
    let resp = app
        .router
        .clone()
        .oneshot(b.body(Body::from(body)).unwrap())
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

async fn upload(
    app: &TestApp,
    tokens: &Tokens,
    product_id: &str,
    data: &[u8],
) -> (StatusCode, Value) {
    let ct = format!("multipart/form-data; boundary={BOUNDARY}");
    let (s, _, b) = raw(
        app,
        Method::POST,
        &format!("/api/v1/products/{product_id}/images"),
        Some(&ct),
        multipart_body("file", data),
        Some(tokens),
    )
    .await;
    (s, json_of(&b))
}

async fn get_image(app: &TestApp, id: &str, size: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    raw(
        app,
        Method::GET,
        &format!("/api/v1/images/{id}?size={size}"),
        None,
        Vec::new(),
        None,
    )
    .await
}

async fn make_product(app: &TestApp, tokens: &Tokens) -> String {
    let (status, body) = app
        .call(
            Method::POST,
            "/api/v1/products",
            Some(json!({
                "name": "Nước suối",
                "base_unit": "chai",
                "units": [{
                    "name": "chai", "factor_milli": 1000, "sale_price": 10000,
                    "for_purchase": true, "for_sale": true,
                    "is_default_purchase": true, "is_default_sale": true, "barcodes": [],
                }],
            })),
            Some(tokens),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
}

async fn product_json(app: &TestApp, tokens: &Tokens, id: &str) -> Value {
    let (s, b) = app
        .call(
            Method::GET,
            &format!("/api/v1/products/{id}"),
            None,
            Some(tokens),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b
}

fn encode(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// Ảnh có nhiễu để JPEG không nén được về vài byte.
fn noisy(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
        Rgb([
            (x * 7 + y * 3) as u8,
            (x ^ y) as u8,
            (x.wrapping_mul(y) % 251) as u8,
        ])
    }))
}

/// Ảnh chuyển sắc mượt: PNG nén tốt nên 3000x2000 vẫn dưới 10 MB.
fn smooth(w: u32, h: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
        Rgb([(x / 12) as u8, (y / 8) as u8, ((x + y) / 20) as u8])
    }))
}

fn dims(jpeg: &[u8]) -> (u32, u32) {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).unwrap();
    (img.width(), img.height())
}

fn images_dir_entries(app: &TestApp) -> Vec<String> {
    std::fs::read_dir(app.data_dir.path().join("images"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn upload_png_creates_full_and_thumb() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let png = encode(&smooth(3000, 2000), ImageFormat::Png);

    let (status, body) = upload(&app, &chu, &pid, &png).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["is_primary"], true);

    let (s, h, full) = get_image(&app, &id, "full").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], "image/jpeg");
    assert_eq!(h["cache-control"], "public, max-age=31536000, immutable");
    assert_eq!(dims(&full), (1024, 683));

    let (s, _, thumb) = get_image(&app, &id, "thumb").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(dims(&thumb), (256, 171));

    // Không có `size` thì là bản full.
    let (s, _, default) = raw(
        &app,
        Method::GET,
        &format!("/api/v1/images/{id}"),
        None,
        Vec::new(),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(default, full);

    let product = product_json(&app, &chu, &pid).await;
    assert_eq!(product["primary_image_id"], id.as_str());
    assert_eq!(product["images"].as_array().unwrap().len(), 1);
    assert_eq!(images_dir_entries(&app).len(), 2);
}

#[tokio::test]
async fn small_image_is_not_upscaled_and_webp_accepted() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let webp = encode(&noisy(300, 100), ImageFormat::WebP);
    let (status, body) = upload(&app, &chu, &pid, &webp).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap();
    let (_, _, full) = get_image(&app, id, "full").await;
    assert_eq!(dims(&full), (300, 100));
    let (_, _, thumb) = get_image(&app, id, "thumb").await;
    assert_eq!(dims(&thumb), (256, 85));
}

/// Chèn đoạn APP1/EXIF với Orientation = 6 (xoay 90° theo chiều kim đồng hồ) sau SOI.
fn with_exif_orientation_6(jpeg: &[u8]) -> Vec<u8> {
    let tiff: Vec<u8> = [
        b"MM\x00\x2a\x00\x00\x00\x08".as_slice(),
        b"\x00\x01",         // 1 entry
        b"\x01\x12\x00\x03", // tag Orientation, type SHORT
        b"\x00\x00\x00\x01", // count 1
        b"\x00\x06\x00\x00", // value 6
        b"\x00\x00\x00\x00", // next IFD
    ]
    .concat();
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[tokio::test]
async fn exif_orientation_is_applied() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let jpeg = with_exif_orientation_6(&encode(&noisy(400, 200), ImageFormat::Jpeg));
    let (status, body) = upload(&app, &chu, &pid, &jpeg).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, _, full) = get_image(&app, body["id"].as_str().unwrap(), "full").await;
    assert_eq!(dims(&full), (200, 400));
}

#[tokio::test]
async fn non_image_rejected_without_leftover_files() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let (status, body) = upload(&app, &chu, &pid, b"hello").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "IMAGE_INVALID");
    assert!(images_dir_entries(&app).is_empty());
}

#[tokio::test]
async fn truncated_jpeg_rejected() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let jpeg = encode(&noisy(800, 600), ImageFormat::Jpeg);
    let (status, body) = upload(&app, &chu, &pid, &jpeg[..jpeg.len() / 2]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "IMAGE_INVALID");
    assert!(images_dir_entries(&app).is_empty());
}

#[tokio::test]
async fn over_10mb_rejected() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    // 10 MB + 1 byte: qua được giới hạn body (10 MB + 64 KB) nên do core từ chối.
    let (status, body) = upload(&app, &chu, &pid, &vec![0u8; 10 * 1024 * 1024 + 1]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["code"], "IMAGE_TOO_LARGE");
    assert!(images_dir_entries(&app).is_empty());
}

#[tokio::test]
async fn body_over_route_limit_is_json_413() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let (status, body) = upload(&app, &chu, &pid, &vec![0u8; 11 * 1024 * 1024]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["code"], "IMAGE_TOO_LARGE");
    assert!(body["message"].as_str().is_some_and(|m| !m.is_empty()));
}

#[tokio::test]
async fn missing_file_field_and_wrong_content_type() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let ct = format!("multipart/form-data; boundary={BOUNDARY}");
    let (s, _, b) = raw(
        &app,
        Method::POST,
        &format!("/api/v1/products/{pid}/images"),
        Some(&ct),
        multipart_body("other", b"x"),
        Some(&chu),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(json_of(&b)["details"]["field"], "file");

    let (s, _, b) = raw(
        &app,
        Method::POST,
        &format!("/api/v1/products/{pid}/images"),
        Some("application/json"),
        b"{}".to_vec(),
        Some(&chu),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(json_of(&b)["code"], "VALIDATION_FAILED");
}

#[tokio::test]
async fn db_failure_removes_written_files() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    app.db
        .lock()
        .unwrap()
        .conn()
        .execute_batch(
            "CREATE TRIGGER fail_image BEFORE INSERT ON product_images \
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
    let png = encode(&noisy(100, 100), ImageFormat::Png);
    let (status, body) = upload(&app, &chu, &pid, &png).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert!(images_dir_entries(&app).is_empty());
}

#[tokio::test]
async fn image_get_needs_no_auth_and_delete_moves_primary() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let png = encode(&noisy(500, 400), ImageFormat::Png);
    let (_, first) = upload(&app, &chu, &pid, &png).await;
    let (_, second) = upload(&app, &chu, &pid, &png).await;
    let (first, second) = (
        first["id"].as_str().unwrap().to_string(),
        second["id"].as_str().unwrap().to_string(),
    );
    assert_eq!(second_is_primary(&app, &chu, &pid).await, first);

    // Không header nào: vẫn 200.
    let (s, h, _) = get_image(&app, &first, "full").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h["content-type"], "image/jpeg");

    let (s, _) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/products/{pid}/images/{first}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(second_is_primary(&app, &chu, &pid).await, second);

    let (s, _, b) = get_image(&app, &first, "full").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(json_of(&b)["code"], "NOT_FOUND");
    // File của ảnh đã xoá cũng biến mất; còn lại 2 file của ảnh thứ hai.
    assert_eq!(images_dir_entries(&app).len(), 2);

    // Xoá lại ảnh đã xoá, hoặc ảnh không thuộc sản phẩm: 404.
    let (s, _) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/products/{pid}/images/{first}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let other = make_product(&app, &chu).await;
    let (s, _) = app
        .call(
            Method::DELETE,
            &format!("/api/v1/products/{other}/images/{second}"),
            None,
            Some(&chu),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn second_is_primary(app: &TestApp, tokens: &Tokens, pid: &str) -> String {
    product_json(app, tokens, pid).await["primary_image_id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn unknown_or_malicious_image_id_is_404() {
    let app = TestApp::new();
    for id in ["0190a5e0-7b3c-7000-8000-000000000000", "..%2Fpos.db"] {
        let (s, _, _) = get_image(&app, id, "full").await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{id}");
    }
    let (s, _, _) = get_image(&app, "x", "huge").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn reorder_sets_primary_and_validates_ids() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    let other = make_product(&app, &chu).await;
    let png = encode(&noisy(120, 90), ImageFormat::Png);
    let mut ids = Vec::new();
    for _ in 0..3 {
        let (_, b) = upload(&app, &chu, &pid, &png).await;
        ids.push(b["id"].as_str().unwrap().to_string());
    }
    let (_, foreign) = upload(&app, &chu, &other, &png).await;
    let foreign = foreign["id"].as_str().unwrap().to_string();
    let path = format!("/api/v1/products/{pid}/images/order");

    let new_order = vec![ids[2].clone(), ids[0].clone(), ids[1].clone()];
    let (s, b) = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"ids": new_order})),
            Some(&chu),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let got: Vec<&str> = b
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(got, [&ids[2], &ids[0], &ids[1]]);
    assert_eq!(b[0]["is_primary"], true);
    assert_eq!(second_is_primary(&app, &chu, &pid).await, ids[2]);

    let bad_bodies = [
        json!({"ids": [ids[0], ids[1], foreign]}), // ảnh của sản phẩm khác
        json!({"ids": [ids[0], ids[1]]}),          // thiếu ảnh
        json!({"ids": [ids[0], ids[0], ids[1]]}),  // lặp
        json!({"ids": [ids[0], ids[1], ids[2], foreign]}),
    ];
    for body in bad_bodies {
        let (s, b) = app
            .call(Method::PUT, &path, Some(body.clone()), Some(&chu))
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}: {b}");
        assert_eq!(b["code"], "VALIDATION_FAILED");
        assert_eq!(b["details"]["field"], "ids");
    }
    // Thứ tự cũ không bị đổi sau các lần bị từ chối.
    assert_eq!(second_is_primary(&app, &chu, &pid).await, ids[2]);
}

#[tokio::test]
async fn cashier_cannot_upload() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let ngan = app.login("thu_ngan").await;
    let pid = make_product(&app, &chu).await;
    let png = encode(&noisy(50, 50), ImageFormat::Png);
    let (status, body) = upload(&app, &ngan, &pid, &png).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "PERMISSION_DENIED");
    assert!(images_dir_entries(&app).is_empty());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// PNG nhỏ nhưng tiêu đề IHDR khai báo kích thước `w` x `h` (CRC được tính lại).
fn png_declaring(w: u32, h: u32) -> Vec<u8> {
    let mut png = encode(&noisy(8, 8), ImageFormat::Png);
    // 8 byte chữ ký + 4 độ dài + "IHDR" rồi tới 13 byte dữ liệu.
    png[16..20].copy_from_slice(&w.to_be_bytes());
    png[20..24].copy_from_slice(&h.to_be_bytes());
    let crc = crc32(&png[12..29]);
    png[29..33].copy_from_slice(&crc.to_be_bytes());
    png
}

#[tokio::test]
async fn oversized_declared_dimensions_rejected_before_decode() {
    let app = TestApp::new();
    let chu = app.login("chu").await;
    let pid = make_product(&app, &chu).await;
    for (w, h) in [(20_000, 20_000), (7_000, 7_000), (10_001, 10)] {
        let (status, body) = upload(&app, &chu, &pid, &png_declaring(w, h)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{w}x{h}: {body}");
        assert_eq!(body["code"], "IMAGE_INVALID", "{w}x{h}");
        assert!(images_dir_entries(&app).is_empty());
    }
}
