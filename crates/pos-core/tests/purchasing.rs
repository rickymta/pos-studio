use pos_core::auth::{Actor, Permission};
use pos_core::cash::PayMethod;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::catalog::suppliers::{self, NewSupplier};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{self, LotRef, Movement, MovementKind};
use pos_core::purchasing::orders::{
    self, NewPurchase, NewPurchaseLine, PurchaseHeaderPatch, PurchaseLinePatch, PurchaseOrder,
    PurchaseQuery, PurchaseStatus,
};
use pos_core::purchasing::returns::{
    self, NewPurchaseReturn, NewReturnLine, RefundMethod, ReturnQuery, ReturnStatus,
};
use pos_core::purchasing::supplier_debt::{self, SupplierPayment};
use pos_core::testing::{SeedIds, actor_for, post_for_test, seeded_db};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn reason_of(e: &CoreError) -> &str {
    match e {
        CoreError::ValidationFailed { reason, .. } => reason,
        _ => "",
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
    ids: SeedIds,
    owner: Actor,
    keeper: Actor,
}

fn env() -> Env {
    let (db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let keeper = actor_for(&db, &ids.warehouse_user_id);
    Env {
        db,
        ids,
        owner,
        keeper,
    }
}

fn unit(
    name: &str,
    factor: i64,
    price: i64,
    sale: bool,
    purchase: bool,
    default_purchase: bool,
    barcodes: &[&str],
) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: 10_000,
        last_purchase_price: Some(price),
        for_purchase: purchase,
        for_sale: sale,
        is_default_purchase: default_purchase,
        is_default_sale: sale && factor == 1000,
        barcodes: barcodes.iter().map(|s| s.to_string()).collect(),
    }
}

/// Hàng cơ bản `chai` (bán, nhập 5.000) và `thùng` = 24 chai (nhập mặc định, 100.000).
fn product(env: &mut Env, name: &str, track_lot: bool, thung_barcodes: &[&str]) -> String {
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
            unit("chai", 1000, 5_000, true, true, false, &[]),
            unit("thùng", 24_000, 100_000, false, true, true, thung_barcodes),
        ],
    };
    products::create(&mut env.db, &env.owner.clone(), input)
        .unwrap()
        .id
}

fn unit_id(env: &Env, product_id: &str, name: &str) -> String {
    env.db
        .conn()
        .query_row(
            "SELECT id FROM product_units WHERE product_id = ?1 AND name = ?2",
            [product_id, name],
            |r| r.get(0),
        )
        .unwrap()
}

fn supplier(env: &mut Env) -> String {
    suppliers::create(
        &mut env.db,
        &env.owner.clone(),
        NewSupplier {
            name: "Công ty Nước Mát".into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn line(product_id: &str, qty: i64, price: Option<i64>) -> NewPurchaseLine {
    NewPurchaseLine {
        product_id: product_id.into(),
        unit_id: None,
        qty_milli: qty,
        unit_price: price,
        discount: 0,
        lot_no: None,
        expiry_date: None,
        request_id: None,
        merge: false,
    }
}

fn draft(env: &mut Env, supplier_id: Option<String>) -> PurchaseOrder {
    orders::create_draft(
        &mut env.db,
        &env.owner.clone(),
        NewPurchase {
            supplier_id,
            note: String::new(),
        },
    )
    .unwrap()
}

fn count(env: &Env, sql: &str) -> i64 {
    env.db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn draft_totals_and_discount_allocation() {
    let mut e = env();
    let a = product(&mut e, "Nước A", false, &[]);
    let b = product(&mut e, "Nước B", false, &[]);
    let sup = supplier(&mut e);
    let owner = e.owner.clone();
    let o = draft(&mut e, Some(sup));
    orders::add_line(&mut e.db, &owner, &o.id, line(&a, 1000, Some(100_000))).unwrap();
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&b, 1000, Some(200_000))).unwrap();
    assert_eq!(o.subtotal, Some(300_000));
    assert_eq!(o.lines[0].line_total, Some(100_000));
    let o = orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            discount: Some(30_000),
            paid: Some(100_000),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        (o.total, o.paid, o.debt),
        (Some(270_000), Some(100_000), Some(170_000))
    );
    // Chiết khấu phiếu không vượt tổng tiền hàng; đã trả không vượt tổng thanh toán.
    let err = orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            discount: Some(300_001),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("discount"));
    let err = orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(270_001),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("paid"));

    let done = orders::complete(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(done.status, PurchaseStatus::Completed);
    assert!(done.completed_at.is_some());
    let value_of = |env: &Env, p: &str| -> i64 {
        env.db
            .conn()
            .query_row(
                "SELECT value_delta FROM stock_ledger WHERE product_id = ?1 AND kind = 'purchase'",
                [p],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(value_of(&e, &a), 90_000);
    assert_eq!(value_of(&e, &b), 180_000);
    let cost: (i64, i64) =
        e.db.conn()
            .query_row(
                "SELECT qty_milli, value FROM product_cost WHERE product_id = ?1",
                [&a],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
    assert_eq!(cost, (24_000, 90_000));
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
}

#[test]
fn fractional_units_must_divide_exactly() {
    let mut e = env();
    let owner = e.owner.clone();
    let input = ProductInput {
        sku: None,
        name: "Kẹo".into(),
        category_id: None,
        brand: None,
        base_unit: "viên".into(),
        track_lot: false,
        is_weighed: false,
        scale_plu: None,
        min_stock_milli: 0,
        description: None,
        active: true,
        units: vec![
            unit("viên", 1000, 1_000, true, true, false, &[]),
            unit("thùng", 24_000, 24_000, false, true, true, &[]),
            unit("lốc", 6_000, 6_000, false, true, false, &[]),
            // 2,5 viên: số lượng lẻ phần nghìn không quy đổi tròn được.
            unit("gói", 2_500, 2_500, false, true, false, &[]),
        ],
    };
    let p = products::create(&mut e.db, &owner, input).unwrap().id;
    let o = draft(&mut e, None);
    let with_unit = |name: &str, qty: i64, e: &Env| NewPurchaseLine {
        unit_id: Some(unit_id(e, &p, name)),
        ..line(&p, qty, None)
    };
    // 1,5 thùng = 36 viên; 0,35 lốc = 2,1 viên: chia hết nên hợp lệ.
    let l = with_unit("thùng", 1500, &e);
    assert!(orders::add_line(&mut e.db, &owner, &o.id, l).is_ok());
    let l = with_unit("lốc", 350, &e);
    assert!(orders::add_line(&mut e.db, &owner, &o.id, l).is_ok());
    let l = with_unit("gói", 1000, &e);
    assert!(orders::add_line(&mut e.db, &owner, &o.id, l).is_ok());
    let l = with_unit("gói", 1001, &e);
    let err = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    // Sửa dòng sang số lượng lẻ cũng bị chặn.
    let o = orders::get(&e.db, &owner, &o.id).unwrap();
    let gói = o.lines.iter().find(|l| l.unit_name == "gói").unwrap();
    let err = orders::update_line(
        &mut e.db,
        &owner,
        &o.id,
        &gói.id,
        PurchaseLinePatch {
            qty_milli: Some(1003),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    // 1,5 thùng đã hoàn thành đúng 36 viên.
    let t = o.lines.iter().find(|l| l.unit_name == "thùng").unwrap();
    assert_eq!(t.qty_milli * t.factor_milli / 1000, 36_000);
}

#[test]
fn default_price_is_last_purchase_price_and_override_needs_edit_cost() {
    let mut e = env();
    let p = product(&mut e, "Nước", false, &[]);
    let (owner, keeper) = (e.owner.clone(), e.keeper.clone());
    let o = draft(&mut e, None);
    let o = orders::add_line(&mut e.db, &keeper, &o.id, line(&p, 1000, None)).unwrap();
    assert_eq!(o.lines[0].unit_price, Some(100_000));
    assert_eq!(o.lines[0].unit_name, "thùng");
    // Đặt đúng giá gần nhất thì không cần quyền; khác giá thì cần `purchase.edit_cost`.
    assert!(orders::add_line(&mut e.db, &keeper, &o.id, line(&p, 1000, Some(100_000))).is_ok());
    let err =
        orders::add_line(&mut e.db, &keeper, &o.id, line(&p, 1000, Some(90_000))).unwrap_err();
    assert_eq!(denied(&err), Some("purchase.edit_cost"));
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, Some(90_000))).unwrap();
    assert_eq!(o.lines[2].unit_price, Some(90_000));
    // Sửa giá dòng cũng cần quyền.
    let lid = o.lines[0].id.clone();
    let err = orders::update_line(
        &mut e.db,
        &keeper,
        &o.id,
        &lid,
        PurchaseLinePatch {
            unit_price: Some(1),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("purchase.edit_cost"));
    // Thủ kho sửa số lượng dòng giá đã đặt riêng thì không bị hỏi quyền giá.
    let lid = o.lines[2].id.clone();
    let o = orders::update_line(
        &mut e.db,
        &keeper,
        &o.id,
        &lid,
        PurchaseLinePatch {
            qty_milli: Some(2000),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(o.lines[2].line_total, Some(180_000));
    // Đơn vị không thuộc hàng bị chặn.
    let p2 = product(&mut e, "Nước 2", false, &[]);
    let mut l = line(&p2, 1000, None);
    // Đơn vị của hàng khác.
    l.unit_id = Some(unit_id(&e, &p, "chai"));
    let err = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap_err();
    assert_eq!(field_of(&err), Some("unit_id"));
}

#[test]
fn complete_requires_expiry_for_lot_products_and_supplier_for_debt() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Sữa", true, &[]);
    let o = draft(&mut e, None);
    let err = orders::complete(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("lines"));
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    let err = orders::complete(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("expiry_date"));
    let lid = o.lines[0].id.clone();
    orders::update_line(
        &mut e.db,
        &owner,
        &o.id,
        &lid,
        PurchaseLinePatch {
            expiry_date: Some(Some("2030-05-01".into())),
            ..Default::default()
        },
    )
    .unwrap();
    // Chưa trả đồng nào và không có NCC: nợ > 0 nên bắt buộc NCC.
    let err = orders::complete(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("supplier_id"));
    // Trả đủ thì không cần NCC.
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(100_000),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(orders::complete(&mut e.db, &owner, &o.id).is_ok());
    // Hạn dùng sai định dạng bị chặn ngay ở dòng.
    let o2 = draft(&mut e, None);
    let mut l = line(&p, 1000, None);
    l.expiry_date = Some("2030-5-1".into());
    let err = orders::add_line(&mut e.db, &owner, &o2.id, l).unwrap_err();
    assert_eq!(field_of(&err), Some("expiry_date"));
}

#[test]
fn complete_posts_ledger_debt_cash_and_last_price() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Sữa", true, &[]);
    let sup = supplier(&mut e);
    let o = draft(&mut e, Some(sup.clone()));
    let mut l = line(&p, 2000, Some(120_000));
    l.lot_no = Some("L01".into());
    l.expiry_date = Some("2030-05-01".into());
    let o = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    let o = orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(50_000),
            paid_method: Some(PayMethod::Transfer),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(o.debt, Some(190_000));
    orders::complete(&mut e.db, &owner, &o.id).unwrap();

    // Sổ kho theo lô: 2 thùng = 48 chai, lô L01.
    let (qty, lot_no): (i64, String) =
        e.db.conn()
            .query_row(
                "SELECT sl.qty_milli, l.lot_no FROM stock_lots sl JOIN lots l ON l.id = sl.lot_id \
             WHERE sl.product_id = ?1",
                [&p],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
    assert_eq!((qty, lot_no.as_str()), (48_000, "L01"));
    let debt: i64 =
        e.db.conn()
            .query_row(
                "SELECT debt_balance FROM suppliers WHERE id = ?1",
                [&sup],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(debt, 190_000);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM supplier_debt_ledger WHERE kind = 'purchase' AND delta = 190000"
        ),
        1
    );
    let cash: (String, String, String, i64) =
        e.db.conn()
            .query_row(
                "SELECT code, kind, method, amount FROM cash_entries WHERE category = 'purchase'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
    assert_eq!(
        cash,
        (
            "PC000001".into(),
            "payment".into(),
            "transfer".into(),
            50_000
        )
    );
    let last: i64 = e
        .db
        .conn()
        .query_row(
            "SELECT last_purchase_price FROM product_units WHERE product_id = ?1 AND name = 'thùng'",
            [&p],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(last, 120_000);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'purchase.complete'"
        ),
        1
    );
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
}

#[test]
fn failed_post_rolls_back_whole_complete() {
    let mut e = env();
    let owner = e.owner.clone();
    let a = product(&mut e, "A", false, &[]);
    let b = product(&mut e, "B", false, &[]);
    let sup = supplier(&mut e);
    let o = draft(&mut e, Some(sup.clone()));
    orders::add_line(&mut e.db, &owner, &o.id, line(&a, 1000, None)).unwrap();
    orders::add_line(&mut e.db, &owner, &o.id, line(&b, 1000, None)).unwrap();
    // Xoá hàng B sau khi đã vào phiếu: `post` của dòng thứ hai báo lỗi.
    products::delete(&mut e.db, &owner, &b).unwrap();
    assert!(orders::complete(&mut e.db, &owner, &o.id).is_err());
    assert_eq!(count(&e, "SELECT COUNT(*) FROM stock_ledger"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM supplier_debt_ledger"), 0);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM stock_lots"), 0);
    let o = orders::get(&e.db, &owner, &o.id).unwrap();
    assert_eq!(o.status, PurchaseStatus::Draft);
}

#[test]
fn add_scan_merges_same_unit_and_unknown_barcode_404() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &["8938500000017"]);
    let o = draft(&mut e, None);
    orders::add_scan(&mut e.db, &owner, &o.id, "8938500000017", 1000, None).unwrap();
    let o = orders::add_scan(&mut e.db, &owner, &o.id, "8938500000017", 1000, None).unwrap();
    assert_eq!(o.lines.len(), 1);
    assert_eq!(o.lines[0].qty_milli, 2000);
    assert_eq!(o.lines[0].unit_name, "thùng");
    assert_eq!(o.lines[0].unit_price, Some(100_000));
    assert_eq!(o.subtotal, Some(200_000));
    // Dòng thêm tay cùng (hàng, đơn vị) không bị gộp lại; quét tiếp cộng vào dòng đầu.
    orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    let o = orders::add_scan(&mut e.db, &owner, &o.id, "8938500000017", 500, None).unwrap();
    assert_eq!(o.lines.len(), 2);
    assert_eq!(o.lines[0].qty_milli, 2500);
    let err = orders::add_scan(&mut e.db, &owner, &o.id, "0000000000000", 1000, None).unwrap_err();
    assert_eq!(err, CoreError::NotFound);
    let err = orders::add_scan(&mut e.db, &owner, &o.id, "8938500000017", 0, None).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
}

#[test]
fn completed_order_is_immutable() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let o = draft(&mut e, None);
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(100_000),
            ..Default::default()
        },
    )
    .unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap();
    let lid = o.lines[0].id.clone();
    let err = orders::update_line(
        &mut e.db,
        &owner,
        &o.id,
        &lid,
        PurchaseLinePatch {
            qty_milli: Some(2000),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    let err = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    let err = orders::remove_line(&mut e.db, &owner, &o.id, &lid).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    let err = orders::update_header(&mut e.db, &owner, &o.id, PurchaseHeaderPatch::default())
        .unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    let err = orders::complete(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
}

#[test]
fn remove_line_and_totals_follow() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let o = draft(&mut e, None);
    orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            discount: Some(150_000),
            paid: Some(50_000),
            ..Default::default()
        },
    )
    .unwrap();
    let lid = o.lines[1].id.clone();
    let o = orders::remove_line(&mut e.db, &owner, &o.id, &lid).unwrap();
    // Tổng tiền hàng còn 100.000: chiết khấu / đã trả bị kẹp theo.
    assert_eq!(o.lines.len(), 1);
    assert_eq!(
        (o.subtotal, o.discount, o.total, o.paid, o.debt),
        (Some(100_000), Some(100_000), Some(0), Some(0), Some(0))
    );
    assert_eq!(
        orders::remove_line(&mut e.db, &owner, &o.id, &lid).unwrap_err(),
        CoreError::NotFound
    );
}

#[test]
fn cancel_completed_reverses_or_blocks_when_stock_insufficient() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let sup = supplier(&mut e);
    let make = |e: &mut Env| -> PurchaseOrder {
        let o = draft(e, Some(sup.clone()));
        let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
        orders::update_header(
            &mut e.db,
            &owner,
            &o.id,
            PurchaseHeaderPatch {
                paid: Some(40_000),
                ..Default::default()
            },
        )
        .unwrap();
        orders::complete(&mut e.db, &owner, &o.id).unwrap()
    };
    let debt_of = |e: &Env| -> i64 {
        e.db.conn()
            .query_row(
                "SELECT debt_balance FROM suppliers WHERE id = ?1",
                [&sup],
                |r| r.get(0),
            )
            .unwrap()
    };

    // Huỷ được: tồn, giá trị và công nợ về như cũ; hoàn tiền bằng phiếu thu.
    let o = make(&mut e);
    assert_eq!(debt_of(&e), 60_000);
    let c = orders::cancel(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(c.status, PurchaseStatus::Cancelled);
    assert_eq!(debt_of(&e), 0);
    let cost: (i64, i64) =
        e.db.conn()
            .query_row(
                "SELECT qty_milli, value FROM product_cost WHERE product_id = ?1",
                [&p],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
    assert_eq!(cost, (0, 0));
    let receipt: (String, i64) =
        e.db.conn()
            .query_row(
                "SELECT code, amount FROM cash_entries WHERE kind = 'receipt'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
    assert_eq!(receipt, ("PT000001".into(), 40_000));
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM supplier_debt_ledger WHERE kind = 'purchase_cancel' AND delta = -60000"
        ),
        1
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'purchase.cancel'"
        ),
        1
    );
    let err = orders::cancel(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());

    // Đã xuất bớt thì không đủ tồn để đảo: giữ nguyên mọi thứ.
    let o = make(&mut e);
    post_for_test(
        &mut e.db,
        &owner,
        Movement {
            product_id: &p,
            lot: LotRef::None,
            qty_delta_milli: -1000,
            kind: MovementKind::PurchaseReturn,
            ref_type: "test",
            ref_id: "x",
            ref_line_id: None,
            amount: None,
        },
    );
    let err = orders::cancel(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    assert!(reason_of(&err).contains("không đủ tồn"), "{err:?}");
    assert_eq!(debt_of(&e), 60_000);
    assert_eq!(
        orders::get(&e.db, &owner, &o.id).unwrap().status,
        PurchaseStatus::Completed
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM cash_entries WHERE kind = 'receipt'"
        ),
        1
    );
}

#[test]
fn cancel_blocked_by_purchase_return_and_draft_cancel_is_free() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let sup = supplier(&mut e);
    let o = draft(&mut e, Some(sup.clone()));
    // Huỷ nháp: không ghi sổ.
    let d = orders::cancel(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(d.status, PurchaseStatus::Cancelled);
    assert_eq!(count(&e, "SELECT COUNT(*) FROM stock_ledger"), 0);
    let err = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));

    let o = draft(&mut e, Some(sup.clone()));
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(&p, 1000, None)).unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap();
    e.db.conn()
        .execute(
            "INSERT INTO purchase_returns(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, supplier_id, purchase_order_id) \
             VALUES ('r1', ?1, 'x', 'x', 'v', ?2, 'TN000001', ?3, ?4)",
            [&e.ids.store_id, &e.ids.device_id, &sup, &o.id],
        )
        .unwrap();
    let err = orders::cancel(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    assert!(reason_of(&err).contains("trả hàng"), "{err:?}");
}

#[test]
fn prices_hidden_without_view_cost() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let mut blind = owner.clone();
    blind.permissions.remove(&Permission::ProductViewCost);
    let o = draft(&mut e, None);
    // Thiếu quyền xem giá vẫn thêm được dòng (giá mặc định) nhưng không thấy tiền.
    let o = orders::add_line(&mut e.db, &blind, &o.id, line(&p, 1000, None)).unwrap();
    assert_eq!(o.lines[0].unit_price, None);
    assert_eq!(o.lines[0].line_total, None);
    assert_eq!(o.lines[0].discount, None);
    assert_eq!(
        (o.subtotal, o.total, o.paid, o.debt),
        (None, None, None, None)
    );
    let got = orders::get(&e.db, &blind, &o.id).unwrap();
    assert_eq!(got.total, None);
    let full = orders::get(&e.db, &owner, &o.id).unwrap();
    assert_eq!(full.total, Some(100_000));
    let err = orders::complete(&mut e.db, &blind, &o.id).unwrap_err();
    assert_eq!(denied(&err), Some("product.view_cost"));
    let page = orders::list(&e.db, &blind, PurchaseQuery::default()).unwrap();
    assert_eq!(page.items[0].total, None);
    assert_eq!(page.items[0].line_count, 1);
    // Thu ngân không có quyền nhập hàng.
    let cashier = actor_for(&e.db, &e.ids.cashier_user_id);
    assert_eq!(
        denied(&orders::get(&e.db, &cashier, &o.id).unwrap_err()),
        Some("purchase.complete")
    );
}

#[test]
fn list_filters_and_pages() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let sup = supplier(&mut e);
    let a = draft(&mut e, Some(sup.clone()));
    let b = draft(&mut e, None);
    let b = orders::add_line(&mut e.db, &owner, &b.id, line(&p, 1000, None)).unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &b.id,
        PurchaseHeaderPatch {
            paid: Some(100_000),
            ..Default::default()
        },
    )
    .unwrap();
    orders::complete(&mut e.db, &owner, &b.id).unwrap();

    let all = orders::list(&e.db, &owner, PurchaseQuery::default()).unwrap();
    assert_eq!(all.items.len(), 2);
    assert_eq!(all.items[0].id, b.id, "mới nhất trước");
    assert_eq!(all.items[0].total, Some(100_000));
    let q = |f: &dyn Fn(&mut PurchaseQuery)| {
        let mut q = PurchaseQuery::default();
        f(&mut q);
        orders::list(&e.db, &owner, q).unwrap().items
    };
    assert_eq!(q(&|q| q.status = Some(PurchaseStatus::Draft)).len(), 1);
    assert_eq!(
        q(&|q| q.supplier_id = Some(sup.clone()))[0]
            .supplier_name
            .as_deref(),
        Some("Công ty Nước Mát")
    );
    assert_eq!(q(&|q| q.q = Some("pn000002".into())).len(), 1);
    assert_eq!(q(&|q| q.from = Some("2999-01-01".into())).len(), 0);
    assert_eq!(q(&|q| q.to = Some("2999-01-01".into())).len(), 2);
    let err = orders::list(
        &e.db,
        &owner,
        PurchaseQuery {
            from: Some("hôm qua".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("from"));
    let first = orders::list(
        &e.db,
        &owner,
        PurchaseQuery {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(first.items.len(), 1);
    let second = orders::list(
        &e.db,
        &owner,
        PurchaseQuery {
            limit: 1,
            cursor: first.next_cursor,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(second.items[0].id, a.id);
    assert!(second.next_cursor.is_none());
}

fn cost_of(e: &Env, p: &str) -> (i64, i64) {
    e.db.conn()
        .query_row(
            "SELECT qty_milli, value FROM product_cost WHERE product_id = ?1",
            [p],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

/// Phiếu 1 thùng, giá `price`, đã hoàn thành (đủ tiền, không NCC).
fn buy(e: &mut Env, p: &str, price: i64, paid: i64) -> PurchaseOrder {
    let owner = e.owner.clone();
    let o = draft(e, None);
    let o = orders::add_line(&mut e.db, &owner, &o.id, line(p, 1000, Some(price))).unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(paid),
            ..Default::default()
        },
    )
    .unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap()
}

#[test]
fn cancel_reverses_original_rows_even_if_unit_factor_changed() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let o = buy(&mut e, &p, 100_000, 100_000);
    assert_eq!(cost_of(&e, &p), (24_000, 100_000));
    // Đổi hệ số của đơn vị đã nhập sau khi hoàn thành.
    e.db.conn()
        .execute(
            "UPDATE product_units SET factor_milli = 12000 WHERE product_id = ?1 AND name = 'thùng'",
            [&p],
        )
        .unwrap();
    let c = orders::cancel(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(c.status, PurchaseStatus::Cancelled);
    // Đảo đúng 24.000 và đúng 100.000 của dòng gốc.
    assert_eq!(cost_of(&e, &p), (0, 0));
    let (q, v): (i64, i64) = e
        .db
        .conn()
        .query_row(
            "SELECT qty_delta_milli, value_delta FROM stock_ledger WHERE kind = 'purchase_cancel'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((q, v), (-24_000, -100_000));
    let refund: (String, i64) =
        e.db.conn()
            .query_row(
                "SELECT kind, amount FROM cash_entries WHERE kind = 'receipt'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
    assert_eq!(refund, ("receipt".into(), 100_000));
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
}

#[test]
fn cancel_removes_exact_value_of_that_order_only() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let a = buy(&mut e, &p, 100_000, 100_000);
    let b = buy(&mut e, &p, 120_000, 120_000);
    assert_eq!(cost_of(&e, &p), (48_000, 220_000));
    orders::cancel(&mut e.db, &owner, &a.id).unwrap();
    // Không phải giá bình quân (110.000): chỉ trừ giá trị của phiếu A.
    assert_eq!(cost_of(&e, &p), (24_000, 120_000));
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
    orders::cancel(&mut e.db, &owner, &b.id).unwrap();
    assert_eq!(cost_of(&e, &p), (0, 0));
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
}

#[test]
fn only_purchase_cancel_may_carry_amount_on_outbound() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    buy(&mut e, &p, 100_000, 100_000);
    let res = e.db.write(&owner, |ctx| {
        ledger::post(
            ctx,
            &Movement {
                product_id: &p,
                lot: LotRef::None,
                qty_delta_milli: -1000,
                kind: MovementKind::PurchaseReturn,
                ref_type: "test",
                ref_id: "x",
                ref_line_id: None,
                amount: Some(1),
            },
        )
    });
    assert_eq!(field_of(&res.unwrap_err()), Some("amount"));
}

#[test]
fn discounts_need_edit_cost_but_echoing_unchanged_values_does_not() {
    let mut e = env();
    let (owner, keeper) = (e.owner.clone(), e.keeper.clone());
    let p = product(&mut e, "Nước", false, &[]);
    let o = draft(&mut e, None);
    // Chiết khấu dòng khác 0 khi thêm cần quyền.
    let mut l = line(&p, 1000, None);
    l.discount = 1_000;
    let err = orders::add_line(&mut e.db, &keeper, &o.id, l.clone()).unwrap_err();
    assert_eq!(denied(&err), Some("purchase.edit_cost"));
    let o = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    let lid = o.lines[0].id.clone();
    // Thủ kho gửi lại nguyên giá và chiết khấu: được.
    let o = orders::update_line(
        &mut e.db,
        &keeper,
        &o.id,
        &lid,
        PurchaseLinePatch {
            qty_milli: Some(2000),
            unit_price: o.lines[0].unit_price,
            discount: o.lines[0].discount,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(o.lines[0].qty_milli, 2000);
    // Đổi chiết khấu dòng: bị chặn.
    let err = orders::update_line(
        &mut e.db,
        &keeper,
        &o.id,
        &lid,
        PurchaseLinePatch {
            discount: Some(0),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("purchase.edit_cost"));
    // Giá riêng (đã đặt bởi chủ) gửi lại nguyên vẹn thì được; đổi thì không.
    let o = orders::update_line(
        &mut e.db,
        &owner,
        &o.id,
        &lid,
        PurchaseLinePatch {
            unit_price: Some(90_000),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        orders::update_line(
            &mut e.db,
            &keeper,
            &o.id,
            &lid,
            PurchaseLinePatch {
                unit_price: Some(90_000),
                ..Default::default()
            },
        )
        .is_ok()
    );
    // Đổi đơn vị mà không nêu giá: giá mặc định, không cần quyền.
    let chai = unit_id(&e, &p, "chai");
    let o = orders::update_line(
        &mut e.db,
        &keeper,
        &o.id,
        &lid,
        PurchaseLinePatch {
            unit_id: Some(chai),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(o.lines[0].unit_price, Some(5_000));
    // Chiết khấu phiếu: đổi cần quyền, gửi lại nguyên vẹn thì không.
    let err = orders::update_header(
        &mut e.db,
        &keeper,
        &o.id,
        PurchaseHeaderPatch {
            discount: Some(500),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("purchase.edit_cost"));
    assert!(
        orders::update_header(
            &mut e.db,
            &keeper,
            &o.id,
            PurchaseHeaderPatch {
                discount: Some(0),
                note: Some("ghi chú".into()),
                ..Default::default()
            },
        )
        .is_ok()
    );
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            discount: Some(500),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        orders::update_header(
            &mut e.db,
            &keeper,
            &o.id,
            PurchaseHeaderPatch {
                discount: Some(500),
                ..Default::default()
            },
        )
        .is_ok()
    );
}

#[test]
fn cancel_also_reverses_cost_adjust_rows() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Sữa", true, &[]);
    // Dựng trạng thái tồn âm (M2 không tạo được qua API): lô X tồn -2000, giá trị -20000.
    let (store, dev) = (e.ids.store_id.clone(), e.ids.device_id.clone());
    let c = e.db.conn();
    c.execute(
        "INSERT INTO lots(id, store_id, created_at, updated_at, row_version, updated_by_device, \
         product_id, lot_no, expiry_date) VALUES ('lotx', ?1, 't', 't', 'v1', ?2, ?3, NULL, '2029-01-01')",
        rusqlite::params![store, dev, p],
    )
    .unwrap();
    c.execute(
        "INSERT INTO stock_lots(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, product_id, lot_id, qty_milli) VALUES ('sl1', ?1, 't', 't', 'v2', ?2, ?3, 'lotx', -2000)",
        rusqlite::params![store, dev, p],
    )
    .unwrap();
    c.execute(
        "INSERT INTO product_cost(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, product_id, qty_milli, value, last_unit_cost) \
         VALUES ('pc1', ?1, 't', 't', 'v3', ?2, ?3, -2000, -20000, 10000)",
        rusqlite::params![store, dev, p],
    )
    .unwrap();
    c.execute(
        "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, product_id, lot_id, qty_delta_milli, value_delta, kind) \
         VALUES ('sg1', ?1, 't', 't', 'v4', ?2, ?3, 'lotx', -2000, -20000, 'opening')",
        rusqlite::params![store, dev, p],
    )
    .unwrap();
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());

    // Nhập 2000 (2 chai) giá 30000 vào lô khác: tồn về 0, value 10000 -> cost_adjust -10000.
    let o = draft(&mut e, None);
    let mut l = line(&p, 2000, Some(15_000));
    l.unit_id = Some(unit_id(&e, &p, "chai"));
    l.expiry_date = Some("2030-01-01".into());
    let o = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(30_000),
            ..Default::default()
        },
    )
    .unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(cost_of(&e, &p), (0, 0));
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'cost_adjust' AND value_delta = -10000"
        ),
        1
    );
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());

    orders::cancel(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(cost_of(&e, &p), (-2000, -20000));
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'cost_adjust' AND value_delta = 10000"
        ),
        1
    );
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
}

// ===== Trả hàng NCC và công nợ NCC =====

/// Phiếu nhập `qty` thùng giá `price`/thùng cho NCC, không trả đồng nào (ghi nợ toàn bộ).
fn buy_on_debt(
    e: &mut Env,
    p: &str,
    sup: &str,
    qty: i64,
    price: i64,
    lot: Option<(&str, &str)>,
) -> PurchaseOrder {
    let owner = e.owner.clone();
    let o = draft(e, Some(sup.to_string()));
    let mut l = line(p, qty, Some(price));
    if let Some((no, exp)) = lot {
        l.lot_no = Some(no.into());
        l.expiry_date = Some(exp.into());
    }
    let o = orders::add_line(&mut e.db, &owner, &o.id, l).unwrap();
    orders::complete(&mut e.db, &owner, &o.id).unwrap()
}

fn debt_of(e: &Env, sup: &str) -> i64 {
    e.db.conn()
        .query_row(
            "SELECT debt_balance FROM suppliers WHERE id = ?1",
            [sup],
            |r| r.get(0),
        )
        .unwrap()
}

fn rline(p: &str, unit: &str, lot: Option<&str>, qty: i64, price: i64) -> NewReturnLine {
    NewReturnLine {
        product_id: p.into(),
        unit_id: unit.into(),
        lot_id: lot.map(str::to_string),
        qty_milli: qty,
        unit_price: Some(price),
    }
}

fn new_return(
    sup: &str,
    order: Option<&str>,
    method: RefundMethod,
    lines: Vec<NewReturnLine>,
) -> NewPurchaseReturn {
    NewPurchaseReturn {
        supplier_id: sup.into(),
        purchase_order_id: order.map(str::to_string),
        refund_method: method,
        note: String::new(),
        lines,
    }
}

#[test]
fn return_without_price_uses_order_price_then_last_purchase_price() {
    let mut e = env();
    let keeper = e.keeper.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let thung = unit_id(&e, &p, "thùng");
    let sup = supplier(&mut e);
    let o = buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    assert_eq!(debt_of(&e, &sup), 240_000);

    // Theo phiếu gốc, không gửi giá: lấy giá dòng phiếu (240.000 / thùng) → 0,5 thùng = 120.000.
    let mut l = rline(&p, &thung, None, 500, 0);
    l.unit_price = None;
    returns::create(
        &mut e.db,
        &keeper,
        new_return(&sup, Some(&o.id), RefundMethod::Debt, vec![l]),
    )
    .unwrap();
    assert_eq!(debt_of(&e, &sup), 120_000);

    // Không theo phiếu: lấy giá nhập gần nhất của đơn vị chai.
    let chai_price: i64 =
        e.db.conn()
            .query_row(
                "SELECT last_purchase_price FROM product_units WHERE id = ?1",
                [&chai],
                |r| r.get(0),
            )
            .unwrap();
    assert!(chai_price > 0);
    let mut l = rline(&p, &chai, None, 2000, 0);
    l.unit_price = None;
    returns::create(
        &mut e.db,
        &keeper,
        new_return(&sup, None, RefundMethod::Debt, vec![l]),
    )
    .unwrap();
    assert_eq!(debt_of(&e, &sup), 120_000 - 2 * chai_price);
    let stored: i64 =
        e.db.conn()
            .query_row(
                "SELECT l.unit_price FROM purchase_return_lines l \
             WHERE l.unit_id = ?1",
                [&chai],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(stored, chai_price);
}

#[test]
fn return_issues_at_average_cost_and_reduces_debt() {
    let mut e = env();
    let keeper = e.keeper.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    assert_eq!(cost_of(&e, &p), (24_000, 240_000));
    assert_eq!(debt_of(&e, &sup), 240_000);

    let r = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 6000, 11_000)],
        ),
    )
    .unwrap();
    assert_eq!(r.status, ReturnStatus::Completed);
    assert_eq!(r.total, Some(66_000));
    assert!(r.code.starts_with("TN"));
    // Kho giảm theo bình quân 10.000/chai (60.000), nợ giảm theo giá trả (66.000).
    assert_eq!(cost_of(&e, &p), (18_000, 180_000));
    assert_eq!(debt_of(&e, &sup), 174_000);
    let (qty, value, kind): (i64, i64, String) =
        e.db.conn()
            .query_row(
                "SELECT qty_delta_milli, value_delta, kind FROM stock_ledger \
             WHERE ref_type = 'purchase_return' AND ref_id = ?1",
                [&r.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
    assert_eq!(
        (qty, value, kind.as_str()),
        (-6000, -60_000, "purchase_return")
    );
    let (base, cv): (i64, i64) =
        e.db.conn()
            .query_row(
                "SELECT base_qty_milli, cost_value FROM purchase_return_lines WHERE return_id = ?1",
                [&r.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
    assert_eq!((base, cv), (6000, 60_000));
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'purchase_return.create'"
        ),
        1
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM supplier_debt_ledger \
             WHERE kind = 'purchase_return' AND delta = -66000"
        ),
        1
    );
    let owner = e.owner.clone();
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());

    // Quyền: thu ngân không trả hàng.
    let cashier = actor_for(&e.db, &e.ids.cashier_user_id);
    let err = returns::create(
        &mut e.db,
        &cashier,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 1)],
        ),
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("purchase.return"));
    // Quy ra đơn vị cơ bản phải chia hết: 0,001 thùng = 24 chai... nhưng 1/1000 thùng x 24 = 24 ok;
    // dùng hệ số lẻ để kiểm tra lỗi.
    let thung = unit_id(&e, &p, "thùng");
    e.db.conn()
        .execute(
            "UPDATE product_units SET factor_milli = 1500 WHERE id = ?1",
            [&thung],
        )
        .unwrap();
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &thung, None, 1, 1)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
}

#[test]
fn return_requires_lot_and_respects_lot_stock() {
    let mut e = env();
    let keeper = e.keeper.clone();
    let p = product(&mut e, "Sữa", true, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, Some(("L1", "2027-06-30")));
    let lot: String =
        e.db.conn()
            .query_row("SELECT id FROM lots WHERE product_id = ?1", [&p], |r| {
                r.get(0)
            })
            .unwrap();
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 10_000)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("lot_id"));
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, Some(&lot), 24_001, 10_000)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    // Lỗi giữa chừng làm cả phiếu rollback.
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![
                rline(&p, &chai, Some(&lot), 20_000, 10_000),
                rline(&p, &chai, Some(&lot), 5000, 10_000),
            ],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    assert_eq!(count(&e, "SELECT COUNT(*) FROM purchase_returns"), 0);
    assert_eq!(cost_of(&e, &p), (24_000, 240_000));
    // Trả đủ trong tồn lô thì được.
    returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, Some(&lot), 24_000, 10_000)],
        ),
    )
    .unwrap();
    assert_eq!(cost_of(&e, &p), (0, 0));
}

#[test]
fn return_against_order_capped_by_received_minus_returned() {
    let mut e = env();
    let keeper = e.keeper.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    let other = {
        let owner = e.owner.clone();
        suppliers::create(
            &mut e.db,
            &owner,
            NewSupplier {
                name: "NCC khác".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    };
    let o = buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    // Phiếu nhập khác để tồn đủ, nhưng phiếu được chọn mới là giới hạn.
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 20_000, 10_000)],
        ),
    )
    .unwrap();
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 5000, 10_000)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 4000, 10_000)],
        ),
    )
    .unwrap();
    // Sai NCC, phiếu nháp.
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &other,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 1)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("purchase_order_id"));
    let d = draft(&mut e, Some(sup.clone()));
    let err = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            Some(&d.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 1)],
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("purchase_order_id"));
}

#[test]
fn cash_refund_creates_receipt_and_cancel_writes_opposite_entry() {
    let mut e = env();
    let (keeper, owner) = (e.keeper.clone(), e.owner.clone());
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    let r = returns::create(
        &mut e.db,
        &keeper,
        new_return(
            &sup,
            None,
            RefundMethod::Cash,
            vec![rline(&p, &chai, None, 2000, 12_000)],
        ),
    )
    .unwrap();
    let (code, kind, method, amount): (String, String, String, i64) =
        e.db.conn()
            .query_row(
                "SELECT code, kind, method, amount FROM cash_entries \
             WHERE category = 'purchase_return' AND ref_id = ?1",
                [&r.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
    assert!(code.starts_with("PT"));
    assert_eq!(
        (kind.as_str(), method.as_str(), amount),
        ("receipt", "cash", 24_000)
    );
    // Hoàn tiền mặt không đụng công nợ.
    assert_eq!(debt_of(&e, &sup), 240_000);

    // Thủ kho không có purchase.complete nên không huỷ được.
    let err = returns::cancel(&mut e.db, &keeper, &r.id).unwrap_err();
    assert_eq!(denied(&err), Some("purchase.complete"));
    let c = returns::cancel(&mut e.db, &owner, &r.id).unwrap();
    assert_eq!(c.status, ReturnStatus::Cancelled);
    let (n, code2): (i64, String) =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*), MAX(code) FROM cash_entries \
             WHERE category = 'purchase_return' AND kind = 'payment' AND amount = 24000 \
             AND ref_id = ?1",
                [&r.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
    assert_eq!(n, 1);
    assert!(code2.starts_with("PC"));
    // Không xoá dòng quỹ nào.
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM cash_entries WHERE deleted_at IS NOT NULL"
        ),
        0
    );
    let err = returns::cancel(&mut e.db, &owner, &r.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
}

#[test]
fn cancel_return_restores_stock_value_and_debt() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let thung = unit_id(&e, &p, "thùng");
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    buy_on_debt(&mut e, &p, &sup, 1000, 360_000, None);
    let before = (cost_of(&e, &p), debt_of(&e, &sup));
    let last_before = last_cost_of(&e, &p);
    assert_eq!(last_before, 15_000);
    assert_eq!(before, ((48_000, 600_000), 600_000));

    let r = returns::create(
        &mut e.db,
        &owner,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![
                rline(&p, &chai, None, 10_000, 13_000),
                rline(&p, &thung, None, 1000, 300_000),
            ],
        ),
    )
    .unwrap();
    assert_eq!(r.total, Some(130_000 + 300_000));
    assert_ne!(cost_of(&e, &p), before.0);
    // Hệ số đơn vị đổi sau khi trả: huỷ vẫn dùng số lượng cơ sở đã lưu.
    e.db.conn()
        .execute(
            "UPDATE product_units SET factor_milli = 12000 WHERE id = ?1",
            [&thung],
        )
        .unwrap();
    let c = returns::cancel(&mut e.db, &owner, &r.id).unwrap();
    assert_eq!(c.status, ReturnStatus::Cancelled);
    assert_eq!((cost_of(&e, &p), debt_of(&e, &sup)), before);
    assert_eq!(last_cost_of(&e, &p), last_before);
    let lot_qty: i64 =
        e.db.conn()
            .query_row(
                "SELECT qty_milli FROM stock_lots WHERE product_id = ?1",
                [&p],
                |x| x.get(0),
            )
            .unwrap();
    assert_eq!(lot_qty, 48_000);
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM stock_ledger WHERE kind = 'purchase_return_cancel'"
        ),
        2
    );
    assert_eq!(
        count(
            &e,
            "SELECT COUNT(*) FROM supplier_debt_ledger \
             WHERE kind = 'purchase_return_cancel' AND delta = 430000"
        ),
        1
    );
    assert!(ledger::verify_balances(&e.db, &owner).unwrap().is_empty());
    let got = returns::get(&e.db, &owner, &r.id).unwrap();
    assert_eq!(got.status, ReturnStatus::Cancelled);
    let page = returns::list(
        &e.db,
        &owner,
        ReturnQuery {
            supplier_id: Some(sup),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(page.items.len(), 1);
}

#[test]
fn supplier_payment_and_history_running_balance() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 500_000, None);
    let entry = supplier_debt::pay(
        &mut e.db,
        &owner,
        &sup,
        SupplierPayment {
            id: None,
            amount: 200_000,
            method: PayMethod::Transfer,
            note: "Trả đợt 1".into(),
        },
    )
    .unwrap();
    assert!(entry.code.starts_with("PC"));
    assert_eq!(entry.category, "supplier_payment");
    assert_eq!(debt_of(&e, &sup), 300_000);

    let h = supplier_debt::history(&e.db, &owner, &sup, None, 50).unwrap();
    let rows: Vec<(&str, i64, i64)> = h
        .items
        .iter()
        .map(|d| (d.kind.as_str(), d.delta, d.balance_after))
        .collect();
    assert_eq!(
        rows,
        [
            ("payment", -200_000, 300_000),
            ("purchase", 500_000, 500_000)
        ]
    );
    assert_eq!(h.items[0].ref_code.as_deref(), Some(entry.code.as_str()));
    assert!(h.items[1].ref_code.as_deref().unwrap().starts_with("PN"));
    // Phân trang giữ đúng số dư.
    let first = supplier_debt::history(&e.db, &owner, &sup, None, 1).unwrap();
    assert_eq!(first.items[0].balance_after, 300_000);
    let second =
        supplier_debt::history(&e.db, &owner, &sup, first.next_cursor.as_deref(), 1).unwrap();
    assert_eq!(second.items[0].balance_after, 500_000);

    // Trả vượt nợ: số dư âm.
    supplier_debt::pay(
        &mut e.db,
        &owner,
        &sup,
        SupplierPayment {
            id: None,
            amount: 400_000,
            method: PayMethod::Cash,
            note: String::new(),
        },
    )
    .unwrap();
    assert_eq!(debt_of(&e, &sup), -100_000);
    for bad_amount in [0, -5, 1_000_000_000_001] {
        let err = supplier_debt::pay(
            &mut e.db,
            &owner,
            &sup,
            SupplierPayment {
                id: None,
                amount: bad_amount,
                method: PayMethod::Cash,
                note: String::new(),
            },
        )
        .unwrap_err();
        assert_eq!(field_of(&err), Some("amount"));
    }

    let cashier = actor_for(&e.db, &e.ids.cashier_user_id);
    let err = supplier_debt::history(&e.db, &cashier, &sup, None, 50).unwrap_err();
    assert!(matches!(err, CoreError::PermissionDenied { .. }), "{err:?}");
    let err = supplier_debt::pay(
        &mut e.db,
        &cashier,
        &sup,
        SupplierPayment {
            id: None,
            amount: 1,
            method: PayMethod::Cash,
            note: String::new(),
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("partner.debt"));
    let err = supplier_debt::history(&e.db, &owner, "khong-co", None, 50).unwrap_err();
    assert!(matches!(err, CoreError::NotFound));
}

/// V17: trả nợ NCC idempotent theo `id` client như thu nợ khách.
#[test]
fn supplier_payment_idempotent_by_id() {
    let mut e = env();
    let owner = e.owner.clone();
    let sup = supplier(&mut e);
    let other = supplier(&mut e);
    let pay = |id: &str, amount: i64| SupplierPayment {
        id: Some(id.to_string()),
        amount,
        method: PayMethod::Cash,
        note: String::new(),
    };
    let counts = |e: &Env| {
        (
            count(
                e,
                "SELECT COUNT(*) FROM cash_entries WHERE category = 'supplier_payment'",
            ),
            count(
                e,
                "SELECT COUNT(*) FROM supplier_debt_ledger WHERE kind = 'payment'",
            ),
        )
    };
    let id = pos_core::ids::new_id();
    let first = supplier_debt::pay(&mut e.db, &owner, &sup, pay(&id, 100_000)).unwrap();
    assert_eq!(first.id, id);
    assert!(!first.replayed);
    assert_eq!(counts(&e), (1, 1));
    assert_eq!(debt_of(&e, &sup), -100_000);

    // Gửi lại cùng id (kể cả số tiền khác): phiếu cũ, không ghi thêm.
    let again = supplier_debt::pay(&mut e.db, &owner, &sup, pay(&id, 999)).unwrap();
    assert!(again.replayed);
    assert_eq!(
        (again.id.as_str(), again.code.as_str()),
        (id.as_str(), first.code.as_str())
    );
    assert_eq!(again.amount, 100_000);
    assert_eq!(counts(&e), (1, 1));
    assert_eq!(debt_of(&e, &sup), -100_000);

    // Cùng id với NCC khác → field id.
    let err = supplier_debt::pay(&mut e.db, &owner, &other, pay(&id, 1)).unwrap_err();
    assert_eq!(field_of(&err), Some("id"));
    // id sai dạng → field id.
    let err = supplier_debt::pay(&mut e.db, &owner, &sup, pay("khong-phai-uuid", 1)).unwrap_err();
    assert_eq!(field_of(&err), Some("id"));
    assert_eq!(counts(&e), (1, 1));
    assert_eq!(debt_of(&e, &other), 0);
}

#[test]
fn order_with_return_cannot_be_cancelled() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    let o = buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    let r = returns::create(
        &mut e.db,
        &owner,
        new_return(
            &sup,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 10_000)],
        ),
    )
    .unwrap();
    let err = orders::cancel(&mut e.db, &owner, &o.id).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));
    assert!(reason_of(&err).contains("trả hàng"), "{err:?}");
    // Huỷ phiếu trả thì phiếu nhập huỷ được.
    returns::cancel(&mut e.db, &owner, &r.id).unwrap();
    orders::cancel(&mut e.db, &owner, &o.id).unwrap();
    assert_eq!(debt_of(&e, &sup), 0);
    assert_eq!(cost_of(&e, &p), (0, 0));
}

#[test]
fn return_amounts_hidden_without_view_cost() {
    let mut e = env();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    let r = returns::create(
        &mut e.db,
        &owner,
        new_return(
            &sup,
            None,
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 1000, 10_000)],
        ),
    )
    .unwrap();
    // Thu ngân xem phiếu trả qua purchase.complete? Không có; cấp riêng purchase.return, không có view_cost.
    e.db.conn()
        .execute(
            "DELETE FROM role_permissions WHERE role_id = ?1 AND permission = 'product.view_cost'",
            [&e.ids.warehouse_role_id],
        )
        .unwrap();
    let blind = actor_for(&e.db, &e.ids.warehouse_user_id);
    let got = returns::get(&e.db, &blind, &r.id).unwrap();
    assert_eq!(got.total, None);
    assert!(
        got.lines
            .iter()
            .all(|l| l.unit_price.is_none() && l.line_total.is_none())
    );
    let page = returns::list(&e.db, &blind, ReturnQuery::default()).unwrap();
    assert_eq!(page.items[0].total, None);
}

fn last_cost_of(e: &Env, p: &str) -> i64 {
    e.db.conn()
        .query_row(
            "SELECT last_unit_cost FROM product_cost WHERE product_id = ?1",
            [p],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn cancelled_return_frees_the_order_cap() {
    let mut e = env();
    let keeper = e.keeper.clone();
    let owner = e.owner.clone();
    let p = product(&mut e, "Nước", false, &[]);
    let chai = unit_id(&e, &p, "chai");
    let sup = supplier(&mut e);
    let o = buy_on_debt(&mut e, &p, &sup, 1000, 240_000, None);
    let full = || {
        new_return(
            &sup,
            Some(&o.id),
            RefundMethod::Debt,
            vec![rline(&p, &chai, None, 24_000, 10_000)],
        )
    };
    let r = returns::create(&mut e.db, &keeper, full()).unwrap();
    let err = returns::create(&mut e.db, &keeper, full()).unwrap_err();
    assert_eq!(field_of(&err), Some("qty_milli"));
    returns::cancel(&mut e.db, &owner, &r.id).unwrap();
    returns::create(&mut e.db, &keeper, full()).unwrap();
    assert_eq!(cost_of(&e, &p), (0, 0));
}
