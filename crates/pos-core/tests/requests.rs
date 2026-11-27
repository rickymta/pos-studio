//! `request_id` chống ghi trùng khi gửi lại (A10) và `merge` khi thêm dòng nhập.

use pos_core::auth::Actor;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::catalog::suppliers::{self, NewSupplier};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::LotRef;
use pos_core::purchasing::orders::{self, NewPurchase, NewPurchaseLine, PurchaseOrder};
use pos_core::requests::prune_applied_requests;
use pos_core::stocktake::{self, NewStocktake, Stocktake, StocktakeScan};
use pos_core::testing::{actor_for, seeded_db};

const RID_A: &str = "0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c";
const RID_B: &str = "1c7a6e4f-9d4b-4a8f-8e3b-2d5f6a7b8c9d";
const RID_C: &str = "2d8b7f5a-ae5c-4b9a-9f4c-3e6a7b8c9dae";
/// Mã vạch của đơn vị `chai` (cơ bản) của "Coca".
const COCA: &str = "8930000000011";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

struct Env {
    db: Db,
    owner: Actor,
}

fn env() -> Env {
    let (db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    Env { db, owner }
}

fn unit(
    name: &str,
    factor: i64,
    price: i64,
    sale: bool,
    default_purchase: bool,
    barcodes: &[&str],
) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: 10_000,
        last_purchase_price: Some(price),
        for_purchase: true,
        for_sale: sale,
        is_default_purchase: default_purchase,
        is_default_sale: sale,
        barcodes: barcodes.iter().map(|s| s.to_string()).collect(),
    }
}

/// `chai` (cơ bản, bán, nhập 5.000, mã `chai_code`), `thùng` = 24 chai (nhập mặc định, 100.000),
/// `gói` = 2,5 chai (nhập 12.000).
fn product(e: &mut Env, name: &str, track_lot: bool, chai_code: &str) -> String {
    let input = ProductInput {
        sku: None,
        name: name.into(),
        category_id: None,
        brand: None,
        base_unit: "chai".into(),
        track_lot,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![
            unit("chai", 1000, 5_000, true, false, &[chai_code]),
            unit("thùng", 24_000, 100_000, false, true, &[]),
            unit("gói", 2_500, 12_000, false, false, &[]),
        ],
    };
    let owner = e.owner.clone();
    products::create(&mut e.db, &owner, input).unwrap().id
}

fn unit_id(e: &Env, product_id: &str, name: &str) -> String {
    e.db.conn()
        .query_row(
            "SELECT id FROM product_units WHERE product_id = ?1 AND name = ?2",
            [product_id, name],
            |r| r.get(0),
        )
        .unwrap()
}

fn new_stocktake(e: &mut Env) -> Stocktake {
    let owner = e.owner.clone();
    stocktake::create(&mut e.db, &owner, NewStocktake::default()).unwrap()
}

fn draft(e: &mut Env, supplier_id: Option<String>) -> PurchaseOrder {
    let owner = e.owner.clone();
    orders::create_draft(
        &mut e.db,
        &owner,
        NewPurchase {
            supplier_id,
            note: String::new(),
        },
    )
    .unwrap()
}

fn scan_code(code: &str, qty: i64, request_id: Option<&str>) -> StocktakeScan {
    StocktakeScan {
        barcode: Some(code.into()),
        product_id: None,
        unit_id: None,
        lot: LotRef::None,
        qty_milli: qty,
        request_id: request_id.map(str::to_string),
    }
}

fn line(product_id: &str, unit_id: Option<String>, qty: i64) -> NewPurchaseLine {
    NewPurchaseLine {
        product_id: product_id.into(),
        unit_id,
        qty_milli: qty,
        unit_price: None,
        discount: 0,
        lot_no: None,
        expiry_date: None,
        request_id: None,
        merge: false,
    }
}

fn count(e: &Env, sql: &str) -> i64 {
    e.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn max_seq(e: &Env) -> i64 {
    count(e, "SELECT COALESCE(MAX(seq), 0) FROM change_log")
}

fn st_scan(e: &mut Env, id: &str, scan: StocktakeScan) -> Result<Stocktake, CoreError> {
    let owner = e.owner.clone();
    stocktake::scan(&mut e.db, &owner, id, scan)
}

fn counted(st: &Stocktake) -> Option<i64> {
    st.lines.first().and_then(|l| l.counted_qty_milli)
}

#[test]
fn scan_replay_with_same_request_id_counts_once() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    let first = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    assert_eq!(counted(&first), Some(1000));
    let replay = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    assert_eq!(counted(&replay), Some(1000), "gửi lại không cộng thêm");
    assert_eq!(replay, first, "gửi lại trả đúng phiếu hiện tại");
    // Viết hoa vẫn là cùng một id.
    let upper = st_scan(
        &mut e,
        &st.id,
        scan_code(COCA, 1000, Some(&RID_A.to_uppercase())),
    )
    .unwrap();
    assert_eq!(counted(&upper), Some(1000));
    let other = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_B))).unwrap();
    assert_eq!(counted(&other), Some(2000));
    // Không có request_id: như cũ, luôn cộng.
    let plain = st_scan(&mut e, &st.id, scan_code(COCA, 1000, None)).unwrap();
    assert_eq!(counted(&plain), Some(3000));
}

#[test]
fn replay_writes_nothing_to_change_log() {
    let mut e = env();
    let p = product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    let line_updated = |e: &Env| -> String {
        e.db.conn()
            .query_row(
                "SELECT updated_at || row_version FROM stocktake_lines WHERE stocktake_id = ?1",
                [&st.id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let before = (max_seq(&e), line_updated(&e));
    e.db.take_events();
    st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    assert_eq!((max_seq(&e), line_updated(&e)), before);
    assert!(e.db.take_events().is_empty(), "gửi lại không phát sự kiện");

    // Phiếu nhập: gửi lại không tính lại tổng, không đổi `updated_at` của phiếu.
    let o = draft(&mut e, None);
    let owner = e.owner.clone();
    orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_B)).unwrap();
    let order_updated = |e: &Env| -> String {
        e.db.conn()
            .query_row(
                "SELECT updated_at || row_version FROM purchase_orders WHERE id = ?1",
                [&o.id],
                |r| r.get(0),
            )
            .unwrap()
    };
    let before = (max_seq(&e), order_updated(&e));
    e.db.take_events();
    orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_B)).unwrap();
    let mut l = line(&p, None, 1000);
    l.request_id = Some(RID_C.into());
    orders::add_line(&mut e.db, &owner, &o.id, l.clone()).unwrap();
    let after_line = (max_seq(&e), order_updated(&e));
    e.db.take_events();
    orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    assert_ne!(after_line, before, "lần đầu thêm dòng có ghi");
    assert_eq!((max_seq(&e), order_updated(&e)), after_line);
    assert!(e.db.take_events().is_empty());
}

#[test]
fn request_id_reused_for_other_doc_is_rejected() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st1 = new_stocktake(&mut e);
    let st2 = new_stocktake(&mut e);
    st_scan(&mut e, &st1.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    // Cùng loại thao tác, phiếu khác.
    let err = st_scan(&mut e, &st2.id, scan_code(COCA, 1000, Some(RID_A))).unwrap_err();
    assert_eq!(field_of(&err), Some("request_id"), "{err:?}");
    // Thao tác khác (phiếu nhập).
    let o = draft(&mut e, None);
    let owner = e.owner.clone();
    let err = orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_A)).unwrap_err();
    assert_eq!(field_of(&err), Some("request_id"), "{err:?}");
    let o = orders::get(&e.db, &owner, &o.id).unwrap();
    assert!(o.lines.is_empty(), "lỗi thì không ghi gì");
    let st2 = stocktake::get(&e.db, &owner, &st2.id).unwrap();
    assert!(st2.lines.is_empty());
}

#[test]
fn bad_request_id_is_validation_error() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    let before = max_seq(&e);
    for bad in ["abc", "", "0b6f5f3e8c3a4f7e9d2a1c4e5f6a7b8c"] {
        let err = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(bad))).unwrap_err();
        assert_eq!(field_of(&err), Some("request_id"), "{bad}: {err:?}");
    }
    assert_eq!(max_seq(&e), before);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM applied_requests"), 0);
    let owner = e.owner.clone();
    assert!(
        stocktake::get(&e.db, &owner, &st.id)
            .unwrap()
            .lines
            .is_empty()
    );
}

#[test]
fn failed_write_does_not_consume_request_id() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    // Số lượng sai: lỗi, rollback cả id đã giữ; gửi lại (đã sửa) với cùng id thì ghi được.
    let err = st_scan(&mut e, &st.id, scan_code(COCA, 0, Some(RID_A))).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    let ok = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    assert_eq!(counted(&ok), Some(1000));
}

#[test]
fn purchase_scan_and_line_replay() {
    let mut e = env();
    let p = product(&mut e, "Coca", false, COCA);
    let o = draft(&mut e, None);
    let owner = e.owner.clone();
    orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_A)).unwrap();
    let o2 = orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_A)).unwrap();
    assert_eq!(o2.lines.len(), 1);
    assert_eq!(o2.lines[0].qty_milli, 1000);

    let mut l = line(&p, Some(unit_id(&e, &p, "thùng")), 2000);
    l.request_id = Some(RID_B.into());
    orders::add_line(&mut e.db, &owner, &o.id, l.clone()).unwrap();
    let o3 = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    assert_eq!(o3.lines.len(), 2, "gửi lại không thêm dòng thứ ba");
    assert_eq!(o3.lines[1].qty_milli, 2000);
    assert_eq!(o3.subtotal, Some(5_000 + 200_000));
}

#[test]
fn merge_line_accumulates_same_unit_lot_price() {
    let mut e = env();
    let milk = product(&mut e, "Sữa", true, "8930000000028");
    let thung = unit_id(&e, &milk, "thùng");
    let o = draft(&mut e, None);
    let owner = e.owner.clone();
    let lot = |expiry: &str, qty: i64| NewPurchaseLine {
        expiry_date: Some(expiry.into()),
        unit_price: Some(100_000),
        merge: true,
        ..line(&milk, Some(thung.clone()), qty)
    };
    orders::add_line(&mut e.db, &owner, &o.id, lot("2027-01-01", 1000)).unwrap();
    let o1 = orders::add_line(&mut e.db, &owner, &o.id, lot("2027-01-01", 1000)).unwrap();
    assert_eq!(o1.lines.len(), 1);
    assert_eq!(o1.lines[0].qty_milli, 2000);
    assert_eq!(o1.lines[0].line_total, Some(200_000));
    assert_eq!(o1.subtotal, Some(200_000));

    // Khác hạn dùng: dòng mới.
    let o2 = orders::add_line(&mut e.db, &owner, &o.id, lot("2027-02-01", 1000)).unwrap();
    assert_eq!(o2.lines.len(), 2);

    // Khác đơn giá: dòng mới.
    let other_price = NewPurchaseLine {
        unit_price: Some(90_000),
        ..lot("2027-01-01", 1000)
    };
    let o3 = orders::add_line(&mut e.db, &owner, &o.id, other_price).unwrap();
    assert_eq!(o3.lines.len(), 3);

    // Dòng có chiết khấu không bị gộp, và dòng mới có chiết khấu cũng không gộp.
    let o = draft(&mut e, None);
    let discounted = NewPurchaseLine {
        discount: 1_000,
        ..lot("2027-01-01", 1000)
    };
    orders::add_line(&mut e.db, &owner, &o.id, discounted.clone()).unwrap();
    let d1 = orders::add_line(&mut e.db, &owner, &o.id, lot("2027-01-01", 1000)).unwrap();
    assert_eq!(d1.lines.len(), 2, "dòng có chiết khấu không bị gộp");
    let d2 = orders::add_line(&mut e.db, &owner, &o.id, discounted).unwrap();
    assert_eq!(d2.lines.len(), 3, "dòng mới có chiết khấu không gộp");
    assert_eq!(d2.lines[1].qty_milli, 1000);

    // merge = false: luôn thêm dòng.
    let plain = NewPurchaseLine {
        merge: false,
        ..lot("2027-01-01", 1000)
    };
    let d3 = orders::add_line(&mut e.db, &owner, &o.id, plain).unwrap();
    assert_eq!(d3.lines.len(), 4);
}

#[test]
fn merge_respects_divisibility() {
    let mut e = env();
    let p = product(&mut e, "Coca", false, COCA);
    let goi = unit_id(&e, &p, "gói");
    let o = draft(&mut e, None);
    let owner = e.owner.clone();
    let merged = |qty: i64| NewPurchaseLine {
        merge: true,
        ..line(&p, Some(goi.clone()), qty)
    };
    // 1 gói = 2,5 chai: chia hết.
    orders::add_line(&mut e.db, &owner, &o.id, merged(1000)).unwrap();
    let before = max_seq(&e);
    // 1,001 gói = 2,5025 chai: lẻ phần nghìn sau khi cộng.
    let err = orders::add_line(&mut e.db, &owner, &o.id, merged(1)).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"), "{err:?}");
    assert_eq!(max_seq(&e), before, "không ghi");
    let err = orders::add_line(&mut e.db, &owner, &o.id, merged(0)).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"), "{err:?}");
    let o = orders::add_line(&mut e.db, &owner, &o.id, merged(1000)).unwrap();
    assert_eq!(o.lines.len(), 1);
    assert_eq!(o.lines[0].qty_milli, 2000);
}

#[test]
fn replay_on_completed_order_still_rejected() {
    let mut e = env();
    let p = product(&mut e, "Coca", false, COCA);
    let owner = e.owner.clone();
    let supplier = suppliers::create(
        &mut e.db,
        &owner,
        NewSupplier {
            name: "Công ty Nước".into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    let o = draft(&mut e, Some(supplier));
    let mut l = line(&p, None, 1000);
    l.request_id = Some(RID_A.into());
    orders::add_line(&mut e.db, &owner, &o.id, l.clone()).unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap();
    let err = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap_err();
    assert_eq!(field_of(&err), Some("status"), "{err:?}");
    let err = orders::add_scan(&mut e.db, &owner, &o.id, COCA, 1000, Some(RID_B)).unwrap_err();
    assert_eq!(field_of(&err), Some("status"), "{err:?}");
}

#[test]
fn replay_on_balanced_stocktake_still_rejected() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    let owner = e.owner.clone();
    stocktake::balance(&mut e.db, &owner, &st.id).unwrap();
    let err = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap_err();
    assert_eq!(field_of(&err), Some("status"), "{err:?}");
}

#[test]
fn prune_drops_entries_older_than_7_days() {
    let mut e = env();
    product(&mut e, "Coca", false, COCA);
    let st = new_stocktake(&mut e);
    st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    let created: String =
        e.db.conn()
            .query_row("SELECT created_at FROM applied_requests", [], |r| r.get(0))
            .unwrap();
    let t0 = chrono::DateTime::parse_from_rfc3339(&created)
        .unwrap()
        .timestamp_millis();
    assert_eq!(
        prune_applied_requests(&mut e.db, t0 + 7 * DAY_MS).unwrap(),
        0
    );
    assert_eq!(
        prune_applied_requests(&mut e.db, t0 + 7 * DAY_MS + 1).unwrap(),
        1
    );
    // Đã quên id: gửi lại sau 7 ngày bị tính như lần đầu.
    let again = st_scan(&mut e, &st.id, scan_code(COCA, 1000, Some(RID_A))).unwrap();
    assert_eq!(counted(&again), Some(2000));
}

#[test]
fn migration_6_adds_local_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    {
        let db = Db::open_at_version_for_test(&path, 5).unwrap();
        assert_eq!(db.schema_version(), 5);
        let n: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'applied_requests'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
    }
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), 6);
    let objects: Vec<(String, String)> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT type, name FROM sqlite_master WHERE tbl_name = 'applied_requests' \
                 ORDER BY type, name",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(objects.contains(&("table".into(), "applied_requests".into())));
    assert!(objects.contains(&("index".into(), "applied_requests_created_at".into())));
    assert!(
        objects.iter().all(|(t, _)| t != "trigger"),
        "bảng cục bộ không có trigger: {objects:?}"
    );
}
