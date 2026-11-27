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
            prefixes: (20..=29).map(|n| n.to_string()).collect(),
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
        vietqr: Some(VietQrSettings {
            account_name: " nguyen  van a ".into(),
            ..vietqr()
        }),
        receipt: ReceiptSettings {
            footer: "Cảm ơn quý khách!".into(),
            show_barcode: false,
            show_transfer_qr: true,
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
