use std::time::Instant;

use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::catalog::search::{self, ProductQuery};
use pos_core::catalog::{categories, industries};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::testing::{actor_for, seeded_db};
use pos_core::text::{normalize_barcode, normalize_search};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

/// Đơn vị cơ bản bán được và nhập được, mặc định cả hai.
fn base_unit(name: &str, price: i64, barcodes: &[&str]) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: 1000,
        sale_price: price,
        last_purchase_price: Some(price / 2),
        for_purchase: true,
        for_sale: true,
        is_default_purchase: true,
        is_default_sale: true,
        barcodes: barcodes.iter().map(|s| s.to_string()).collect(),
    }
}

fn simple(name: &str, barcodes: &[&str]) -> ProductInput {
    ProductInput {
        sku: None,
        name: name.into(),
        category_id: None,
        brand: None,
        base_unit: "chai".into(),
        track_lot: false,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![base_unit("chai", 10_000, barcodes)],
    }
}

fn coca() -> ProductInput {
    let mut p = simple("Coca Cola", &["8935049500469"]);
    p.brand = Some("Coca".into());
    p.units = vec![
        ProductUnitInput {
            id: None,
            name: "chai".into(),
            factor_milli: 1000,
            sale_price: 10_000,
            last_purchase_price: Some(7_000),
            for_purchase: false,
            for_sale: true,
            is_default_purchase: false,
            is_default_sale: true,
            barcodes: vec!["8935049500469".into()],
        },
        ProductUnitInput {
            id: None,
            name: "lốc".into(),
            factor_milli: 6000,
            sale_price: 58_000,
            last_purchase_price: Some(0),
            for_purchase: false,
            for_sale: true,
            is_default_purchase: false,
            is_default_sale: false,
            barcodes: vec![],
        },
        ProductUnitInput {
            id: None,
            name: "thùng".into(),
            factor_milli: 24000,
            sale_price: 230_000,
            last_purchase_price: Some(160_000),
            for_purchase: true,
            for_sale: false,
            is_default_purchase: true,
            is_default_sale: false,
            barcodes: vec!["18935049500466".into()],
        },
    ];
    p
}

#[test]
fn normalize_search_vietnamese() {
    assert_eq!(normalize_search("  Đường  Biên Hoà "), "duong bien hoa");
    assert_eq!(normalize_search("SỮA Ông Thọ"), "sua ong tho");
}

#[test]
fn normalize_barcode_upc_to_ean() {
    assert_eq!(normalize_barcode(" 036000291452 "), "0036000291452");
    assert_eq!(normalize_barcode("8934563138165"), "8934563138165");
    // Không phải 12 chữ số thì giữ nguyên.
    assert_eq!(normalize_barcode("12345678901a"), "12345678901a");
}

#[test]
fn create_product_with_carton_and_bottle_units() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let created = products::create(&mut db, &owner, coca()).unwrap();
    assert_eq!(created.sku, "SP000001");
    let p = products::get(&db, &owner, &created.id).unwrap();
    assert_eq!(p.units.len(), 3);
    let by = |n: &str| p.units.iter().find(|u| u.name == n).unwrap();
    let chai = by("chai");
    assert_eq!(chai.factor_milli, 1000);
    assert!(chai.is_default_sale && chai.for_sale && !chai.for_purchase);
    assert_eq!(chai.barcodes, vec!["8935049500469".to_string()]);
    let loc = by("lốc");
    assert_eq!(loc.factor_milli, 6000);
    assert!(loc.for_sale && !loc.is_default_sale && !loc.is_default_purchase);
    let thung = by("thùng");
    assert_eq!(thung.factor_milli, 24000);
    assert!(thung.is_default_purchase && thung.for_purchase && !thung.for_sale);
    assert_eq!(thung.last_purchase_price, 160_000);
    assert_eq!(thung.barcodes, vec!["18935049500466".to_string()]);
    assert!(p.images.is_empty());
    assert_eq!(p.primary_image_id, None);

    // Sinh mã kế tiếp.
    let second = products::create(&mut db, &owner, simple("Pepsi", &[])).unwrap();
    assert_eq!(second.sku, "SP000002");
}

#[test]
fn unit_rules_enforced() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);

    // Không có đơn vị 1000.
    let mut p = simple("A", &[]);
    p.units[0].factor_milli = 2000;
    let err = products::create(&mut db, &owner, p).unwrap_err();
    assert_eq!(field_of(&err), Some("units"), "{err:?}");

    // Hai default_sale.
    let mut p = coca();
    p.units[1].is_default_sale = true;
    let err = products::create(&mut db, &owner, p).unwrap_err();
    assert_eq!(field_of(&err), Some("units"), "{err:?}");

    // default_purchase trên đơn vị không for_purchase.
    let mut p = coca();
    p.units[0].is_default_purchase = true;
    p.units[2].is_default_purchase = false;
    let err = products::create(&mut db, &owner, p).unwrap_err();
    assert_eq!(field_of(&err), Some("units"), "{err:?}");

    // factor 0.
    let mut p = coca();
    p.units[1].factor_milli = 0;
    let err = products::create(&mut db, &owner, p).unwrap_err();
    assert_eq!(field_of(&err), Some("units"), "{err:?}");

    // Trùng tên đơn vị, trùng factor.
    let mut p = coca();
    p.units[1].name = "chai".into();
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("units")
    );
    let mut p = coca();
    p.units[1].factor_milli = 24000;
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("units")
    );

    // Tên đơn vị cơ bản khác base_unit.
    let mut p = simple("B", &[]);
    p.base_unit = "lon".into();
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("units")
    );

    // Giá ngoài khoảng.
    let mut p = simple("C", &[]);
    p.units[0].sale_price = 1_000_000_000_001;
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("units")
    );

    // Tên, base_unit.
    let mut p = simple("", &[]);
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p.clone()).unwrap_err()),
        Some("name")
    );
    p.name = "x".repeat(201);
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("name")
    );
    let mut p = simple("D", &[]);
    p.base_unit = "".into();
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("base_unit")
    );

    // Mã vạch rỗng sau chuẩn hoá.
    let p = simple("E", &["   "]);
    assert_eq!(
        field_of(&products::create(&mut db, &owner, p).unwrap_err()),
        Some("barcodes")
    );

    // Không có gì được ghi.
    assert!(
        search::search_products(&db, &owner, ProductQuery::default())
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn duplicate_barcode_reports_owner_and_soft_deleted_is_reusable() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = products::create(&mut db, &owner, simple("A", &["8934563138165"])).unwrap();
    let err = products::create(&mut db, &owner, simple("B", &["8934563138165"])).unwrap_err();
    match err {
        CoreError::DuplicateBarcode {
            barcode,
            product_id,
            product_name,
        } => {
            assert_eq!(barcode, "8934563138165");
            assert_eq!(product_id, a.id);
            assert_eq!(product_name, "A");
        }
        other => panic!("{other:?}"),
    }
    products::delete(&mut db, &owner, &a.id).unwrap();
    let b = products::create(&mut db, &owner, simple("B", &["8934563138165"])).unwrap();
    assert_eq!(b.units[0].barcodes, vec!["8934563138165".to_string()]);
    assert_eq!(
        products::get(&db, &owner, &a.id).unwrap_err(),
        CoreError::NotFound
    );
}

#[test]
fn duplicate_barcode_across_units_of_same_product_rejected() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut p = coca();
    p.units[2].barcodes = vec!["8935049500469".into()];
    let err = products::create(&mut db, &owner, p).unwrap_err();
    assert!(matches!(err, CoreError::DuplicateBarcode { .. }), "{err:?}");
}

#[test]
fn upc_and_ean_forms_find_same_product() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = products::create(&mut db, &owner, simple("Kẹo", &["036000291452"])).unwrap();
    assert_eq!(p.units[0].barcodes, vec!["0036000291452".to_string()]);
    let a = search::lookup_barcode(&db, &owner, "0036000291452")
        .unwrap()
        .unwrap();
    let b = search::lookup_barcode(&db, &owner, "036000291452")
        .unwrap()
        .unwrap();
    assert_eq!(a.unit_id, b.unit_id);
    assert_eq!(a.product_id, p.id);
    assert_eq!(a.product_name, "Kẹo");
    assert_eq!(a.sale_price, 10_000);
    assert_eq!(a.factor_milli, 1000);
    assert!(
        search::lookup_barcode(&db, &owner, "0000")
            .unwrap()
            .is_none()
    );
}

fn names(db: &Db, actor: &pos_core::auth::Actor, q: &str) -> Vec<String> {
    search::search_products(
        db,
        actor,
        ProductQuery {
            q: Some(q.into()),
            ..Default::default()
        },
    )
    .unwrap()
    .items
    .into_iter()
    .map(|i| i.name)
    .collect()
}

#[test]
fn search_without_diacritics_and_prefix() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    for n in ["Sữa Ông Thọ", "Sữa tươi Vinamilk", "Đường Biên Hoà"] {
        products::create(&mut db, &owner, simple(n, &[])).unwrap();
    }
    assert_eq!(names(&db, &owner, "sua ong"), vec!["Sữa Ông Thọ"]);
    assert_eq!(names(&db, &owner, "SUA").len(), 2);
    assert_eq!(names(&db, &owner, "đuong"), vec!["Đường Biên Hoà"]);
    assert_eq!(names(&db, &owner, "duong bi"), vec!["Đường Biên Hoà"]);
    // Ký tự đặc biệt không làm hỏng truy vấn FTS.
    assert!(names(&db, &owner, "\"sua*").len() <= 2);
    assert!(names(&db, &owner, "-").is_empty());
    // Tìm theo sku.
    assert_eq!(names(&db, &owner, "sp000003"), vec!["Đường Biên Hoà"]);
}

#[test]
fn search_exact_barcode_first() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    products::create(&mut db, &owner, simple("Nước A", &["111"])).unwrap();
    let second = products::create(&mut db, &owner, simple("Nước B", &["222"])).unwrap();
    let page = search::search_products(
        &db,
        &owner,
        ProductQuery {
            q: Some("222".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.items[0].id, second.id);
    assert_eq!(page.items[0].default_sale_unit_name, "chai");
    assert_eq!(page.items[0].default_sale_price, 10_000);
}

#[test]
fn search_paging_filters_and_categories() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let ind = industries::create(&mut db, &owner, "Đồ uống", None).unwrap();
    let root = categories::create(
        &mut db,
        &owner,
        categories::NewCategory {
            industry_id: ind.id.clone(),
            parent_id: None,
            name: "Bia".into(),
            sort: None,
        },
    )
    .unwrap();
    let child = categories::create(
        &mut db,
        &owner,
        categories::NewCategory {
            industry_id: ind.id.clone(),
            parent_id: Some(root.id.clone()),
            name: "Bia lon".into(),
            sort: None,
        },
    )
    .unwrap();
    for i in 0..5 {
        let mut p = simple(&format!("Bia {i}"), &[]);
        p.category_id = Some(if i % 2 == 0 {
            root.id.clone()
        } else {
            child.id.clone()
        });
        products::create(&mut db, &owner, p).unwrap();
    }
    let mut inactive = simple("Bia ngừng", &[]);
    inactive.active = false;
    products::create(&mut db, &owner, inactive).unwrap();
    products::create(&mut db, &owner, simple("Không danh mục", &[])).unwrap();

    let count = |q: ProductQuery| search::search_products(&db, &owner, q).unwrap().items.len();
    // Danh mục gốc gồm cả con.
    assert_eq!(
        count(ProductQuery {
            category_id: Some(root.id.clone()),
            ..Default::default()
        }),
        5
    );
    assert_eq!(
        count(ProductQuery {
            category_id: Some(child.id.clone()),
            ..Default::default()
        }),
        2
    );
    assert_eq!(
        count(ProductQuery {
            industry_id: Some(ind.id.clone()),
            ..Default::default()
        }),
        5
    );
    assert_eq!(
        count(ProductQuery {
            active: Some(false),
            ..Default::default()
        }),
        1
    );

    // Phân trang keyset không có q.
    let mut seen = vec![];
    let mut cursor = None;
    loop {
        let page = search::search_products(
            &db,
            &owner,
            ProductQuery {
                cursor: cursor.clone(),
                limit: 3,
                ..Default::default()
            },
        )
        .unwrap();
        seen.extend(page.items.into_iter().map(|i| i.name));
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(seen.len(), 7);
    let mut sorted = seen.clone();
    sorted.sort_by_key(|n| normalize_search(n));
    assert_eq!(seen, sorted);

    // Phân trang có q (offset cursor), mã vạch đứng đầu.
    let mut seen = vec![];
    let mut cursor = None;
    loop {
        let page = search::search_products(
            &db,
            &owner,
            ProductQuery {
                q: Some("bia".into()),
                cursor: cursor.clone(),
                limit: 2,
                ..Default::default()
            },
        )
        .unwrap();
        seen.extend(page.items.into_iter().map(|i| i.name));
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert_eq!(seen.len(), 6);
    let mut dedup = seen.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), 6);

    let err = search::search_products(
        &db,
        &owner,
        ProductQuery {
            q: Some("bia".into()),
            cursor: Some("!!".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("cursor"));
    let err = search::search_products(
        &db,
        &owner,
        ProductQuery {
            cursor: Some("!!".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("cursor"));
}

#[test]
fn weighed_product_requires_unique_plu() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut p = simple("Thịt", &[]);
    p.base_unit = "kg".into();
    p.units[0].name = "kg".into();
    p.is_weighed = true;
    let err = products::create(&mut db, &owner, p.clone()).unwrap_err();
    assert_eq!(field_of(&err), Some("scale_plu"));
    p.scale_plu = Some("12".into());
    let err = products::create(&mut db, &owner, p.clone()).unwrap_err();
    assert_eq!(field_of(&err), Some("scale_plu"));
    p.scale_plu = Some("1234".into());
    products::create(&mut db, &owner, p.clone()).unwrap();
    p.name = "Cá".into();
    assert_eq!(
        products::create(&mut db, &owner, p).unwrap_err(),
        CoreError::DuplicateScalePlu
    );
    // Không phải hàng cân thì không được có plu.
    let mut q = simple("Gói", &[]);
    q.scale_plu = Some("1234".into());
    assert_eq!(
        field_of(&products::create(&mut db, &owner, q).unwrap_err()),
        Some("scale_plu")
    );
}

#[test]
fn sku_duplicates_rejected() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut a = simple("A", &[]);
    a.sku = Some("ABC".into());
    products::create(&mut db, &owner, a.clone()).unwrap();
    a.name = "B".into();
    a.sku = Some("abc".into());
    assert_eq!(
        products::create(&mut db, &owner, a).unwrap_err(),
        CoreError::DuplicateSku
    );
}

#[test]
fn price_change_needs_permission_and_is_audited() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    let p = products::create(&mut db, &owner, simple("Nước", &["999"])).unwrap();

    let mut input = simple("Nước", &["999"]);
    input.units[0].id = Some(p.units[0].id.clone());
    input.units[0].sale_price = 12_000;
    let err = products::update(&mut db, &kho, &p.id, input.clone()).unwrap_err();
    assert!(
        matches!(&err, CoreError::PermissionDenied { permission } if permission == "product.edit_price"),
        "{err:?}"
    );

    // Thủ kho vẫn sửa được các trường khác (giá giữ nguyên).
    let mut same = simple("Nước suối", &["999"]);
    same.units[0].id = Some(p.units[0].id.clone());
    let updated = products::update(&mut db, &kho, &p.id, same).unwrap();
    assert_eq!(updated.name, "Nước suối");

    let updated = products::update(&mut db, &owner, &p.id, input).unwrap();
    assert_eq!(updated.units[0].sale_price, 12_000);
    let (before, after): (String, String) = db
        .conn()
        .query_row(
            "SELECT before_json, after_json FROM audit_log WHERE action = 'product.price'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(before.contains("10000"), "{before}");
    assert!(after.contains("12000"), "{after}");
}

#[test]
fn update_replaces_units_and_barcodes() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = products::create(&mut db, &owner, coca()).unwrap();

    // Giữ chai (đổi mã vạch), bỏ lốc, thùng nhận mã vạch cũ của chai.
    let chai = p.units.iter().find(|u| u.name == "chai").unwrap();
    let thung = p.units.iter().find(|u| u.name == "thùng").unwrap();
    let mut input = coca();
    input.units.remove(1);
    input.units[0].id = Some(chai.id.clone());
    input.units[0].barcodes = vec!["5000000000001".into()];
    input.units[1].id = Some(thung.id.clone());
    input.units[1].barcodes = vec!["8935049500469".into()];
    let updated = products::update(&mut db, &owner, &p.id, input).unwrap();
    assert_eq!(updated.units.len(), 2);
    assert_eq!(updated.sku, p.sku);
    let hit = search::lookup_barcode(&db, &owner, "8935049500469")
        .unwrap()
        .unwrap();
    assert_eq!(hit.unit_id, thung.id);
    assert!(
        search::lookup_barcode(&db, &owner, "18935049500466")
            .unwrap()
            .is_none()
    );

    // Đơn vị lạ id.
    let mut bad = coca();
    bad.units[0].id = Some("khong-co".into());
    assert_eq!(
        field_of(&products::update(&mut db, &owner, &p.id, bad).unwrap_err()),
        Some("units")
    );
}

#[test]
fn product_permissions() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let ngan = actor_for(&db, &ids.cashier_user_id);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    assert!(matches!(
        products::create(&mut db, &ngan, simple("X", &[])).unwrap_err(),
        CoreError::PermissionDenied { .. }
    ));
    let p = products::create(&mut db, &kho, simple("X", &[])).unwrap();
    assert!(products::get(&db, &ngan, &p.id).is_ok());
    assert!(matches!(
        products::delete(&mut db, &kho, &p.id).unwrap_err(),
        CoreError::PermissionDenied { .. }
    ));
    products::delete(&mut db, &owner, &p.id).unwrap();
}

#[test]
fn product_changes_are_logged() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = products::create(&mut db, &owner, simple("Log", &["777"])).unwrap();
    let n = |t: &str| -> i64 {
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM change_log WHERE table_name = ?1",
                [t],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert!(n("products") >= 1 && n("product_units") >= 1 && n("product_barcodes") >= 1);
    // FTS không có trigger change_log.
    assert_eq!(n("product_search"), 0);
    products::delete(&mut db, &owner, &p.id).unwrap();
    assert!(
        names(&db, &owner, "log").is_empty(),
        "xoá sản phẩm phải gỡ khỏi FTS"
    );
}

#[test]
#[ignore = "đo hiệu năng, chạy với --release"]
fn search_perf_20k() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let words = [
        "sua", "tuoi", "duong", "bia", "nuoc", "mam", "banh", "keo", "gao", "dau", "tra", "ca",
        "phe", "xa", "bong",
    ];
    // Chèn trực tiếp bằng SQL để dựng 20.000 dòng nhanh; barcodes và FTS dựng đủ như thật.
    let store_id = ids.store_id.clone();
    db.write(&owner, |ctx| {
        let s = ctx.stamp();
        for i in 0..20_000usize {
            let name = format!(
                "{} {} {} {}",
                words[i % 15],
                words[(i / 15) % 15],
                words[(i / 225) % 15],
                i
            );
            let sku = format!("SP{i:06}");
            let pid = format!("p{i:08}");
            let uid = format!("u{i:08}");
            let search_text = normalize_search(&format!("{name} {sku}"));
            ctx.tx.execute(
                "INSERT INTO products(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, sku, name, search_text, base_unit) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, 'cái')",
                rusqlite::params![
                    &pid,
                    &store_id,
                    &s.now,
                    &s.row_version,
                    &s.device_id,
                    &sku,
                    &name,
                    &search_text
                ],
            )?;
            ctx.tx.execute(
                "INSERT INTO product_units(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, product_id, name, factor_milli, sale_price, is_default_sale, \
                 is_default_purchase) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, 'cái', 1000, 5000, 1, 1)",
                rusqlite::params![&uid, &store_id, &s.now, &s.row_version, &s.device_id, &pid],
            )?;
            for k in 0..2 {
                let code = format!("893{:010}", i * 2 + k);
                ctx.tx.execute(
                    "INSERT INTO product_barcodes(id, store_id, created_at, updated_at, \
                     row_version, updated_by_device, barcode, product_id, unit_id) \
                     VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![
                        &format!("b{i:08}{k}"),
                        &store_id,
                        &s.now,
                        &s.row_version,
                        &s.device_id,
                        &code,
                        &pid,
                        &uid,
                    ],
                )?;
            }
            ctx.tx.execute(
                "INSERT INTO product_search(product_id, search_text) VALUES (?1, ?2)",
                rusqlite::params![&pid, &search_text],
            )?;
        }
        Ok(())
    })
    .unwrap();

    let runs = 200u32;
    let t = Instant::now();
    for i in 0..runs {
        let code = format!("893{:010}", (i as usize * 97) % 40_000);
        let hit = search::lookup_barcode(&db, &owner, &code).unwrap();
        assert!(hit.is_some());
    }
    let barcode_ms = t.elapsed().as_secs_f64() * 1000.0 / runs as f64;

    let queries = [
        "sua",
        "sua tuoi",
        "duong bia",
        "banh keo gao",
        "nuoc mam 1",
        "s",
        "ca phe",
    ];
    let mut total = 0.0;
    let mut worst = 0.0f64;
    let mut n = 0u32;
    for _ in 0..20 {
        for q in queries {
            let t = Instant::now();
            let page = search::search_products(
                &db,
                &owner,
                ProductQuery {
                    q: Some(q.into()),
                    limit: 50,
                    ..Default::default()
                },
            )
            .unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            assert!(!page.items.is_empty(), "{q}");
            total += ms;
            worst = worst.max(ms);
            n += 1;
        }
    }
    let name_ms = total / n as f64;
    println!(
        "search_perf_20k: barcode lookup avg {barcode_ms:.3} ms; name search avg {name_ms:.3} ms (worst {worst:.3} ms) over {n} queries"
    );
    assert!(barcode_ms < 5.0, "tra mã vạch {barcode_ms} ms");
    assert!(name_ms < 50.0, "tìm theo tên {name_ms} ms");
}

/// Đầu vào giống hệt sản phẩm đang lưu (đơn vị khớp theo id, giữ giá nhập).
fn input_of(p: &products::Product) -> ProductInput {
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
            .map(|u| ProductUnitInput {
                id: Some(u.id.clone()),
                name: u.name.clone(),
                factor_milli: u.factor_milli,
                sale_price: u.sale_price,
                last_purchase_price: None,
                for_purchase: u.for_purchase,
                for_sale: u.for_sale,
                is_default_purchase: u.is_default_purchase,
                is_default_sale: u.is_default_sale,
                barcodes: u.barcodes.clone(),
            })
            .collect(),
    }
}

fn denied(e: &CoreError, perm: &str) -> bool {
    matches!(e, CoreError::PermissionDenied { permission } if permission == perm)
}

#[test]
fn sale_price_affecting_changes_need_edit_price() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    let p = products::create(&mut db, &owner, coca()).unwrap();
    let unit = |n: &str| p.units.iter().position(|u| u.name == n).unwrap();
    let (chai, loc, thung) = (unit("chai"), unit("lốc"), unit("thùng"));

    // (a) đổi giá bán của đơn vị có sẵn.
    let mut i = input_of(&p);
    i.units[loc].sale_price += 1000;
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "(a) {e:?}");

    // (b) xoá đơn vị bán.
    let mut i = input_of(&p);
    i.units.remove(loc);
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "(b) {e:?}");

    // (c) thêm đơn vị bán mới (cùng tên/hệ số với đơn vị bị thay thế).
    let mut i = input_of(&p);
    i.units.remove(loc);
    let mut replacement = i.units[0].clone();
    replacement.id = None;
    replacement.name = "lốc".into();
    replacement.factor_milli = 6000;
    replacement.sale_price = 1;
    replacement.is_default_sale = false;
    replacement.barcodes = vec![];
    i.units.push(replacement);
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "(c) {e:?}");

    // (d) bật for_sale trên đơn vị chỉ nhập.
    let mut i = input_of(&p);
    i.units[thung].for_sale = true;
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "(d) {e:?}");

    // (e) đổi đơn vị bán mặc định.
    let mut i = input_of(&p);
    i.units[chai].is_default_sale = false;
    i.units[loc].is_default_sale = true;
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "(e) {e:?}");

    // Thêm đơn vị chỉ nhập thì thủ kho được phép.
    let mut i = input_of(&p);
    i.units.push(ProductUnitInput {
        id: None,
        name: "két".into(),
        factor_milli: 12_000,
        sale_price: 0,
        last_purchase_price: Some(80_000),
        for_purchase: true,
        for_sale: false,
        is_default_purchase: false,
        is_default_sale: false,
        barcodes: vec![],
    });
    let updated = products::update(&mut db, &kho, &p.id, i).unwrap();
    assert_eq!(updated.units.len(), 4);

    // Không có thay đổi nào bị ghi nửa chừng sau các lần từ chối.
    let p2 = products::get(&db, &owner, &p.id).unwrap();
    assert_eq!(p2.units[loc].sale_price, 58_000);

    // Có quyền thì làm được và được ghi audit (kể cả đơn vị thêm/xoá).
    let mut i = input_of(&p2);
    i.units.retain(|u| u.name != "lốc");
    let mut added = i.units[0].clone();
    added.id = None;
    added.name = "gói".into();
    added.factor_milli = 500;
    added.sale_price = 6_000;
    added.is_default_sale = false;
    added.barcodes = vec![];
    i.units.push(added);
    products::update(&mut db, &owner, &p.id, i).unwrap();
    let (before, after): (String, String) = db
        .conn()
        .query_row(
            "SELECT before_json, after_json FROM audit_log WHERE action = 'product.price'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(before.contains("58000"), "{before}");
    assert!(
        after.contains("null") && after.contains("\"gói\""),
        "{after}"
    );
}

#[test]
fn purchase_cost_needs_view_cost_in_core() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut editor = actor_for(&db, &ids.warehouse_user_id);
    editor
        .permissions
        .remove(&pos_core::auth::Permission::ProductViewCost);
    let p = products::create(&mut db, &owner, coca()).unwrap();
    let chai = p.units.iter().position(|u| u.name == "chai").unwrap();

    // Some(khác) bị từ chối.
    let mut i = input_of(&p);
    i.units[chai].last_purchase_price = Some(1);
    let e = products::update(&mut db, &editor, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.view_cost"), "{e:?}");

    // Some(đúng giá trị đang lưu) và None đều giữ nguyên.
    let mut i = input_of(&p);
    i.name = "Coca Cola 2".into();
    i.units[chai].last_purchase_price = Some(7_000);
    products::update(&mut db, &editor, &p.id, i).unwrap();
    let mut i = input_of(&p);
    i.name = "Coca Cola 3".into();
    let u = products::update(&mut db, &editor, &p.id, i).unwrap();
    assert_eq!(u.units[chai].last_purchase_price, 7_000);

    // Đơn vị mới: Some(khác 0) bị từ chối, None thì 0.
    let mut i = input_of(&p);
    i.units.push(ProductUnitInput {
        id: None,
        name: "két".into(),
        factor_milli: 12_000,
        sale_price: 0,
        last_purchase_price: Some(5),
        for_purchase: true,
        for_sale: false,
        is_default_purchase: false,
        is_default_sale: false,
        barcodes: vec![],
    });
    let e = products::update(&mut db, &editor, &p.id, i.clone()).unwrap_err();
    assert!(denied(&e, "product.view_cost"), "{e:?}");
    i.units[3].last_purchase_price = None;
    let u = products::update(&mut db, &editor, &p.id, i).unwrap();
    assert_eq!(u.units[3].last_purchase_price, 0);
}

#[test]
fn factor_and_barcode_moves_need_edit_price() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    let p = products::create(&mut db, &owner, coca()).unwrap();
    let unit = |n: &str| p.units.iter().position(|u| u.name == n).unwrap();
    let (chai, loc, thung) = (unit("chai"), unit("lốc"), unit("thùng"));

    // Đổi hệ số quy đổi của đơn vị đang bán.
    let mut i = input_of(&p);
    i.units[loc].factor_milli = 5000;
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "factor {e:?}");

    // Chuyển mã vạch từ thùng (chỉ nhập) sang chai (đang bán).
    let mut i = input_of(&p);
    let code = i.units[thung].barcodes.remove(0);
    i.units[chai].barcodes.push(code.clone());
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "move to sale {e:?}");

    // Chuyển mã vạch từ chai (đang bán) sang thùng.
    let mut i = input_of(&p);
    let code2 = i.units[chai].barcodes.remove(0);
    i.units[thung].barcodes.push(code2);
    let e = products::update(&mut db, &kho, &p.id, i).unwrap_err();
    assert!(denied(&e, "product.edit_price"), "move from sale {e:?}");

    // Thêm mã vạch mới vào chai thì được.
    let mut i = input_of(&p);
    i.units[chai].barcodes.push("4006381333931".into());
    products::update(&mut db, &kho, &p.id, i).unwrap();

    // Chủ làm được cả hai và có audit.
    let p2 = products::get(&db, &owner, &p.id).unwrap();
    let mut i = input_of(&p2);
    i.units[loc].factor_milli = 5000;
    let code = i.units[thung].barcodes.remove(0);
    i.units[chai].barcodes.push(code);
    products::update(&mut db, &owner, &p.id, i).unwrap();
    let after: String = db
        .conn()
        .query_row(
            "SELECT after_json FROM audit_log WHERE action = 'product.price'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(after.contains("5000"), "{after}");
    assert!(after.contains("barcode"), "{after}");
}

#[test]
fn for_sale_turned_off_is_audited_without_permission() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    let p = products::create(&mut db, &owner, coca()).unwrap();
    let loc = p.units.iter().position(|u| u.name == "lốc").unwrap();
    let mut i = input_of(&p);
    i.units[loc].for_sale = false;
    products::update(&mut db, &kho, &p.id, i).unwrap();
    let before: String = db
        .conn()
        .query_row(
            "SELECT before_json FROM audit_log WHERE action = 'product.price'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(before.contains("\"for_sale\":true"), "{before}");
}
