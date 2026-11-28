use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::catalog::{categories, industries};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::stocktake::{
    self, NewStocktake, Stocktake, StocktakeQuery, StocktakeScan, StocktakeStatus,
};
use pos_core::testing::{SeedIds, actor_for, post_for_test, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn denied(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::PermissionDenied { permission } => Some(permission),
        _ => None,
    }
}

struct Env {
    db: Db,
    owner: Actor,
    keeper: Actor,
    cashier: Actor,
}

fn env() -> Env {
    let (db, ids): (Db, SeedIds) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let keeper = actor_for(&db, &ids.warehouse_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    Env {
        db,
        owner,
        keeper,
        cashier,
    }
}

/// Hàng `chai` + `thùng` = 24 chai (thùng mang mã vạch `barcodes`).
fn product(
    e: &mut Env,
    name: &str,
    track_lot: bool,
    category: Option<&str>,
    thung_bc: &[&str],
) -> String {
    let unit = |name: &str, factor: i64, bc: &[&str]| ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: 10_000,
        last_purchase_price: Some(5_000),
        for_purchase: true,
        for_sale: true,
        is_default_purchase: factor == 1000,
        is_default_sale: factor == 1000,
        barcodes: bc.iter().map(|s| s.to_string()).collect(),
    };
    let input = ProductInput {
        sku: None,
        name: name.into(),
        category_id: category.map(str::to_string),
        brand: None,
        base_unit: "chai".into(),
        track_lot,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![unit("chai", 1000, &[]), unit("thùng", 24_000, thung_bc)],
    };
    let owner = e.owner.clone();
    products::create(&mut e.db, &owner, input).unwrap().id
}

fn stock_in(e: &mut Env, product_id: &str, lot: LotRef, qty: i64, amount: i64) {
    let owner = e.owner.clone();
    post_for_test(
        &mut e.db,
        &owner,
        Movement {
            product_id,
            lot,
            qty_delta_milli: qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "r1",
            ref_line_id: None,
            amount: Some(amount),
        },
    );
}

fn stock_out(e: &mut Env, product_id: &str, lot: LotRef, qty: i64) {
    let owner = e.owner.clone();
    post_for_test(
        &mut e.db,
        &owner,
        Movement {
            product_id,
            lot,
            qty_delta_milli: -qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "sale",
            ref_line_id: None,
            amount: None,
        },
    );
}

fn qty_of(e: &Env, product_id: &str) -> (i64, i64) {
    e.db.conn()
        .query_row(
            "SELECT qty_milli, value FROM product_cost WHERE product_id = ?1",
            [product_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn new_st(e: &mut Env, actor: &Actor) -> Stocktake {
    stocktake::create(&mut e.db, actor, NewStocktake::default()).unwrap()
}

fn scan_product(product_id: &str, qty: i64) -> StocktakeScan {
    StocktakeScan {
        barcode: None,
        product_id: Some(product_id.into()),
        unit_id: None,
        lot: LotRef::None,
        qty_milli: qty,
        request_id: None,
    }
}

fn scan_code(code: &str, qty: i64) -> StocktakeScan {
    StocktakeScan {
        barcode: Some(code.into()),
        product_id: None,
        unit_id: None,
        lot: LotRef::None,
        qty_milli: qty,
        request_id: None,
    }
}

#[test]
fn scans_accumulate_across_actors() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &["8930000000011"]);
    stock_in(&mut e, &p, LotRef::None, 10_000, 50_000);
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let st = new_st(&mut e, &keeper);
    assert!(st.code.starts_with("KK"));
    for _ in 0..3 {
        stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 1000)).unwrap();
    }
    // Chủ quét 2 lần cùng mã (mã vạch của chai nằm ở thùng: 1 thùng = 24 chai → dùng product_id).
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&p, 1000)).unwrap();
    let st = stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&p, 1000)).unwrap();
    assert_eq!(st.lines.len(), 1);
    assert_eq!(st.lines[0].counted_qty_milli, Some(5000));
    assert_eq!(st.lines[0].system_qty_milli, Some(10_000));
    assert_eq!(st.lines[0].diff_milli, Some(-5000));
}

#[test]
fn scan_by_barcode_converts_unit_and_rejects_fraction() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &["8930000000011"]);
    let keeper = e.keeper.clone();
    let st = new_st(&mut e, &keeper);
    // 1 thùng = 24 chai.
    let st = stocktake::scan(&mut e.db, &keeper, &st.id, scan_code("8930000000011", 1000)).unwrap();
    assert_eq!(st.lines[0].counted_qty_milli, Some(24_000));
    // 0,5 thùng = 12 chai: chia hết. 0,0001 thùng không có nghĩa (qty nguyên nên dùng 1 milli thùng = 24 milli chai).
    let st = stocktake::scan(&mut e.db, &keeper, &st.id, scan_code("8930000000011", 500)).unwrap();
    assert_eq!(st.lines[0].counted_qty_milli, Some(36_000));
    // Mã không tồn tại.
    let err =
        stocktake::scan(&mut e.db, &keeper, &st.id, scan_code("0000000000000", 1000)).unwrap_err();
    assert_eq!(err, CoreError::NotFound);
    // Số lượng <= 0.
    let err = stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 0)).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
}

#[test]
fn blind_count_hides_system_qty() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &[]);
    stock_in(&mut e, &p, LotRef::None, 10_000, 50_000);
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let st = new_st(&mut e, &keeper);
    let seen = stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 8000)).unwrap();
    assert_eq!(seen.lines[0].counted_qty_milli, Some(8000));
    assert_eq!(seen.lines[0].system_qty_milli, None);
    assert_eq!(seen.lines[0].diff_milli, None);
    let got = stocktake::get(&e.db, &keeper, &st.id).unwrap();
    assert_eq!(got.lines[0].system_qty_milli, None);
    let boss = stocktake::get(&e.db, &owner, &st.id).unwrap();
    assert_eq!(boss.lines[0].system_qty_milli, Some(10_000));
    assert_eq!(boss.lines[0].diff_milli, Some(-2000));
    // Thu ngân không có quyền nào: không xem được.
    let cashier = e.cashier.clone();
    let err = stocktake::get(&e.db, &cashier, &st.id).unwrap_err();
    assert!(denied(&err).is_some());
    let err = stocktake::list(&e.db, &cashier, StocktakeQuery::default()).unwrap_err();
    assert!(denied(&err).is_some());
}

#[test]
fn balance_uses_system_qty_at_count_time() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &[]);
    stock_in(&mut e, &p, LotRef::None, 10_000, 50_000);
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let st = new_st(&mut e, &keeper);
    stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 8000)).unwrap();
    // Sau lúc đếm, bán 3 chai.
    stock_out(&mut e, &p, LotRef::None, 3000);
    let st = stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    assert_eq!(st.status, StocktakeStatus::Balanced);
    assert!(st.balanced_at.is_some());
    // Điều chỉnh −2 (đếm 8 − tồn lúc đếm 10), tồn cuối 5.
    assert_eq!(qty_of(&e, &p), (5000, 25_000));
    let n: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM stock_ledger WHERE ref_type = 'stocktake' AND ref_id = ?1 \
         AND kind = 'stocktake_adjust' AND qty_delta_milli = -2000 AND ref_line_id = ?2",
                [&st.id, &st.lines[0].id],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(n, 1);
    let audit: String = e.db.conn().query_row(
        "SELECT after_json FROM audit_log WHERE action = 'stocktake.balance' AND entity_id = ?1",
        [&st.id],
        |r| r.get(0),
    ).unwrap();
    assert!(audit.contains("\"total_diff_milli\":-2000"), "{audit}");
}

#[test]
fn balance_inbound_uses_current_unit_cost_and_zero_diff_writes_nothing() {
    let mut e = env();
    let a = product(&mut e, "Nước A", false, None, &[]);
    let b = product(&mut e, "Nước B", false, None, &[]);
    stock_in(&mut e, &a, LotRef::None, 10_000, 50_000); // 5.000 / chai
    stock_in(&mut e, &b, LotRef::None, 4000, 8_000);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&a, 12_000)).unwrap();
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&b, 4000)).unwrap();
    let before: i64 =
        e.db.conn()
            .query_row("SELECT COUNT(*) FROM stock_ledger", [], |r| r.get(0))
            .unwrap();
    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    let after: i64 =
        e.db.conn()
            .query_row("SELECT COUNT(*) FROM stock_ledger", [], |r| r.get(0))
            .unwrap();
    assert_eq!(after - before, 1, "chỉ dòng chênh lệch ghi sổ");
    assert_eq!(qty_of(&e, &a), (12_000, 60_000));
    assert_eq!(qty_of(&e, &b), (4000, 8_000));
}

#[test]
fn uncounted_category_lines_are_skipped() {
    let mut e = env();
    let owner = e.owner.clone();
    let ind = industries::create(&mut e.db, &owner, "Đồ uống", None).unwrap();
    let parent = categories::create(
        &mut e.db,
        &owner,
        categories::NewCategory {
            industry_id: ind.id.clone(),
            parent_id: None,
            name: "Nước".into(),
            sort: None,
        },
    )
    .unwrap();
    let child = categories::create(
        &mut e.db,
        &owner,
        categories::NewCategory {
            industry_id: ind.id.clone(),
            parent_id: Some(parent.id.clone()),
            name: "Nước ngọt".into(),
            sort: None,
        },
    )
    .unwrap();
    let a = product(&mut e, "A", false, Some(&parent.id), &[]);
    let b = product(&mut e, "B", false, Some(&child.id), &[]);
    let c = product(&mut e, "C", false, Some(&child.id), &[]);
    let other = product(&mut e, "D", false, None, &[]);
    let zero = product(&mut e, "Z", false, Some(&parent.id), &[]);
    for p in [&a, &b, &c, &other] {
        stock_in(&mut e, p, LotRef::None, 10_000, 50_000);
    }
    let _ = zero;
    let st = stocktake::create(
        &mut e.db,
        &owner,
        NewStocktake {
            scope_note: "  Kiểm nước  ".into(),
            category_id: Some(parent.id.clone()),
        },
    )
    .unwrap();
    assert_eq!(st.scope_note, "Kiểm nước");
    assert_eq!(
        st.lines.len(),
        3,
        "hàng tồn 0 và ngoài danh mục không có dòng"
    );
    assert!(st.lines.iter().all(|l| l.counted_qty_milli.is_none()));
    let list = stocktake::list(&e.db, &owner, StocktakeQuery::default()).unwrap();
    assert_eq!(
        (list.items[0].line_count, list.items[0].counted_count),
        (3, 0)
    );
    assert_eq!(list.items[0].scope_note, "Kiểm nước");

    let st = stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&b, 9000)).unwrap();
    assert_eq!(st.lines.len(), 3);
    let list = stocktake::list(&e.db, &owner, StocktakeQuery::default()).unwrap();
    assert_eq!(list.items[0].counted_count, 1);
    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    assert_eq!(qty_of(&e, &a), (10_000, 50_000));
    assert_eq!(qty_of(&e, &b), (9000, 45_000));
    assert_eq!(qty_of(&e, &c), (10_000, 50_000));
}

#[test]
fn found_new_lot_created_on_balance() {
    let mut e = env();
    let p = product(&mut e, "Sữa", true, None, &[]);
    stock_in(
        &mut e,
        &p,
        LotRef::ByExpiry {
            lot_no: Some("L1".into()),
            expiry_date: "2027-01-01".into(),
        },
        10_000,
        50_000,
    );
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    let by = |no: &str, d: &str| StocktakeScan {
        barcode: None,
        product_id: Some(p.clone()),
        unit_id: None,
        lot: LotRef::ByExpiry {
            lot_no: Some(no.into()),
            expiry_date: d.into(),
        },
        qty_milli: 3000,
        request_id: None,
    };
    // Lô đã có resolve về lô cũ; lô mới chỉ lưu lot_no/expiry trên dòng.
    let s = stocktake::scan(&mut e.db, &owner, &st.id, by("L1", "2027-01-01")).unwrap();
    assert!(s.lines[0].lot_id.is_some());
    let s = stocktake::scan(&mut e.db, &owner, &st.id, by("L2", "2027-06-01")).unwrap();
    stocktake::scan(&mut e.db, &owner, &st.id, by("L2", "2027-06-01")).unwrap();
    let s2 = stocktake::get(&e.db, &owner, &s.id).unwrap();
    assert_eq!(s2.lines.len(), 2);
    let new_line = s2.lines.iter().find(|l| l.lot_id.is_none()).unwrap();
    assert_eq!(new_line.lot_no.as_deref(), Some("L2"));
    assert_eq!(new_line.expiry_date.as_deref(), Some("2027-06-01"));
    assert_eq!(
        (new_line.counted_qty_milli, new_line.system_qty_milli),
        (Some(6000), Some(0))
    );
    let lots: i64 =
        e.db.conn()
            .query_row("SELECT COUNT(*) FROM lots", [], |r| r.get(0))
            .unwrap();
    assert_eq!(lots, 1);

    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    let lots: i64 =
        e.db.conn()
            .query_row("SELECT COUNT(*) FROM lots", [], |r| r.get(0))
            .unwrap();
    assert_eq!(lots, 2);
    // Lô cũ: đếm 3, tồn 10 → −7; lô mới +6 theo giá vốn 5.000 → 30.000. Tổng tồn 9, giá trị 45.000.
    assert_eq!(qty_of(&e, &p), (9000, 45_000));
    // Hàng theo lô phải có lô.
    let err = stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&p, 1000)).unwrap_err();
    assert_eq!(
        field_of(&err),
        Some("status"),
        "phiếu đã cân bằng chặn trước"
    );
    let st2 = new_st(&mut e, &owner);
    let err = stocktake::scan(&mut e.db, &owner, &st2.id, scan_product(&p, 1000)).unwrap_err();
    assert_eq!(field_of(&err), Some("lot_id"));
}

#[test]
fn balanced_stocktake_is_immutable_and_needs_permission() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &[]);
    stock_in(&mut e, &p, LotRef::None, 10_000, 50_000);
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let st = new_st(&mut e, &keeper);
    let st = stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 8000)).unwrap();
    let line = st.lines[0].id.clone();
    let err = stocktake::balance(&mut e.db, &keeper, &st.id).unwrap_err();
    assert_eq!(denied(&err), Some("stocktake.balance"));
    let err = stocktake::cancel(&mut e.db, &keeper, &st.id).unwrap_err();
    assert_eq!(denied(&err), Some("stocktake.balance"));
    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    for err in [
        stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 1000)).unwrap_err(),
        stocktake::set_count(&mut e.db, &keeper, &st.id, &line, Some(1)).unwrap_err(),
        stocktake::remove_line(&mut e.db, &keeper, &st.id, &line).unwrap_err(),
        stocktake::balance(&mut e.db, &owner, &st.id).unwrap_err(),
        stocktake::cancel(&mut e.db, &owner, &st.id).unwrap_err(),
    ] {
        assert_eq!(field_of(&err), Some("status"));
    }
}

#[test]
fn set_count_remove_line_and_cancel() {
    let mut e = env();
    let p = product(&mut e, "Nước A", false, None, &[]);
    stock_in(&mut e, &p, LotRef::None, 10_000, 50_000);
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let st = new_st(&mut e, &keeper);
    let st = stocktake::scan(&mut e.db, &keeper, &st.id, scan_product(&p, 3000)).unwrap();
    let line = st.lines[0].id.clone();
    let st = stocktake::set_count(&mut e.db, &keeper, &st.id, &line, Some(7000)).unwrap();
    assert_eq!(st.lines[0].counted_qty_milli, Some(7000));
    assert!(st.lines[0].counted_at.is_some());
    let err = stocktake::set_count(&mut e.db, &keeper, &st.id, &line, Some(-1)).unwrap_err();
    assert_eq!(field_of(&err), Some("counted_qty_milli"));
    let st = stocktake::set_count(&mut e.db, &keeper, &st.id, &line, None).unwrap();
    assert_eq!(st.lines[0].counted_qty_milli, None);
    assert_eq!(st.lines[0].counted_at, None);
    let err = stocktake::set_count(&mut e.db, &keeper, &st.id, "khong-co", Some(1)).unwrap_err();
    assert_eq!(err, CoreError::NotFound);
    let st = stocktake::remove_line(&mut e.db, &keeper, &st.id, &line).unwrap();
    assert!(st.lines.is_empty());
    let st = stocktake::cancel(&mut e.db, &owner, &st.id).unwrap();
    assert_eq!(st.status, StocktakeStatus::Cancelled);
    let l = stocktake::list(
        &e.db,
        &owner,
        StocktakeQuery {
            status: Some(StocktakeStatus::Cancelled),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(l.items.len(), 1);
}

#[test]
fn balance_fails_whole_when_stock_dropped_below_decrease() {
    let mut e = env();
    let a = product(&mut e, "Nước A", false, None, &[]);
    let b = product(&mut e, "Nước B", false, None, &[]);
    stock_in(&mut e, &a, LotRef::None, 10_000, 50_000);
    stock_in(&mut e, &b, LotRef::None, 10_000, 50_000);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&a, 12_000)).unwrap();
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&b, 2000)).unwrap(); // −8
    stock_out(&mut e, &b, LotRef::None, 5000); // còn 5 < 8
    let err = stocktake::balance(&mut e.db, &owner, &st.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    assert_eq!(
        qty_of(&e, &a),
        (10_000, 50_000),
        "không điều chỉnh dòng nào"
    );
    let still = stocktake::get(&e.db, &owner, &st.id).unwrap();
    assert_eq!(still.status, StocktakeStatus::Counting);
    // Đếm lại thì cân bằng được.
    let line = still
        .lines
        .iter()
        .find(|l| l.product_id == b)
        .unwrap()
        .id
        .clone();
    stocktake::set_count(&mut e.db, &owner, &st.id, &line, Some(1000)).unwrap();
    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    assert_eq!(qty_of(&e, &b).0, 1000);
}

#[test]
fn error_field_names_match_request_fields() {
    let mut e = env();
    let plain = product(&mut e, "Nước A", false, None, &[]);
    let lotted = product(&mut e, "Sữa", true, None, &[]);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    let line = stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&plain, 1000))
        .unwrap()
        .lines[0]
        .id
        .clone();
    let err = stocktake::set_count(&mut e.db, &owner, &st.id, &line, Some(-1)).unwrap_err();
    assert_eq!(field_of(&err), Some("counted_qty_milli"));
    let with = |lot: LotRef, p: &str| StocktakeScan {
        lot,
        ..scan_product(p, 1000)
    };
    let by = |d: &str| LotRef::ByExpiry {
        lot_no: None,
        expiry_date: d.into(),
    };
    for (scan, field) in [
        (with(LotRef::None, &lotted), "lot_id"),
        (with(LotRef::Existing("khong-co".into()), &lotted), "lot_id"),
        (with(by("2027-13-45"), &lotted), "expiry_date"),
        (with(by("2027-01-01"), &plain), "expiry_date"),
        (with(LotRef::Existing("x".into()), &plain), "lot_id"),
    ] {
        let err = stocktake::scan(&mut e.db, &owner, &st.id, scan).unwrap_err();
        assert_eq!(field_of(&err), Some(field), "{err:?}");
    }
}

fn lot_id_of(e: &Env, product_id: &str) -> String {
    e.db.conn()
        .query_row(
            "SELECT id FROM lots WHERE product_id = ?1",
            [product_id],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn pending_lot_line_attaches_when_lot_created_later() {
    let mut e = env();
    let p = product(&mut e, "Sữa", true, None, &[]);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    let by = |qty: i64| StocktakeScan {
        lot: LotRef::ByExpiry {
            lot_no: Some("L2".into()),
            expiry_date: "2027-06-01".into(),
        },
        ..scan_product(&p, qty)
    };
    stocktake::scan(&mut e.db, &owner, &st.id, by(3000)).unwrap();
    // Lô được tạo sau (như khi hoàn thành một phiếu nhập).
    stock_in(
        &mut e,
        &p,
        LotRef::ByExpiry {
            lot_no: Some("L2".into()),
            expiry_date: "2027-06-01".into(),
        },
        10_000,
        50_000,
    );
    let s = stocktake::scan(&mut e.db, &owner, &st.id, by(2000)).unwrap();
    assert_eq!(s.lines.len(), 1);
    assert_eq!(
        s.lines[0].lot_id.as_deref(),
        Some(lot_id_of(&e, &p).as_str())
    );
    assert_eq!(s.lines[0].counted_qty_milli, Some(5000));
}

#[test]
fn pending_and_existing_lot_lines_merge() {
    let mut e = env();
    let p = product(&mut e, "Sữa", true, None, &[]);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    let by = StocktakeScan {
        lot: LotRef::ByExpiry {
            lot_no: Some("L2".into()),
            expiry_date: "2027-06-01".into(),
        },
        ..scan_product(&p, 3000)
    };
    stocktake::scan(&mut e.db, &owner, &st.id, by).unwrap();
    stock_in(
        &mut e,
        &p,
        LotRef::ByExpiry {
            lot_no: Some("L2".into()),
            expiry_date: "2027-06-01".into(),
        },
        10_000,
        50_000,
    );
    let lot = lot_id_of(&e, &p);
    // Dựng trạng thái có cả dòng gắn lô lẫn dòng chờ (đã đếm 4, tồn lúc đó 10).
    e.db.conn()
        .execute(
            "INSERT INTO stocktake_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, stocktake_id, product_id, lot_id, counted_qty_milli, counted_at, \
             system_qty_at_count_milli) \
             SELECT 'dup-line', store_id, created_at, updated_at, row_version, updated_by_device, \
             id, ?2, ?3, 4000, created_at, 10000 FROM stocktakes WHERE id = ?1",
            rusqlite::params![st.id, p, lot],
        )
        .unwrap();
    let s = stocktake::scan(
        &mut e.db,
        &owner,
        &st.id,
        StocktakeScan {
            lot: LotRef::Existing(lot.clone()),
            ..scan_product(&p, 1000)
        },
    )
    .unwrap();
    assert_eq!(s.lines.len(), 1);
    assert_eq!(s.lines[0].counted_qty_milli, Some(8000));
    assert_eq!(s.lines[0].lot_id.as_deref(), Some(lot.as_str()));
}

#[test]
fn failure_mid_balance_rolls_back_earlier_adjustments() {
    let mut e = env();
    let a = product(&mut e, "Nước A", false, None, &[]);
    let lotted = product(&mut e, "Sữa", true, None, &[]);
    stock_in(&mut e, &a, LotRef::None, 10_000, 50_000);
    let owner = e.owner.clone();
    let st = new_st(&mut e, &owner);
    stocktake::scan(&mut e.db, &owner, &st.id, scan_product(&a, 8000)).unwrap(); // −2, xuất trước
    // Dòng lô chờ có số lô quá dài: `post` nhập sẽ lỗi sau khi dòng xuất của A đã ghi.
    let long = "x".repeat(60);
    e.db.conn()
        .execute(
            "INSERT INTO stocktake_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, stocktake_id, product_id, lot_no, expiry_date, \
             counted_qty_milli, counted_at, system_qty_at_count_milli) \
             SELECT 'bad-line', store_id, created_at, updated_at, row_version, updated_by_device, \
             id, ?2, ?3, '2027-01-01', 1000, created_at, 0 FROM stocktakes WHERE id = ?1",
            rusqlite::params![st.id, lotted, long],
        )
        .unwrap();
    let err = stocktake::balance(&mut e.db, &owner, &st.id).unwrap_err();
    assert_eq!(field_of(&err), Some("lot_no"), "{err:?}");
    assert_eq!(qty_of(&e, &a), (10_000, 50_000));
    let rows: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM stock_ledger WHERE ref_type = 'stocktake'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(rows, 0);
    let still = stocktake::get(&e.db, &owner, &st.id).unwrap();
    assert_eq!(still.status, StocktakeStatus::Counting);
}
