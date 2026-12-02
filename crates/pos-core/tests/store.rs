use std::io::Cursor;

use base64::Engine;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine};
use pos_core::sales::settings::{self, ReceiptSettings, SalesSettings};
use pos_core::store::{clear_logo, get_store_info, set_logo};
use pos_core::testing::{actor_for, open_shift_for_test, post_for_test, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn png(img: DynamicImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

/// 2000 × 1000, nửa trái trong suốt hoàn toàn, nửa phải đen đặc.
fn half_transparent_png() -> Vec<u8> {
    let img = RgbaImage::from_fn(2000, 1000, |x, _| {
        if x < 1000 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([0, 0, 0, 255])
        }
    });
    png(DynamicImage::ImageRgba8(img))
}

/// Ảnh nhiễu đúng khung 576 × 200: PNG không nén được, vượt 64 KB base64.
fn noise_png() -> Vec<u8> {
    let mut seed: u32 = 12345;
    let img = RgbaImage::from_fn(576, 200, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let v = (seed >> 16) as u8;
        Rgba([v, v.wrapping_mul(7), v.wrapping_mul(13), 255])
    });
    png(DynamicImage::ImageRgba8(img))
}

fn decode(b64: &str) -> image::GrayImage {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::Png).unwrap();
    assert!(
        matches!(img, DynamicImage::ImageLuma8(_)),
        "logo phải là PNG xám 8 bit"
    );
    img.to_luma8()
}

#[test]
fn set_logo_normalizes_and_limits() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    assert_eq!(get_store_info(&db).logo_png, None);

    let info = set_logo(&mut db, &owner, &half_transparent_png()).unwrap();
    let logo = decode(info.logo_png.as_deref().unwrap());
    assert_eq!(logo.dimensions(), (400, 200));
    // Phần trong suốt thành nền trắng, phần đen giữ đen.
    assert_eq!(logo.get_pixel(10, 100).0, [255]);
    assert_eq!(logo.get_pixel(390, 100).0, [0]);
    // Đọc lại từ DB, có ghi audit.
    assert_eq!(get_store_info(&db).logo_png, info.logo_png);
    let audits: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'store.logo'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audits, 1);
    // Logo không làm mất tên cửa hàng.
    assert_eq!(get_store_info(&db).name, "Tạp hoá Test");

    // Ảnh nhỏ hơn khung giữ nguyên kích thước (không phóng to).
    let small = png(DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        120,
        40,
        Rgba([200, 0, 0, 255]),
    )));
    let info = set_logo(&mut db, &owner, &small).unwrap();
    assert_eq!(
        decode(info.logo_png.as_deref().unwrap()).dimensions(),
        (120, 40)
    );

    let e = set_logo(&mut db, &owner, b"khong phai anh").unwrap_err();
    assert_eq!(field_of(&e), Some("file"));
    let e = set_logo(&mut db, &owner, &noise_png()).unwrap_err();
    assert_eq!(field_of(&e), Some("file"));
    assert!(e.to_string().contains("logo quá lớn"), "{e}");
    // Lỗi không đổi logo đang có.
    assert_eq!(get_store_info(&db).logo_png, info.logo_png);

    let e = set_logo(&mut db, &cashier, &small).unwrap_err();
    assert_eq!(e.code(), "PERMISSION_DENIED");
    let e = clear_logo(&mut db, &cashier).unwrap_err();
    assert_eq!(e.code(), "PERMISSION_DENIED");

    let info = clear_logo(&mut db, &owner).unwrap();
    assert_eq!(info.logo_png, None);
    assert_eq!(get_store_info(&db).logo_png, None);
    // Xoá lần nữa: không lỗi.
    assert_eq!(clear_logo(&mut db, &owner).unwrap().logo_png, None);
}

#[test]
fn receipt_has_logo_only_when_enabled() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    open_shift_for_test(&mut db, &cashier, 0);
    let created = products::create(
        &mut db,
        &owner,
        ProductInput {
            sku: None,
            name: "Nước suối".into(),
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
        },
    )
    .unwrap();
    let p = (created.id.clone(), created.units[0].id.clone());
    post_for_test(
        &mut db,
        &owner,
        Movement {
            product_id: &p.0,
            lot: LotRef::None,
            qty_delta_milli: 10_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(50_000),
        },
    );
    let inv = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            id: pos_core::ids::new_id(),
            customer_id: None,
            lines: vec![CheckoutLine {
                product_id: p.0.clone(),
                unit_id: p.1.clone(),
                qty_milli: 1000,
                unit_price: None,
                discount: None,
                scale_code: None,
            }],
            discount: None,
            paid_cash: 10_000,
            paid_transfer: 0,
            note: String::new(),
            expected_total: None,
        },
    )
    .unwrap()
    .invoice;

    // Chưa có logo.
    assert_eq!(
        invoices::receipt(&db, &cashier, &inv.id).unwrap().logo,
        None
    );

    let info = set_logo(&mut db, &owner, &half_transparent_png()).unwrap();
    let r = invoices::receipt(&db, &cashier, &inv.id).unwrap();
    assert_eq!(r.logo, info.logo_png);
    assert!(r.logo.is_some());

    let s = settings::get(&db);
    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            receipt: ReceiptSettings {
                show_logo: false,
                ..s.receipt.clone()
            },
            ..s
        },
    )
    .unwrap();
    assert_eq!(
        invoices::receipt(&db, &cashier, &inv.id).unwrap().logo,
        None
    );
}
