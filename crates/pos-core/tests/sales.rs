use std::time::{Duration, Instant};

use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::import::{commit_bytes, perf_xlsx};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::inventory::settings::{self as inventory_settings, InventorySettings};
use pos_core::sales::lookup::{LookupKey, lookup};
use pos_core::sales::scale::{ScaleCode, ScaleRead, ean13_check_digit, parse_scale};
use pos_core::sales::settings::{
    self, ReceiptSettings, SalesSettings, ScaleSettings, ScaleValueKind, VietQrSettings,
};
use pos_core::sales::vietqr::{
    VietQrInput, content_ascii, crc16_ccitt, invoice_qr, payload, qr_svg,
};
use pos_core::testing::{SeedIds, actor_for, post_for_test, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn vietqr() -> VietQrSettings {
    VietQrSettings {
        bank_bin: "970436".into(),
        account_no: "0123456789".into(),
        account_name: "NGUYEN VAN A".into(),
    }
}

#[test]
fn role_without_discount_permission_has_zero_cap() {
    let (db, ids) = seeded_db();
    assert_eq!(
        actor_for(&db, &ids.warehouse_user_id).discount_max_pct,
        Some(0)
    );
    assert_eq!(
        actor_for(&db, &ids.cashier_user_id).discount_max_pct,
        Some(10)
    );
    assert_eq!(
        actor_for(&db, &ids.owner_user_id).discount_max_pct,
        Some(100)
    );
}

#[test]
fn sales_settings_defaults_validation_audit() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);

    let d = settings::get(&db);
    assert_eq!(d, SalesSettings::default());
    assert!(d.allow_sell_beyond_stock);
    assert_eq!(
        d.scale,
        ScaleSettings {
            enabled: true,
            prefixes: (20..=28).map(|n| n.to_string()).collect(),
            plu_len: 5,
            value_kind: ScaleValueKind::Weight,
            value_decimals: 3,
        }
    );
    assert_eq!(d.vietqr, None);
    assert_eq!(
        d.receipt,
        ReceiptSettings {
            footer: String::new(),
            show_barcode: true,
            show_transfer_qr: false,
            show_logo: true,
        }
    );

    let with = |f: &dyn Fn(&mut SalesSettings)| {
        let mut s = SalesSettings::default();
        f(&mut s);
        s
    };
    let cases: Vec<(SalesSettings, &str)> = vec![
        (with(&|s| s.scale.plu_len = 7), "scale.plu_len"),
        (with(&|s| s.scale.plu_len = 3), "scale.plu_len"),
        (
            with(&|s| s.scale.prefixes = vec!["3".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.prefixes = vec!["31".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.prefixes = vec!["21".into(), "21".into()]),
            "scale.prefixes",
        ),
        (
            with(&|s| s.scale.value_decimals = 4),
            "scale.value_decimals",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    bank_bin: "97043".into(),
                    ..vietqr()
                })
            }),
            "vietqr.bank_bin",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    account_no: "01234567890123456789".into(),
                    ..vietqr()
                })
            }),
            "vietqr.account_no",
        ),
        (
            with(&|s| {
                s.vietqr = Some(VietQrSettings {
                    account_name: "NGUYỄN VĂN A".into(),
                    ..vietqr()
                })
            }),
            "vietqr.account_name",
        ),
        (
            with(&|s| s.receipt.footer = "x".repeat(201)),
            "receipt.footer",
        ),
    ];
    for (bad, field) in cases {
        let e = settings::update(&mut db, &owner, bad).unwrap_err();
        assert_eq!(field_of(&e), Some(field), "{e:?}");
    }

    let e = settings::update(&mut db, &cashier, SalesSettings::default()).unwrap_err();
    assert_eq!(
        e,
        CoreError::PermissionDenied {
            permission: "system.settings".into()
        }
    );

    let new = SalesSettings {
        allow_sell_beyond_stock: false,
        scale: ScaleSettings {
            enabled: true,
            prefixes: vec!["21".into(), "22".into()],
            plu_len: 4,
            value_kind: ScaleValueKind::Price,
            value_decimals: 0,
        },
        internal_prefix: "29".into(),
        vietqr: Some(VietQrSettings {
            account_name: " nguyen  van a ".into(),
            ..vietqr()
        }),
        receipt: ReceiptSettings {
            footer: "Cảm ơn quý khách!".into(),
            show_barcode: false,
            show_transfer_qr: true,
            show_logo: true,
        },
    };
    let saved = settings::update(&mut db, &owner, new.clone()).unwrap();
    assert_eq!(saved.vietqr.as_ref().unwrap().account_name, "NGUYEN VAN A");
    assert_eq!(settings::get(&db), saved);
    assert_eq!(saved.scale, new.scale);
    assert_eq!(saved.receipt, new.receipt);

    // Lần hai dùng UPDATE, không thêm dòng `settings`.
    settings::update(&mut db, &owner, SalesSettings::default()).unwrap();
    let rows: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'sales' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1);
    let audits: Vec<(Option<String>, Option<String>)> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT before_json, after_json FROM audit_log \
                 WHERE action = 'settings.sales' ORDER BY created_at, rowid",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(audits.len(), 2);
    let before: serde_json::Value = serde_json::from_str(audits[0].0.as_deref().unwrap()).unwrap();
    let after: serde_json::Value = serde_json::from_str(audits[0].1.as_deref().unwrap()).unwrap();
    assert_eq!(before["allow_sell_beyond_stock"], true);
    assert_eq!(after["allow_sell_beyond_stock"], false);
    assert_eq!(after["vietqr"]["bank_bin"], "970436");
    assert_eq!(after["scale"]["value_kind"], "price");
}

#[test]
fn sales_settings_ignore_invalid_stored_sections() {
    let (db, _) = seeded_db();
    // Dòng `settings` hỏng một phần (ví dụ do phiên bản cũ ghi): phần hỏng lấy mặc định.
    db.conn()
        .execute(
            "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, key, value_json) VALUES ('x', 's', 't', 't', 'v', 'd', 'sales', ?1)",
            [r#"{"allow_sell_beyond_stock": false, "scale": {"plu_len": 9},
                "vietqr": {"bank_bin": "1"}, "receipt": {"footer": "Hẹn gặp lại"}}"#],
        )
        .unwrap();
    let s = settings::get(&db);
    assert!(!s.allow_sell_beyond_stock);
    assert_eq!(s.scale, ScaleSettings::default());
    assert_eq!(s.vietqr, None);
    assert_eq!(s.receipt.footer, "Hẹn gặp lại");
    assert!(s.receipt.show_barcode);
}

#[test]
fn new_error_codes_defined() {
    let e = CoreError::StockInsufficient {
        product_id: "p1".into(),
        product_name: "Sữa tươi".into(),
        available_milli: 7_000,
        requested_milli: 9_500,
    };
    assert_eq!(e.code(), "STOCK_INSUFFICIENT");
    assert_eq!(
        e.message(),
        "Hàng \"Sữa tươi\" không đủ tồn (còn 7, cần 9,5)."
    );
    let e = CoreError::LotExpired {
        product_id: "p1".into(),
        product_name: "Bánh mì".into(),
    };
    assert_eq!(e.code(), "LOT_EXPIRED");
    assert_eq!(e.message(), "Hàng \"Bánh mì\" chỉ còn lô đã hết hạn.");
}

// ===== Task 5: mã cân và tra hàng bán =====

fn sale_unit(
    name: &str,
    factor: i64,
    price: i64,
    for_sale: bool,
    codes: &[&str],
) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: price,
        last_purchase_price: Some(price / 2),
        for_purchase: true,
        for_sale,
        is_default_purchase: factor == 1000,
        is_default_sale: factor == 1000,
        barcodes: codes.iter().map(|c| c.to_string()).collect(),
    }
}

fn product_input(name: &str, base: &str, units: Vec<ProductUnitInput>) -> ProductInput {
    ProductInput {
        sku: None,
        name: name.into(),
        category_id: None,
        brand: None,
        base_unit: base.into(),
        track_lot: false,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units,
    }
}

fn create(db: &mut Db, owner: &Actor, input: ProductInput) -> String {
    products::create(db, owner, input).unwrap().id
}

/// Hàng cân "Thịt heo" PLU `0123`, 120.000 đ/kg.
fn weighed_pork(db: &mut Db, owner: &Actor) -> String {
    create(
        db,
        owner,
        ProductInput {
            is_weighed: true,
            scale_plu: Some("0123".into()),
            ..product_input(
                "Thịt heo",
                "kg",
                vec![sale_unit("kg", 1000, 120_000, true, &[])],
            )
        },
    )
}

fn opening(db: &mut Db, owner: &Actor, product_id: &str, lot: LotRef, qty: i64) {
    post_for_test(
        db,
        owner,
        Movement {
            product_id,
            lot,
            qty_delta_milli: qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(qty),
        },
    );
}

fn actors(db: &Db, ids: &SeedIds) -> (Actor, Actor) {
    (
        actor_for(db, &ids.owner_user_id),
        actor_for(db, &ids.cashier_user_id),
    )
}

/// Mã cân 13 chữ số từ 12 chữ số đầu (tự thêm số kiểm tra).
fn with_check(first12: &str) -> String {
    format!("{first12}{}", ean13_check_digit(first12).unwrap())
}

#[test]
fn ean13_check_digit_known_vectors() {
    assert_eq!(ean13_check_digit("400638133393"), Some(1));
    assert_eq!(ean13_check_digit("200012301234"), Some(6));
    assert_eq!(ean13_check_digit("210012345000"), Some(8));
    assert_eq!(ean13_check_digit("890000000000"), Some(5));
    assert_eq!(ean13_check_digit("40063813339"), None);
    assert_eq!(ean13_check_digit("40063813339x"), None);
}

#[test]
fn parse_weight_and_price_codes() {
    let d = ScaleSettings::default();
    assert_eq!(
        parse_scale("2000123012346", &d).unwrap().unwrap(),
        ScaleCode {
            plu: "00123".into(),
            read: ScaleRead::Weight { qty_milli: 1234 }
        }
    );
    let price = ScaleSettings {
        value_kind: ScaleValueKind::Price,
        value_decimals: 0,
        ..ScaleSettings::default()
    };
    assert_eq!(
        parse_scale("2100123450008", &price).unwrap().unwrap(),
        ScaleCode {
            plu: "00123".into(),
            read: ScaleRead::Price { amount: 45_000 }
        }
    );
    let e = parse_scale("2000123012345", &d).unwrap().unwrap_err();
    assert_eq!(field_of(&e), Some("code"));
    assert_eq!(parse_scale("4006381333931", &d), None);
    assert_eq!(parse_scale("200012301234", &d), None);
    assert_eq!(parse_scale("20001230123x6", &d), None);
    let off = ScaleSettings {
        enabled: false,
        ..ScaleSettings::default()
    };
    assert_eq!(parse_scale("2000123012346", &off), None);
    let narrow = ScaleSettings {
        prefixes: vec!["21".into()],
        ..ScaleSettings::default()
    };
    assert_eq!(parse_scale("2000123012346", &narrow), None);
    let plu4 = ScaleSettings {
        plu_len: 4,
        ..ScaleSettings::default()
    };
    assert_eq!(
        parse_scale("2000123012346", &plu4).unwrap().unwrap(),
        ScaleCode {
            plu: "0012".into(),
            read: ScaleRead::Weight { qty_milli: 301_234 }
        }
    );
    // Khối lượng 1 chữ số thập phân: 01234 = 123,4 kg; giá 1 chữ số thập phân làm tròn.
    let dec1 = ScaleSettings {
        value_decimals: 1,
        ..ScaleSettings::default()
    };
    assert_eq!(
        parse_scale("2000123012346", &dec1).unwrap().unwrap().read,
        ScaleRead::Weight { qty_milli: 123_400 }
    );
    let price1 = ScaleSettings {
        value_decimals: 1,
        ..price
    };
    assert_eq!(
        parse_scale(&with_check("210012345005"), &price1)
            .unwrap()
            .unwrap()
            .read,
        ScaleRead::Price { amount: 4501 }
    );
}

#[test]
fn lookup_barcode_unit_and_stock() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let p = create(
        &mut db,
        &owner,
        product_input(
            "Nước suối",
            "chai",
            vec![
                sale_unit("chai", 1000, 5_000, true, &["8930000000017"]),
                sale_unit("lốc", 6000, 28_000, false, &[]),
                sale_unit("thùng", 24_000, 110_000, true, &["8930000000024"]),
            ],
        ),
    );
    opening(&mut db, &owner, &p, LotRef::None, 48_000);

    let hit = lookup(&db, &cashier, LookupKey::Code(" 8930000000024 ")).unwrap();
    assert_eq!(hit.product_id, p);
    assert_eq!(hit.name, "Nước suối");
    assert_eq!(hit.base_unit, "chai");
    assert!(!hit.track_lot && !hit.is_weighed);
    assert_eq!(hit.unit.name, "thùng");
    assert_eq!(hit.unit.factor_milli, 24_000);
    assert_eq!(hit.unit.sale_price, 110_000);
    assert!(!hit.unit.is_default_sale);
    let names: Vec<&str> = hit.units.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(names, ["chai", "thùng"]);
    assert_eq!(hit.stock_qty_milli, 48_000);
    assert_eq!(hit.sellable_qty_milli, 48_000);
    assert_eq!(hit.expired_qty_milli, 0);
    assert_eq!(hit.primary_image_id, None);
    assert_eq!(hit.scale, None);

    // Theo id: đơn vị mặc định bán, hoặc đơn vị chọn.
    let by_id = lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &p,
            unit_id: None,
        },
    )
    .unwrap();
    assert_eq!(by_id.unit.name, "chai");
    assert!(by_id.unit.is_default_sale);
    let thung = hit.unit.unit_id.clone();
    let by_unit = lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &p,
            unit_id: Some(&thung),
        },
    )
    .unwrap();
    assert_eq!(by_unit.unit, hit.unit);

    assert_eq!(
        lookup(&db, &cashier, LookupKey::Code("8930000000099")).unwrap_err(),
        CoreError::NotFound
    );
    assert_eq!(
        lookup(
            &db,
            &cashier,
            LookupKey::Product {
                product_id: "khong-co",
                unit_id: None
            }
        )
        .unwrap_err(),
        CoreError::NotFound
    );
    let e = lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &p,
            unit_id: Some("khong-co"),
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("unit_id"));
}

#[test]
fn lookup_rejects_inactive_and_non_sale_unit() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let stopped = create(
        &mut db,
        &owner,
        ProductInput {
            active: false,
            ..product_input(
                "Bánh cũ",
                "gói",
                vec![sale_unit("gói", 1000, 8_000, true, &["8930000000031"])],
            )
        },
    );
    let e = lookup(&db, &cashier, LookupKey::Code("8930000000031")).unwrap_err();
    assert_eq!(field_of(&e), Some("product_id"), "{e:?}");
    let e = lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &stopped,
            unit_id: None,
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("product_id"));

    // Đơn vị chỉ dùng để nhập: mã vạch của nó không bán được.
    let p = create(
        &mut db,
        &owner,
        product_input(
            "Mì gói",
            "gói",
            vec![
                sale_unit("gói", 1000, 4_000, true, &["8930000000048"]),
                sale_unit("thùng", 30_000, 100_000, false, &["8930000000055"]),
            ],
        ),
    );
    let e = lookup(&db, &cashier, LookupKey::Code("8930000000055")).unwrap_err();
    assert_eq!(field_of(&e), Some("unit_id"), "{e:?}");
    let ok = lookup(&db, &cashier, LookupKey::Code("8930000000048")).unwrap();
    assert_eq!(ok.product_id, p);
    assert_eq!(ok.units.len(), 1);
}

#[test]
fn lookup_scale_weight_and_price() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let pork = weighed_pork(&mut db, &owner);

    let hit = lookup(&db, &cashier, LookupKey::Code("2000123012346")).unwrap();
    assert_eq!(hit.product_id, pork);
    assert!(hit.is_weighed);
    assert_eq!(hit.unit.factor_milli, 1000);
    let scale = hit.scale.unwrap();
    assert_eq!(scale.code, "2000123012346");
    assert_eq!(scale.qty_milli, 1234);
    assert_eq!(scale.amount, None);

    // Sai số kiểm tra; mã 13 số không phải mã cân và không có mã vạch.
    let e = lookup(&db, &cashier, LookupKey::Code("2000123012345")).unwrap_err();
    assert_eq!(field_of(&e), Some("code"));
    assert_eq!(
        lookup(&db, &cashier, LookupKey::Code("4006381333931")).unwrap_err(),
        CoreError::NotFound
    );
    // Tem cân khối lượng 0.
    let e = lookup(&db, &cashier, LookupKey::Code(&with_check("200012300000"))).unwrap_err();
    assert_eq!(field_of(&e), Some("code"));

    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            scale: ScaleSettings {
                value_kind: ScaleValueKind::Price,
                value_decimals: 0,
                ..ScaleSettings::default()
            },
            ..SalesSettings::default()
        },
    )
    .unwrap();
    let hit = lookup(&db, &cashier, LookupKey::Code("2100123450008")).unwrap();
    assert_eq!(hit.product_id, pork);
    let scale = hit.scale.unwrap();
    assert_eq!(scale.qty_milli, 375);
    assert_eq!(scale.amount, Some(45_000));
    // Thành tiền nhỏ hơn giá 1 gam vẫn ra ít nhất 1.
    let tiny = lookup(&db, &cashier, LookupKey::Code(&with_check("210012300001"))).unwrap();
    assert_eq!(tiny.scale.unwrap().qty_milli, 1);

    let e = lookup(&db, &cashier, LookupKey::Code(&with_check("210099945000"))).unwrap_err();
    assert_eq!(
        e,
        CoreError::validation("code", "không có hàng cân mã 00999")
    );

    // Hàng cân chưa có giá.
    create(
        &mut db,
        &owner,
        ProductInput {
            is_weighed: true,
            scale_plu: Some("4567".into()),
            ..product_input("Rau", "kg", vec![sale_unit("kg", 1000, 0, true, &[])])
        },
    );
    let e = lookup(&db, &cashier, LookupKey::Code(&with_check("210456701000"))).unwrap_err();
    assert_eq!(e, CoreError::validation("code", "hàng cân chưa có giá"));
}

#[test]
fn real_barcode_wins_over_scale_parse() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    weighed_pork(&mut db, &owner);
    let x = create(
        &mut db,
        &owner,
        product_input(
            "Hàng X",
            "cái",
            vec![sale_unit("cái", 1000, 9_000, true, &["2000123012346"])],
        ),
    );
    let hit = lookup(&db, &cashier, LookupKey::Code("2000123012346")).unwrap();
    assert_eq!(hit.product_id, x);
    assert_eq!(hit.scale, None);
}

#[test]
fn lookup_sellable_excludes_expired_when_blocked() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let p = create(
        &mut db,
        &owner,
        ProductInput {
            track_lot: true,
            ..product_input(
                "Sữa chua",
                "hộp",
                vec![sale_unit("hộp", 1000, 7_000, true, &["8930000000062"])],
            )
        },
    );
    let today = chrono::Local::now().date_naive();
    let day = |n: i64| {
        (today + chrono::Duration::days(n))
            .format("%Y-%m-%d")
            .to_string()
    };
    for (expiry, qty) in [(day(-1), 5_000), (day(10), 3_000)] {
        opening(
            &mut db,
            &owner,
            &p,
            LotRef::ByExpiry {
                lot_no: None,
                expiry_date: expiry,
            },
            qty,
        );
    }
    let hit = lookup(&db, &cashier, LookupKey::Code("8930000000062")).unwrap();
    assert!(hit.track_lot);
    assert_eq!(hit.stock_qty_milli, 8_000);
    assert_eq!(hit.expired_qty_milli, 5_000);
    assert_eq!(hit.sellable_qty_milli, 3_000);

    inventory_settings::update(
        &mut db,
        &owner,
        InventorySettings {
            block_expired_sale: false,
            ..InventorySettings::default()
        },
    )
    .unwrap();
    let hit = lookup(&db, &cashier, LookupKey::Code("8930000000062")).unwrap();
    assert_eq!(hit.expired_qty_milli, 5_000);
    assert_eq!(hit.sellable_qty_milli, 8_000);
}

#[test]
fn lookup_requires_sale_sell() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    create(
        &mut db,
        &owner,
        product_input(
            "Kẹo",
            "gói",
            vec![sale_unit("gói", 1000, 2_000, true, &["8930000000079"])],
        ),
    );
    assert_eq!(
        lookup(&db, &warehouse, LookupKey::Code("8930000000079")).unwrap_err(),
        CoreError::PermissionDenied {
            permission: "sale.sell".into()
        }
    );
}

/// Mục tiêu spec 2.3 / 12: tra hàng bán dưới 50 ms ở server với 20.000 sản phẩm. Chạy bằng
/// `cargo test -p pos-core --release --test sales -- --ignored lookup_under_50ms --nocapture`.
#[test]
#[ignore]
fn lookup_under_50ms_with_20000_products() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let started = Instant::now();
    let report = commit_bytes(&mut db, &owner, &perf_xlsx(20_000)).unwrap();
    assert!(
        report.ok,
        "{:?}",
        &report.errors[..report.errors.len().min(5)]
    );
    assert_eq!(report.counts.products_created, 20_000);
    println!("nhập 20.000 hàng: {:?}", started.elapsed());

    let barcodes: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT barcode FROM product_barcodes WHERE deleted_at IS NULL ORDER BY barcode",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let plus: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT scale_plu FROM products WHERE is_weighed = 1 ORDER BY scale_plu")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert!(barcodes.len() > 20_000 && plus.len() >= 1_000);

    // 500 lần tra: 80% mã vạch thường (rải đều trên cả bảng), 20% mã cân.
    let mut codes: Vec<String> = (0..400)
        .map(|i| barcodes[i * barcodes.len() / 400].clone())
        .collect();
    codes.extend((0..100).map(|i| {
        let plu = &plus[i * plus.len() / 100];
        with_check(&format!("20{plu:0>5}{:05}", 250 + i))
    }));
    let mut times: Vec<Duration> = Vec::with_capacity(codes.len());
    for (i, code) in codes.iter().enumerate() {
        let t = Instant::now();
        let hit = lookup(&db, &cashier, LookupKey::Code(code)).unwrap();
        times.push(t.elapsed());
        assert_eq!(hit.scale.is_some(), i >= 400, "{code}");
    }
    times.sort();
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let max = times[times.len() - 1];
    println!("tra hàng bán 500 lần: p50 {p50:?}, p95 {p95:?}, max {max:?}");
    assert!(p95 < Duration::from_millis(50), "p95 {p95:?}");
}

// ===== Task 6: VietQR =====

/// CRC-16/CCITT-FALSE viết lại theo từng bit, độc lập với `crc16_ccitt`, để kiểm payload.
fn crc_reference(data: &[u8]) -> u16 {
    let mut crc: u32 = 0xFFFF;
    for &byte in data {
        for bit in (0..8).rev() {
            let in_bit = (u32::from(byte) >> bit) & 1;
            let top = (crc >> 15) & 1;
            crc = (crc << 1) & 0xFFFF;
            if top ^ in_bit == 1 {
                crc ^= 0x1021;
            }
        }
    }
    crc as u16
}

fn qr_input<'a>(amount: Option<i64>, content: &'a str) -> VietQrInput<'a> {
    VietQrInput {
        bank_bin: "970436",
        account_no: "0011001234567",
        amount,
        content,
    }
}

#[test]
fn crc16_ccitt_false_check_value() {
    // Giá trị kiểm tra chuẩn của CRC-16/CCITT-FALSE.
    assert_eq!(crc16_ccitt(b"123456789"), 0x29B1);
    assert_eq!(crc_reference(b"123456789"), 0x29B1);
    assert_eq!(crc16_ccitt(b""), 0xFFFF);
    assert_eq!(crc16_ccitt(b"A"), crc_reference(b"A"));
}

#[test]
fn payload_layout_exact() {
    let p = payload(&qr_input(Some(137_000), "HD000123")).unwrap();
    let body = &p[..p.len() - 4];
    let expected = [
        "000201",
        "010212",
        "3857",
        "0010A000000727",
        "0127",
        "0006970436",
        "0113",
        "0011001234567",
        "0208QRIBFTTA",
        "5303704",
        "5406137000",
        "5802VN",
        "6212",
        "0808HD000123",
        "6304",
    ]
    .concat();
    assert_eq!(body, expected);
    let crc = format!("{:04X}", crc_reference(body.as_bytes()));
    assert_eq!(&p[p.len() - 4..], crc);
    assert_eq!(crc16_ccitt(body.as_bytes()), crc_reference(body.as_bytes()));
}

#[test]
fn static_payload_has_no_amount() {
    let p = payload(&qr_input(None, "")).unwrap();
    assert!(p.starts_with("000201010211"), "{p}");
    assert!(!p.contains("5406"));
    // Không có số tiền, không có nội dung: sau 5802VN là thẳng 6304.
    assert!(p.contains("5303704"), "{p}");
    assert!(p.contains("5802VN6304"), "{p}");
    let body = &p[..p.len() - 4];
    assert_eq!(
        &p[p.len() - 4..],
        format!("{:04X}", crc_reference(body.as_bytes()))
    );
}

#[test]
fn content_is_ascii_and_capped() {
    assert_eq!(content_ascii("Hoá đơn HD000123"), "Hoa don HD000123");
    assert_eq!(content_ascii("ĐẶNG  Thị Ánh, #12!"), "DANG Thi Anh 12");
    // Dạng tách dấu (NFD) cũng ra cùng kết quả.
    assert_eq!(
        content_ascii("Ho\u{0061}\u{0301} \u{0111}\u{01A1}n"),
        "Hoa don"
    );
    let long = "A".repeat(40);
    assert_eq!(content_ascii(&long).len(), 25);
    assert_eq!(content_ascii("   "), "");
}

#[test]
fn payload_rejects_bad_fields() {
    let bad_bin = VietQrInput {
        bank_bin: "97043",
        ..qr_input(None, "x")
    };
    assert_eq!(field_of(&payload(&bad_bin).unwrap_err()), Some("bank_bin"));
    let long_acc = "1".repeat(20);
    let bad_acc = VietQrInput {
        account_no: &long_acc,
        ..qr_input(None, "x")
    };
    assert_eq!(
        field_of(&payload(&bad_acc).unwrap_err()),
        Some("account_no")
    );
    let lower = VietQrInput {
        account_no: "abc",
        ..qr_input(None, "x")
    };
    assert_eq!(field_of(&payload(&lower).unwrap_err()), Some("account_no"));
    assert_eq!(
        field_of(&payload(&qr_input(Some(0), "x")).unwrap_err()),
        Some("amount")
    );
}

#[test]
fn qr_svg_renders() {
    let svg = qr_svg(&payload(&qr_input(Some(1_000), "HD000001")).unwrap());
    assert!(svg.starts_with("<svg"), "{}", &svg[..40]);
    assert!(svg.ends_with("</svg>"));
    // Tối thiểu 240 × 240.
    let width: u32 = svg
        .split("width=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .and_then(|s| s.parse().ok())
        .unwrap();
    assert!(width >= 240, "{width}");
}

fn with_vietqr(db: &mut Db, owner: &Actor) {
    settings::update(
        db,
        owner,
        SalesSettings {
            vietqr: Some(vietqr()),
            ..SalesSettings::default()
        },
    )
    .unwrap();
}

#[test]
fn invoice_qr_reserves_code_once() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    with_vietqr(&mut db, &owner);
    let a = pos_core::ids::new_id();
    let b = pos_core::ids::new_id();

    let first = invoice_qr(&mut db, &cashier, &a, 137_000).unwrap();
    assert_eq!(first.code, "HD000001");
    assert_eq!(first.invoice_id, a);
    assert_eq!(first.amount, 137_000);
    assert_eq!(first.bank_bin, "970436");
    assert_eq!(first.account_no, "0123456789");
    assert_eq!(first.account_name, "NGUYEN VAN A");
    assert!(first.payload.contains("0808HD000001"));
    assert!(first.payload.contains("5406137000"));
    assert!(first.svg.contains("<svg"));

    // Gọi lại cùng id (kể cả số tiền khác): cùng mã, không tốn số.
    let again = invoice_qr(&mut db, &cashier, &a, 140_000).unwrap();
    assert_eq!(again.code, "HD000001");
    assert!(again.payload.contains("5406140000"));
    assert_eq!(
        invoice_qr(&mut db, &cashier, &b, 5_000).unwrap().code,
        "HD000002"
    );
    let reserved: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM doc_code_reservations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(reserved, 2);

    // Thủ kho không bán hàng.
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    assert_eq!(
        invoice_qr(&mut db, &warehouse, &a, 1).unwrap_err(),
        CoreError::PermissionDenied {
            permission: "sale.sell".into()
        }
    );
}

#[test]
fn invoice_qr_requires_settings_and_v7() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let id = pos_core::ids::new_id();
    let e = invoice_qr(&mut db, &cashier, &id, 1_000).unwrap_err();
    assert_eq!(field_of(&e), Some("vietqr"));

    with_vietqr(&mut db, &owner);
    for bad in [
        "9b2f4c1e-3a5d-4e7f-8a9b-0c1d2e3f4a5b", // v4
        "khong-phai-uuid",
        "",
    ] {
        let e = invoice_qr(&mut db, &cashier, bad, 1_000).unwrap_err();
        assert_eq!(field_of(&e), Some("invoice_id"), "{bad}");
    }
    let upper = id.to_uppercase();
    let e = invoice_qr(&mut db, &cashier, &upper, 1_000).unwrap_err();
    assert_eq!(field_of(&e), Some("invoice_id"));
    for amount in [0, -1, 1_000_000_000_001] {
        let e = invoice_qr(&mut db, &cashier, &id, amount).unwrap_err();
        assert_eq!(field_of(&e), Some("amount"), "{amount}");
    }
    // Lỗi không giữ mã nào.
    let reserved: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM doc_code_reservations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(reserved, 0);
}

#[test]
fn invoice_qr_uses_code_of_existing_invoice() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    with_vietqr(&mut db, &owner);
    let shift = pos_core::cash::shifts::open(
        &mut db,
        &cashier,
        pos_core::cash::shifts::OpenShift {
            opening_cash: 0,
            note: String::new(),
        },
    )
    .unwrap();
    // Hoá đơn đã thanh toán (checkout có ở Task 7): ghi thẳng một dòng với mã thật.
    let id = pos_core::ids::new_id();
    db.conn()
        .execute(
            "INSERT INTO invoices(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, shift_id, device_id, total) \
             VALUES (?1, 's', 't', 't', 'v', 'd', 'HD000077', ?2, ?3, 50000)",
            rusqlite::params![id, shift.id, ids.device_id],
        )
        .unwrap();
    let qr = invoice_qr(&mut db, &cashier, &id, 50_000).unwrap();
    assert_eq!(qr.code, "HD000077");
    assert!(qr.payload.contains("0808HD000077"));
    let reserved: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM doc_code_reservations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(reserved, 0);
    // Không tốn số HD: lần giữ mã đầu tiên vẫn ra HD000001.
    let other = invoice_qr(&mut db, &cashier, &pos_core::ids::new_id(), 1).unwrap();
    assert_eq!(other.code, "HD000001");
}

// ===== Task 7: thanh toán hoá đơn =====

use pos_core::catalog::customers::{self, NewCustomer};
use pos_core::inventory::ledger::verify_balances;
use pos_core::inventory::stock::{
    ExpiringQuery, LotStatus, StockQuery, expiring, list_stock, product_lots,
};
use pos_core::sales::invoices::{
    self, Checkout, CheckoutLine, DiscountInput, InvoiceQuery, InvoiceStatus,
};
use pos_core::testing::open_shift_for_test;

/// `(product_id, unit_id)` của hàng một đơn vị "chai" (hệ số 1000).
type Item = (String, String);

fn bottle(db: &mut Db, owner: &Actor, name: &str, price: i64, track_lot: bool) -> Item {
    let p = products::create(
        db,
        owner,
        ProductInput {
            track_lot,
            ..product_input(
                name,
                "chai",
                vec![sale_unit("chai", 1000, price, true, &[])],
            )
        },
    )
    .unwrap();
    (p.id, p.units[0].id.clone())
}

/// Nhập tồn đầu kỳ `qty` (phần nghìn) với tổng giá trị `amount`.
fn stock_in(db: &mut Db, owner: &Actor, product_id: &str, lot: LotRef, qty: i64, amount: i64) {
    post_for_test(
        db,
        owner,
        Movement {
            product_id,
            lot,
            qty_delta_milli: qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(amount),
        },
    );
}

fn day(n: i64) -> String {
    (chrono::Local::now().date_naive() + chrono::Duration::days(n))
        .format("%Y-%m-%d")
        .to_string()
}

fn line(item: &Item, qty_milli: i64) -> CheckoutLine {
    CheckoutLine {
        product_id: item.0.clone(),
        unit_id: item.1.clone(),
        qty_milli,
        unit_price: None,
        discount: None,
        scale_code: None,
    }
}

fn sale(lines: Vec<CheckoutLine>, paid_cash: i64) -> Checkout {
    Checkout {
        id: pos_core::ids::new_id(),
        customer_id: None,
        lines,
        discount: None,
        paid_cash,
        paid_transfer: 0,
        note: String::new(),
        expected_total: None,
    }
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn assert_balanced(db: &Db, owner: &Actor) {
    assert_eq!(verify_balances(db, owner).unwrap(), vec![]);
}

fn denied(permission: &str) -> CoreError {
    CoreError::PermissionDenied {
        permission: permission.into(),
    }
}

/// `(qty, value, last_unit_cost)` của `product_cost`.
fn cost_of(db: &Db, product_id: &str) -> (i64, i64, i64) {
    db.conn()
        .query_row(
            "SELECT qty_milli, value, last_unit_cost FROM product_cost WHERE product_id = ?1",
            [product_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

#[test]
fn checkout_simple_cash_with_change() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    let shift = open_shift_for_test(&mut db, &cashier, 0);

    let r = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 2_000)], 50_000)).unwrap();
    assert!(!r.replayed);
    let inv = r.invoice;
    assert_eq!(inv.code, "HD000001");
    assert_eq!(inv.status, InvoiceStatus::Completed);
    assert_eq!((inv.subtotal, inv.discount, inv.total), (30_000, 0, 30_000));
    assert_eq!(
        (inv.paid_cash, inv.change_amount, inv.debt_amount),
        (50_000, 20_000, 0)
    );
    assert_eq!(inv.shift_id, shift);
    assert_eq!(inv.device_id, ids.device_id);
    assert_eq!(
        inv.cashier_id.as_deref(),
        Some(ids.cashier_user_id.as_str())
    );
    assert_eq!(inv.cashier_name.as_deref(), Some("Thu ngân"));
    assert_eq!(inv.active_return_count, 0);
    let l = &inv.lines[0];
    assert_eq!((l.qty_milli, l.base_qty_milli), (2_000, 2_000));
    assert_eq!(
        (l.list_price, l.unit_price, l.line_total, l.net_total),
        (15_000, 15_000, 30_000, 30_000)
    );
    assert_eq!(
        (l.product_name.as_str(), l.unit_name.as_str()),
        ("Nước suối", "chai")
    );
    assert_eq!((l.returned_qty_milli, l.returned_amount), (0, 0));
    // Thu ngân không xem giá vốn.
    assert_eq!(l.cost_value, None);

    assert_eq!(cost_of(&db, &water.0).0, 22_000);
    assert_eq!(cost_of(&db, &water.0).1, 220_000);
    let full = invoices::get(&db, &owner, &inv.id).unwrap();
    assert_eq!(full.lines[0].cost_value, Some(20_000));
    assert_eq!(full.lines[0].lots.len(), 1);
    assert_eq!(full.lines[0].lots[0].lot_id, None);
    assert_eq!(full.lines[0].lots[0].qty_milli_base, 2_000);
    assert_eq!(full.lines[0].lots[0].cost_value, Some(20_000));

    type CashRow = (String, String, i64, String, String, Option<String>);
    let cash: Vec<CashRow> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT kind, method, amount, ref_type, ref_id, shift_id FROM cash_entries \
                 WHERE category = 'sale'",
            )
            .unwrap();
        stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(
        cash,
        vec![(
            "receipt".into(),
            "cash".into(),
            30_000,
            "invoice".into(),
            inv.id.clone(),
            Some(shift.clone())
        )]
    );
    // Sổ kho: một dòng `sale` tham chiếu hoá đơn và dòng.
    let (kind, ref_type, ref_line): (String, String, String) = db
        .conn()
        .query_row(
            "SELECT kind, ref_type, ref_line_id FROM stock_ledger WHERE ref_id = ?1",
            [&inv.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((kind.as_str(), ref_type.as_str()), ("sale", "invoice"));
    assert_eq!(ref_line, l.id);
    // Không có giảm giá / sửa giá thì không ghi audit.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'invoice.discount'"
        ),
        0
    );
    assert_balanced(&db, &owner);
}

#[test]
fn checkout_is_idempotent_by_client_id() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    open_shift_for_test(&mut db, &cashier, 0);

    let first_req = sale(vec![line(&water, 2_000)], 30_000);
    let first = invoices::checkout(&mut db, &cashier, first_req.clone()).unwrap();
    assert!(!first.replayed);
    // Lần hai cùng id nhưng khác dòng và tiền: trả đúng hoá đơn cũ, không ghi gì.
    let mut second_req = first_req.clone();
    second_req.lines = vec![line(&water, 5_000)];
    second_req.paid_cash = 75_000;
    let second = invoices::checkout(&mut db, &cashier, second_req).unwrap();
    assert!(second.replayed);
    assert_eq!(second.invoice, first.invoice);
    assert_eq!(second.invoice.code, "HD000001");
    assert_eq!(second.invoice.lines[0].qty_milli, 2_000);

    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 1);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoice_lines"), 1);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'sale'"),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM cash_entries WHERE category = 'sale'"
        ),
        1
    );
    assert_eq!(cost_of(&db, &water.0).0, 22_000);

    // Replay vẫn trả được khi ca đã chốt (không kiểm tra lại gì).
    let shift = pos_core::cash::shifts::current(&db, &cashier)
        .unwrap()
        .unwrap();
    pos_core::cash::shifts::close(
        &mut db,
        &cashier,
        &shift.id,
        pos_core::cash::shifts::CloseShift {
            counted_cash: 30_000,
            handed_to_store_fund: 0,
            note: String::new(),
        },
    )
    .unwrap();
    let third = invoices::checkout(&mut db, &cashier, first_req).unwrap();
    assert!(third.replayed);
    assert_eq!(third.invoice.code, "HD000001");

    // Replay không tốn số HD.
    open_shift_for_test(&mut db, &cashier, 0);
    let next =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 1_000)], 15_000)).unwrap();
    assert_eq!(next.invoice.code, "HD000002");
    assert_balanced(&db, &owner);
}

#[test]
fn checkout_uses_reserved_code() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    with_vietqr(&mut db, &owner);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    open_shift_for_test(&mut db, &cashier, 0);

    let mut reserved = Checkout {
        paid_transfer: 30_000,
        ..sale(vec![line(&water, 2_000)], 0)
    };
    assert_eq!(
        invoice_qr(&mut db, &cashier, &reserved.id, 30_000)
            .unwrap()
            .code,
        "HD000001"
    );
    let other =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 1_000)], 15_000)).unwrap();
    assert_eq!(other.invoice.code, "HD000002");
    reserved.note = "  chuyển khoản  ".into();
    let r = invoices::checkout(&mut db, &cashier, reserved).unwrap();
    assert_eq!(r.invoice.code, "HD000001");
    assert_eq!(r.invoice.paid_transfer, 30_000);
    assert_eq!(r.invoice.note, "chuyển khoản");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM doc_code_reservations"), 0);
    let transfer: i64 = db
        .conn()
        .query_row(
            "SELECT amount FROM cash_entries WHERE category = 'sale' AND method = 'transfer'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(transfer, 30_000);
    // Hoá đơn tiếp theo không dùng lại mã đã giữ.
    let next =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 1_000)], 15_000)).unwrap();
    assert_eq!(next.invoice.code, "HD000003");
}

#[test]
fn checkout_requires_open_shift_and_v7_id() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);

    let e =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 1_000)], 15_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("shift"), "{e:?}");

    open_shift_for_test(&mut db, &cashier, 0);
    let mut v4 = sale(vec![line(&water, 1_000)], 15_000);
    v4.id = "9b2f4c1e-3a5d-4e7f-8a9b-0c1d2e3f4a5b".into();
    let e = invoices::checkout(&mut db, &cashier, v4).unwrap_err();
    assert_eq!(field_of(&e), Some("id"));
    let e = invoices::checkout(&mut db, &cashier, sale(vec![], 0)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines"));
    let e = invoices::checkout(
        &mut db,
        &cashier,
        sale((0..301).map(|_| line(&water, 1)).collect(), 0),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines"));
    let mut long = sale(vec![line(&water, 1_000)], 15_000);
    long.note = "x".repeat(501);
    let e = invoices::checkout(&mut db, &cashier, long).unwrap_err();
    assert_eq!(field_of(&e), Some("note"));
    let e = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 0)], 0)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));

    // Thủ kho không bán hàng.
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    let e = invoices::checkout(&mut db, &warehouse, sale(vec![line(&water, 1_000)], 15_000))
        .unwrap_err();
    assert_eq!(e, denied("sale.sell"));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 0);
}

/// Hàng theo lô "Sữa tươi" (12.000 đ, bình quân 10.000 đ/chai): lô A hết hạn hôm qua còn 5,
/// lô B hạn +10 ngày còn 3, lô C hạn +40 ngày còn 4. Trả `(hàng, [A, B, C])`.
fn fefo_setup(db: &mut Db, owner: &Actor) -> (Item, [String; 3]) {
    let milk = bottle(db, owner, "Sữa tươi", 12_000, true);
    let mut lots = Vec::new();
    for (n, qty) in [(-1, 5_000), (10, 3_000), (40, 4_000)] {
        let expiry = day(n);
        stock_in(
            db,
            owner,
            &milk.0,
            LotRef::ByExpiry {
                lot_no: None,
                expiry_date: expiry.clone(),
            },
            qty,
            qty * 10,
        );
        lots.push(
            db.conn()
                .query_row(
                    "SELECT id FROM lots WHERE product_id = ?1 AND expiry_date = ?2",
                    [&milk.0, &expiry],
                    |r| r.get::<_, String>(0),
                )
                .unwrap(),
        );
    }
    (milk, [lots[0].clone(), lots[1].clone(), lots[2].clone()])
}

type LotPart = (Option<String>, i64, Option<i64>);

/// `(lot_id, qty_base, cost)` các phần xuất của dòng đầu (đọc bằng chủ, có giá vốn).
fn lots_of(db: &Db, owner: &Actor, invoice_id: &str) -> Vec<LotPart> {
    invoices::get(db, owner, invoice_id).unwrap().lines[0]
        .lots
        .iter()
        .map(|l| (l.lot_id.clone(), l.qty_milli_base, l.cost_value))
        .collect()
}

#[test]
fn fefo_skips_expired_when_blocked() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let (milk, [_a, b, c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);

    let r = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 6_000)], 72_000)).unwrap();
    assert_eq!(
        lots_of(&db, &owner, &r.invoice.id),
        vec![
            (Some(b), 3_000, Some(30_000)),
            (Some(c), 3_000, Some(30_000))
        ]
    );
    let l = &r.invoice.lines[0];
    assert_eq!(l.cost_value, Some(60_000));
    assert_eq!(l.lots[0].expiry_date.as_deref(), Some(day(10).as_str()));
    assert_eq!(l.lots[1].expiry_date.as_deref(), Some(day(40).as_str()));
    // Lô A (hết hạn) giữ nguyên 5.
    let a_qty: i64 = db
        .conn()
        .query_row(
            "SELECT sl.qty_milli FROM stock_lots sl JOIN lots l ON l.id = sl.lot_id \
             WHERE l.expiry_date = ?1",
            [day(-1)],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(a_qty, 5_000);
    assert_balanced(&db, &owner);
}

#[test]
fn beyond_stock_goes_to_unknown_lot_with_permission() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let (milk, [_a, b, c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);
    assert_eq!(cost_of(&db, &milk.0).2, 10_000);

    let r = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 9_000)], 108_000)).unwrap();
    // Phần thiếu (2 chai) tính theo giá nhập gần nhất 10.000 đ/chai.
    assert_eq!(
        lots_of(&db, &owner, &r.invoice.id),
        vec![
            (Some(b), 3_000, Some(30_000)),
            (Some(c), 4_000, Some(40_000)),
            (None, 2_000, Some(20_000)),
        ]
    );
    let unknown: i64 = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM stock_lots WHERE product_id = ?1 AND lot_id IS NULL",
            [&milk.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unknown, -2_000);
    assert_eq!(cost_of(&db, &milk.0), (3_000, 30_000, 10_000));

    // Bán tiếp 1 chai: chỉ còn lô hết hạn (bị chặn) → dồn vào "lô không rõ".
    let r = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 1_000)], 12_000)).unwrap();
    assert_eq!(
        lots_of(&db, &owner, &r.invoice.id),
        vec![(None, 1_000, Some(10_000))]
    );
    assert_balanced(&db, &owner);

    // Hàng không theo lô bán vượt tồn: một phần duy nhất, tồn âm.
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 1_000, 8_000);
    let r = invoices::checkout(&mut db, &owner, sale(vec![line(&water, 3_000)], 45_000)).unwrap();
    assert_eq!(
        lots_of(&db, &owner, &r.invoice.id),
        vec![(None, 3_000, Some(24_000))]
    );
    assert_eq!(cost_of(&db, &water.0), (-2_000, -16_000, 8_000));
    assert_balanced(&db, &owner);

    // Tắt cài đặt bán vượt tồn: chủ cũng bị chặn.
    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            allow_sell_beyond_stock: false,
            ..SalesSettings::default()
        },
    )
    .unwrap();
    let e =
        invoices::checkout(&mut db, &owner, sale(vec![line(&water, 1_000)], 15_000)).unwrap_err();
    assert_eq!(
        e,
        CoreError::StockInsufficient {
            product_id: water.0.clone(),
            product_name: "Nước suối".into(),
            available_milli: 0,
            requested_milli: 1_000,
        }
    );
}

#[test]
fn unknown_lot_negative_row_in_lot_list_and_expiring() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let (milk, [a, _b, _c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);
    invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 9_000)], 108_000)).unwrap();

    // Lô B, C về 0 thì ẩn; lô A (hết hạn) trước, phần "không rõ lô" âm đứng cuối, không có hạn.
    let lots = product_lots(&db, &owner, &milk.0).unwrap();
    assert_eq!(lots.len(), 2, "{lots:?}");
    assert_eq!(lots[0].lot_id.as_deref(), Some(a.as_str()));
    assert_eq!(lots[0].qty_milli, 5_000);
    assert_eq!(lots[0].status, LotStatus::Expired);
    assert_eq!(lots[1].lot_id, None);
    assert_eq!(lots[1].lot_no, None);
    assert_eq!(lots[1].expiry_date, None);
    assert_eq!(lots[1].qty_milli, -2_000);
    assert_eq!(lots[1].status, LotStatus::Ok);
    assert_eq!(lots[1].days_left, None);

    // Danh sách sắp / đã hết hạn chỉ có lô thật còn tồn dương.
    let exp = expiring(
        &db,
        &owner,
        ExpiringQuery {
            include_expired: true,
            within_days: Some(3650),
        },
    )
    .unwrap();
    let mine: Vec<_> = exp.iter().filter(|e| e.product_id == milk.0).collect();
    assert_eq!(mine.len(), 1, "{exp:?}");
    assert_eq!(mine[0].lot_id, a);
    assert_eq!(mine[0].qty_milli, 5_000);

    // Tồn tổng = 5 − 2; tồn bán được trừ lô hết hạn nên âm (đang thiếu 2 chai không rõ lô).
    let stock = list_stock(&db, &owner, StockQuery::default()).unwrap();
    let row = stock.items.iter().find(|r| r.product_id == milk.0).unwrap();
    assert_eq!(row.qty_milli, 3_000);
    let hit = lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &milk.0,
            unit_id: None,
        },
    )
    .unwrap();
    assert_eq!(hit.stock_qty_milli, 3_000);
    assert_eq!(hit.expired_qty_milli, 5_000);
    assert_eq!(hit.sellable_qty_milli, -2_000);
    assert_balanced(&db, &owner);
}

#[test]
fn stock_insufficient_and_lot_expired_errors() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let (milk, [a, _b, _c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &cashier, 0);
    let snapshot = |db: &Db| {
        (
            count(db, "SELECT COUNT(*) FROM invoices"),
            count(db, "SELECT COUNT(*) FROM stock_ledger"),
            count(db, "SELECT COUNT(*) FROM cash_entries"),
            count(db, "SELECT COUNT(*) FROM doc_sequences WHERE prefix = 'HD'"),
            count(db, "SELECT COALESCE(SUM(qty_milli), 0) FROM stock_lots"),
        )
    };
    let before = snapshot(&db);

    // Thu ngân không có `sale.sell_out_of_stock`: lô A hết hạn không tính.
    let e =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&milk, 9_000)], 108_000)).unwrap_err();
    assert_eq!(
        e,
        CoreError::StockInsufficient {
            product_id: milk.0.clone(),
            product_name: "Sữa tươi".into(),
            available_milli: 7_000,
            requested_milli: 9_000,
        }
    );
    assert_eq!(snapshot(&db), before);

    // Hai dòng cùng hàng: dòng sau thấy tồn đã bị dòng trước trừ.
    let e = invoices::checkout(
        &mut db,
        &cashier,
        sale(vec![line(&milk, 5_000), line(&milk, 3_000)], 96_000),
    )
    .unwrap_err();
    assert_eq!(
        e,
        CoreError::StockInsufficient {
            product_id: milk.0.clone(),
            product_name: "Sữa tươi".into(),
            available_milli: 2_000,
            requested_milli: 3_000,
        }
    );
    assert_eq!(snapshot(&db), before);

    // Bán hết B + C, chỉ còn lô A hết hạn.
    invoices::checkout(&mut db, &cashier, sale(vec![line(&milk, 7_000)], 84_000)).unwrap();
    let e =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&milk, 1_000)], 12_000)).unwrap_err();
    assert_eq!(
        e,
        CoreError::LotExpired {
            product_id: milk.0.clone(),
            product_name: "Sữa tươi".into(),
        }
    );

    // Tắt chặn bán hàng hết hạn: bán được từ lô A.
    inventory_settings::update(
        &mut db,
        &owner,
        InventorySettings {
            block_expired_sale: false,
            ..InventorySettings::default()
        },
    )
    .unwrap();
    let r = invoices::checkout(&mut db, &cashier, sale(vec![line(&milk, 1_000)], 12_000)).unwrap();
    assert_eq!(
        lots_of(&db, &owner, &r.invoice.id),
        vec![(Some(a), 1_000, Some(10_000))]
    );
    assert_balanced(&db, &owner);
}

#[test]
fn discount_caps_for_cashier() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let wine = bottle(&mut db, &owner, "Rượu vang", 100_000, false);
    stock_in(&mut db, &owner, &wine.0, LotRef::None, 20_000, 1_200_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let with = |line_d: Option<DiscountInput>, header: Option<DiscountInput>| Checkout {
        discount: header,
        ..sale(
            vec![CheckoutLine {
                discount: line_d,
                ..line(&wine, 1_000)
            }],
            100_000,
        )
    };

    let ok = invoices::checkout(
        &mut db,
        &cashier,
        with(Some(DiscountInput::Percent(10)), None),
    )
    .unwrap()
    .invoice;
    assert_eq!(
        (ok.lines[0].discount, ok.lines[0].line_total),
        (10_000, 90_000)
    );
    assert_eq!((ok.total, ok.change_amount), (90_000, 10_000));
    let ok = invoices::checkout(
        &mut db,
        &cashier,
        with(None, Some(DiscountInput::Amount(10_000))),
    )
    .unwrap()
    .invoice;
    assert_eq!((ok.discount, ok.total), (10_000, 90_000));
    // Giảm giá ghi audit kèm mức trần của người bán.
    let after: String = db
        .conn()
        .query_row(
            "SELECT after_json FROM audit_log WHERE action = 'invoice.discount' \
             AND entity_id = ?1",
            [&ok.id],
            |r| r.get(0),
        )
        .unwrap();
    let after: serde_json::Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after["cap"], 10);
    assert_eq!(after["header"], 10_000);

    let cases = [
        (Some(DiscountInput::Percent(11)), None),
        (
            Some(DiscountInput::Percent(10)),
            Some(DiscountInput::Amount(1_000)),
        ),
        (None, Some(DiscountInput::Amount(10_001))),
        (Some(DiscountInput::Amount(10_001)), None),
        (None, Some(DiscountInput::Percent(11))),
    ];
    let invoices_before = count(&db, "SELECT COUNT(*) FROM invoices");
    for (l, h) in cases {
        let e = invoices::checkout(&mut db, &cashier, with(l, h)).unwrap_err();
        assert_eq!(e, denied("sale.discount"), "{l:?} {h:?}");
    }
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), invoices_before);

    // Vai trò có bán hàng nhưng không có `sale.discount`: giảm 1 đồng cũng bị chặn.
    let mut no_discount = cashier.clone();
    no_discount
        .permissions
        .remove(&pos_core::auth::Permission::SaleDiscount);
    no_discount.discount_max_pct = Some(0);
    let e = invoices::checkout(
        &mut db,
        &no_discount,
        with(Some(DiscountInput::Amount(1)), None),
    )
    .unwrap_err();
    assert_eq!(e, denied("sale.discount"));
    // Không giảm thì vẫn bán được.
    invoices::checkout(&mut db, &no_discount, with(None, None)).unwrap();

    // Chủ (100%) giảm hết được; giảm vượt thành tiền là lỗi field.
    let free = invoices::checkout(
        &mut db,
        &owner,
        with(Some(DiscountInput::Percent(100)), None),
    )
    .unwrap()
    .invoice;
    assert_eq!(free.total, 0);
    let e = invoices::checkout(
        &mut db,
        &owner,
        with(Some(DiscountInput::Amount(100_001)), None),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].discount"));
    let e = invoices::checkout(
        &mut db,
        &owner,
        with(Some(DiscountInput::Percent(101)), None),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].discount"));
    let e = invoices::checkout(
        &mut db,
        &owner,
        with(None, Some(DiscountInput::Amount(100_001))),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("discount"));
    assert_balanced(&db, &owner);
}

#[test]
fn price_override_needs_edit_price_and_is_audited() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let cheaper = || {
        sale(
            vec![CheckoutLine {
                unit_price: Some(14_000),
                ..line(&water, 2_000)
            }],
            28_000,
        )
    };

    let e = invoices::checkout(&mut db, &cashier, cheaper()).unwrap_err();
    assert_eq!(e, denied("product.edit_price"));
    // Gửi đúng giá bán thì không cần quyền.
    let same = sale(
        vec![CheckoutLine {
            unit_price: Some(15_000),
            ..line(&water, 1_000)
        }],
        15_000,
    );
    invoices::checkout(&mut db, &cashier, same).unwrap();

    let inv = invoices::checkout(&mut db, &owner, cheaper())
        .unwrap()
        .invoice;
    let l = &inv.lines[0];
    assert_eq!(
        (l.list_price, l.unit_price, l.line_total),
        (15_000, 14_000, 28_000)
    );
    let after: String = db
        .conn()
        .query_row(
            "SELECT after_json FROM audit_log WHERE action = 'invoice.discount' \
             AND entity_id = ?1",
            [&inv.id],
            |r| r.get(0),
        )
        .unwrap();
    let after: serde_json::Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after["code"], inv.code.as_str());
    assert_eq!(after["cap"], 100);
    assert_eq!(after["header"], 0);
    assert_eq!(after["lines"][0]["sku"], l.sku.as_str());
    assert_eq!(after["lines"][0]["list_price"], 15_000);
    assert_eq!(after["lines"][0]["unit_price"], 14_000);
    assert_eq!(after["lines"][0]["discount"], 0);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'invoice.discount'"
        ),
        1
    );
}

#[test]
fn mixed_payment_and_customer_debt() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let wine = bottle(&mut db, &owner, "Rượu vang", 100_000, false);
    stock_in(&mut db, &owner, &wine.0, LotRef::None, 20_000, 1_200_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let lan = customers::create(
        &mut db,
        &owner,
        NewCustomer {
            name: "Chị Lan".into(),
            phone: Some("0901 234 567".into()),
            ..NewCustomer::default()
        },
    )
    .unwrap();
    let req = |customer: Option<&str>, cash: i64, transfer: i64| Checkout {
        customer_id: customer.map(str::to_string),
        paid_transfer: transfer,
        ..sale(vec![line(&wine, 3_000)], cash)
    };

    let e = invoices::checkout(&mut db, &cashier, req(None, 50_000, 100_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("customer_id"));
    let e = invoices::checkout(&mut db, &cashier, req(Some(&lan.id), 50_000, 100_000)).unwrap_err();
    assert_eq!(e, denied("sale.customer_debt"));
    let e = invoices::checkout(&mut db, &owner, req(Some("khong-co"), 300_000, 0)).unwrap_err();
    assert_eq!(field_of(&e), Some("customer_id"));
    let e = invoices::checkout(&mut db, &owner, req(Some(&lan.id), 0, 300_001)).unwrap_err();
    assert_eq!(field_of(&e), Some("paid_transfer"));
    let e = invoices::checkout(&mut db, &owner, req(None, -1, 0)).unwrap_err();
    assert_eq!(field_of(&e), Some("paid_cash"));

    let inv = invoices::checkout(&mut db, &owner, req(Some(&lan.id), 50_000, 100_000))
        .unwrap()
        .invoice;
    assert_eq!(inv.total, 300_000);
    assert_eq!(
        (
            inv.paid_cash,
            inv.paid_transfer,
            inv.change_amount,
            inv.debt_amount
        ),
        (50_000, 100_000, 0, 150_000)
    );
    assert_eq!(inv.customer_id.as_deref(), Some(lan.id.as_str()));
    assert_eq!(inv.customer_name.as_deref(), Some("Chị Lan"));
    assert_eq!(inv.customer_phone.as_deref(), Some(lan.phone.as_str()));
    assert_eq!(
        customers::get(&db, &owner, &lan.id).unwrap().debt_balance,
        150_000
    );
    let cash: Vec<(String, i64, String, String)> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT method, amount, partner_type, partner_id FROM cash_entries \
                 WHERE category = 'sale' AND ref_id = ?1 ORDER BY method",
            )
            .unwrap();
        stmt.query_map([&inv.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(
        cash,
        vec![
            ("cash".into(), 50_000, "customer".into(), lan.id.clone()),
            (
                "transfer".into(),
                100_000,
                "customer".into(),
                lan.id.clone()
            ),
        ]
    );
    let (delta, kind, ref_type, ref_id): (i64, String, String, String) = db
        .conn()
        .query_row(
            "SELECT delta, kind, ref_type, ref_id FROM customer_debt_ledger \
             WHERE customer_id = ?1",
            [&lan.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (delta, kind.as_str(), ref_type.as_str()),
        (150_000, "sale", "invoice")
    );
    assert_eq!(ref_id, inv.id);

    // CK + TM thừa: tiền thối lấy từ tiền mặt, phiếu thu TM ghi số thực nhận.
    let paid = invoices::checkout(&mut db, &cashier, req(None, 250_000, 100_000))
        .unwrap()
        .invoice;
    assert_eq!((paid.change_amount, paid.debt_amount), (50_000, 0));
    let cash_in: i64 = db
        .conn()
        .query_row(
            "SELECT amount FROM cash_entries WHERE ref_id = ?1 AND method = 'cash'",
            [&paid.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cash_in, 200_000);

    // Tìm theo đầu số điện thoại và theo mã (không phân biệt hoa thường).
    let page = invoices::list(
        &db,
        &cashier,
        InvoiceQuery {
            q: Some("0901".into()),
            ..InvoiceQuery::default()
        },
    )
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, inv.id);
    assert_eq!(page.items[0].customer_name.as_deref(), Some("Chị Lan"));
    assert_eq!(page.items[0].debt_amount, 150_000);
    let page = invoices::list(
        &db,
        &cashier,
        InvoiceQuery {
            q: Some(paid.code.to_lowercase()),
            ..InvoiceQuery::default()
        },
    )
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, paid.id);
    let page = invoices::list(
        &db,
        &cashier,
        InvoiceQuery {
            customer_id: Some(lan.id.clone()),
            status: Some(InvoiceStatus::Completed),
            ..InvoiceQuery::default()
        },
    )
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_balanced(&db, &owner);
}

#[test]
fn header_discount_allocated_to_net_totals() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let a = bottle(&mut db, &owner, "Hàng A", 100_000, false);
    let b = bottle(&mut db, &owner, "Hàng B", 200_000, false);
    for item in [&a, &b] {
        stock_in(&mut db, &owner, &item.0, LotRef::None, 10_000, 500_000);
    }
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            discount: Some(DiscountInput::Amount(30_000)),
            ..sale(vec![line(&a, 1_000), line(&b, 1_000)], 270_000)
        },
    )
    .unwrap()
    .invoice;
    let got: Vec<(i64, i64, i64)> = inv
        .lines
        .iter()
        .map(|l| (l.line_total, l.alloc_discount, l.net_total))
        .collect();
    assert_eq!(
        got,
        vec![(100_000, 10_000, 90_000), (200_000, 20_000, 180_000)]
    );
    assert_eq!(
        (inv.subtotal, inv.discount, inv.total),
        (300_000, 30_000, 270_000)
    );
    assert_eq!(inv.discount_pct, None);

    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            discount: Some(DiscountInput::Percent(5)),
            ..sale(vec![line(&a, 1_000), line(&b, 1_000)], 285_000)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(
        (inv.discount, inv.discount_pct, inv.total),
        (15_000, Some(5), 285_000)
    );
    let net: i64 = inv.lines.iter().map(|l| l.net_total).sum();
    assert_eq!(net, inv.total);
}

#[test]
fn scale_lines_use_label_values() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            scale: ScaleSettings {
                value_kind: ScaleValueKind::Price,
                value_decimals: 0,
                ..ScaleSettings::default()
            },
            ..SalesSettings::default()
        },
    )
    .unwrap();
    let pork = weighed_pork(&mut db, &owner);
    let kg: String = db
        .conn()
        .query_row(
            "SELECT id FROM product_units WHERE product_id = ?1",
            [&pork],
            |r| r.get(0),
        )
        .unwrap();
    stock_in(&mut db, &owner, &pork, LotRef::None, 10_000, 800_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let item = (pork.clone(), kg);
    let scaled = |qty: i64| CheckoutLine {
        scale_code: Some("2100123450008".into()),
        ..line(&item, qty)
    };

    let inv = invoices::checkout(&mut db, &cashier, sale(vec![scaled(375)], 45_000))
        .unwrap()
        .invoice;
    let l = &inv.lines[0];
    assert_eq!((l.qty_milli, l.line_total), (375, 45_000));
    assert_eq!(l.scale_code.as_deref(), Some("2100123450008"));
    assert_eq!(inv.total, 45_000);

    let e = invoices::checkout(&mut db, &cashier, sale(vec![scaled(400)], 48_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));
    // Tem ghi giá không sửa đơn giá; mã cân của hàng khác / sai số kiểm tra bị từ chối.
    let e = invoices::checkout(
        &mut db,
        &owner,
        sale(
            vec![CheckoutLine {
                unit_price: Some(100_000),
                ..scaled(375)
            }],
            45_000,
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].unit_price"));
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    let e = invoices::checkout(
        &mut db,
        &cashier,
        sale(
            vec![CheckoutLine {
                scale_code: Some("2100123450008".into()),
                ..line(&water, 375)
            }],
            45_000,
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].scale_code"));
    let e = invoices::checkout(
        &mut db,
        &cashier,
        sale(
            vec![CheckoutLine {
                scale_code: Some("2100123450009".into()),
                ..line(&item, 375)
            }],
            45_000,
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].scale_code"));
    assert_balanced(&db, &owner);
}

#[test]
fn inactive_or_non_sale_unit_rejected_at_checkout() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    let soda = bottle(&mut db, &owner, "Nước ngọt", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    open_shift_for_test(&mut db, &cashier, 0);
    // Đã vào giỏ rồi mới bị ngừng kinh doanh / bỏ cờ bán.
    db.conn()
        .execute("UPDATE products SET active = 0 WHERE id = ?1", [&water.0])
        .unwrap();
    db.conn()
        .execute(
            "UPDATE product_units SET for_sale = 0 WHERE id = ?1",
            [&soda.1],
        )
        .unwrap();
    let e =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 1_000)], 15_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].product_id"));
    let e =
        invoices::checkout(&mut db, &cashier, sale(vec![line(&soda, 1_000)], 10_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].unit_id"));
    // Đơn vị của hàng khác; hàng không tồn tại.
    db.conn()
        .execute("UPDATE products SET active = 1 WHERE id = ?1", [&water.0])
        .unwrap();
    let mixed = CheckoutLine {
        unit_id: soda.1.clone(),
        ..line(&water, 1_000)
    };
    let e = invoices::checkout(
        &mut db,
        &cashier,
        sale(vec![line(&water, 1_000), mixed], 30_000),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[1].unit_id"));
    let ghost = CheckoutLine {
        product_id: "khong-co".into(),
        ..line(&water, 1_000)
    };
    let e = invoices::checkout(&mut db, &cashier, sale(vec![ghost], 15_000)).unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].product_id"));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 0);
}

#[test]
fn cost_hidden_without_view_cost() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let (milk, _) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &cashier, 0);
    let r = invoices::checkout(&mut db, &cashier, sale(vec![line(&milk, 4_000)], 48_000)).unwrap();
    let got = invoices::get(&db, &cashier, &r.invoice.id).unwrap();
    for inv in [&r.invoice, &got] {
        let l = &inv.lines[0];
        assert_eq!(l.cost_value, None);
        assert_eq!(l.lots.len(), 2);
        assert!(l.lots.iter().all(|x| x.cost_value.is_none()));
        assert!(l.lots.iter().all(|x| x.lot_id.is_some()));
    }
    let full = invoices::get(&db, &owner, &r.invoice.id).unwrap();
    assert_eq!(full.lines[0].cost_value, Some(40_000));
    assert!(full.lines[0].lots.iter().all(|x| x.cost_value.is_some()));
    // Thủ kho (không bán, không trả hàng) không xem hoá đơn.
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    assert_eq!(
        invoices::get(&db, &warehouse, &r.invoice.id).unwrap_err(),
        denied("sale.sell")
    );
    assert_eq!(
        invoices::get(&db, &cashier, "khong-co").unwrap_err(),
        CoreError::NotFound
    );
}

#[test]
fn receipt_has_store_lines_and_optional_qr() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 15_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 24_000, 240_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let qr_settings = |show: bool| SalesSettings {
        vietqr: Some(vietqr()),
        receipt: ReceiptSettings {
            footer: "Cảm ơn quý khách!".into(),
            show_barcode: true,
            show_transfer_qr: show,
            show_logo: true,
        },
        ..SalesSettings::default()
    };
    settings::update(&mut db, &owner, qr_settings(true)).unwrap();
    let inv = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            discount: Some(DiscountInput::Amount(1_000)),
            ..sale(
                vec![CheckoutLine {
                    discount: Some(DiscountInput::Amount(500)),
                    ..line(&water, 2_000)
                }],
                30_000,
            )
        },
    )
    .unwrap()
    .invoice;

    let r = invoices::receipt(&db, &cashier, &inv.id).unwrap();
    assert_eq!(r.store_name, "Tạp hoá Test");
    assert_eq!(r.code, "HD000001");
    assert_eq!(r.cashier_name, "Thu ngân");
    assert_eq!(r.customer_name, None);
    assert_eq!(r.lines.len(), 1);
    assert_eq!(r.lines[0].name, "Nước suối");
    assert_eq!(r.lines[0].unit_name, "chai");
    assert_eq!(
        (
            r.lines[0].qty_milli,
            r.lines[0].unit_price,
            r.lines[0].discount,
            r.lines[0].line_total
        ),
        (2_000, 15_000, 500, 29_500)
    );
    assert_eq!(
        (
            r.subtotal,
            r.discount,
            r.total,
            r.paid_cash,
            r.change_amount
        ),
        (29_500, 1_000, 28_500, 30_000, 1_500)
    );
    assert_eq!(r.footer, "Cảm ơn quý khách!");
    assert!(r.show_barcode);
    assert!(!r.cancelled);
    let qr = r.transfer_qr.unwrap();
    assert!(qr.contains("0808HD000001"), "{qr}");
    assert!(qr.contains("540528500"), "{qr}");

    settings::update(&mut db, &owner, qr_settings(false)).unwrap();
    assert_eq!(
        invoices::receipt(&db, &cashier, &inv.id)
            .unwrap()
            .transfer_qr,
        None
    );
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    assert_eq!(
        invoices::receipt(&db, &warehouse, &inv.id).unwrap_err(),
        denied("sale.sell")
    );
}

/// Sinh số giả ngẫu nhiên cố định (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> i64 {
        (self.next() % n) as i64
    }
}

#[test]
fn invariants_after_200_random_sales() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    open_shift_for_test(&mut db, &owner, 0);
    let mut items: Vec<(Item, bool)> = Vec::new();
    for (i, price) in [7_000, 12_500, 33_000].into_iter().enumerate() {
        let item = bottle(&mut db, &owner, &format!("Hàng {i}"), price, false);
        stock_in(&mut db, &owner, &item.0, LotRef::None, 30_000, price * 21);
        items.push((item, false));
    }
    for (i, price) in [18_000, 9_900].into_iter().enumerate() {
        let item = bottle(&mut db, &owner, &format!("Hàng lô {i}"), price, true);
        for (n, qty) in [(-3, 4_000), (5, 6_000), (60, 8_000)] {
            stock_in(
                &mut db,
                &owner,
                &item.0,
                LotRef::ByExpiry {
                    lot_no: Some(format!("L{n}")),
                    expiry_date: day(n),
                },
                qty,
                qty * price / 1_700,
            );
        }
        items.push((item, true));
    }

    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut ok = 0;
    let mut failed = 0;
    for round in 0..200 {
        // Thỉnh thoảng nhập thêm hàng (giá khác) để giá vốn bình quân đổi.
        if round % 25 == 24 {
            for (item, lot) in &items {
                let qty = 1_000 * (1 + rng.below(10));
                let lot = if *lot {
                    LotRef::ByExpiry {
                        lot_no: None,
                        expiry_date: day(30 + rng.below(60)),
                    }
                } else {
                    LotRef::None
                };
                stock_in(
                    &mut db,
                    &owner,
                    &item.0,
                    lot,
                    qty,
                    qty * (5 + rng.below(20)),
                );
            }
        }
        let n_lines = 1 + rng.below(3) as usize;
        let lines: Vec<CheckoutLine> = (0..n_lines)
            .map(|_| {
                let (item, _) = &items[rng.below(items.len() as u64) as usize];
                let discount = match rng.below(5) {
                    0 => Some(DiscountInput::Percent(rng.below(16) as u8)),
                    1 => Some(DiscountInput::Amount(rng.below(3_000))),
                    _ => None,
                };
                CheckoutLine {
                    discount,
                    ..line(item, 1_000 * (1 + rng.below(6)))
                }
            })
            .collect();
        let header = match rng.below(6) {
            0 => Some(DiscountInput::Amount(rng.below(2_000))),
            1 => Some(DiscountInput::Percent(rng.below(8) as u8)),
            _ => None,
        };
        let actor = if rng.below(4) == 0 { &cashier } else { &owner };
        let c = Checkout {
            discount: header,
            paid_transfer: if rng.below(3) == 0 { 1_000 } else { 0 },
            ..sale(lines, 1_000_000)
        };
        match invoices::checkout(&mut db, actor, c) {
            Ok(r) => {
                ok += 1;
                let inv = r.invoice;
                let net: i64 = inv.lines.iter().map(|l| l.net_total).sum();
                assert_eq!(net, inv.total);
                assert_eq!(inv.subtotal - inv.discount, inv.total);
            }
            Err(
                CoreError::StockInsufficient { .. }
                | CoreError::LotExpired { .. }
                | CoreError::PermissionDenied { .. }
                | CoreError::ValidationFailed { .. },
            ) => failed += 1,
            Err(e) => panic!("lỗi lạ: {e:?}"),
        }
    }
    assert!(ok >= 120, "ok {ok}, failed {failed}");
    assert!(failed > 0);
    assert_balanced(&db, &owner);

    // Σ nhập + Σ điều chỉnh == Σ giá vốn đã bán + giá trị tồn.
    let inbound = count(
        &db,
        "SELECT COALESCE(SUM(value_delta), 0) FROM stock_ledger \
         WHERE kind IN ('opening', 'cost_adjust')",
    );
    let sold = count(
        &db,
        "SELECT COALESCE(SUM(cost_value), 0) FROM invoice_line_lots",
    );
    let value = count(&db, "SELECT COALESCE(SUM(value), 0) FROM product_cost");
    assert_eq!(inbound, sold + value);
    // Giá vốn dòng == tổng giá vốn lô == −Σ value_delta của dòng sổ `sale`.
    assert_eq!(
        count(
            &db,
            "SELECT COALESCE(SUM(cost_value), 0) FROM invoice_lines"
        ),
        sold
    );
    assert_eq!(
        count(
            &db,
            "SELECT -COALESCE(SUM(value_delta), 0) FROM stock_ledger WHERE kind = 'sale'"
        ),
        sold
    );
    // Mỗi phần lô trỏ đúng dòng sổ của nó.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM invoice_line_lots ll JOIN stock_ledger s ON s.id = ll.ledger_id \
             WHERE s.qty_delta_milli = -ll.qty_milli_base AND -s.value_delta = ll.cost_value \
             AND COALESCE(s.lot_id, '') = COALESCE(ll.lot_id, '')"
        ),
        count(&db, "SELECT COUNT(*) FROM invoice_line_lots")
    );
    // Tiền: Σ phiếu thu bán hàng == Σ (tổng − nợ).
    assert_eq!(
        count(
            &db,
            "SELECT COALESCE(SUM(amount), 0) FROM cash_entries WHERE category = 'sale'"
        ),
        count(
            &db,
            "SELECT COALESCE(SUM(total - debt_amount), 0) FROM invoices"
        )
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), i64::from(ok));
}

// ===== Task 8: trả hàng bán, huỷ phiếu trả, huỷ hoá đơn =====

use pos_core::cash::shifts::{self, CloseShift};
use pos_core::sales::returns::{
    self, NewSaleReturn, NewSaleReturnLine, ReturnStatus, SaleRefundMethod, SaleReturnQuery,
};

fn ret(
    invoice: &invoices::Invoice,
    lines: &[(usize, i64)],
    method: SaleRefundMethod,
) -> NewSaleReturn {
    NewSaleReturn {
        id: pos_core::ids::new_id(),
        invoice_id: invoice.id.clone(),
        lines: lines
            .iter()
            .map(|(i, q)| NewSaleReturnLine {
                invoice_line_id: invoice.lines[*i].id.clone(),
                qty_milli: *q,
            })
            .collect(),
        refund_method: method,
        note: String::new(),
    }
}

fn new_customer(db: &mut Db, owner: &Actor, name: &str) -> String {
    customers::create(
        db,
        owner,
        NewCustomer {
            name: name.into(),
            ..NewCustomer::default()
        },
    )
    .unwrap()
    .id
}

/// `(lot_id hoặc "", qty)` của mọi dòng `stock_lots` của hàng, sắp theo lô.
fn lot_qtys(db: &Db, product_id: &str) -> Vec<(String, i64)> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT COALESCE(lot_id, ''), qty_milli FROM stock_lots WHERE product_id = ?1 \
             ORDER BY 1",
        )
        .unwrap();
    stmt.query_map([product_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn lot_qty(db: &Db, lot_id: &str) -> i64 {
    db.conn()
        .query_row(
            "SELECT qty_milli FROM stock_lots WHERE lot_id = ?1",
            [lot_id],
            |r| r.get(0),
        )
        .unwrap()
}

/// Σ phiếu thu − Σ phiếu chi.
fn cash_net(db: &Db) -> i64 {
    count(
        db,
        "SELECT COALESCE(SUM(CASE kind WHEN 'receipt' THEN amount ELSE -amount END), 0) \
         FROM cash_entries",
    )
}

fn debt_of(db: &Db, customer_id: &str) -> i64 {
    db.conn()
        .query_row(
            "SELECT debt_balance FROM customers WHERE id = ?1",
            [customer_id],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn return_reenters_original_lots_at_original_cost() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let (milk, [_a, b, c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 6_000)], 72_000))
        .unwrap()
        .invoice;
    let last_cost = cost_of(&db, &milk.0).2;

    let (r, replayed) = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 4_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    assert!(!replayed);
    assert_eq!(r.code, "TH000001");
    assert_eq!(r.status, ReturnStatus::Completed);
    assert_eq!(r.invoice_code, inv.code);
    assert_eq!(r.total, 48_000);
    assert_eq!(r.refund_cash, 48_000);
    assert_eq!(r.lines[0].qty_milli, 4_000);
    assert_eq!(r.lines[0].base_qty_milli, 4_000);
    assert_eq!(r.lines[0].amount, 48_000);
    assert_eq!(r.lines[0].cost_value, Some(40_000));
    assert_eq!(r.lines[0].product_name, "Sữa tươi");
    // Về đúng lô đã xuất, theo thứ tự đã trừ: B đủ 3 (30.000), C 1 (10.000).
    let rows: Vec<(String, i64, i64)> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT lot_id, qty_delta_milli, value_delta FROM stock_ledger \
                 WHERE kind = 'sale_return' ORDER BY rowid",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        rows,
        vec![(b.clone(), 3_000, 30_000), (c.clone(), 1_000, 10_000)]
    );
    assert_eq!(lot_qty(&db, &b), 3_000);
    assert_eq!(lot_qty(&db, &c), 2_000);
    assert_eq!(cost_of(&db, &milk.0).2, last_cost);
    // Thu ngân xem phiếu: không có giá vốn.
    let seen = returns::get(&db, &cashier, &r.id).unwrap();
    assert_eq!(seen.lines[0].cost_value, None);
    let got = invoices::get(&db, &owner, &inv.id).unwrap();
    assert_eq!(got.lines[0].returned_qty_milli, 4_000);
    assert_eq!(got.lines[0].returned_amount, 48_000);
    assert_eq!(got.active_return_count, 1);
    assert_balanced(&db, &owner);
}

#[test]
fn partial_returns_sum_exactly_to_cost_and_amount() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let tea = bottle(&mut db, &owner, "Trà xanh", 20_000, false);
    stock_in(&mut db, &owner, &tea.0, LotRef::None, 3_000, 100_000);
    open_shift_for_test(&mut db, &owner, 0);
    let before = cost_of(&db, &tea.0);
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            discount: Some(DiscountInput::Amount(10_000)),
            ..sale(vec![line(&tea, 3_000)], 50_000)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.lines[0].net_total, 50_000);
    assert_eq!(inv.lines[0].cost_value, Some(100_000));

    let mut costs = Vec::new();
    let mut amounts = Vec::new();
    for _ in 0..3 {
        let (r, _) = returns::create(
            &mut db,
            &owner,
            ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash),
        )
        .unwrap();
        costs.push(r.lines[0].cost_value.unwrap());
        amounts.push(r.lines[0].amount);
        assert_eq!(r.total, r.lines[0].amount);
    }
    assert_eq!(costs, vec![33_333, 33_333, 33_334]);
    assert_eq!(amounts, vec![16_667, 16_667, 16_666]);
    assert_eq!(cost_of(&db, &tea.0), before);
    assert_eq!(cost_of(&db, &tea.0).0, 3_000);
    assert_eq!(cost_of(&db, &tea.0).1, 100_000);
    assert_eq!(
        count(
            &db,
            "SELECT SUM(amount) FROM cash_entries WHERE category = 'sale_return'"
        ),
        50_000
    );
    let got = invoices::get(&db, &owner, &inv.id).unwrap();
    assert_eq!(got.lines[0].returned_qty_milli, 3_000);
    assert_eq!(got.lines[0].returned_amount, 50_000);
    // Đã trả hết: trả thêm là lỗi.
    let e = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));
    assert_balanced(&db, &owner);
}

#[test]
fn return_capped_by_bought_minus_returned() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 10_000, 70_000);
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 3_000)], 30_000))
        .unwrap()
        .invoice;

    let (first, _) = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 2_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    let e = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 2_000)], SaleRefundMethod::Cash),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));
    // Dòng trùng được gộp: 1 + 1 = 2 vẫn vượt phần còn 1.
    let e = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 1_000), (0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));
    let e = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 0)], SaleRefundMethod::Cash),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].qty_milli"));
    let e = returns::create(
        &mut db,
        &cashier,
        NewSaleReturn {
            lines: vec![NewSaleReturnLine {
                invoice_line_id: "khong-co".into(),
                qty_milli: 1_000,
            }],
            ..ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash)
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("lines[0].invoice_line_id"));

    // Huỷ phiếu đầu thì trả lại được 2 (gộp từ hai dòng).
    returns::cancel(&mut db, &owner, &first.id).unwrap();
    let (again, _) = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 1_000), (0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    assert_eq!(again.lines.len(), 1);
    assert_eq!(again.lines[0].qty_milli, 2_000);
    assert_eq!(again.total, 20_000);
    assert_eq!(
        invoices::get(&db, &owner, &inv.id).unwrap().lines[0].returned_qty_milli,
        2_000
    );
    assert_balanced(&db, &owner);
}

#[test]
fn refund_cash_from_open_shift_or_store_fund() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 10_000, 70_000);
    let shift = open_shift_for_test(&mut db, &cashier, 0);
    let inv = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 5_000)], 50_000))
        .unwrap()
        .invoice;

    let (r, _) = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    assert_eq!(r.shift_id.as_deref(), Some(shift.as_str()));
    type Row = (String, String, i64, Option<String>, String);
    let (kind, method, amount, shift_id, ref_type): Row = db
        .conn()
        .query_row(
            "SELECT kind, method, amount, shift_id, ref_type FROM cash_entries \
             WHERE category = 'sale_return' AND ref_id = ?1",
            [&r.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        (kind.as_str(), method.as_str(), amount, ref_type.as_str()),
        ("payment", "cash", 10_000, "sale_return")
    );
    assert_eq!(shift_id.as_deref(), Some(shift.as_str()));

    shifts::close(
        &mut db,
        &cashier,
        &shift,
        CloseShift {
            counted_cash: 40_000,
            handed_to_store_fund: 40_000,
            note: String::new(),
        },
    )
    .unwrap();
    let (r, _) = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Transfer),
    )
    .unwrap();
    assert_eq!(r.shift_id, None);
    assert_eq!(r.refund_transfer, 10_000);
    let (method, shift_id): (String, Option<String>) = db
        .conn()
        .query_row(
            "SELECT method, shift_id FROM cash_entries \
             WHERE category = 'sale_return' AND ref_id = ?1",
            [&r.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(method, "transfer");
    assert_eq!(shift_id, None);
}

#[test]
fn refund_debt_requires_customer() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let wine = bottle(&mut db, &owner, "Rượu nếp", 50_000, false);
    stock_in(&mut db, &owner, &wine.0, LotRef::None, 10_000, 300_000);
    open_shift_for_test(&mut db, &owner, 0);
    let walk_in = invoices::checkout(&mut db, &owner, sale(vec![line(&wine, 1_000)], 50_000))
        .unwrap()
        .invoice;
    let e = returns::create(
        &mut db,
        &owner,
        ret(&walk_in, &[(0, 1_000)], SaleRefundMethod::Debt),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("refund_method"));

    let lan = new_customer(&mut db, &owner, "Chị Lan");
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            customer_id: Some(lan.clone()),
            ..sale(vec![line(&wine, 3_000)], 0)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.debt_amount, 150_000);
    assert_eq!(debt_of(&db, &lan), 150_000);
    let (r, _) = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Debt),
    )
    .unwrap();
    assert_eq!(r.refund_debt, 50_000);
    assert_eq!(r.customer_id.as_deref(), Some(lan.as_str()));
    assert_eq!(r.customer_name.as_deref(), Some("Chị Lan"));
    assert_eq!(debt_of(&db, &lan), 100_000);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM cash_entries WHERE category = 'sale_return'"
        ),
        0
    );
    let (delta, kind): (i64, String) = db
        .conn()
        .query_row(
            "SELECT delta, kind FROM customer_debt_ledger WHERE ref_type = 'sale_return' \
             AND ref_id = ?1",
            [&r.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((delta, kind.as_str()), (-50_000, "sale_return"));
    // Huỷ phiếu trả cộng lại nợ.
    returns::cancel(&mut db, &owner, &r.id).unwrap();
    assert_eq!(debt_of(&db, &lan), 150_000);
}

#[test]
fn return_idempotent_by_client_id() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 10_000, 70_000);
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 3_000)], 30_000))
        .unwrap()
        .invoice;
    let req = ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash);
    let (first, replayed) = returns::create(&mut db, &cashier, req.clone()).unwrap();
    assert!(!replayed);
    // Lần hai cùng id, khác số lượng: trả phiếu cũ, không ghi gì.
    let mut again = req.clone();
    again.lines[0].qty_milli = 2_000;
    let (second, replayed) = returns::create(&mut db, &cashier, again).unwrap();
    assert!(replayed);
    assert_eq!(second, first);
    assert_eq!(second.lines[0].qty_milli, 1_000);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM sale_returns"), 1);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'sale_return'"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM cash_entries WHERE category = 'sale_return'"
        ),
        1
    );
    let e = returns::create(
        &mut db,
        &cashier,
        NewSaleReturn {
            id: "0190a0b0-0000-4000-8000-000000000000".into(),
            ..req.clone()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("id"));
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    let e = returns::create(
        &mut db,
        &warehouse,
        NewSaleReturn {
            id: pos_core::ids::new_id(),
            ..req
        },
    )
    .unwrap_err();
    assert_eq!(e, denied("sale.return"));
}

#[test]
fn cancel_invoice_requires_cancelling_returns_first_and_restores_everything() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let (milk, _) = fefo_setup(&mut db, &owner);
    let lan = new_customer(&mut db, &owner, "Chị Lan");
    open_shift_for_test(&mut db, &owner, 0);

    let lots_before = lot_qtys(&db, &milk.0);
    let cost_before = cost_of(&db, &milk.0);
    let debt_before = debt_of(&db, &lan);
    let cash_before = cash_net(&db);

    // 6 chai × 12.000 = 72.000: tiền mặt 50.000, nợ 22.000.
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            customer_id: Some(lan.clone()),
            ..sale(vec![line(&milk, 6_000)], 50_000)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.debt_amount, 22_000);
    let (r, _) = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 4_000)], SaleRefundMethod::Cash),
    )
    .unwrap();

    let e = invoices::cancel(&mut db, &owner, &inv.id, "Khách đổi ý").unwrap_err();
    match &e {
        CoreError::ValidationFailed { field, reason } => {
            assert_eq!(field, "status");
            assert!(reason.contains("TH000001"), "{reason}");
        }
        other => panic!("lỗi lạ: {other:?}"),
    }

    let cancelled = returns::cancel(&mut db, &owner, &r.id).unwrap();
    assert_eq!(cancelled.status, ReturnStatus::Cancelled);
    assert!(cancelled.cancelled_at.is_some());
    assert_eq!(
        invoices::get(&db, &owner, &inv.id).unwrap().lines[0].returned_qty_milli,
        0
    );
    let done = invoices::cancel(&mut db, &owner, &inv.id, "  Khách đổi ý  ").unwrap();
    assert_eq!(done.status, InvoiceStatus::Cancelled);
    assert_eq!(done.cancel_reason.as_deref(), Some("Khách đổi ý"));
    assert!(done.cancelled_at.is_some());
    assert_eq!(done.active_return_count, 0);

    // Mọi số về như trước khi bán.
    assert_eq!(lot_qtys(&db, &milk.0), lots_before);
    assert_eq!(cost_of(&db, &milk.0), cost_before);
    assert_eq!(debt_of(&db, &lan), debt_before);
    assert_eq!(cash_net(&db), cash_before);
    assert_balanced(&db, &owner);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM cash_entries WHERE category = 'sale_cancel' AND kind = 'payment'"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM cash_entries WHERE category = 'sale_return_cancel' \
             AND kind = 'receipt'"
        ),
        1
    );
    let (before, after): (String, String) = db
        .conn()
        .query_row(
            "SELECT before_json, after_json FROM audit_log WHERE action = 'invoice.cancel'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(before.contains("\"completed\""), "{before}");
    assert!(after.contains("Khách đổi ý"), "{after}");
    assert!(after.contains("\"cancelled\""), "{after}");
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale_return.cancel'"
        ),
        1
    );
    // Hoá đơn đã huỷ vẫn xem và in được (đánh dấu huỷ).
    assert!(invoices::receipt(&db, &owner, &inv.id).unwrap().cancelled);
}

#[test]
fn cancel_permission_and_immutability() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 10_000, 70_000);
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 3_000)], 30_000))
        .unwrap()
        .invoice;
    let (r, _) = returns::create(
        &mut db,
        &cashier,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap();

    assert_eq!(
        invoices::cancel(&mut db, &cashier, &inv.id, "lý do").unwrap_err(),
        denied("sale.cancel")
    );
    assert_eq!(
        returns::cancel(&mut db, &cashier, &r.id).unwrap_err(),
        denied("sale.cancel")
    );
    returns::cancel(&mut db, &owner, &r.id).unwrap();
    let e = returns::cancel(&mut db, &owner, &r.id).unwrap_err();
    assert_eq!(field_of(&e), Some("status"));

    let long = "x".repeat(201);
    for reason in ["", "   ", long.as_str()] {
        let e = invoices::cancel(&mut db, &owner, &inv.id, reason).unwrap_err();
        assert_eq!(field_of(&e), Some("reason"));
    }
    invoices::cancel(&mut db, &owner, &inv.id, &"x".repeat(200)).unwrap();
    let e = invoices::cancel(&mut db, &owner, &inv.id, "lần hai").unwrap_err();
    assert_eq!(field_of(&e), Some("status"));
    let e = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("invoice_id"));
    assert_eq!(
        invoices::cancel(&mut db, &owner, "khong-co", "lý do").unwrap_err(),
        CoreError::NotFound
    );
    assert_balanced(&db, &owner);
}

#[test]
fn cancel_return_blocked_when_stock_sold_again() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let (milk, [_a, b, _c]) = fefo_setup(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);
    let inv = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 3_000)], 36_000))
        .unwrap()
        .invoice;
    let (r, _) = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 2_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    assert_eq!(lot_qty(&db, &b), 2_000);
    // Bán lại hết lô B (FEFO lấy B trước, không vượt tồn).
    let again = invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 2_000)], 24_000))
        .unwrap()
        .invoice;
    assert_eq!(again.lines[0].lots[0].lot_id.as_deref(), Some(b.as_str()));
    assert_eq!(lot_qty(&db, &b), 0);

    let cash = cash_net(&db);
    let e = returns::cancel(&mut db, &owner, &r.id).unwrap_err();
    assert_eq!(field_of(&e), Some("status"));
    assert_eq!(
        returns::get(&db, &owner, &r.id).unwrap().status,
        ReturnStatus::Completed
    );
    assert_eq!(cash_net(&db), cash);
    assert_balanced(&db, &owner);
}

#[test]
fn sale_return_list_filters_and_pages() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let water = bottle(&mut db, &owner, "Nước suối", 10_000, false);
    stock_in(&mut db, &owner, &water.0, LotRef::None, 10_000, 70_000);
    open_shift_for_test(&mut db, &owner, 0);
    let one = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 3_000)], 30_000))
        .unwrap()
        .invoice;
    let two = invoices::checkout(&mut db, &cashier, sale(vec![line(&water, 3_000)], 30_000))
        .unwrap()
        .invoice;
    returns::create(
        &mut db,
        &cashier,
        ret(&one, &[(0, 1_000)], SaleRefundMethod::Cash),
    )
    .unwrap();
    returns::create(
        &mut db,
        &cashier,
        ret(&two, &[(0, 2_000)], SaleRefundMethod::Cash),
    )
    .unwrap();

    let all = returns::list(&db, &cashier, SaleReturnQuery::default()).unwrap();
    assert_eq!(all.items.len(), 2);
    assert_eq!(all.items[0].code, "TH000002");
    assert_eq!(all.items[0].invoice_code, two.code);
    assert_eq!(all.items[0].total, 20_000);
    assert_eq!(all.items[0].line_count, 1);
    let only = returns::list(
        &db,
        &cashier,
        SaleReturnQuery {
            invoice_id: Some(one.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(only.items.len(), 1);
    assert_eq!(only.items[0].code, "TH000001");
    let page = returns::list(
        &db,
        &cashier,
        SaleReturnQuery {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let next = returns::list(
        &db,
        &cashier,
        SaleReturnQuery {
            limit: 1,
            cursor: page.next_cursor.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(next.items[0].code, "TH000001");
    assert_eq!(next.next_cursor, None);
    let today = day(0);
    let dated = returns::list(
        &db,
        &cashier,
        SaleReturnQuery {
            from: Some(today.clone()),
            to: Some(today),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(dated.items.len(), 2);
    let e = returns::list(
        &db,
        &cashier,
        SaleReturnQuery {
            from: Some("2026-1-1".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("from"));
    let warehouse = actor_for(&db, &ids.warehouse_user_id);
    assert_eq!(
        returns::list(&db, &warehouse, SaleReturnQuery::default()).unwrap_err(),
        denied("sale.sell")
    );
}

#[test]
fn invariants_after_mixed_sales_returns_cancels() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    open_shift_for_test(&mut db, &owner, 0);
    let mut items: Vec<Item> = Vec::new();
    for (i, price) in [7_000, 12_500].into_iter().enumerate() {
        let item = bottle(&mut db, &owner, &format!("Hàng {i}"), price, false);
        stock_in(&mut db, &owner, &item.0, LotRef::None, 150_000, price * 105);
        items.push(item);
    }
    for (i, price) in [18_000, 9_900].into_iter().enumerate() {
        let item = bottle(&mut db, &owner, &format!("Hàng lô {i}"), price, true);
        for (n, qty) in [(-3, 4_000), (5, 60_000), (60, 80_000)] {
            stock_in(
                &mut db,
                &owner,
                &item.0,
                LotRef::ByExpiry {
                    lot_no: Some(format!("L{n}")),
                    expiry_date: day(n),
                },
                qty,
                qty * price / 1_700,
            );
        }
        items.push(item);
    }
    let customers: Vec<String> = (0..3)
        .map(|i| new_customer(&mut db, &owner, &format!("Khách {i}")))
        .collect();

    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut invoice_ids: Vec<String> = Vec::new();
    let mut return_ids: Vec<String> = Vec::new();
    let (mut sold, mut returned, mut ret_cancelled, mut inv_cancelled, mut failed) =
        (0, 0, 0, 0, 0);
    let ok_err = |e: &CoreError| {
        matches!(
            e,
            CoreError::StockInsufficient { .. }
                | CoreError::LotExpired { .. }
                | CoreError::PermissionDenied { .. }
                | CoreError::ValidationFailed { .. }
        )
    };
    for round in 0..300 {
        if round % 40 == 39 {
            for item in &items[..2] {
                let qty = 1_000 * (10 + rng.below(40));
                let amount = qty * (5 + rng.below(20));
                stock_in(&mut db, &owner, &item.0, LotRef::None, qty, amount);
            }
        }
        let op = rng.below(20);
        if op < 10 || invoice_ids.is_empty() {
            let n_lines = 1 + rng.below(3) as usize;
            let lines: Vec<CheckoutLine> = (0..n_lines)
                .map(|_| {
                    let item = &items[rng.below(items.len() as u64) as usize];
                    let discount = match rng.below(5) {
                        0 => Some(DiscountInput::Percent(rng.below(10) as u8)),
                        _ => None,
                    };
                    CheckoutLine {
                        discount,
                        ..line(item, 1_000 * (1 + rng.below(5)))
                    }
                })
                .collect();
            let customer = match rng.below(3) {
                0 => None,
                _ => Some(customers[rng.below(3) as usize].clone()),
            };
            let paid = if customer.is_some() && rng.below(2) == 0 {
                rng.below(30_000)
            } else {
                10_000_000
            };
            let actor = if rng.below(4) == 0 { &cashier } else { &owner };
            let c = Checkout {
                customer_id: customer,
                discount: if rng.below(6) == 0 {
                    Some(DiscountInput::Amount(rng.below(2_000)))
                } else {
                    None
                },
                ..sale(lines, paid)
            };
            match invoices::checkout(&mut db, actor, c) {
                Ok(r) => {
                    sold += 1;
                    invoice_ids.push(r.invoice.id);
                }
                Err(e) if ok_err(&e) => failed += 1,
                Err(e) => panic!("lỗi lạ khi bán: {e:?}"),
            }
        } else if op < 15 {
            let id = &invoice_ids[rng.below(invoice_ids.len() as u64) as usize];
            let inv = invoices::get(&db, &owner, id).unwrap();
            let i = rng.below(inv.lines.len() as u64) as usize;
            let left = (inv.lines[i].qty_milli - inv.lines[i].returned_qty_milli) / 1_000;
            let qty = 1_000 * (1 + rng.below(left.max(1) as u64 + 1));
            let method = match rng.below(3) {
                0 => SaleRefundMethod::Cash,
                1 => SaleRefundMethod::Transfer,
                _ => SaleRefundMethod::Debt,
            };
            let actor = if rng.below(3) == 0 { &cashier } else { &owner };
            match returns::create(&mut db, actor, ret(&inv, &[(i, qty)], method)) {
                Ok((r, _)) => {
                    returned += 1;
                    return_ids.push(r.id);
                }
                Err(e) if ok_err(&e) => failed += 1,
                Err(e) => panic!("lỗi lạ khi trả: {e:?}"),
            }
        } else if op < 17 && !return_ids.is_empty() {
            let id = return_ids[rng.below(return_ids.len() as u64) as usize].clone();
            match returns::cancel(&mut db, &owner, &id) {
                Ok(_) => ret_cancelled += 1,
                Err(e) if ok_err(&e) => failed += 1,
                Err(e) => panic!("lỗi lạ khi huỷ phiếu trả: {e:?}"),
            }
        } else {
            let id = invoice_ids[rng.below(invoice_ids.len() as u64) as usize].clone();
            match invoices::cancel(&mut db, &owner, &id, "kiểm tra") {
                Ok(_) => inv_cancelled += 1,
                Err(e) if ok_err(&e) => failed += 1,
                Err(e) => panic!("lỗi lạ khi huỷ hoá đơn: {e:?}"),
            }
        }
    }
    assert!(sold >= 100, "bán {sold}");
    assert!(returned >= 30, "trả {returned}");
    assert!(ret_cancelled >= 5, "huỷ phiếu trả {ret_cancelled}");
    assert!(inv_cancelled >= 10, "huỷ hoá đơn {inv_cancelled}");
    assert!(failed > 0);
    assert_balanced(&db, &owner);

    // Công nợ: Σ sổ nợ == số dư từng khách.
    for c in &customers {
        let sum: i64 = db
            .conn()
            .query_row(
                "SELECT COALESCE(SUM(delta), 0) FROM customer_debt_ledger WHERE customer_id = ?1",
                [c],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sum, debt_of(&db, c), "khách {c}");
    }
    // Không dòng nào trả vượt số đã mua / thành tiền / giá vốn (chỉ tính phiếu chưa huỷ).
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM invoice_lines l WHERE \
             (SELECT COALESCE(SUM(rl.qty_milli), 0) FROM sale_return_lines rl \
              JOIN sale_returns r ON r.id = rl.return_id \
              WHERE rl.invoice_line_id = l.id AND r.status = 'completed') > l.qty_milli \
             OR (SELECT COALESCE(SUM(rl.amount), 0) FROM sale_return_lines rl \
              JOIN sale_returns r ON r.id = rl.return_id \
              WHERE rl.invoice_line_id = l.id AND r.status = 'completed') > l.net_total \
             OR (SELECT COALESCE(SUM(rl.cost_value), 0) FROM sale_return_lines rl \
              JOIN sale_returns r ON r.id = rl.return_id \
              WHERE rl.invoice_line_id = l.id AND r.status = 'completed') > l.cost_value"
        ),
        0
    );
    // Giá vốn dòng trả == Σ dòng sổ `sale_return` của nó.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sale_return_lines rl WHERE rl.cost_value != \
             (SELECT COALESCE(SUM(s.value_delta), 0) FROM stock_ledger s \
              WHERE s.kind = 'sale_return' AND s.ref_line_id = rl.id)"
        ),
        0
    );
    // Hoá đơn đã huỷ: kho và tiền đã đảo hết.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM invoices i WHERE i.status = 'cancelled' AND ( \
             (SELECT COALESCE(SUM(qty_delta_milli), 0) FROM stock_ledger \
              WHERE ref_type = 'invoice' AND ref_id = i.id \
              AND kind IN ('sale', 'sale_cancel')) != 0 \
             OR (SELECT COALESCE(SUM(CASE kind WHEN 'receipt' THEN amount ELSE -amount END), 0) \
              FROM cash_entries WHERE ref_type = 'invoice' AND ref_id = i.id) != 0)"
        ),
        0
    );
    // Phiếu trả đã huỷ: kho và tiền đã đảo hết.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sale_returns r WHERE r.status = 'cancelled' AND ( \
             (SELECT COALESCE(SUM(qty_delta_milli), 0) FROM stock_ledger \
              WHERE ref_type = 'sale_return' AND ref_id = r.id \
              AND kind IN ('sale_return', 'sale_return_cancel')) != 0 \
             OR (SELECT COALESCE(SUM(CASE kind WHEN 'receipt' THEN amount ELSE -amount END), 0) \
              FROM cash_entries WHERE ref_type = 'sale_return' AND ref_id = r.id) != 0)"
        ),
        0
    );
}

// ===== Cấu hình máy in theo thiết bị =====

#[test]
fn printer_config_per_device() {
    use pos_core::sales::printer::{self, Paper, PrinterConfig, PrinterKind};
    use pos_core::testing::{actor_on, add_device};

    let (mut db, ids) = seeded_db();
    let owner_a = actor_for(&db, &ids.owner_user_id);
    let device_b = add_device(&mut db, "Quầy 2");
    let owner_b = actor_on(&db, &ids.owner_user_id, &device_b);
    let cashier_b = actor_on(&db, &ids.cashier_user_id, &device_b);

    let d = PrinterConfig::default();
    assert_eq!(printer::get_for_device(&db, &owner_a), d);
    assert_eq!(
        (d.kind, d.paper, d.auto_print, d.open_drawer, d.copies),
        (PrinterKind::None, Paper::Mm80, true, false, 1)
    );

    // Thiết bị A: máy in mạng, cổng mặc định 9100 được thêm vào.
    let net = PrinterConfig {
        kind: PrinterKind::Network,
        address: " 192.168.1.50 ".into(),
        paper: Paper::Mm58,
        open_drawer: true,
        copies: 2,
        ..PrinterConfig::default()
    };
    let saved = printer::set_for_device(&mut db, &owner_a, net.clone()).unwrap();
    assert_eq!(saved.address, "192.168.1.50:9100");
    assert_eq!(printer::get_for_device(&db, &owner_a), saved);
    // Thiết bị B vẫn mặc định; thu ngân trên B đọc được cấu hình của B.
    assert_eq!(printer::get_for_device(&db, &cashier_b), d);

    let bad = |c: PrinterConfig, db: &mut Db| {
        let e = printer::set_for_device(db, &owner_b, c).unwrap_err();
        field_of(&e).map(str::to_string)
    };
    let abc = PrinterConfig {
        address: "abc".into(),
        ..net.clone()
    };
    assert_eq!(bad(abc, &mut db).as_deref(), Some("address"));
    let no_name = PrinterConfig {
        kind: PrinterKind::System,
        system_name: "  ".into(),
        ..d.clone()
    };
    assert_eq!(bad(no_name, &mut db).as_deref(), Some("system_name"));
    let four = PrinterConfig {
        copies: 4,
        ..d.clone()
    };
    assert_eq!(bad(four, &mut db).as_deref(), Some("copies"));

    let e = printer::set_for_device(&mut db, &cashier_b, net).unwrap_err();
    assert!(
        matches!(&e, CoreError::PermissionDenied { permission } if permission == "system.settings"),
        "{e:?}"
    );

    // Chủ đặt máy in hệ thống cho B; A không đổi; audit theo khoá của thiết bị B.
    let sys = PrinterConfig {
        kind: PrinterKind::System,
        system_name: "XP-80C".into(),
        ..d
    };
    printer::set_for_device(&mut db, &owner_b, sys.clone()).unwrap();
    assert_eq!(printer::get_for_device(&db, &cashier_b), sys);
    assert_eq!(printer::get_for_device(&db, &owner_a), saved);
    let audits: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'settings.printer' AND entity_id = ?1",
            [format!("printer.{device_b}")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audits, 1);
}

// ===== Sửa lỗi review M3 =====

#[test]
fn checkout_rejects_changed_total_without_writing() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    let wine = bottle(&mut db, &owner, "Rượu vang", 100_000, false);
    stock_in(&mut db, &owner, &wine.0, LotRef::None, 20_000, 1_200_000);
    open_shift_for_test(&mut db, &cashier, 0);

    // Quầy treo hoá đơn lúc giá còn 90.000, nay giá là 100.000: không ghi gì.
    let parked = Checkout {
        expected_total: Some(90_000),
        ..sale(vec![line(&wine, 1_000)], 100_000)
    };
    let e = invoices::checkout(&mut db, &cashier, parked.clone()).unwrap_err();
    assert_eq!(
        e,
        CoreError::PriceChanged {
            expected_total: 90_000,
            actual_total: 100_000
        }
    );
    assert_eq!(e.code(), "PRICE_CHANGED");
    assert!(e.message().contains("90.000đ"), "{}", e.message());
    assert!(e.message().contains("100.000đ"), "{}", e.message());
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM cash_entries"), 0);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'sale'"),
        0
    );

    // Cùng tab (cùng id), quầy cập nhật giá rồi gửi lại với tổng mới: ghi được.
    let ok = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            expected_total: Some(100_000),
            ..parked.clone()
        },
    )
    .unwrap();
    assert!(!ok.replayed);
    assert_eq!(ok.invoice.total, 100_000);

    // Gửi lại id đã ghi: luôn trả hoá đơn cũ, không so `expected_total`.
    let again = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            expected_total: Some(1),
            ..parked
        },
    )
    .unwrap();
    assert!(again.replayed);
    assert_eq!(again.invoice.code, ok.invoice.code);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 1);
    assert_balanced(&db, &owner);
}

#[test]
fn cashier_can_apply_exactly_cap_percent_despite_rounding() {
    let (mut db, ids) = seeded_db();
    let (owner, cashier) = actors(&db, &ids);
    assert_eq!(cashier.discount_max_pct, Some(10));
    let item = bottle(&mut db, &owner, "Hàng lẻ", 12_345, false);
    stock_in(&mut db, &owner, &item.0, LotRef::None, 100_000, 100_000);
    open_shift_for_test(&mut db, &cashier, 0);
    let one = |d: DiscountInput| {
        sale(
            vec![CheckoutLine {
                discount: Some(d),
                ..line(&item, 1_000)
            }],
            20_000,
        )
    };
    let two_at_10 = || {
        vec![
            CheckoutLine {
                discount: Some(DiscountInput::Percent(10)),
                ..line(&item, 1_000)
            },
            CheckoutLine {
                discount: Some(DiscountInput::Percent(10)),
                ..line(&item, 1_000)
            },
        ]
    };

    // 10% của 12.345 = 1.234,5 → 1.235 (> 10% chính xác) vẫn được.
    let inv = invoices::checkout(&mut db, &cashier, one(DiscountInput::Percent(10)))
        .unwrap()
        .invoice;
    assert_eq!(inv.lines[0].discount, 1_235);
    // Gõ số tiền đúng bằng 10% đã làm tròn cũng được; hơn 1 đồng thì không.
    invoices::checkout(&mut db, &cashier, one(DiscountInput::Amount(1_235))).unwrap();
    let e = invoices::checkout(&mut db, &cashier, one(DiscountInput::Amount(1_236))).unwrap_err();
    assert_eq!(e, denied("sale.discount"));
    let e = invoices::checkout(&mut db, &cashier, one(DiscountInput::Percent(11))).unwrap_err();
    assert_eq!(e, denied("sale.discount"));

    // Giảm 10% cả đơn trên 12.345.
    let inv = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            discount: Some(DiscountInput::Percent(10)),
            ..sale(vec![line(&item, 1_000)], 20_000)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.discount, 1_235);

    // Hai dòng, mỗi dòng 10%: 1.235 + 1.235 = 2.470 > round(10% × 24.690) = 2.469 vẫn được.
    let inv = invoices::checkout(&mut db, &cashier, sale(two_at_10(), 30_000))
        .unwrap()
        .invoice;
    assert_eq!(inv.subtotal, 24_690 - 2_470);
    // Nhưng thêm 1 đồng giảm cả đơn thì vượt trần.
    let e = invoices::checkout(
        &mut db,
        &cashier,
        Checkout {
            discount: Some(DiscountInput::Amount(1)),
            ..sale(two_at_10(), 30_000)
        },
    )
    .unwrap_err();
    assert_eq!(e, denied("sale.discount"));
}

#[test]
fn stocktake_corrects_unknown_lot_of_lot_tracked_product() {
    use pos_core::catalog::{categories, industries};
    use pos_core::stocktake::{self, NewStocktake};

    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let ind = industries::create(&mut db, &owner, "Đồ uống", None).unwrap();
    let cat = categories::create(
        &mut db,
        &owner,
        categories::NewCategory {
            industry_id: ind.id.clone(),
            parent_id: None,
            name: "Sữa".into(),
            sort: None,
        },
    )
    .unwrap();
    let p = products::create(
        &mut db,
        &owner,
        ProductInput {
            track_lot: true,
            category_id: Some(cat.id.clone()),
            ..product_input(
                "Sữa tươi",
                "hộp",
                vec![sale_unit("hộp", 1000, 12_000, true, &[])],
            )
        },
    )
    .unwrap();
    let milk: Item = (p.id.clone(), p.units[0].id.clone());
    stock_in(
        &mut db,
        &owner,
        &milk.0,
        LotRef::ByExpiry {
            lot_no: None,
            expiry_date: day(30),
        },
        3_000,
        30_000,
    );
    open_shift_for_test(&mut db, &owner, 0);
    // Bán vượt tồn: 2 hộp vào "lô không rõ" (tồn -2).
    invoices::checkout(&mut db, &owner, sale(vec![line(&milk, 5_000)], 60_000)).unwrap();
    let unknown_sql = format!(
        "SELECT qty_milli FROM stock_lots WHERE product_id = '{}' AND lot_id IS NULL",
        milk.0
    );
    assert_eq!(count(&db, &unknown_sql), -2_000);

    let unknown_line = |st: &stocktake::Stocktake| {
        st.lines
            .iter()
            .find(|l| l.lot_id.is_none() && l.expiry_date.is_none())
            .expect("dòng lô không rõ")
            .id
            .clone()
    };
    let scope = || NewStocktake {
        scope_note: String::new(),
        category_id: Some(cat.id.clone()),
    };
    // Đếm được 1 hộp không rõ lô: tồn hệ thống là -2 (tồn thật), chênh +3.
    let st = stocktake::create(&mut db, &owner, scope()).unwrap();
    let line_id = unknown_line(&st);
    let st = stocktake::set_count(&mut db, &owner, &st.id, &line_id, Some(1_000)).unwrap();
    let l = st.lines.iter().find(|l| l.id == line_id).unwrap();
    assert_eq!(
        (l.system_qty_milli, l.diff_milli),
        (Some(-2_000), Some(3_000))
    );
    stocktake::balance(&mut db, &owner, &st.id).unwrap();
    assert_eq!(count(&db, &unknown_sql), 1_000);
    assert_balanced(&db, &owner);

    // Đếm 0: đưa lô không rõ về 0.
    let st = stocktake::create(&mut db, &owner, scope()).unwrap();
    let line_id = unknown_line(&st);
    let st = stocktake::set_count(&mut db, &owner, &st.id, &line_id, Some(0)).unwrap();
    stocktake::balance(&mut db, &owner, &st.id).unwrap();
    assert_eq!(count(&db, &unknown_sql), 0);
    assert_balanced(&db, &owner);

    // Kind khác (không phải bán / kiểm kho) vẫn không được dùng "lô không rõ" của hàng theo lô.
    let post_none = |db: &mut Db, product_id: &str, kind: MovementKind| {
        db.write(&owner, |ctx| {
            pos_core::inventory::ledger::post(
                ctx,
                &Movement {
                    product_id,
                    lot: LotRef::None,
                    qty_delta_milli: 1_000,
                    kind,
                    ref_type: "test",
                    ref_id: "x",
                    ref_line_id: None,
                    amount: Some(1_000),
                },
            )
        })
        .unwrap_err()
    };
    for kind in [MovementKind::Opening, MovementKind::Purchase] {
        let e = post_none(&mut db, &milk.0, kind);
        assert_eq!(field_of(&e), Some("lot"), "{kind:?}");
    }
    // Kiểm kho chỉ chỉnh được lô không rõ đã có.
    let fresh = bottle(&mut db, &owner, "Bánh", 5_000, true);
    let e = post_none(&mut db, &fresh.0, MovementKind::StocktakeAdjust);
    assert_eq!(field_of(&e), Some("lot"));
}

#[test]
fn customer_with_sales_cannot_be_deleted_and_deleted_customer_still_reverses_debt() {
    let (mut db, ids) = seeded_db();
    let (owner, _) = actors(&db, &ids);
    let wine = bottle(&mut db, &owner, "Rượu vang", 100_000, false);
    stock_in(&mut db, &owner, &wine.0, LotRef::None, 20_000, 1_200_000);
    open_shift_for_test(&mut db, &owner, 0);
    let new_customer = |db: &mut Db, name: &str| {
        customers::create(
            db,
            &owner,
            NewCustomer {
                name: name.into(),
                ..NewCustomer::default()
            },
        )
        .unwrap()
    };
    let debt_sale = |customer: &str| Checkout {
        customer_id: Some(customer.into()),
        ..sale(vec![line(&wine, 2_000)], 0)
    };

    // Khách đã có hoá đơn (trả đủ, không nợ): chặn xoá.
    let lan = new_customer(&mut db, "Chị Lan");
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            paid_cash: 200_000,
            ..debt_sale(&lan.id)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.debt_amount, 0);
    let e = customers::delete(&mut db, &owner, &lan.id).unwrap_err();
    assert_eq!(field_of(&e), Some("id"));
    assert!(
        matches!(&e, CoreError::ValidationFailed { reason, .. } if reason.contains("hoá đơn")),
        "{e:?}"
    );
    // Hoá đơn đã huỷ thì không còn chặn.
    invoices::cancel(&mut db, &owner, &inv.id, "Khách đổi ý").unwrap();
    customers::delete(&mut db, &owner, &lan.id).unwrap();

    // Phiếu trả chưa huỷ cũng chặn xoá.
    let mai = new_customer(&mut db, "Chị Mai");
    let inv = invoices::checkout(
        &mut db,
        &owner,
        Checkout {
            paid_cash: 100_000,
            ..debt_sale(&mai.id)
        },
    )
    .unwrap()
    .invoice;
    assert_eq!(inv.debt_amount, 100_000);
    let (r, _) = returns::create(
        &mut db,
        &owner,
        ret(&inv, &[(0, 1_000)], SaleRefundMethod::Debt),
    )
    .unwrap();
    assert_eq!(r.refund_debt, 100_000);
    let e = customers::delete(&mut db, &owner, &mai.id).unwrap_err();
    assert_eq!(field_of(&e), Some("id"));

    // Dữ liệu cũ: khách đã bị xoá mềm dù còn chứng từ. Huỷ phiếu trả trừ nợ rồi huỷ hoá đơn vẫn
    // đảo được công nợ (trước đây lỗi 404).
    db.conn()
        .execute(
            "UPDATE customers SET deleted_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
            [&mai.id],
        )
        .unwrap();
    returns::cancel(&mut db, &owner, &r.id).unwrap();
    invoices::cancel(&mut db, &owner, &inv.id, "Khách đổi ý").unwrap();
    let balance = count(
        &db,
        &format!("SELECT debt_balance FROM customers WHERE id = '{}'", mai.id),
    );
    assert_eq!(balance, 0);
    assert_balanced(&db, &owner);
}
