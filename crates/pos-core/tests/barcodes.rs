//! Mã vạch nội bộ (M6 Task 6, RF5): tiền tố rời mã cân, EAN-13 đúng, không cấp lại mã đã dùng
//! (kể cả đã xoá), bỏ qua hàng cân / đơn vị đã có mã / đã xoá, dữ liệu tem.

use pos_core::auth::{Actor, Permission};
use pos_core::catalog::barcodes::{assign_internal, label_items, next_internal};
use pos_core::catalog::products::{self, Product, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::events::EventKind;
use pos_core::sales::lookup::{LookupKey, lookup};
use pos_core::sales::scale::ean13_check_digit;
use pos_core::sales::settings::{self, SalesSettings};
use pos_core::testing::{actor_for, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn reason_of(e: &CoreError) -> &str {
    match e {
        CoreError::ValidationFailed { reason, .. } => reason,
        other => panic!("{other:?}"),
    }
}

fn unit(name: &str, factor: i64, price: i64, barcodes: &[&str]) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: price,
        last_purchase_price: None,
        for_purchase: true,
        for_sale: true,
        is_default_purchase: factor == 1000,
        is_default_sale: factor == 1000,
        barcodes: barcodes.iter().map(|b| b.to_string()).collect(),
    }
}

fn product(
    db: &mut Db,
    owner: &Actor,
    name: &str,
    weighed: bool,
    units: Vec<ProductUnitInput>,
) -> Product {
    products::create(
        db,
        owner,
        ProductInput {
            sku: None,
            name: name.into(),
            category_id: None,
            brand: None,
            base_unit: units[0].name.clone(),
            track_lot: false,
            is_weighed: weighed,
            scale_plu: weighed.then(|| "00123".into()),
            min_stock_milli: 0,
            description: None,
            active: true,
            units,
        },
    )
    .unwrap()
}

/// `ProductInput` của hàng đã có (giữ id đơn vị), mã vạch theo `barcodes(unit_index)`.
fn input_of(p: &Product, barcodes: impl Fn(usize) -> Vec<String>) -> ProductInput {
    ProductInput {
        sku: Some(p.sku.clone()),
        name: p.name.clone(),
        category_id: p.category_id.clone(),
        brand: p.brand.clone(),
        base_unit: p.base_unit.clone(),
        track_lot: p.track_lot,
        is_weighed: p.is_weighed,
        scale_plu: p.scale_plu.clone(),
        min_stock_milli: p.min_stock_milli,
        description: Some(p.description.clone()),
        active: p.active,
        units: p
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| ProductUnitInput {
                id: Some(u.id.clone()),
                name: u.name.clone(),
                factor_milli: u.factor_milli,
                sale_price: u.sale_price,
                last_purchase_price: None,
                for_purchase: u.for_purchase,
                for_sale: u.for_sale,
                is_default_purchase: u.is_default_purchase,
                is_default_sale: u.is_default_sale,
                barcodes: barcodes(i),
            })
            .collect(),
    }
}

fn valid_ean13(code: &str) -> bool {
    code.len() == 13 && ean13_check_digit(&code[..12]) == Some(code.as_bytes()[12] - b'0')
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn internal_prefix_must_not_overlap_scale() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let d = SalesSettings::default();
    assert_eq!(d.internal_prefix, "29");
    assert_eq!(
        d.scale.prefixes,
        (20..=28).map(|n| n.to_string()).collect::<Vec<_>>()
    );
    let saved = settings::update(&mut db, &owner, d.clone()).unwrap();
    assert_eq!(saved.internal_prefix, "29");

    let with = |f: &dyn Fn(&mut SalesSettings)| {
        let mut s = SalesSettings::default();
        f(&mut s);
        s
    };
    let overlap = settings::update(
        &mut db,
        &owner,
        with(&|s| s.scale.prefixes.push("29".into())),
    )
    .unwrap_err();
    assert_eq!(field_of(&overlap), Some("scale.prefixes"));
    assert_eq!(reason_of(&overlap), "tiền tố 29 đang dành cho mã nội bộ");
    // Mã cân đang tắt vẫn kiểm (bật lại sẽ trùng).
    let off = with(&|s| {
        s.scale.enabled = false;
        s.scale.prefixes = vec!["29".into()];
    });
    assert_eq!(
        field_of(&settings::update(&mut db, &owner, off).unwrap_err()),
        Some("scale.prefixes")
    );
    for bad in ["19", "2a", "290", "", "3"] {
        let e = settings::update(&mut db, &owner, with(&|s| s.internal_prefix = bad.into()))
            .unwrap_err();
        assert_eq!(field_of(&e), Some("internal_prefix"), "{bad:?}");
    }
    // Đổi tiền tố nội bộ sang 27 và bỏ 27 khỏi mã cân: lưu được, mã mới theo tiền tố đó.
    let moved = with(&|s| {
        s.internal_prefix = " 27 ".into();
        s.scale.prefixes = vec!["20".into(), "21".into()];
    });
    assert_eq!(
        settings::update(&mut db, &owner, moved)
            .unwrap()
            .internal_prefix,
        "27"
    );
    assert!(next_internal(&mut db, &owner).unwrap().starts_with("2700"));
    assert_eq!(settings::get(&db).internal_prefix, "27");
}

#[test]
fn internal_codes_are_valid_ean13_with_prefix() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = next_internal(&mut db, &owner).unwrap();
    let b = next_internal(&mut db, &owner).unwrap();
    assert_eq!(
        a,
        format!("290000000001{}", ean13_check_digit("290000000001").unwrap())
    );
    assert!(valid_ean13(&a) && valid_ean13(&b), "{a} {b}");
    assert!(b.starts_with("2900") && b != a);
    assert_eq!(&b[4..12], "00000002");
    // Chỉ giữ chỗ: không gắn vào hàng nào.
    assert_eq!(count(&db, "SELECT COUNT(*) FROM product_barcodes"), 0);
}

#[test]
fn internal_codes_unique_and_never_reused() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Bánh A",
        false,
        vec![unit("cái", 1000, 5_000, &[])],
    );
    let (assigned, skipped) = assign_internal(&mut db, &owner, &[a.units[0].id.clone()]).unwrap();
    assert!(skipped.is_empty());
    let first = assigned[0].barcode.clone();
    assert_eq!(&first[..12], "290000000001");
    // Bỏ mã khỏi hàng (xoá mềm dòng mã vạch): mã đó không bao giờ được cấp lại.
    let a = products::get(&db, &owner, &a.id).unwrap();
    products::update(&mut db, &owner, &a.id, input_of(&a, |_| vec![])).unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM product_barcodes WHERE deleted_at IS NOT NULL"
        ),
        1
    );
    // Mã gõ tay trùng đúng số kế tiếp (…02) và …03: bị nhảy qua.
    let manual: Vec<String> = ["290000000002", "290000000003"]
        .iter()
        .map(|f| format!("{f}{}", ean13_check_digit(f).unwrap()))
        .collect();
    product(
        &mut db,
        &owner,
        "Bánh B",
        false,
        vec![unit(
            "cái",
            1000,
            6_000,
            &manual.iter().map(String::as_str).collect::<Vec<_>>(),
        )],
    );
    let next = next_internal(&mut db, &owner).unwrap();
    assert_ne!(next, first);
    assert!(!manual.contains(&next));
    assert_eq!(&next[..12], "290000000004");
    let again = next_internal(&mut db, &owner).unwrap();
    assert_eq!(&again[..12], "290000000005");
}

#[test]
fn assign_skips_weighed_existing_and_deleted() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let plain = product(
        &mut db,
        &owner,
        "Kẹo",
        false,
        vec![unit("gói", 1000, 2_000, &[])],
    );
    let coded = product(
        &mut db,
        &owner,
        "Nước suối",
        false,
        vec![unit("chai", 1000, 5_000, &["8934567890123"])],
    );
    let meat = product(
        &mut db,
        &owner,
        "Thịt heo",
        true,
        vec![unit("kg", 1000, 120_000, &[])],
    );
    let gone = product(
        &mut db,
        &owner,
        "Hàng cũ",
        false,
        vec![unit("cái", 1000, 1_000, &[])],
    );
    products::delete(&mut db, &owner, &gone.id).unwrap();
    let ids4 = vec![
        plain.units[0].id.clone(),
        coded.units[0].id.clone(),
        meat.units[0].id.clone(),
        gone.units[0].id.clone(),
        "khong-co".to_string(),
        plain.units[0].id.clone(),
    ];
    db.take_events();
    let (assigned, skipped) = assign_internal(&mut db, &owner, &ids4).unwrap();
    assert_eq!(assigned.len(), 1);
    let events = db.take_events();
    assert!(
        events
            .iter()
            .any(|e| e.kind == EventKind::ProductChanged && e.ids.contains(&plain.id)),
        "{events:?}"
    );
    assert_eq!(
        (
            assigned[0].product_id.as_str(),
            assigned[0].unit_id.as_str()
        ),
        (plain.id.as_str(), plain.units[0].id.as_str())
    );
    assert!(valid_ean13(&assigned[0].barcode));
    let reasons: Vec<(&str, &str)> = skipped
        .iter()
        .map(|s| (s.unit_id.as_str(), s.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (coded.units[0].id.as_str(), "đã có mã vạch"),
            (meat.units[0].id.as_str(), "hàng cân dùng tem của cân"),
            (gone.units[0].id.as_str(), "hàng hoặc đơn vị đã xoá"),
            ("khong-co", "không tìm thấy đơn vị"),
        ]
    );
    let p = products::get(&db, &owner, &plain.id).unwrap();
    assert_eq!(p.units[0].barcodes, [assigned[0].barcode.clone()]);
    // Gán lần nữa: đơn vị đã có mã.
    let (assigned, skipped) =
        assign_internal(&mut db, &owner, &[plain.units[0].id.clone()]).unwrap();
    assert!(assigned.is_empty());
    assert_eq!(skipped[0].reason, "đã có mã vạch");
    // Quá 500 đơn vị.
    let many = vec!["x".to_string(); 501];
    assert_eq!(
        field_of(&assign_internal(&mut db, &owner, &many).unwrap_err()),
        Some("unit_ids")
    );
}

#[test]
fn assign_needs_product_edit_not_edit_price() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = product(
        &mut db,
        &owner,
        "Kẹo",
        false,
        vec![unit("gói", 1000, 2_000, &[])],
    );
    let kho = actor_for(&db, &ids.warehouse_user_id);
    assert!(kho.permissions.contains(&Permission::ProductEdit));
    assert!(!kho.permissions.contains(&Permission::ProductEditPrice));
    let (assigned, _) = assign_internal(&mut db, &kho, &[p.units[0].id.clone()]).unwrap();
    assert_eq!(assigned.len(), 1);
    assert!(next_internal(&mut db, &kho).is_ok());
    let ngan = actor_for(&db, &ids.cashier_user_id);
    let denied = |e: CoreError| match e {
        CoreError::PermissionDenied { permission } => permission,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        denied(assign_internal(&mut db, &ngan, &[p.units[0].id.clone()]).unwrap_err()),
        "product.edit"
    );
    assert_eq!(
        denied(next_internal(&mut db, &ngan).unwrap_err()),
        "product.edit"
    );
    // Dữ liệu tem chỉ cần product.view.
    assert_eq!(
        label_items(&db, &ngan, &[p.units[0].id.clone()])
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn assign_fails_when_settings_overlap() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = product(
        &mut db,
        &owner,
        "Kẹo",
        false,
        vec![unit("gói", 1000, 2_000, &[])],
    );
    settings::update(&mut db, &owner, SalesSettings::default()).unwrap();
    // Cài đặt lưu từ trước M6: mã cân mặc định cũ 20–29.
    db.conn()
        .execute(
            "UPDATE settings SET value_json = json_set(value_json, '$.scale.prefixes', \
             json('[\"20\",\"21\",\"22\",\"23\",\"24\",\"25\",\"26\",\"27\",\"28\",\"29\"]')) \
             WHERE key = 'sales'",
            [],
        )
        .unwrap();
    // Không tự sửa cài đặt đã lưu.
    let s = settings::get(&db);
    assert!(s.scale.prefixes.contains(&"29".to_string()));
    assert_eq!(s.internal_prefix, "29");
    let before_seq = count(
        &db,
        "SELECT COUNT(*) FROM doc_sequences WHERE prefix = 'barcode.internal'",
    );
    let e = assign_internal(&mut db, &owner, &[p.units[0].id.clone()]).unwrap_err();
    assert_eq!(field_of(&e), Some("scale.prefixes"));
    let e = next_internal(&mut db, &owner).unwrap_err();
    assert_eq!(field_of(&e), Some("scale.prefixes"));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM product_barcodes"), 0);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM doc_sequences WHERE prefix = 'barcode.internal'"
        ),
        before_seq
    );
    // Lưu lại cài đặt đó cũng báo đúng lỗi.
    assert_eq!(
        field_of(&settings::update(&mut db, &owner, s).unwrap_err()),
        Some("scale.prefixes")
    );
}

#[test]
fn internal_code_not_parsed_as_scale() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Bánh A",
        false,
        vec![unit("cái", 1000, 5_000, &[])],
    );
    // Hàng cân PLU 00123: nếu 29 là tiền tố cân thì mã 29… sẽ bị đọc thành PLU.
    product(
        &mut db,
        &owner,
        "Thịt heo",
        true,
        vec![unit("kg", 1000, 120_000, &[])],
    );
    let (assigned, _) = assign_internal(&mut db, &owner, &[a.units[0].id.clone()]).unwrap();
    let hit = lookup(&db, &owner, LookupKey::Code(&assigned[0].barcode)).unwrap();
    assert_eq!(hit.product_id, a.id);
    assert!(hit.scale.is_none());
    let stranger = format!("290012300100{}", ean13_check_digit("290012300100").unwrap());
    assert_eq!(
        lookup(&db, &owner, LookupKey::Code(&stranger)).unwrap_err(),
        CoreError::NotFound
    );
    // Cùng phần sau với tiền tố cân 20: đọc thành hàng cân PLU 00123.
    let scale = format!("200012300100{}", ean13_check_digit("200012300100").unwrap());
    assert!(
        lookup(&db, &owner, LookupKey::Code(&scale))
            .unwrap()
            .scale
            .is_some()
    );
}

#[test]
fn label_items_keep_order_and_skip_unknown() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Coca lon",
        false,
        vec![
            unit("lon", 1000, 10_000, &["8935049500011", "8935049500028"]),
            unit("thùng", 24_000, 220_000, &[]),
        ],
    );
    let b = product(
        &mut db,
        &owner,
        "Kẹo",
        false,
        vec![unit("gói", 1000, 2_000, &[])],
    );
    let req = vec![
        b.units[0].id.clone(),
        "khong-co".into(),
        a.units[1].id.clone(),
        a.units[0].id.clone(),
    ];
    let items = label_items(&db, &owner, &req).unwrap();
    let got: Vec<(&str, &str, Option<&str>, i64)> = items
        .iter()
        .map(|i| {
            (
                i.product_name.as_str(),
                i.unit_name.as_str(),
                i.barcode.as_deref(),
                i.sale_price,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("Kẹo", "gói", None, 2_000),
            ("Coca lon", "thùng", None, 220_000),
            ("Coca lon", "lon", Some("8935049500011"), 10_000),
        ]
    );
    assert_eq!(items[1].factor_milli, 24_000);
    assert!(
        items
            .iter()
            .all(|i| i.active && i.for_sale && !i.is_weighed)
    );
    assert_eq!(items[0].sku, b.sku);
    let nobody = Actor {
        permissions: Default::default(),
        ..owner.clone()
    };
    assert!(matches!(
        label_items(&db, &nobody, &req).unwrap_err(),
        CoreError::PermissionDenied { .. }
    ));
}
