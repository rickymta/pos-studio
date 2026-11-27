//! Sự kiện miền sinh từ `change_log` sau mỗi lần ghi đã commit (N5).

use std::collections::BTreeSet;

use pos_core::auth::Actor;
use pos_core::auth::devices::{rename_device, revoke_device};
use pos_core::auth::session::{self, Credential};
use pos_core::catalog::customers::{self, NewCustomer};
use pos_core::catalog::products::{self, Product, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::events::{DomainEvent, EventKind, IGNORED_TABLES, table_kind};
use pos_core::import::load_sample;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine};
use pos_core::sales::lookup::{LookupKey, lookup};
use pos_core::sales::printer::{self, PrinterConfig, PrinterKind};
use pos_core::sales::settings::{self, SalesSettings};
use pos_core::testing::{
    SEED_PASSWORD, SeedIds, actor_for, actor_on, add_paired_device, open_shift_for_test,
    post_for_test, seeded_db,
};

fn owner(db: &Db, ids: &SeedIds) -> Actor {
    actor_for(db, &ids.owner_user_id)
}

fn unit(name: &str, price: i64) -> ProductUnitInput {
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
        barcodes: vec![],
    }
}

fn input(name: &str, price: i64) -> ProductInput {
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
        units: vec![unit("chai", price)],
    }
}

/// Đầu vào sửa hàng giữ nguyên đơn vị (theo id) của `p`.
fn input_from(p: &Product) -> ProductInput {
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
                last_purchase_price: Some(u.last_purchase_price),
                for_purchase: u.for_purchase,
                for_sale: u.for_sale,
                is_default_purchase: u.is_default_purchase,
                is_default_sale: u.is_default_sale,
                barcodes: u.barcodes.clone(),
            })
            .collect(),
    }
}

fn product(db: &mut Db, actor: &Actor, name: &str, price: i64) -> Product {
    products::create(db, actor, input(name, price)).unwrap()
}

fn stock_in(db: &mut Db, actor: &Actor, product_id: &str, qty: i64) {
    post_for_test(
        db,
        actor,
        Movement {
            product_id,
            lot: LotRef::None,
            qty_delta_milli: qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(qty * 5),
        },
    );
}

fn line(p: &Product, qty_milli: i64) -> CheckoutLine {
    CheckoutLine {
        product_id: p.id.clone(),
        unit_id: p.units[0].id.clone(),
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

fn kinds(events: &[DomainEvent]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.as_str()).collect()
}

fn find(events: &[DomainEvent], kind: EventKind) -> &DomainEvent {
    events
        .iter()
        .find(|e| e.kind == kind)
        .unwrap_or_else(|| panic!("thiếu {}: {:?}", kind.as_str(), kinds(events)))
}

fn ids_of(e: &DomainEvent) -> BTreeSet<String> {
    e.ids.iter().cloned().collect()
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn every_synced_table_maps_to_event_or_is_ignored() {
    let db = Db::open_in_memory().unwrap();
    let tables: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let mut synced = 0;
    for t in tables {
        // Bảng đồng bộ = có trigger change_log (như every_business_table_has_sync_columns_and_triggers).
        let has_trigger: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
                [format!("{t}_cl_ins")],
                |r| r.get(0),
            )
            .unwrap();
        if has_trigger == 0 {
            assert!(table_kind(&t).is_none(), "{t} là bảng cục bộ nhưng có kind");
            continue;
        }
        synced += 1;
        assert!(
            table_kind(&t).is_some() || IGNORED_TABLES.contains(&t.as_str()),
            "bảng đồng bộ {t} chưa dịch ra sự kiện nào (thêm vào events::table_kind hoặc IGNORED_TABLES)"
        );
        assert!(
            !(table_kind(&t).is_some() && IGNORED_TABLES.contains(&t.as_str())),
            "{t} vừa có kind vừa bị bỏ qua"
        );
    }
    assert_eq!(synced, 33);
}

#[test]
fn product_update_emits_product_and_price_only_when_price_changes() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    let p = product(&mut db, &owner, "Nước suối", 5_000);
    let created = db.take_events();
    assert_eq!(
        ids_of(find(&created, EventKind::ProductChanged)),
        set(&[&p.id])
    );
    assert_eq!(
        ids_of(find(&created, EventKind::PriceChanged)),
        set(&[&p.id])
    );

    let mut renamed = input_from(&p);
    renamed.name = "Nước suối Lavie".into();
    let p = products::update(&mut db, &owner, &p.id, renamed).unwrap();
    let ev = db.take_events();
    assert_eq!(kinds(&ev), vec!["product.changed"], "{ev:?}");
    assert_eq!(ev[0].ids, vec![p.id.clone()]);
    assert!(!ev[0].truncated);

    let mut repriced = input_from(&p);
    repriced.units[0].sale_price = 6_000;
    products::update(&mut db, &owner, &p.id, repriced).unwrap();
    let ev = db.take_events();
    assert_eq!(
        kinds(&ev),
        vec!["product.changed", "price.changed"],
        "{ev:?}"
    );
    assert_eq!(ids_of(find(&ev, EventKind::PriceChanged)), set(&[&p.id]));
}

#[test]
fn checkout_emits_invoice_stock_cash_events() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let p1 = product(&mut db, &owner, "Nước suối", 5_000);
    let p2 = product(&mut db, &owner, "Bánh mì", 10_000);
    stock_in(&mut db, &owner, &p1.id, 10_000);
    stock_in(&mut db, &owner, &p2.id, 10_000);
    open_shift_for_test(&mut db, &cashier, 0);
    db.take_events();

    let r = invoices::checkout(
        &mut db,
        &cashier,
        sale(vec![line(&p1, 2_000), line(&p2, 1_000)], 20_000),
    )
    .unwrap();
    let ev = db.take_events();
    assert_eq!(
        ids_of(find(&ev, EventKind::InvoiceChanged)),
        set(&[&r.invoice.id])
    );
    assert_eq!(
        ids_of(find(&ev, EventKind::StockChanged)),
        set(&[&p1.id, &p2.id])
    );
    find(&ev, EventKind::CashChanged);
    assert!(
        !ev.iter().any(|e| e.kind == EventKind::ShiftChanged),
        "{:?}",
        kinds(&ev)
    );
    let mut seen = BTreeSet::new();
    for e in &ev {
        assert!(seen.insert(e.kind.as_str()), "{} hai lần", e.kind.as_str());
        assert_eq!(e.origin_device_id, ids.device_id);
    }
}

#[test]
fn settings_event_carries_keys() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    db.take_events();
    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            allow_sell_beyond_stock: false,
            ..SalesSettings::default()
        },
    )
    .unwrap();
    let ev = db.take_events();
    assert_eq!(kinds(&ev), vec!["settings.changed"], "{ev:?}");
    assert_eq!(ev[0].ids, vec!["sales".to_string()]);

    printer::set_for_device(
        &mut db,
        &owner,
        PrinterConfig {
            kind: PrinterKind::Network,
            address: "192.168.1.50:9100".into(),
            ..PrinterConfig::default()
        },
    )
    .unwrap();
    let ev = db.take_events();
    assert_eq!(kinds(&ev), vec!["settings.changed"], "{ev:?}");
    assert_eq!(ev[0].ids, vec![format!("printer.{}", ids.device_id)]);
}

#[test]
fn revoke_emits_device_revoked() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    let (d, _) = add_paired_device(&mut db, "Quầy 1");
    db.take_events();

    rename_device(&mut db, &owner, &d, "Quầy thu ngân").unwrap();
    let ev = db.take_events();
    assert_eq!(kinds(&ev), vec!["device.changed"], "{ev:?}");
    assert_eq!(ev[0].ids, vec![d.clone()]);

    revoke_device(&mut db, &owner, &d, chrono::Utc::now().timestamp_millis()).unwrap();
    let ev = db.take_events();
    assert_eq!(
        kinds(&ev),
        vec!["device.changed", "device.revoked"],
        "{ev:?}"
    );
    assert_eq!(find(&ev, EventKind::DeviceRevoked).ids, vec![d.clone()]);
    assert_eq!(find(&ev, EventKind::DeviceChanged).ids, vec![d]);
}

#[test]
fn origin_device_and_seq_are_set() {
    let (mut db, ids) = seeded_db();
    let (d, _) = add_paired_device(&mut db, "Quầy 1");
    db.take_events();
    let on_d = actor_on(&db, &ids.owner_user_id, &d);
    let new_customer = |name: &str| NewCustomer {
        code: None,
        name: name.into(),
        phone: None,
        address: None,
        note: None,
    };
    let c1 = customers::create(&mut db, &on_d, new_customer("Chị Lan")).unwrap();
    let first = db.take_events();
    let e1 = find(&first, EventKind::CustomerChanged);
    assert_eq!(e1.ids, vec![c1.id.clone()]);
    assert_eq!(e1.origin_device_id, d);
    assert!(e1.seq > 0);

    let on_main = owner(&db, &ids);
    customers::create(&mut db, &on_main, new_customer("Anh Tư")).unwrap();
    let second = db.take_events();
    let e2 = find(&second, EventKind::CustomerChanged);
    assert_eq!(e2.origin_device_id, ids.device_id);
    assert!(e2.seq > e1.seq, "{} > {}", e2.seq, e1.seq);
}

#[test]
fn failed_write_emits_nothing() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    let p = product(&mut db, &owner, "Nước suối", 5_000);
    settings::update(
        &mut db,
        &owner,
        SalesSettings {
            allow_sell_beyond_stock: false,
            ..SalesSettings::default()
        },
    )
    .unwrap();
    open_shift_for_test(&mut db, &owner, 0);
    db.take_events();

    let e = invoices::checkout(&mut db, &owner, sale(vec![line(&p, 1_000)], 5_000)).unwrap_err();
    assert!(matches!(e, CoreError::StockInsufficient { .. }), "{e:?}");
    assert!(db.take_events().is_empty());
    assert!(!db.take_overflowed());
}

#[test]
fn large_import_is_truncated() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    db.take_events();
    db.set_event_id_limit_for_test(50);
    let report = load_sample(&mut db, &owner, chrono::Local::now().date_naive()).unwrap();
    assert!(report.ok);
    let ev = db.take_events();
    let products: Vec<_> = ev
        .iter()
        .filter(|e| e.kind == EventKind::ProductChanged)
        .collect();
    assert!(!products.is_empty(), "{:?}", kinds(&ev));
    for e in products {
        assert!(e.truncated, "{e:?}");
        assert!(e.ids.is_empty());
    }
}

#[test]
fn outbox_overflow_sets_flag() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    db.take_events();
    assert!(!db.take_overflowed());
    let c = customers::create(
        &mut db,
        &owner,
        NewCustomer {
            code: None,
            name: "Khách 0".into(),
            phone: None,
            address: None,
            note: None,
        },
    )
    .unwrap();
    for i in 1..=1_000 {
        customers::update(
            &mut db,
            &owner,
            &c.id,
            customers::CustomerPatch {
                name: Some(format!("Khách {i}")),
                ..Default::default()
            },
        )
        .unwrap();
    }
    assert!(db.take_overflowed());
    assert!(db.take_events().is_empty());
    assert!(!db.take_overflowed(), "cờ bị xoá sau khi lấy");
}

#[test]
fn reads_and_local_writes_emit_nothing() {
    let (mut db, ids) = seeded_db();
    let owner = owner(&db, &ids);
    let p = product(&mut db, &owner, "Nước suối", 5_000);
    db.take_events();

    let now = chrono::Utc::now().timestamp_millis();
    let s = session::login(
        &mut db,
        &ids.device_token,
        "thu_ngan",
        Credential::Password(SEED_PASSWORD.into()),
        now,
    )
    .unwrap();
    let cashier = session::authenticate(&mut db, &ids.device_token, &s.session_token, now).unwrap();
    lookup(
        &db,
        &cashier,
        LookupKey::Product {
            product_id: &p.id,
            unit_id: None,
        },
    )
    .unwrap();
    assert!(db.take_events().is_empty());
    assert!(!db.take_overflowed());
}
