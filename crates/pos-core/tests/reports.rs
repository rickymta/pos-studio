//! Báo cáo (M6): khoảng ngày giờ máy, nhóm kỳ, doanh thu / lợi nhuận, hàng bán chạy, xuất nhập
//! tồn. Fixture lùi giờ bằng `backdate_doc` và chạy báo cáo với `ReportClock::fixed(420, …)` nên
//! kết quả không phụ thuộc múi giờ của máy chạy test.

use std::collections::HashSet;

use chrono::NaiveDate;
use pos_core::auth::{Actor, Permission};
use pos_core::catalog::categories::{self, NewCategory};
use pos_core::catalog::industries;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::reports::sales::{SalesQuery, SalesReport, explain_sales, sales_report};
use pos_core::reports::{DateRange, Group, ReportClock, SalesFilter, SalesTotals, bounds};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine, DiscountInput};
use pos_core::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use pos_core::testing::{
    Doc, SeedIds, actor_for, actor_on, add_device, backdate_doc, open_shift_for_test,
    post_for_test, seeded_db, vn,
};

// ===== Helper =====

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// Giờ máy +07:00, "hôm nay" là 10/11/2026 (sau mọi chứng từ của fixture).
fn clock() -> ReportClock {
    ReportClock::fixed(420, d("2026-11-10"))
}

fn range(from: &str, to: &str) -> DateRange {
    DateRange {
        from: d(from),
        to: d(to),
    }
}

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn denied(permission: &str) -> CoreError {
    CoreError::PermissionDenied {
        permission: permission.into(),
    }
}

fn unit(name: &str, factor: i64, price: i64) -> ProductUnitInput {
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
        barcodes: vec![],
    }
}

/// Hàng `(id, [unit_id theo thứ tự units])`.
struct Item {
    id: String,
    units: Vec<String>,
}

fn product(
    db: &mut Db,
    owner: &Actor,
    name: &str,
    base: &str,
    category_id: Option<&str>,
    units: Vec<ProductUnitInput>,
) -> Item {
    let p = products::create(
        db,
        owner,
        ProductInput {
            sku: None,
            name: name.into(),
            category_id: category_id.map(Into::into),
            brand: None,
            base_unit: base.into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units,
        },
    )
    .unwrap();
    Item {
        id: p.id,
        units: p.units.into_iter().map(|u| u.id).collect(),
    }
}

/// Coca lon (cơ bản `lon`, 10.000) có đơn vị `thùng` 24 lon giá 220.000.
fn coca(db: &mut Db, owner: &Actor, category_id: Option<&str>) -> Item {
    product(
        db,
        owner,
        "Coca lon",
        "lon",
        category_id,
        vec![unit("lon", 1000, 10_000), unit("thùng", 24_000, 220_000)],
    )
}

/// Tồn đầu kỳ `qty` (phần nghìn) với tổng giá trị `amount` (sổ kho `opening`, ref `test`).
fn stock_in(db: &mut Db, owner: &Actor, product_id: &str, qty: i64, amount: i64) {
    post_for_test(
        db,
        owner,
        Movement {
            product_id,
            lot: LotRef::None,
            qty_delta_milli: qty,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(amount),
        },
    );
}

fn line(item: &Item, unit: usize, qty_milli: i64) -> CheckoutLine {
    CheckoutLine {
        product_id: item.id.clone(),
        unit_id: item.units[unit].clone(),
        qty_milli,
        unit_price: None,
        discount: None,
        scale_code: None,
    }
}

fn sale(lines: Vec<CheckoutLine>, paid_cash: i64, paid_transfer: i64) -> Checkout {
    Checkout {
        id: pos_core::ids::new_id(),
        customer_id: None,
        lines,
        discount: None,
        paid_cash,
        paid_transfer,
        note: String::new(),
        expected_total: None,
    }
}

/// Bán rồi lùi hoá đơn về `at` (UTC ISO). Trả hoá đơn.
fn sell_at(db: &mut Db, actor: &Actor, c: Checkout, at: &str) -> invoices::Invoice {
    let inv = invoices::checkout(db, actor, c).unwrap().invoice;
    backdate_doc(db, Doc::Invoice, &inv.id, at);
    inv
}

/// Trả `qty` (đơn vị của dòng × 1000) của dòng `line` rồi lùi phiếu về `at`. Trả id phiếu.
fn return_at(
    db: &mut Db,
    actor: &Actor,
    inv: &invoices::Invoice,
    lines: &[(usize, i64)],
    method: SaleRefundMethod,
    at: &str,
) -> String {
    let (r, _) = returns::create(
        db,
        actor,
        NewSaleReturn {
            id: pos_core::ids::new_id(),
            invoice_id: inv.id.clone(),
            lines: lines
                .iter()
                .map(|(i, q)| NewSaleReturnLine {
                    invoice_line_id: inv.lines[*i].id.clone(),
                    qty_milli: *q,
                })
                .collect(),
            refund_method: method,
            note: String::new(),
        },
    )
    .unwrap();
    backdate_doc(db, Doc::SaleReturn, &r.id, at);
    r.id
}

#[allow(clippy::too_many_arguments)]
fn tot(
    invoice_count: i64,
    gross: i64,
    discount: i64,
    sales: i64,
    return_count: i64,
    returns: i64,
    net: i64,
    cogs: Option<i64>,
) -> SalesTotals {
    SalesTotals {
        invoice_count,
        gross,
        discount,
        sales,
        return_count,
        returns,
        net,
        cogs,
        profit: cogs.map(|c| net - c),
    }
}

fn sum(items: &[&SalesTotals]) -> SalesTotals {
    let opt = |f: &dyn Fn(&SalesTotals) -> Option<i64>| {
        items
            .iter()
            .map(|t| f(t))
            .try_fold(0i64, |acc, v| v.map(|v| acc + v))
    };
    SalesTotals {
        invoice_count: items.iter().map(|t| t.invoice_count).sum(),
        gross: items.iter().map(|t| t.gross).sum(),
        discount: items.iter().map(|t| t.discount).sum(),
        sales: items.iter().map(|t| t.sales).sum(),
        return_count: items.iter().map(|t| t.return_count).sum(),
        returns: items.iter().map(|t| t.returns).sum(),
        net: items.iter().map(|t| t.net).sum(),
        cogs: opt(&|t| t.cogs),
        profit: opt(&|t| t.profit),
    }
}

fn report(db: &Db, actor: &Actor, r: DateRange, group: Group, filter: SalesFilter) -> SalesReport {
    sales_report(
        db.conn(),
        actor,
        &clock(),
        &SalesQuery {
            range: r,
            group,
            filter,
        },
    )
    .unwrap()
}

/// Actor của chủ nhưng chỉ có các quyền `perms`.
fn actor_with(db: &Db, ids: &SeedIds, perms: &[Permission]) -> Actor {
    Actor {
        permissions: perms.iter().copied().collect::<HashSet<_>>(),
        discount_max_pct: Some(0),
        ..actor_for(db, &ids.owner_user_id)
    }
}

// ===== Fixture "Coca" =====

struct CocaFx {
    db: Db,
    ids: SeedIds,
    owner: Actor,
    coca: Item,
    hd1: invoices::Invoice,
    hd2: invoices::Invoice,
    hd3: invoices::Invoice,
    th1: String,
}

/// Coca lon nhập 48 lon giá vốn 7.000/lon; chủ bán (giờ máy +07:00):
/// - HD1 03/11 10:00: 2 lon (20.000) + 1 thùng (220.000, giảm dòng 10.000), giảm cả đơn 23.000
///   (phân bổ 2.000 / 21.000) → tổng 207.000; tiền mặt 210.000, thối 3.000; giá vốn 14.000 +
///   168.000;
/// - HD2 03/11 11:00: 5 lon 50.000 tiền mặt, huỷ lúc 05/11 09:00;
/// - HD3 04/11 23:59:59.999: 1 lon 10.000 chuyển khoản, giá vốn 7.000;
/// - TH1 05/11 00:00:00.000: trả 1 trong 2 lon của HD1 → 9.000, giá vốn 7.000, hoàn tiền mặt.
fn coca_fixture() -> CocaFx {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let coca = coca(&mut db, &owner, None);
    stock_in(&mut db, &owner, &coca.id, 48_000, 336_000);
    let shift = open_shift_for_test(&mut db, &owner, 0);
    backdate_doc(&db, Doc::Shift, &shift, &vn("2026-11-03 07:00"));

    let mut thung = line(&coca, 1, 1_000);
    thung.discount = Some(DiscountInput::Amount(10_000));
    let hd1 = sell_at(
        &mut db,
        &owner,
        Checkout {
            discount: Some(DiscountInput::Amount(23_000)),
            ..sale(vec![line(&coca, 0, 2_000), thung], 210_000, 0)
        },
        &vn("2026-11-03 10:00"),
    );
    let hd2 = sell_at(
        &mut db,
        &owner,
        sale(vec![line(&coca, 0, 5_000)], 50_000, 0),
        &vn("2026-11-03 11:00"),
    );
    let hd3 = sell_at(
        &mut db,
        &owner,
        sale(vec![line(&coca, 0, 1_000)], 0, 10_000),
        &vn("2026-11-04 23:59:59.999"),
    );
    let th1 = return_at(
        &mut db,
        &owner,
        &hd1,
        &[(0, 1_000)],
        SaleRefundMethod::Cash,
        &vn("2026-11-05 00:00:00.000"),
    );
    invoices::cancel(&mut db, &owner, &hd2.id, "Khách đổi ý").unwrap();
    backdate_doc(&db, Doc::Invoice, &hd2.id, &vn("2026-11-05 09:00"));
    CocaFx {
        db,
        ids,
        owner,
        coca,
        hd1,
        hd2,
        hd3,
        th1,
    }
}

// ===== Task 1: khoảng ngày, nhóm kỳ, doanh thu / lợi nhuận =====

#[test]
fn bounds_for_fixed_offset() {
    let r = range("2026-11-03", "2026-11-03");
    assert_eq!(
        bounds(&r, &clock()),
        (
            "2026-11-02T17:00:00.000Z".to_string(),
            "2026-11-03T17:00:00.000Z".to_string()
        )
    );
    let utc = ReportClock::fixed(0, d("2026-11-10"));
    assert_eq!(
        bounds(&range("2026-11-03", "2026-11-05"), &utc),
        (
            "2026-11-03T00:00:00.000Z".to_string(),
            "2026-11-06T00:00:00.000Z".to_string()
        )
    );
    // Độ lệch âm (UTC−05:00) và qua năm mới.
    let ny = ReportClock::fixed(-300, d("2026-12-31"));
    assert_eq!(
        bounds(&range("2026-12-31", "2026-12-31"), &ny),
        (
            "2026-12-31T05:00:00.000Z".to_string(),
            "2027-01-01T05:00:00.000Z".to_string()
        )
    );
    assert_eq!(vn("2026-11-04 23:59:59.999"), "2026-11-04T16:59:59.999Z");
}

#[test]
fn date_range_validation() {
    let c = clock();
    let today = DateRange::parse(None, None, &c).unwrap();
    assert_eq!(today, range("2026-11-10", "2026-11-10"));
    assert_eq!(
        DateRange::parse(Some(" "), Some(""), &c).unwrap(),
        range("2026-11-10", "2026-11-10")
    );
    assert_eq!(
        DateRange::parse(Some("2026-11-03"), None, &c).unwrap(),
        range("2026-11-03", "2026-11-10")
    );
    for (from, to, field) in [
        (Some("03/11/2026"), None, "from"),
        (Some("2026-11-3"), None, "from"),
        (None, Some("2026-13-01"), "to"),
        (Some("2026-11-05"), Some("2026-11-03"), "to"),
        (Some("2023-11-11"), Some("2026-11-11"), "to"),
    ] {
        let e = DateRange::parse(from, to, &c).unwrap_err();
        assert_eq!(field_of(&e), Some(field), "{from:?} {to:?}: {e:?}");
    }
    // 1.096 ngày (gồm cả hai đầu) được, 1.097 thì không.
    let from = d("2024-01-01");
    let ok = (from + chrono::Duration::days(1_095))
        .format("%Y-%m-%d")
        .to_string();
    let over = (from + chrono::Duration::days(1_096))
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        DateRange::parse(Some("2024-01-01"), Some(&ok), &c)
            .unwrap()
            .days(),
        1_096
    );
    let e = DateRange::parse(Some("2024-01-01"), Some(&over), &c).unwrap_err();
    assert_eq!(field_of(&e), Some("to"));

    assert_eq!(Group::parse("week").unwrap(), Group::Week);
    assert_eq!(field_of(&Group::parse("year").unwrap_err()), Some("group"));

    // Nhóm theo ngày: tối đa 186 ngày.
    let (db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let q = |to: &str, group| SalesQuery {
        range: range("2026-01-01", to),
        group,
        filter: SalesFilter::default(),
    };
    // 01/01 + 185 ngày = 05/07 (186 ngày).
    let r = sales_report(db.conn(), &owner, &c, &q("2026-07-05", Group::Day)).unwrap();
    assert_eq!(r.series.len(), 186);
    let e = sales_report(db.conn(), &owner, &c, &q("2026-07-06", Group::Day)).unwrap_err();
    assert_eq!(field_of(&e), Some("group"), "{e:?}");
    let r = sales_report(db.conn(), &owner, &c, &q("2026-07-06", Group::Week)).unwrap();
    assert_eq!(r.series.first().unwrap().period.key, "2025-12-29");
    assert_eq!(r.series.first().unwrap().period.start, d("2026-01-01"));
}

#[test]
fn sales_report_coca_fixture_exact() {
    let fx = coca_fixture();
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-03", "2026-11-05"),
        Group::Day,
        SalesFilter::default(),
    );
    assert_eq!(r.group, Group::Day);
    let keys: Vec<&str> = r.series.iter().map(|p| p.period.key.as_str()).collect();
    assert_eq!(keys, ["2026-11-03", "2026-11-04", "2026-11-05"]);
    assert_eq!(
        r.series[0].totals,
        tot(1, 240_000, 33_000, 207_000, 0, 0, 207_000, Some(182_000))
    );
    assert_eq!(r.series[0].totals.profit, Some(25_000));
    assert_eq!(
        r.series[1].totals,
        tot(1, 10_000, 0, 10_000, 0, 0, 10_000, Some(7_000))
    );
    assert_eq!(r.series[1].totals.profit, Some(3_000));
    assert_eq!(
        r.series[2].totals,
        tot(0, 0, 0, 0, 1, 9_000, -9_000, Some(-7_000))
    );
    assert_eq!(r.series[2].totals.profit, Some(-2_000));
    assert_eq!(
        r.totals,
        tot(
            2,
            250_000,
            33_000,
            217_000,
            1,
            9_000,
            208_000,
            Some(182_000)
        )
    );
    assert_eq!(r.totals.profit, Some(26_000));
    let p = r.payments.unwrap();
    assert_eq!(
        (p.cash, p.transfer, p.debt),
        (207_000, 10_000, 0),
        "tiền mặt là số thực nhận (210.000 − thối 3.000)"
    );
    assert_eq!(
        (p.refund_cash, p.refund_transfer, p.refund_debt),
        (9_000, 0, 0)
    );
    // Một thu ngân (chủ), một quầy (máy chính), tên lấy từ users / devices.
    assert_eq!(r.by_cashier.len(), 1);
    assert_eq!(
        r.by_cashier[0].id.as_deref(),
        Some(fx.ids.owner_user_id.as_str())
    );
    assert_eq!(r.by_cashier[0].name, "Chủ cửa hàng");
    assert_eq!(r.by_cashier[0].totals, r.totals);
    assert_eq!(r.by_device.len(), 1);
    assert_eq!(r.by_device[0].name, "Máy chính");
    assert_eq!(r.by_device[0].totals, r.totals);

    // Khoảng chỉ ngày 05/11: chỉ có phiếu trả.
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-05", "2026-11-05"),
        Group::Day,
        SalesFilter::default(),
    );
    assert_eq!(r.totals, tot(0, 0, 0, 0, 1, 9_000, -9_000, Some(-7_000)));
    assert_eq!(r.payments.unwrap().refund_cash, 9_000);
    // Đối chiếu dữ liệu nguồn của fixture.
    assert_eq!(fx.hd1.total, 207_000);
    assert_eq!(fx.hd3.total, 10_000);
    let _ = (&fx.coca, &fx.th1);
}

#[test]
fn cancelled_invoice_and_cancelled_return_excluded() {
    let mut fx = coca_fixture();
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-01", "2026-11-09"),
        Group::Day,
        SalesFilter::default(),
    );
    // HD2 (đã huỷ) không ở ngày nào: 03/11 chỉ có HD1.
    assert_eq!(r.series[2].period.key, "2026-11-03");
    assert_eq!(r.series[2].totals.invoice_count, 1);
    assert_eq!(r.series[2].totals.sales, 207_000);
    assert_eq!(r.totals.invoice_count, 2);
    assert_eq!(r.totals.net, 208_000);
    let p = r.payments.unwrap();
    assert_eq!(p.cash, 207_000, "tiền HD2 đã huỷ không tính");
    // backdate_doc theo thứ tự: bút toán bán ở giờ bán, bút toán huỷ ở giờ huỷ.
    let ledger: Vec<(String, String)> = {
        let mut stmt = fx
            .db
            .conn()
            .prepare(
                "SELECT kind, created_at FROM stock_ledger WHERE ref_id = ?1 \
                 ORDER BY created_at, rowid",
            )
            .unwrap();
        stmt.query_map([&fx.hd2.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        ledger,
        [
            ("sale".to_string(), vn("2026-11-03 11:00")),
            ("sale_cancel".to_string(), vn("2026-11-05 09:00")),
        ]
    );
    let (created, cancelled): (String, String) = fx
        .db
        .conn()
        .query_row(
            "SELECT created_at, cancelled_at FROM invoices WHERE id = ?1",
            [&fx.hd2.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (created, cancelled),
        (vn("2026-11-03 11:00"), vn("2026-11-05 09:00"))
    );

    returns::cancel(&mut fx.db, &fx.owner, &fx.th1).unwrap();
    backdate_doc(&fx.db, Doc::SaleReturn, &fx.th1, &vn("2026-11-06 08:00"));
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-03", "2026-11-05"),
        Group::Day,
        SalesFilter::default(),
    );
    assert_eq!(r.series[2].totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));
    assert_eq!(r.totals.net, 217_000);
    assert_eq!(r.totals.cogs, Some(189_000));
    assert_eq!(r.totals.profit, Some(28_000));
    assert_eq!(r.payments.unwrap().refund_cash, 0);
    let _ = &fx.hd2;
}

#[test]
fn day_boundary_uses_local_offset() {
    let fx = coca_fixture();
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-04", "2026-11-05"),
        Group::Day,
        SalesFilter::default(),
    );
    // HD3 23:59:59.999 thuộc 04/11, TH1 00:00:00.000 thuộc 05/11.
    assert_eq!(r.series[0].totals.invoice_count, 1);
    assert_eq!(r.series[0].totals.sales, 10_000);
    assert_eq!(r.series[0].totals.return_count, 0);
    assert_eq!(r.series[1].totals.invoice_count, 0);
    assert_eq!(r.series[1].totals.return_count, 1);

    // Cùng dữ liệu, giờ UTC: cả hai rơi vào 04/11 (test bắt được lỗi quên độ lệch).
    let utc = ReportClock::fixed(0, d("2026-11-10"));
    let r = sales_report(
        fx.db.conn(),
        &fx.owner,
        &utc,
        &SalesQuery {
            range: range("2026-11-04", "2026-11-05"),
            group: Group::Day,
            filter: SalesFilter::default(),
        },
    )
    .unwrap();
    assert_eq!(r.series[0].totals.invoice_count, 1);
    assert_eq!(r.series[0].totals.return_count, 1);
    assert_eq!(r.series[1].totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));
}

#[test]
fn week_starts_monday_and_month_groups() {
    let mut fx = coca_fixture();
    // HD4 CN 08/11 23:30, HD5 T2 09/11 00:10, mỗi hoá đơn 1 lon tiền mặt.
    sell_at(
        &mut fx.db,
        &fx.owner,
        sale(vec![line(&fx.coca, 0, 1_000)], 10_000, 0),
        &vn("2026-11-08 23:30"),
    );
    sell_at(
        &mut fx.db,
        &fx.owner,
        sale(vec![line(&fx.coca, 0, 1_000)], 10_000, 0),
        &vn("2026-11-09 00:10"),
    );
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-03", "2026-11-09"),
        Group::Week,
        SalesFilter::default(),
    );
    assert_eq!(r.series.len(), 2);
    let w0 = &r.series[0];
    assert_eq!(
        (w0.period.key.as_str(), w0.period.start, w0.period.end),
        ("2026-11-02", d("2026-11-03"), d("2026-11-08"))
    );
    // HD1 + HD3 + HD4 − TH1.
    assert_eq!(
        w0.totals,
        tot(
            3,
            260_000,
            33_000,
            227_000,
            1,
            9_000,
            218_000,
            Some(189_000)
        )
    );
    let w1 = &r.series[1];
    assert_eq!(
        (w1.period.key.as_str(), w1.period.start, w1.period.end),
        ("2026-11-09", d("2026-11-09"), d("2026-11-09"))
    );
    assert_eq!(
        w1.totals,
        tot(1, 10_000, 0, 10_000, 0, 0, 10_000, Some(7_000))
    );

    // Kỳ trống có số 0 và đủ số kỳ: 20/10..09/11 theo tuần là 4 tuần (19/10, 26/10, 02/11, 09/11).
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-10-20", "2026-11-09"),
        Group::Week,
        SalesFilter::default(),
    );
    let keys: Vec<&str> = r.series.iter().map(|p| p.period.key.as_str()).collect();
    assert_eq!(
        keys,
        ["2026-10-19", "2026-10-26", "2026-11-02", "2026-11-09"]
    );
    assert_eq!(r.series[0].period.start, d("2026-10-20"));
    assert_eq!(r.series[0].totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));
    assert_eq!(r.series[1].totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));

    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-10-20", "2026-11-09"),
        Group::Month,
        SalesFilter::default(),
    );
    let keys: Vec<&str> = r.series.iter().map(|p| p.period.key.as_str()).collect();
    assert_eq!(keys, ["2026-10", "2026-11"]);
    assert_eq!(
        (r.series[0].period.start, r.series[0].period.end),
        (d("2026-10-20"), d("2026-10-31"))
    );
    assert_eq!(
        (r.series[1].period.start, r.series[1].period.end),
        (d("2026-11-01"), d("2026-11-09"))
    );
    assert_eq!(r.series[0].totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));
    assert_eq!(r.series[1].totals, r.totals);
    assert_eq!(r.totals.net, 228_000);
}

// ===== Fixture hai quầy, hai thu ngân, hai danh mục =====

struct TwoFx {
    db: Db,
    ids: SeedIds,
    owner: Actor,
    cashier: Actor,
    main: String,
    counter: String,
    s1: String,
    s2: String,
    drinks: String,
    soft: String,
    snacks: String,
}

/// - Danh mục "Đồ uống" (con "Nước ngọt": Coca lon 10.000, giá vốn 7.000) và "Bánh" (Bánh quy
///   15.000, giá vốn 10.000).
/// - Chủ, máy chính, ca S1: HDa 03/11 09:00 = 2 Coca + 1 Bánh = 35.000 tiền mặt.
/// - Thu ngân, Quầy 2, ca S2: HDb 03/11 10:00 = 3 Coca + 1 Bánh = 45.000 chuyển khoản.
/// - Thu ngân ở Quầy 2 nhận trả 1 Coca của HDa 04/11 08:00 → 10.000 tiền mặt (ca S2), giá vốn
///   7.000.
fn two_fixture() -> TwoFx {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let ind = industries::create(&mut db, &owner, "Tạp hoá", None).unwrap();
    let cat = |db: &mut Db, parent: Option<&str>, name: &str| {
        categories::create(
            db,
            &owner,
            NewCategory {
                industry_id: ind.id.clone(),
                parent_id: parent.map(Into::into),
                name: name.into(),
                sort: None,
            },
        )
        .unwrap()
        .id
    };
    let drinks = cat(&mut db, None, "Đồ uống");
    let soft = cat(&mut db, Some(&drinks), "Nước ngọt");
    let snacks = cat(&mut db, None, "Bánh");
    let coca = coca(&mut db, &owner, Some(&soft));
    let cookie = product(
        &mut db,
        &owner,
        "Bánh quy",
        "gói",
        Some(&snacks),
        vec![unit("gói", 1000, 15_000)],
    );
    stock_in(&mut db, &owner, &coca.id, 48_000, 336_000);
    stock_in(&mut db, &owner, &cookie.id, 20_000, 200_000);

    let counter = add_device(&mut db, "Quầy 2");
    let cashier = actor_on(&db, &ids.cashier_user_id, &counter);
    let s1 = open_shift_for_test(&mut db, &owner, 0);
    let s2 = open_shift_for_test(&mut db, &cashier, 0);
    let hda = sell_at(
        &mut db,
        &owner,
        sale(
            vec![line(&coca, 0, 2_000), line(&cookie, 0, 1_000)],
            35_000,
            0,
        ),
        &vn("2026-11-03 09:00"),
    );
    sell_at(
        &mut db,
        &cashier,
        sale(
            vec![line(&cookie, 0, 1_000), line(&coca, 0, 3_000)],
            0,
            45_000,
        ),
        &vn("2026-11-03 10:00"),
    );
    return_at(
        &mut db,
        &cashier,
        &hda,
        &[(0, 1_000)],
        SaleRefundMethod::Cash,
        &vn("2026-11-04 08:00"),
    );
    TwoFx {
        main: ids.device_id.clone(),
        db,
        ids,
        owner,
        cashier,
        counter,
        s1,
        s2,
        drinks,
        soft,
        snacks,
    }
}

fn filter() -> SalesFilter {
    SalesFilter::default()
}

#[test]
fn filters_shift_cashier_device_category() {
    let fx = two_fixture();
    let all = range("2026-11-01", "2026-11-09");
    let run = |f: SalesFilter| report(&fx.db, &fx.owner, all, Group::Day, f);

    let r = run(filter());
    assert_eq!(
        r.totals,
        tot(2, 80_000, 0, 80_000, 1, 10_000, 70_000, Some(48_000))
    );
    let p = r.payments.unwrap();
    assert_eq!(
        (p.cash, p.transfer, p.refund_cash),
        (35_000, 45_000, 10_000)
    );

    // Phần của chủ / máy chính / ca S1: chỉ HDa (phiếu trả thuộc thu ngân, Quầy 2, ca S2).
    let owner_part = tot(1, 35_000, 0, 35_000, 0, 0, 35_000, Some(24_000));
    // Phần của thu ngân / Quầy 2 / ca S2: HDb + phiếu trả.
    let cashier_part = tot(1, 45_000, 0, 45_000, 1, 10_000, 35_000, Some(24_000));
    for (f, want, cash, transfer, refund) in [
        (
            SalesFilter {
                cashier_id: Some(fx.ids.owner_user_id.clone()),
                ..filter()
            },
            &owner_part,
            35_000,
            0,
            0,
        ),
        (
            SalesFilter {
                device_id: Some(fx.main.clone()),
                ..filter()
            },
            &owner_part,
            35_000,
            0,
            0,
        ),
        (
            SalesFilter {
                shift_id: Some(fx.s1.clone()),
                ..filter()
            },
            &owner_part,
            35_000,
            0,
            0,
        ),
        (
            SalesFilter {
                cashier_id: Some(fx.ids.cashier_user_id.clone()),
                ..filter()
            },
            &cashier_part,
            0,
            45_000,
            10_000,
        ),
        (
            SalesFilter {
                device_id: Some(fx.counter.clone()),
                ..filter()
            },
            &cashier_part,
            0,
            45_000,
            10_000,
        ),
        (
            SalesFilter {
                shift_id: Some(fx.s2.clone()),
                ..filter()
            },
            &cashier_part,
            0,
            45_000,
            10_000,
        ),
    ] {
        let r = run(f.clone());
        assert_eq!(&r.totals, want, "{f:?}");
        let p = r
            .payments
            .expect("không lọc danh mục thì có phương thức thanh toán");
        assert_eq!(
            (p.cash, p.transfer, p.refund_cash),
            (cash, transfer, refund),
            "{f:?}"
        );
    }
    // Kết hợp hai lọc: ca S1 của thu ngân → không có gì.
    let r = run(SalesFilter {
        shift_id: Some(fx.s1.clone()),
        cashier_id: Some(fx.ids.cashier_user_id.clone()),
        ..filter()
    });
    assert_eq!(r.totals, tot(0, 0, 0, 0, 0, 0, 0, Some(0)));

    // Danh mục cha gồm cả con: Coca của HDa (20.000) + HDb (30.000), trả 10.000.
    let drinks = tot(2, 50_000, 0, 50_000, 1, 10_000, 40_000, Some(28_000));
    for cat in [&fx.drinks, &fx.soft] {
        let r = run(SalesFilter {
            category_id: Some(cat.clone()),
            ..filter()
        });
        assert_eq!(r.totals, drinks);
        assert_eq!(
            r.payments, None,
            "lọc danh mục thì bỏ phương thức thanh toán"
        );
    }
    let r = run(SalesFilter {
        category_id: Some(fx.snacks.clone()),
        ..filter()
    });
    assert_eq!(
        r.totals,
        tot(2, 30_000, 0, 30_000, 0, 0, 30_000, Some(20_000))
    );
    // Danh mục + thu ngân.
    let r = run(SalesFilter {
        category_id: Some(fx.drinks.clone()),
        cashier_id: Some(fx.ids.cashier_user_id.clone()),
        ..filter()
    });
    assert_eq!(
        r.totals,
        tot(1, 30_000, 0, 30_000, 1, 10_000, 20_000, Some(14_000))
    );
    // Chuỗi rỗng coi như không lọc.
    let r = run(SalesFilter {
        category_id: Some(" ".into()),
        ..filter()
    });
    assert!(r.payments.is_some());
    assert_eq!(r.totals.net, 70_000);
    let _ = &fx.cashier;
}

#[test]
fn profit_fields_absent_without_report_profit() {
    let fx = two_fixture();
    let sales_only = actor_with(&fx.db, &fx.ids, &[Permission::ReportSales]);
    let r = report(
        &fx.db,
        &sales_only,
        range("2026-11-01", "2026-11-09"),
        Group::Week,
        filter(),
    );
    assert_eq!(r.totals.net, 70_000);
    assert_eq!((r.totals.cogs, r.totals.profit), (None, None));
    assert!(
        r.series
            .iter()
            .all(|p| p.totals.cogs.is_none() && p.totals.profit.is_none())
    );
    assert!(
        r.by_cashier
            .iter()
            .chain(&r.by_device)
            .all(|p| p.totals.cogs.is_none() && p.totals.profit.is_none())
    );
    // `product.view_cost` không thay cho `report.profit` (T6).
    let with_cost = actor_with(
        &fx.db,
        &fx.ids,
        &[Permission::ReportSales, Permission::ProductViewCost],
    );
    let r = report(
        &fx.db,
        &with_cost,
        range("2026-11-01", "2026-11-09"),
        Group::Day,
        filter(),
    );
    assert_eq!(r.totals.cogs, None);
    let profit = actor_with(
        &fx.db,
        &fx.ids,
        &[Permission::ReportSales, Permission::ReportProfit],
    );
    let r = report(
        &fx.db,
        &profit,
        range("2026-11-01", "2026-11-09"),
        Group::Day,
        filter(),
    );
    assert_eq!(
        (r.totals.cogs, r.totals.profit),
        (Some(48_000), Some(22_000))
    );
}

#[test]
fn sales_report_requires_report_sales() {
    let fx = two_fixture();
    let q = SalesQuery {
        range: range("2026-11-01", "2026-11-09"),
        group: Group::Day,
        filter: filter(),
    };
    for actor in [
        &fx.cashier,
        &actor_for(&fx.db, &fx.ids.warehouse_user_id),
        &actor_with(&fx.db, &fx.ids, &[Permission::ReportProfit]),
    ] {
        assert_eq!(
            sales_report(fx.db.conn(), actor, &clock(), &q).unwrap_err(),
            denied("report.sales")
        );
    }
}

#[test]
fn series_and_parties_sum_to_totals() {
    let fx = two_fixture();
    for group in [Group::Day, Group::Week, Group::Month] {
        let r = report(
            &fx.db,
            &fx.owner,
            range("2026-10-15", "2026-11-09"),
            group,
            filter(),
        );
        let series: Vec<&SalesTotals> = r.series.iter().map(|p| &p.totals).collect();
        assert_eq!(sum(&series), r.totals, "{group:?}");
        let cashiers: Vec<&SalesTotals> = r.by_cashier.iter().map(|p| &p.totals).collect();
        assert_eq!(sum(&cashiers), r.totals);
        let devices: Vec<&SalesTotals> = r.by_device.iter().map(|p| &p.totals).collect();
        assert_eq!(sum(&devices), r.totals);
        assert_eq!(r.by_cashier.len(), 2);
        assert_eq!(r.by_device.len(), 2);
        let p = r.payments.unwrap();
        assert_eq!(
            p.cash + p.transfer + p.debt - p.refund_cash - p.refund_transfer - p.refund_debt,
            r.totals.net,
            "thu − hoàn theo phương thức = doanh thu thuần"
        );
    }
    // Thu ngân / quầy sắp theo doanh thu thuần giảm dần (bằng nhau thì theo tên).
    let r = report(
        &fx.db,
        &fx.owner,
        range("2026-11-01", "2026-11-09"),
        Group::Day,
        filter(),
    );
    let names: Vec<&str> = r.by_cashier.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Chủ cửa hàng", "Thu ngân"]);
    let names: Vec<&str> = r.by_device.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Máy chính", "Quầy 2"]);
}

#[test]
fn uses_indexes() {
    let fx = coca_fixture();
    let plan = explain_sales(
        fx.db.conn(),
        &clock(),
        &SalesQuery {
            range: range("2026-11-01", "2026-11-30"),
            group: Group::Day,
            filter: filter(),
        },
    )
    .unwrap();
    let has = |s: &str| plan.iter().any(|d| d.contains(s));
    assert!(has("invoices_created_idx"), "{plan:#?}");
    assert!(has("COVERING INDEX invoice_lines_report_idx"), "{plan:#?}");
    assert!(has("sale_returns_created_idx"), "{plan:#?}");
    assert!(
        has("COVERING INDEX sale_return_lines_report_idx"),
        "{plan:#?}"
    );
}

#[test]
fn migration_7_adds_only_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let objects = |db: &Db, kind: &str| -> Vec<String> {
        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type = ?1 ORDER BY name")
            .unwrap();
        stmt.query_map([kind], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let (tables_v6, indexes_v6) = {
        let db = Db::open_at_version_for_test(&path, 6).unwrap();
        assert_eq!(db.schema_version(), 6);
        (objects(&db, "table"), objects(&db, "index"))
    };
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version(), 7);
    assert_eq!(objects(&db, "table"), tables_v6, "0007 không thêm bảng");
    let new: Vec<String> = objects(&db, "index")
        .into_iter()
        .filter(|i| !indexes_v6.contains(i))
        .collect();
    assert_eq!(
        new,
        [
            "customer_debt_ledger_created_idx",
            "invoice_lines_report_idx",
            "sale_return_lines_report_idx",
            "stock_ledger_created_idx",
            "supplier_debt_ledger_created_idx",
        ]
    );
    // Không đổi cột: mọi bảng giữ đúng cột như bản 6 (so qua số bảng đồng bộ có trigger).
    let synced = objects(&db, "trigger")
        .iter()
        .filter(|t| t.ends_with("_cl_ins"))
        .count();
    assert_eq!(synced, 33);
}
