use chrono::NaiveDate;
use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{self, LotRef, Movement, MovementKind};
use pos_core::inventory::settings::{self, InventorySettings};
use pos_core::inventory::stock::{
    self, ExpiringQuery, LotStatus, StockQuery, expiring_on, ledger_page, list_stock,
    product_lots_on,
};
use pos_core::testing::{actor_for, post_for_test, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn unit(name: &str, factor: i64, sale: bool, purchase: bool) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: 10_000,
        last_purchase_price: Some(5_000),
        for_purchase: purchase,
        for_sale: sale,
        is_default_purchase: purchase && factor == 1000,
        is_default_sale: sale && factor == 1000,
        barcodes: vec![],
    }
}

fn input(name: &str, track_lot: bool, min: i64) -> ProductInput {
    ProductInput {
        sku: None,
        name: name.into(),
        category_id: None,
        brand: None,
        base_unit: "chai".into(),
        track_lot,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: min,
        description: None,
        active: true,
        units: vec![unit("chai", 1000, true, true)],
    }
}

fn make(db: &mut Db, actor: &Actor, name: &str, track_lot: bool) -> String {
    products::create(db, actor, input(name, track_lot, 0))
        .unwrap()
        .id
}

fn mv<'a>(product_id: &'a str, lot: LotRef, qty: i64, amount: Option<i64>) -> Movement<'a> {
    Movement {
        product_id,
        lot,
        qty_delta_milli: qty,
        kind: if qty > 0 {
            MovementKind::Purchase
        } else {
            MovementKind::PurchaseReturn
        },
        ref_type: "test",
        ref_id: "ref-1",
        ref_line_id: None,
        amount,
    }
}

fn by_expiry(expiry: &str) -> LotRef {
    LotRef::ByExpiry {
        lot_no: None,
        expiry_date: expiry.into(),
    }
}

fn post_err(db: &mut Db, actor: &Actor, m: Movement) -> CoreError {
    db.write(actor, |ctx| ledger::post(ctx, &m)).unwrap_err()
}

fn cost_row(db: &Db, product_id: &str) -> (i64, i64, i64) {
    db.conn()
        .query_row(
            "SELECT qty_milli, value, last_unit_cost FROM product_cost WHERE product_id = ?1",
            [product_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[test]
fn opening_then_purchase_updates_lot_and_cost() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Nước suối", false);
    let a = post_for_test(
        &mut db,
        &owner,
        Movement {
            kind: MovementKind::Opening,
            ..mv(&p, LotRef::None, 24_000, Some(240_000))
        },
    );
    assert_eq!(a.value_delta, 240_000);
    assert_eq!(a.lot_id, None);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 24_000, Some(264_000)));
    assert_eq!(cost_row(&db, &p), (48_000, 504_000, 11_000));
    let lot_qty: i64 = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM stock_lots WHERE product_id = ?1 AND lot_id IS NULL",
            [&p],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(lot_qty, 48_000);
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());

    // Xuất: giá vốn bình quân 10.500/chai.
    let out = post_for_test(&mut db, &owner, mv(&p, LotRef::None, -4_000, None));
    assert_eq!(out.value_delta, -42_000);
    assert_eq!(cost_row(&db, &p), (44_000, 462_000, 11_000));
}

#[test]
fn lot_product_requires_lot_and_creates_by_expiry() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Sữa", true);
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, 1_000, Some(1_000)));
    assert_eq!(field_of(&e), Some("lot"));
    let first = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-01-31"), 2_000, Some(2_000)),
    );
    let second = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-01-31"), 3_000, Some(3_000)),
    );
    assert!(first.lot_id.is_some());
    assert_eq!(first.lot_id, second.lot_id);
    let other = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-02-28"), 1_000, Some(1_000)),
    );
    assert_ne!(first.lot_id, other.lot_id);
    // Ngày không hợp lệ.
    let e = post_err(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-02-30"), 1_000, Some(1_000)),
    );
    assert_eq!(field_of(&e), Some("expiry_date"));
    let e = post_err(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-1-5"), 1_000, Some(1_000)),
    );
    assert_eq!(field_of(&e), Some("expiry_date"));
}

#[test]
fn non_lot_product_rejects_lot() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Bánh", false);
    let e = post_err(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-01-31"), 1_000, Some(1_000)),
    );
    assert_eq!(field_of(&e), Some("lot"));
}

#[test]
fn post_validates_inputs_in_release_too() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Kẹo", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 5_000, Some(5_000)));
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, 0, None));
    assert_eq!(field_of(&e), Some("qty_milli"));
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, 1_000, None));
    assert_eq!(field_of(&e), Some("amount"));
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, 1_000, Some(-1)));
    assert_eq!(field_of(&e), Some("amount"));
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, -1_000, Some(10)));
    assert_eq!(field_of(&e), Some("amount"));
    let e = post_err(
        &mut db,
        &owner,
        mv("khong-co", LotRef::None, 1_000, Some(1)),
    );
    assert_eq!(e, CoreError::NotFound);
    // Sản phẩm đã xoá mềm.
    products::delete(&mut db, &owner, &p).unwrap();
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, 1_000, Some(1)));
    assert_eq!(e, CoreError::NotFound);
}

#[test]
fn issue_cannot_exceed_lot_stock() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Sữa chua", true);
    let a = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-01-31"), 5_000, Some(50_000)),
    );
    post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-03-31"), 9_000, Some(90_000)),
    );
    let lot_a = LotRef::Existing(a.lot_id.clone().unwrap());
    // Tổng sản phẩm đủ (14000) nhưng lô A chỉ có 5000.
    let e = post_err(&mut db, &owner, mv(&p, lot_a.clone(), -6_000, None));
    assert_eq!(field_of(&e), Some("qty_milli"));
    assert!(e.to_string().contains("vượt tồn"));
    // Giao dịch lỗi không để lại gì.
    assert_eq!(cost_row(&db, &p).0, 14_000);
    let out = post_for_test(&mut db, &owner, mv(&p, lot_a, -5_000, None));
    assert_eq!(out.value_delta, -50_000);
    // Không theo lô: vượt tồn sản phẩm.
    let q = make(&mut db, &owner, "Trà", false);
    post_for_test(&mut db, &owner, mv(&q, LotRef::None, 1_000, Some(1_000)));
    let e = post_err(&mut db, &owner, mv(&q, LotRef::None, -1_001, None));
    assert_eq!(field_of(&e), Some("qty_milli"));
    // Lô của sản phẩm khác.
    let e = post_err(
        &mut db,
        &owner,
        mv(&q, LotRef::Existing(a.lot_id.unwrap()), 1_000, Some(1)),
    );
    assert_eq!(field_of(&e), Some("lot"));
}

#[test]
fn cost_adjust_row_keeps_ledger_value_equal_to_product_cost() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Gạo", false);
    // Đưa sản phẩm vào trạng thái âm bằng SQL trực tiếp (M3 sẽ cho bán âm): ghi sổ + số dư khớp.
    db.write(&owner, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO product_cost(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_milli, value, last_unit_cost) \
             VALUES ('pc1', ?1, ?2, ?2, ?3, ?4, ?5, -2000, -20000, 10000)",
            rusqlite::params![ctx.store_id, s.now, s.row_version, s.device_id, p],
        )?;
        ctx.tx.execute(
            "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_delta_milli, value_delta, kind) \
             VALUES ('sl1', ?1, ?2, ?2, ?3, ?4, ?5, -2000, -20000, 'opening')",
            rusqlite::params![ctx.store_id, s.now, s.row_version, s.device_id, p],
        )?;
        ctx.tx.execute(
            "INSERT INTO stock_lots(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_milli) VALUES ('st1', ?1, ?2, ?2, ?3, ?4, ?5, -2000)",
            rusqlite::params![ctx.store_id, s.now, s.row_version, s.device_id, p],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 5_000, Some(1_000)));
    assert_eq!(cost_row(&db, &p), (3_000, 0, 200));
    let kinds: Vec<String> = db
        .conn()
        .prepare("SELECT kind FROM stock_ledger WHERE product_id = ?1 ORDER BY created_at, id")
        .unwrap()
        .query_map([&p], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(kinds.contains(&"cost_adjust".to_string()));
    let sum: i64 = db
        .conn()
        .query_row(
            "SELECT SUM(value_delta) FROM stock_ledger WHERE product_id = ?1",
            [&p],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sum, 0);
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());
}

#[test]
fn verify_balances_detects_tampering() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Muối", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 5_000, Some(5_000)));
    db.conn()
        .execute("UPDATE product_cost SET value = value + 1", [])
        .unwrap();
    let bad = ledger::verify_balances(&db, &owner).unwrap();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].expected_value, Some(5_000));
    assert_eq!(bad[0].actual_value, Some(5_001));
    let cashier = actor_for(&db, &ids.cashier_user_id);
    assert!(matches!(
        ledger::verify_balances(&db, &cashier),
        Err(CoreError::PermissionDenied { .. })
    ));
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }
}

#[test]
fn ledger_matches_balances_after_random_ops() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let plain = make(&mut db, &owner, "Thường", false);
    let lotted = make(&mut db, &owner, "Theo lô", true);
    let expiries = ["2027-01-31", "2027-02-28", "2027-03-31"];
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut rejected = 0;
    for _ in 0..300 {
        let use_lot = rng.next().is_multiple_of(2);
        let (p, lot) = if use_lot {
            (
                lotted.as_str(),
                by_expiry(expiries[rng.range(0, 2) as usize]),
            )
        } else {
            (plain.as_str(), LotRef::None)
        };
        if rng.next().is_multiple_of(2) {
            let m = mv(p, lot, rng.range(1, 5_000), Some(rng.range(0, 100_000)));
            post_for_test(&mut db, &owner, m);
        } else {
            // Xuất: lô theo lô phải đã tồn tại thì `ByExpiry` mới tìm ra, còn lại báo vượt tồn.
            let m = mv(p, lot, -rng.range(1, 6_000), None);
            match db.write(&owner, |ctx| ledger::post(ctx, &m)) {
                Ok(_) => {}
                Err(e) => {
                    assert_eq!(field_of(&e), Some("qty_milli"));
                    rejected += 1;
                }
            }
        }
    }
    assert!(rejected > 0, "test phải chạm nhánh vượt tồn");
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());
    for p in [&plain, &lotted] {
        let (qty, value, _) = cost_row(&db, p);
        let (sq, sv): (i64, i64) = db
            .conn()
            .query_row(
                "SELECT SUM(qty_delta_milli), SUM(value_delta) FROM stock_ledger WHERE product_id = ?1",
                [p],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((qty, value), (sq, sv));
        assert!(qty >= 0 && value >= 0);
        if qty == 0 {
            assert_eq!(value, 0);
        }
    }
}

#[test]
fn ledger_page_running_balance_newest_first() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Bia", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 10_000, Some(100_000)));
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 5_000, Some(60_000)));
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, -3_000, None));
    let page = ledger_page(&db, &owner, &p, None, 50).unwrap();
    let bal: Vec<i64> = page.items.iter().map(|e| e.balance_after_milli).collect();
    assert_eq!(bal, vec![12_000, 15_000, 10_000]);
    assert_eq!(page.items[0].kind, "purchase_return");
    assert_eq!(page.items[0].qty_delta_milli, -3_000);
    assert!(page.items[0].value_delta.is_some());

    // Phân trang: số dư luỹ kế vẫn tính trên toàn bộ sổ.
    let first = ledger_page(&db, &owner, &p, None, 2).unwrap();
    assert_eq!(first.items.len(), 2);
    let cur = first.next_cursor.clone().unwrap();
    let rest = ledger_page(&db, &owner, &p, Some(&cur), 2).unwrap();
    assert_eq!(rest.items.len(), 1);
    assert_eq!(rest.items[0].balance_after_milli, 10_000);
    assert_eq!(rest.next_cursor, None);

    // Không có view_cost thì không thấy giá trị.
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let page = ledger_page(&db, &cashier, &p, None, 50).unwrap();
    assert!(page.items.iter().all(|e| e.value_delta.is_none()));
    assert!(matches!(
        ledger_page(&db, &owner, "khong-co", None, 50),
        Err(CoreError::NotFound)
    ));
}

#[test]
fn expiring_uses_setting_and_marks_expired() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Sữa tươi", true);
    let today = date("2026-11-26");
    for expiry in ["2026-11-25", "2026-12-06", "2027-01-05"] {
        post_for_test(
            &mut db,
            &owner,
            mv(&p, by_expiry(expiry), 1_000, Some(1_000)),
        );
    }
    // Ngưỡng mặc định 30 ngày: hôm qua (đã hết hạn) bị ẩn, +10 ngày có, +40 ngày không.
    let list = expiring_on(&db, &owner, ExpiringQuery::default(), today).unwrap();
    assert_eq!(
        list.iter().map(|l| l.days_left).collect::<Vec<_>>(),
        vec![10]
    );
    // Kèm đơn vị để giao diện hiển thị số lượng như tab Tồn kho.
    assert_eq!(list[0].base_unit, "chai");
    assert_eq!(
        list[0]
            .display_units
            .iter()
            .map(|u| (u.name.as_str(), u.factor_milli))
            .collect::<Vec<_>>(),
        vec![("chai", 1000)]
    );
    let list = expiring_on(
        &db,
        &owner,
        ExpiringQuery {
            include_expired: true,
            within_days: None,
        },
        today,
    )
    .unwrap();
    assert_eq!(
        list.iter().map(|l| l.days_left).collect::<Vec<_>>(),
        vec![-1, 10]
    );
    let list = expiring_on(
        &db,
        &owner,
        ExpiringQuery {
            include_expired: false,
            within_days: Some(45),
        },
        today,
    )
    .unwrap();
    assert_eq!(list.len(), 2);
    // Đổi ngưỡng trong cài đặt.
    settings::update(
        &mut db,
        &owner,
        InventorySettings {
            expiry_warning_days: 5,
            block_expired_sale: true,
        },
    )
    .unwrap();
    assert!(
        expiring_on(&db, &owner, ExpiringQuery::default(), today)
            .unwrap()
            .is_empty()
    );
    let e = expiring_on(
        &db,
        &owner,
        ExpiringQuery {
            include_expired: false,
            within_days: Some(-1),
        },
        today,
    )
    .unwrap_err();
    assert_eq!(field_of(&e), Some("within_days"));

    // Trạng thái từng lô.
    settings::update(&mut db, &owner, InventorySettings::default()).unwrap();
    let lots = product_lots_on(&db, &owner, &p, today).unwrap();
    let st: Vec<(LotStatus, Option<i64>)> = lots.iter().map(|l| (l.status, l.days_left)).collect();
    assert_eq!(
        st,
        vec![
            (LotStatus::Expired, Some(-1)),
            (LotStatus::Expiring, Some(10)),
            (LotStatus::Ok, Some(40)),
        ]
    );
}

#[test]
fn product_lots_hides_empty_lots_sorted_by_expiry() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Yaourt", true);
    let late = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-06-01"), 2_000, Some(2_000)),
    );
    let early = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-02-01"), 1_000, Some(1_000)),
    );
    let empty = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-04-01"), 1_000, Some(1_000)),
    );
    post_for_test(
        &mut db,
        &owner,
        mv(&p, LotRef::Existing(empty.lot_id.unwrap()), -1_000, None),
    );
    let lots = stock::product_lots(&db, &owner, &p).unwrap();
    assert_eq!(
        lots.iter().map(|l| l.lot_id.clone()).collect::<Vec<_>>(),
        vec![early.lot_id, late.lot_id]
    );
}

#[test]
fn stock_hides_value_without_view_cost() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Dầu ăn", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 4_000, Some(80_000)));
    let row = list_stock(&db, &owner, StockQuery::default())
        .unwrap()
        .items
        .remove(0);
    assert_eq!(row.qty_milli, 4_000);
    assert_eq!(row.value, Some(80_000));
    assert_eq!(row.unit_cost, Some(20_000));
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let row = list_stock(&db, &cashier, StockQuery::default())
        .unwrap()
        .items
        .remove(0);
    assert_eq!(row.qty_milli, 4_000);
    assert_eq!(row.value, None);
    assert_eq!(row.unit_cost, None);
}

#[test]
fn stock_list_filters_pages_and_lists_units() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut multi = input("Coca", false, 10_000);
    multi.units = vec![
        unit("chai", 1000, true, true),
        unit("lốc", 6000, true, false),
        unit("thùng", 24_000, false, true),
        unit("khay", 12_000, false, false),
    ];
    let coca = products::create(&mut db, &owner, multi).unwrap().id;
    let pepsi = make(&mut db, &owner, "Pepsi", false);
    make(&mut db, &owner, "Sting", false);
    post_for_test(&mut db, &owner, mv(&pepsi, LotRef::None, 50_000, Some(1)));
    post_for_test(&mut db, &owner, mv(&coca, LotRef::None, 3_000, Some(1)));

    let all = list_stock(&db, &owner, StockQuery::default()).unwrap();
    assert_eq!(all.items.len(), 3);
    let coca_row = all.items.iter().find(|r| r.product_id == coca).unwrap();
    assert!(coca_row.below_min);
    let units: Vec<(&str, i64)> = coca_row
        .display_units
        .iter()
        .map(|u| (u.name.as_str(), u.factor_milli))
        .collect();
    assert_eq!(
        units,
        vec![("thùng", 24_000), ("lốc", 6_000), ("chai", 1_000)]
    );

    let below = list_stock(
        &db,
        &owner,
        StockQuery {
            below_min_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(below.items.len(), 1);
    assert_eq!(below.items[0].product_id, coca);

    let found = list_stock(
        &db,
        &owner,
        StockQuery {
            q: Some("pep".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].product_id, pepsi);
    let none = list_stock(
        &db,
        &owner,
        StockQuery {
            q: Some("!!".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(none.items.is_empty());

    let first = list_stock(
        &db,
        &owner,
        StockQuery {
            limit: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(first.items.len(), 2);
    let rest = list_stock(
        &db,
        &owner,
        StockQuery {
            limit: 2,
            cursor: first.next_cursor,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rest.items.len(), 1);
    assert_eq!(rest.next_cursor, None);
}

#[test]
fn inventory_settings_validate_and_audit() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    assert_eq!(settings::get(&db), InventorySettings::default());
    for bad in [0, 400] {
        let e = settings::update(
            &mut db,
            &owner,
            InventorySettings {
                expiry_warning_days: bad,
                block_expired_sale: true,
            },
        )
        .unwrap_err();
        assert_eq!(field_of(&e), Some("expiry_warning_days"));
    }
    let new = InventorySettings {
        expiry_warning_days: 45,
        block_expired_sale: false,
    };
    assert_eq!(settings::update(&mut db, &owner, new).unwrap(), new);
    assert_eq!(settings::get(&db), new);
    // Cập nhật lần hai dùng UPDATE, không tạo dòng thứ hai.
    settings::update(&mut db, &owner, InventorySettings::default()).unwrap();
    let rows: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'inventory' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1);
    let audits: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'settings.inventory'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audits, 2);
    let kho = actor_for(&db, &ids.warehouse_user_id);
    let e = settings::update(&mut db, &kho, new).unwrap_err();
    assert!(matches!(e, CoreError::PermissionDenied { .. }));
}

#[test]
fn lots_unique_index_rejects_null_lot_no_duplicate_but_allows_soft_deleted() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Sữa", true);
    let insert = |id: &str, deleted: Option<&str>| {
        db.conn().execute(
            "INSERT INTO lots(id, store_id, created_at, updated_at, deleted_at, row_version, \
             updated_by_device, product_id, lot_no, expiry_date) \
             VALUES (?1, 's', 't', 't', ?2, 'v', 'd', ?3, NULL, '2027-01-31')",
            rusqlite::params![id, deleted, p],
        )
    };
    insert("l1", None).unwrap();
    assert!(insert("l2", None).is_err());
    insert("l3", Some("2026-01-01T00:00:00.000Z")).unwrap();
}

#[test]
fn expiry_boundaries_today_warning_days_and_one_past() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Sữa biên", true);
    let today = date("2026-11-26");
    // Ngưỡng mặc định 30: hôm nay (0), đúng 30 ngày, 31 ngày.
    for expiry in ["2026-11-26", "2026-12-26", "2026-12-27"] {
        post_for_test(
            &mut db,
            &owner,
            mv(&p, by_expiry(expiry), 1_000, Some(1_000)),
        );
    }
    let q = ExpiringQuery {
        include_expired: false,
        within_days: None,
    };
    let list = expiring_on(&db, &owner, q, today).unwrap();
    assert_eq!(
        list.iter().map(|l| l.days_left).collect::<Vec<_>>(),
        vec![0, 30]
    );
    let lots = product_lots_on(&db, &owner, &p, today).unwrap();
    let st: Vec<(LotStatus, Option<i64>)> = lots.iter().map(|l| (l.status, l.days_left)).collect();
    assert_eq!(
        st,
        vec![
            (LotStatus::Expiring, Some(0)),
            (LotStatus::Expiring, Some(30)),
            (LotStatus::Ok, Some(31)),
        ]
    );
}

#[test]
fn post_rejects_unit_cost_overflow_without_creating_lot() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Lô tràn", true);
    let (err, lots) = db
        .write(&owner, |ctx| {
            // qty 1 phần nghìn với 1e12 VND -> đơn giá 1e15 trên 1 đơn vị.
            let m = mv(&p, by_expiry("2027-05-05"), 1, Some(1_000_000_000_000));
            let err = ledger::post(ctx, &m).unwrap_err();
            let lots: i64 = ctx
                .tx
                .query_row("SELECT COUNT(*) FROM lots", [], |r| r.get(0))?;
            Ok((err, lots))
        })
        .unwrap();
    assert_eq!(field_of(&err), Some("amount"));
    assert_eq!(lots, 0);
}

#[test]
fn verify_balances_hides_values_without_view_cost() {
    use pos_core::auth::Permission;
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Muối i-ốt", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 5_000, Some(5_000)));
    db.conn()
        .execute("UPDATE product_cost SET value = value + 1", [])
        .unwrap();
    let mut blind = owner.clone();
    blind.permissions.remove(&Permission::ProductViewCost);
    let bad = ledger::verify_balances(&db, &blind).unwrap();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].expected_value, None);
    assert_eq!(bad[0].actual_value, None);
    assert_eq!(bad[0].expected_qty_milli, 5_000);
    let bad = ledger::verify_balances(&db, &owner).unwrap();
    assert_eq!(bad[0].actual_value, Some(5_001));
}

fn sale_mv<'a>(
    product_id: &'a str,
    lot: LotRef,
    qty: i64,
    kind: MovementKind,
    amount: Option<i64>,
) -> Movement<'a> {
    Movement {
        kind,
        ..mv(product_id, lot, qty, amount)
    }
}

fn lot_qty(db: &Db, product_id: &str, lot_id: Option<&str>) -> i64 {
    db.conn()
        .query_row(
            "SELECT qty_milli FROM stock_lots WHERE product_id = ?1 \
             AND COALESCE(lot_id, '') = COALESCE(?2, '') AND deleted_at IS NULL",
            rusqlite::params![product_id, lot_id],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn sale_kinds_have_stable_names() {
    let kinds = [
        (MovementKind::Sale, "sale"),
        (MovementKind::SaleReturn, "sale_return"),
        (MovementKind::SaleCancel, "sale_cancel"),
        (MovementKind::SaleReturnCancel, "sale_return_cancel"),
    ];
    for (k, name) in kinds {
        assert_eq!(k.as_str(), name);
        assert!(k.is_sale_kind());
    }
    assert!(!MovementKind::Purchase.is_sale_kind());
    assert!(!MovementKind::PurchaseReturnCancel.is_sale_kind());
}

#[test]
fn sale_kind_goes_negative_only_on_unknown_lot() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);

    // Hàng thường: tồn 2 chai giá 20.000 (10.000/chai), bán 3 → tồn -1, giá vốn 30.000.
    let p = make(&mut db, &owner, "Nước ngọt", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 2_000, Some(20_000)));
    let out = post_for_test(
        &mut db,
        &owner,
        sale_mv(&p, LotRef::None, -3_000, MovementKind::Sale, None),
    );
    assert_eq!(out.value_delta, -30_000);
    assert_eq!(lot_qty(&db, &p, None), -1_000);
    assert_eq!(cost_row(&db, &p), (-1_000, -10_000, 10_000));
    // Kind xuất khác vẫn không được vượt tồn.
    let e = post_err(&mut db, &owner, mv(&p, LotRef::None, -1_000, None));
    assert_eq!(field_of(&e), Some("qty_milli"));

    // Hàng theo lô: lô L còn 1 hộp.
    let q = make(&mut db, &owner, "Sữa chua", true);
    let l = post_for_test(
        &mut db,
        &owner,
        mv(&q, by_expiry("2027-03-01"), 1_000, Some(8_000)),
    )
    .lot_id
    .unwrap();
    let e = post_err(
        &mut db,
        &owner,
        sale_mv(
            &q,
            LotRef::Existing(l.clone()),
            -2_000,
            MovementKind::Sale,
            None,
        ),
    );
    assert_eq!(field_of(&e), Some("qty_milli"));
    let out = post_for_test(
        &mut db,
        &owner,
        sale_mv(&q, LotRef::None, -2_000, MovementKind::Sale, None),
    );
    assert_eq!(out.lot_id, None);
    assert_eq!(lot_qty(&db, &q, None), -2_000);
    assert_eq!(lot_qty(&db, &q, Some(&l)), 1_000);
    // Kind không phải bán hàng: hàng theo lô vẫn bắt buộc có lô.
    let e = post_err(&mut db, &owner, mv(&q, LotRef::None, 1_000, Some(1_000)));
    assert_eq!(field_of(&e), Some("lot"));
    // Bán không nhận giá trị.
    let e = post_err(
        &mut db,
        &owner,
        sale_mv(&p, LotRef::None, -1_000, MovementKind::Sale, Some(10_000)),
    );
    assert_eq!(field_of(&e), Some("amount"));
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());
}

#[test]
fn sale_return_and_cancel_restore_exact_value_keep_last_cost() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Dầu ăn", true);
    // Nhập 10 chai giá 100.000 (10.000/chai) vào lô L.
    let l = post_for_test(
        &mut db,
        &owner,
        mv(&p, by_expiry("2027-06-30"), 10_000, Some(100_000)),
    )
    .lot_id
    .unwrap();
    let lot = || LotRef::Existing(l.clone());
    let out = post_for_test(
        &mut db,
        &owner,
        sale_mv(&p, lot(), -3_000, MovementKind::Sale, None),
    );
    assert_eq!(out.value_delta, -30_000);
    // Huỷ hoá đơn: nhập lại đúng 30.000, giá nhập gần nhất giữ nguyên.
    let out = post_for_test(
        &mut db,
        &owner,
        sale_mv(&p, lot(), 3_000, MovementKind::SaleCancel, Some(30_000)),
    );
    assert_eq!(out.value_delta, 30_000);
    assert_eq!(cost_row(&db, &p), (10_000, 100_000, 10_000));

    // Bán 2, khách trả 2 về "lô không rõ" với giá trị gốc, rồi huỷ phiếu trả.
    post_for_test(
        &mut db,
        &owner,
        sale_mv(&p, lot(), -2_000, MovementKind::Sale, None),
    );
    post_for_test(
        &mut db,
        &owner,
        sale_mv(
            &p,
            LotRef::None,
            2_000,
            MovementKind::SaleReturn,
            Some(20_000),
        ),
    );
    assert_eq!(cost_row(&db, &p), (10_000, 100_000, 10_000));
    assert_eq!(lot_qty(&db, &p, None), 2_000);
    // Huỷ phiếu trả vượt tồn của "lô không rõ" (còn 2) bị từ chối, kể cả khi tổng tồn đủ.
    let e = post_err(
        &mut db,
        &owner,
        sale_mv(
            &p,
            LotRef::None,
            -3_000,
            MovementKind::SaleReturnCancel,
            Some(30_000),
        ),
    );
    assert_eq!(field_of(&e), Some("qty_milli"));
    let out = post_for_test(
        &mut db,
        &owner,
        sale_mv(
            &p,
            LotRef::None,
            -2_000,
            MovementKind::SaleReturnCancel,
            Some(20_000),
        ),
    );
    assert_eq!(out.value_delta, -20_000);
    assert_eq!(cost_row(&db, &p), (8_000, 80_000, 10_000));
    // Nhập lại bằng kind bán hàng bắt buộc có giá trị.
    let e = post_err(
        &mut db,
        &owner,
        sale_mv(&p, lot(), 1_000, MovementKind::SaleReturn, None),
    );
    assert_eq!(field_of(&e), Some("amount"));
    assert!(ledger::verify_balances(&db, &owner).unwrap().is_empty());
}

#[test]
fn sale_return_keeps_last_cost_unlike_purchase() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let p = make(&mut db, &owner, "Muối", false);
    post_for_test(&mut db, &owner, mv(&p, LotRef::None, 4_000, Some(40_000)));
    post_for_test(
        &mut db,
        &owner,
        sale_mv(&p, LotRef::None, -4_000, MovementKind::Sale, None),
    );
    // Trả 1 với giá trị gốc 25.000 (khác giá nhập): last_unit_cost vẫn là 10.000.
    post_for_test(
        &mut db,
        &owner,
        sale_mv(
            &p,
            LotRef::None,
            1_000,
            MovementKind::SaleReturn,
            Some(25_000),
        ),
    );
    assert_eq!(cost_row(&db, &p), (1_000, 25_000, 10_000));
}
