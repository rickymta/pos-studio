//! Báo cáo (M6): khoảng ngày giờ máy, nhóm kỳ, doanh thu / lợi nhuận, hàng bán chạy, xuất nhập
//! tồn. Fixture lùi giờ bằng `backdate_doc` và chạy báo cáo với `ReportClock::fixed(420, …)` nên
//! kết quả không phụ thuộc múi giờ của máy chạy test.

use std::collections::HashSet;

use chrono::NaiveDate;
use pos_core::auth::{Actor, Permission};
use pos_core::cash::{CashSource, PayMethod};
use pos_core::catalog::categories::{self, NewCategory};
use pos_core::catalog::customers::{self, NewCustomer};
use pos_core::catalog::industries;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::catalog::suppliers::{self, NewSupplier};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::import::{PerfSales, commit_bytes, demo_sales, load_sample, perf_sales, perf_xlsx};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind, verify_balances};
use pos_core::purchasing::orders::{self, NewPurchase, NewPurchaseLine};
use pos_core::purchasing::returns::RefundMethod;
use pos_core::purchasing::returns::{self as purchase_returns, NewPurchaseReturn, NewReturnLine};
use pos_core::purchasing::supplier_debt::{self, SupplierPayment};
use pos_core::reports::debts::{DebtQuery, DebtReport, DebtRow, Party, debt_report};
use pos_core::reports::movement::{
    MovementQuery, MovementReport, MovementRow, Qv, movement_report,
};
use pos_core::reports::overview::{explain_overview, overview};
use pos_core::reports::products::{
    ProductGroup, ProductRow, ProductSort, ProductsQuery, ProductsReport, UNCATEGORIZED,
    products_report,
};
use pos_core::reports::sales::{SalesQuery, SalesReport, explain_sales, sales_report};
use pos_core::reports::shifts::{ShiftReportQuery, shift_report};
use pos_core::reports::xlsx::{movement_xlsx, products_xlsx, sales_xlsx};
use pos_core::reports::{DateRange, Group, ReportClock, SalesFilter, SalesTotals, bounds};
use pos_core::sales::customer_debt::{self, CustomerPayment};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine, DiscountInput};
use pos_core::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use pos_core::stocktake::{self, NewStocktake, StocktakeScan};
use pos_core::testing::{
    Doc, SeedIds, actor_for, actor_on, add_device, backdate_doc, open_shift_for_test,
    post_for_test, seeded_db, seeded_db_at, vn,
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
    let db = Db::open_at_version_for_test(&path, 7).unwrap();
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
            "products_min_stock_idx",
            "sale_return_lines_report_idx",
            "stock_ledger_created_idx",
            "stock_lots_in_stock_idx",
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

// ===== Task 2: hàng bán chạy =====

fn products_q(r: DateRange, group: ProductGroup, sort: ProductSort, limit: i64) -> ProductsQuery {
    ProductsQuery {
        range: r,
        filter: SalesFilter::default(),
        group,
        sort,
        q: None,
        limit,
    }
}

fn products(db: &Db, actor: &Actor, q: &ProductsQuery) -> ProductsReport {
    products_report(db.conn(), actor, &clock(), q).unwrap()
}

/// `(sold, returned, net_milli, sales, returns, net, cogs, profit, margin_bp)` của một dòng.
type Nums = (
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Option<i64>,
);

fn nums(r: &ProductRow) -> Nums {
    (
        r.sold_milli,
        r.returned_milli,
        r.net_milli,
        r.sales,
        r.returns,
        r.net,
        r.cogs,
        r.profit,
        r.margin_bp,
    )
}

#[test]
fn products_report_multi_unit_in_base_units() {
    let fx = coca_fixture();
    let r = products(
        &fx.db,
        &fx.owner,
        &products_q(
            range("2026-11-03", "2026-11-05"),
            ProductGroup::Product,
            ProductSort::Qty,
            50,
        ),
    );
    assert_eq!(r.total_rows, 1);
    let row = &r.rows[0];
    assert_eq!(row.id.as_deref(), Some(fx.coca.id.as_str()));
    assert_eq!(row.sku.as_deref(), Some("SP000001"));
    assert_eq!(row.name, "Coca lon");
    assert_eq!(row.base_unit.as_deref(), Some("lon"));
    // 2 lon + 1 thùng (24) + 1 lon = 27 lon; trả 1; HD2 đã huỷ không tính.
    assert_eq!(
        nums(row),
        (
            27_000,
            1_000,
            26_000,
            217_000,
            9_000,
            208_000,
            Some(182_000),
            Some(26_000),
            Some(1_250)
        )
    );
    let units: Vec<(&str, i64)> = row
        .display_units
        .iter()
        .map(|u| (u.name.as_str(), u.factor_milli))
        .collect();
    assert_eq!(units, [("thùng", 24_000), ("lon", 1_000)]);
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

    // Theo danh mục: hàng không danh mục vào "Chưa phân loại".
    let r = products(
        &fx.db,
        &fx.owner,
        &products_q(
            range("2026-11-03", "2026-11-05"),
            ProductGroup::Category,
            ProductSort::Revenue,
            50,
        ),
    );
    assert_eq!(r.rows.len(), 1);
    assert_eq!(
        (r.rows[0].id.as_deref(), r.rows[0].name.as_str()),
        (None, UNCATEGORIZED)
    );
    assert_eq!(r.rows[0].sku, None);
    assert!(r.rows[0].display_units.is_empty());
    assert_eq!(
        nums(&r.rows[0]),
        nums(&{
            let mut p = row.clone();
            p.id = None;
            p
        })
    );
}

/// Ba hàng A / B / C bán trong một hoá đơn 03/11 của chủ:
/// - A: 5 × 10.000, giá vốn 9.000 → số lượng 5, doanh thu 50.000, lợi nhuận 5.000;
/// - B: 2 × 50.000, giá vốn 20.000 → 2, 100.000, 60.000;
/// - C: 3 × 30.000, giá vốn 5.000 → 3, 90.000, 75.000.
fn abc_fixture() -> (Db, SeedIds, Actor, [Item; 3]) {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut items = Vec::new();
    for (name, price, cost) in [
        ("Hàng A", 10_000, 9_000),
        ("Hàng B", 50_000, 20_000),
        ("Hàng C", 30_000, 5_000),
    ] {
        let it = product(
            &mut db,
            &owner,
            name,
            "cái",
            None,
            vec![unit("cái", 1000, price)],
        );
        stock_in(&mut db, &owner, &it.id, 10_000, cost * 10);
        items.push(it);
    }
    let items: [Item; 3] = items.try_into().ok().unwrap();
    open_shift_for_test(&mut db, &owner, 0);
    sell_at(
        &mut db,
        &owner,
        sale(
            vec![
                line(&items[0], 0, 5_000),
                line(&items[1], 0, 2_000),
                line(&items[2], 0, 3_000),
            ],
            240_000,
            0,
        ),
        &vn("2026-11-03 10:00"),
    );
    (db, ids, owner, items)
}

#[test]
fn products_sort_and_limit() {
    let (db, _ids, owner, _items) = abc_fixture();
    let r3 = range("2026-11-01", "2026-11-09");
    let names =
        |r: &ProductsReport| -> Vec<String> { r.rows.iter().map(|r| r.name.clone()).collect() };
    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Qty, 50),
    );
    assert_eq!(names(&r), ["Hàng A", "Hàng C", "Hàng B"]);
    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Revenue, 50),
    );
    assert_eq!(names(&r), ["Hàng B", "Hàng C", "Hàng A"]);
    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Profit, 50),
    );
    assert_eq!(names(&r), ["Hàng C", "Hàng B", "Hàng A"]);
    let profits: Vec<Option<i64>> = r.rows.iter().map(|r| r.profit).collect();
    assert_eq!(profits, [Some(75_000), Some(60_000), Some(5_000)]);
    // Tỉ suất: 75.000 / 90.000 = 83,33% → 8.333 phần vạn.
    assert_eq!(r.rows[0].margin_bp, Some(8_333));

    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Revenue, 2),
    );
    assert_eq!((r.rows.len(), r.total_rows), (2, 3));
    assert_eq!(names(&r), ["Hàng B", "Hàng C"]);
    let all = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Revenue, 0),
    );
    assert_eq!((all.rows.len(), all.total_rows), (3, 3));
    let s = |f: fn(&ProductRow) -> i64| all.rows.iter().map(f).sum::<i64>();
    assert_eq!(s(|r| r.sales), all.totals.sales);
    assert_eq!(s(|r| r.returns), all.totals.returns);
    assert_eq!(s(|r| r.net), all.totals.net);
    assert_eq!(s(|r| r.cogs.unwrap()), all.totals.cogs.unwrap());
    assert_eq!(all.totals.net, 240_000);
    // `limit` âm là mặc định 50.
    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Qty, -1),
    );
    assert_eq!(r.rows.len(), 3);
    // `q` chỉ thu hẹp dòng, không đổi tổng.
    let r = products(
        &db,
        &owner,
        &ProductsQuery {
            q: Some("hang b".into()),
            ..products_q(r3, ProductGroup::Product, ProductSort::Qty, 50)
        },
    );
    assert_eq!(names(&r), ["Hàng B"]);
    assert_eq!(r.totals.net, 240_000);
}

/// Hoà khoá sắp xếp ở mép trang: thứ tự theo tên, không theo thứ tự tạo / id.
#[test]
fn products_page_ties_break_by_name() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut items = Vec::new();
    for name in ["Hàng Z", "Hàng Y", "Hàng X", "Hàng W"] {
        let price = if name == "Hàng W" { 5_000 } else { 10_000 };
        let it = product(
            &mut db,
            &owner,
            name,
            "cái",
            None,
            vec![unit("cái", 1000, price)],
        );
        stock_in(&mut db, &owner, &it.id, 10_000, 50_000);
        items.push(it);
    }
    open_shift_for_test(&mut db, &owner, 0);
    sell_at(
        &mut db,
        &owner,
        sale(
            items.iter().map(|it| line(it, 0, 1_000)).collect(),
            35_000,
            0,
        ),
        &vn("2026-11-03 10:00"),
    );
    let r3 = range("2026-11-01", "2026-11-09");
    let names = |limit: i64| -> Vec<String> {
        products(
            &db,
            &owner,
            &products_q(r3, ProductGroup::Product, ProductSort::Revenue, limit),
        )
        .rows
        .into_iter()
        .map(|r| r.name)
        .collect()
    };
    assert_eq!(names(1), ["Hàng X"]);
    assert_eq!(names(2), ["Hàng X", "Hàng Y"]);
    assert_eq!(names(4), ["Hàng X", "Hàng Y", "Hàng Z", "Hàng W"]);
    let r = products(
        &db,
        &owner,
        &products_q(r3, ProductGroup::Product, ProductSort::Revenue, 1),
    );
    assert_eq!(r.total_rows, 4);
}

#[test]
fn products_by_category_includes_uncategorized() {
    let mut fx = two_fixture();
    let bag = product(
        &mut fx.db,
        &fx.owner,
        "Túi nilon",
        "cái",
        None,
        vec![unit("cái", 1000, 1_000)],
    );
    stock_in(&mut fx.db, &fx.owner, &bag.id, 100_000, 50_000);
    sell_at(
        &mut fx.db,
        &fx.owner,
        sale(vec![line(&bag, 0, 2_000)], 2_000, 0),
        &vn("2026-11-03 11:00"),
    );
    let q = products_q(
        range("2026-11-01", "2026-11-09"),
        ProductGroup::Category,
        ProductSort::Revenue,
        50,
    );
    let r = products(&fx.db, &fx.owner, &q);
    let rows: Vec<(Option<&str>, &str, i64, i64)> = r
        .rows
        .iter()
        .map(|r| (r.id.as_deref(), r.name.as_str(), r.net_milli, r.net))
        .collect();
    // Danh mục con "Nước ngọt" là một dòng riêng (không gộp lên "Đồ uống").
    assert_eq!(
        rows,
        [
            (Some(fx.soft.as_str()), "Nước ngọt", 4_000, 40_000),
            (Some(fx.snacks.as_str()), "Bánh", 2_000, 30_000),
            (None, UNCATEGORIZED, 2_000, 2_000),
        ]
    );
    assert_eq!(r.totals.net, 72_000);
    let s: i64 = r.rows.iter().map(|r| r.net).sum();
    assert_eq!(s, r.totals.net);
    // `q` theo tên danh mục (không dấu, không phân biệt hoa thường).
    let r = products(
        &fx.db,
        &fx.owner,
        &ProductsQuery {
            q: Some("NUOC".into()),
            ..q.clone()
        },
    );
    assert_eq!(r.rows.len(), 1);
    assert_eq!(r.rows[0].name, "Nước ngọt");
    // Lọc danh mục cha: chỉ hàng của "Nước ngọt".
    let r = products(
        &fx.db,
        &fx.owner,
        &ProductsQuery {
            filter: SalesFilter {
                category_id: Some(fx.drinks.clone()),
                ..SalesFilter::default()
            },
            ..q
        },
    );
    assert_eq!(r.rows.len(), 1);
    assert_eq!(r.totals.net, 40_000);
}

#[test]
fn products_sort_profit_needs_report_profit() {
    let (db, ids, _owner, _items) = abc_fixture();
    let sales_only = actor_with(&db, &ids, &[Permission::ReportSales]);
    let r3 = range("2026-11-01", "2026-11-09");
    let e = products_report(
        db.conn(),
        &sales_only,
        &clock(),
        &products_q(r3, ProductGroup::Product, ProductSort::Profit, 50),
    )
    .unwrap_err();
    assert_eq!(e, denied("report.profit"));
    let r = products(
        &db,
        &sales_only,
        &products_q(r3, ProductGroup::Product, ProductSort::Qty, 50),
    );
    assert_eq!(r.rows.len(), 3);
    assert!(
        r.rows
            .iter()
            .all(|r| r.cogs.is_none() && r.profit.is_none() && r.margin_bp.is_none())
    );
    assert_eq!((r.totals.cogs, r.totals.profit), (None, None));
    let cashier = actor_for(&db, &ids.cashier_user_id);
    assert_eq!(
        products_report(
            db.conn(),
            &cashier,
            &clock(),
            &products_q(r3, ProductGroup::Product, ProductSort::Qty, 50)
        )
        .unwrap_err(),
        denied("report.sales")
    );
}

// ===== Task 2: xuất nhập tồn =====

fn movement(db: &Db, actor: &Actor, r: DateRange) -> MovementReport {
    movement_report(
        db.conn(),
        actor,
        &clock(),
        &MovementQuery {
            range: r,
            category_id: None,
            q: None,
            only_active: true,
            cursor: None,
            limit: 50,
        },
    )
    .unwrap()
}

fn qv(qty_milli: i64, value: i64) -> Qv {
    Qv {
        qty_milli,
        value: Some(value),
    }
}

/// `(opening, purchase, purchase_return, sale, sale_return, adjust, closing)`.
fn cols(r: &MovementRow) -> [Qv; 7] {
    [
        r.opening,
        r.purchase,
        r.purchase_return,
        r.sale,
        r.sale_return,
        r.adjust,
        r.closing,
    ]
}

/// Lùi các bút toán tồn đầu kỳ của `stock_in` (ref `test`) về `at`.
fn backdate_test_opening(db: &Db, at: &str) {
    db.conn()
        .execute(
            "UPDATE stock_ledger SET created_at = ?1, updated_at = ?1 WHERE ref_type = 'test'",
            [at],
        )
        .unwrap();
}

fn new_supplier(db: &mut Db, owner: &Actor) -> String {
    suppliers::create(
        db,
        owner,
        NewSupplier {
            name: "NCC Nước".into(),
            ..NewSupplier::default()
        },
    )
    .unwrap()
    .id
}

/// Phiếu nhập `qty` (phần nghìn đơn vị cơ bản) giá `price`/đơn vị, ghi nợ NCC, lùi về `at`.
fn purchase_at(
    db: &mut Db,
    owner: &Actor,
    sup: &str,
    item: &Item,
    qty: i64,
    price: i64,
    at: &str,
) -> String {
    let o = orders::create_draft(
        db,
        owner,
        NewPurchase {
            supplier_id: Some(sup.into()),
            note: String::new(),
        },
    )
    .unwrap();
    orders::add_line(
        db,
        owner,
        &o.id,
        NewPurchaseLine {
            product_id: item.id.clone(),
            unit_id: Some(item.units[0].clone()),
            qty_milli: qty,
            unit_price: Some(price),
            discount: 0,
            lot_no: None,
            expiry_date: None,
            request_id: None,
            merge: false,
        },
    )
    .unwrap();
    orders::complete(db, owner, &o.id).unwrap();
    backdate_doc(db, Doc::PurchaseOrder, &o.id, at);
    o.id
}

struct MoveFx {
    db: Db,
    ids: SeedIds,
    owner: Actor,
    a: Item,
}

/// Hàng A (chai): đầu kỳ 100 × 10.000 (01/11), nhập 50 × 13.000 (03/11, bình quân 11.000), bán 30
/// (04/11, giá vốn 330.000), khách trả 5 (05/11 09:00, 55.000) + trả NCC 10 (05/11 10:00,
/// 110.000), kiểm kho đếm 112 khi hệ thống 115 → −3 (06/11, −33.000), bán 20 (08/11, 220.000).
fn move_fixture() -> MoveFx {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Nước A",
        "chai",
        None,
        vec![unit("chai", 1000, 20_000)],
    );
    stock_in(&mut db, &owner, &a.id, 100_000, 1_000_000);
    backdate_test_opening(&db, &vn("2026-11-01 08:00"));
    let sup = new_supplier(&mut db, &owner);
    purchase_at(
        &mut db,
        &owner,
        &sup,
        &a,
        50_000,
        13_000,
        &vn("2026-11-03 09:00"),
    );
    let shift = open_shift_for_test(&mut db, &owner, 0);
    backdate_doc(&db, Doc::Shift, &shift, &vn("2026-11-04 07:00"));
    let inv = sell_at(
        &mut db,
        &owner,
        sale(vec![line(&a, 0, 30_000)], 600_000, 0),
        &vn("2026-11-04 10:00"),
    );
    return_at(
        &mut db,
        &owner,
        &inv,
        &[(0, 5_000)],
        SaleRefundMethod::Cash,
        &vn("2026-11-05 09:00"),
    );
    let pr = purchase_returns::create(
        &mut db,
        &owner,
        NewPurchaseReturn {
            supplier_id: sup.clone(),
            purchase_order_id: None,
            refund_method: RefundMethod::Debt,
            note: String::new(),
            lines: vec![NewReturnLine {
                product_id: a.id.clone(),
                unit_id: a.units[0].clone(),
                lot_id: None,
                qty_milli: 10_000,
                unit_price: Some(13_000),
            }],
        },
    )
    .unwrap();
    backdate_doc(&db, Doc::PurchaseReturn, &pr.id, &vn("2026-11-05 10:00"));
    let st = stocktake::create(&mut db, &owner, NewStocktake::default()).unwrap();
    stocktake::scan(
        &mut db,
        &owner,
        &st.id,
        StocktakeScan {
            barcode: None,
            product_id: Some(a.id.clone()),
            unit_id: None,
            lot: LotRef::None,
            qty_milli: 112_000,
            request_id: None,
        },
    )
    .unwrap();
    stocktake::balance(&mut db, &owner, &st.id).unwrap();
    backdate_doc(&db, Doc::Stocktake, &st.id, &vn("2026-11-06 15:00"));
    sell_at(
        &mut db,
        &owner,
        sale(vec![line(&a, 0, 20_000)], 400_000, 0),
        &vn("2026-11-08 10:00"),
    );
    MoveFx { db, ids, owner, a }
}

#[test]
fn movement_fixture_exact() {
    let fx = move_fixture();
    let r = movement(&fx.db, &fx.owner, range("2026-11-03", "2026-11-06"));
    assert_eq!(r.page.items.len(), 1);
    let row = &r.page.items[0];
    assert_eq!(
        (
            row.product_id.as_str(),
            row.name.as_str(),
            row.base_unit.as_str()
        ),
        (fx.a.id.as_str(), "Nước A", "chai")
    );
    assert_eq!(
        cols(row),
        [
            qv(100_000, 1_000_000),
            qv(50_000, 650_000),
            qv(10_000, 110_000),
            qv(30_000, 330_000),
            qv(5_000, 55_000),
            qv(-3_000, -33_000),
            qv(112_000, 1_232_000),
        ]
    );
    assert_eq!(row.cost_adjust, Some(0));
    assert_eq!(r.totals.closing, qv(112_000, 1_232_000));
    assert_eq!(r.totals.opening, qv(100_000, 1_000_000));
    assert_eq!(r.page.next_cursor, None);

    // Tới 08/11: thêm lần bán 20 (giá vốn 220.000), cuối kỳ = tồn hiện tại 92 / 1.012.000.
    let r = movement(&fx.db, &fx.owner, range("2026-11-03", "2026-11-08"));
    let row = &r.page.items[0];
    assert_eq!(row.sale, qv(50_000, 550_000));
    assert_eq!(row.closing, qv(92_000, 1_012_000));
    let (qty, value): (i64, i64) = fx
        .db
        .conn()
        .query_row(
            "SELECT qty_milli, value FROM product_cost WHERE product_id = ?1",
            [&fx.a.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((qty, value), (92_000, 1_012_000));
    // Tồn đầu kỳ nhập Excel tính vào cột Nhập.
    let r = movement(&fx.db, &fx.owner, range("2026-11-01", "2026-11-02"));
    let row = &r.page.items[0];
    assert_eq!(row.opening, qv(0, 0));
    assert_eq!(row.purchase, qv(100_000, 1_000_000));
    assert_eq!(row.closing, qv(100_000, 1_000_000));
    // Kỳ không phát sinh vẫn có dòng (tồn khác 0), đầu kỳ = cuối kỳ.
    let r = movement(&fx.db, &fx.owner, range("2026-11-07", "2026-11-07"));
    let row = &r.page.items[0];
    assert_eq!(row.opening, qv(112_000, 1_232_000));
    assert_eq!(row.closing, qv(112_000, 1_232_000));
    assert_eq!(row.sale, qv(0, 0));
    // Trước khi có hàng: mọi cột 0 → bị bỏ khi only_active, có khi tắt.
    let q = MovementQuery {
        range: range("2026-10-01", "2026-10-31"),
        category_id: None,
        q: None,
        only_active: true,
        cursor: None,
        limit: 50,
    };
    let r = movement_report(fx.db.conn(), &fx.owner, &clock(), &q).unwrap();
    assert!(r.page.items.is_empty());
    let r = movement_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &MovementQuery {
            only_active: false,
            ..q
        },
    )
    .unwrap();
    assert_eq!(r.page.items.len(), 1);
    assert_eq!(cols(&r.page.items[0]), [qv(0, 0); 7]);
    let _ = &fx.ids;
}

/// `opening + purchase − purchase_return − sale + sale_return + adjust = closing` (giá trị cộng
/// thêm `cost_adjust`).
fn assert_balanced_row(r: &MovementRow) {
    let q =
        r.opening.qty_milli + r.purchase.qty_milli - r.purchase_return.qty_milli - r.sale.qty_milli
            + r.sale_return.qty_milli
            + r.adjust.qty_milli;
    assert_eq!(q, r.closing.qty_milli, "{r:?}");
    let v = |x: &Qv| x.value.unwrap();
    let value = v(&r.opening) + v(&r.purchase) - v(&r.purchase_return) - v(&r.sale)
        + v(&r.sale_return)
        + v(&r.adjust)
        + r.cost_adjust.unwrap();
    assert_eq!(value, v(&r.closing), "{r:?}");
}

/// Mọi dòng (tới hôm nay) có cuối kỳ = `product_cost`, và cân đối theo cột.
fn assert_movement_matches_current(db: &Db, owner: &Actor, from: NaiveDate) {
    let clock = ReportClock::local_now();
    let r = movement_report(
        db.conn(),
        owner,
        &clock,
        &MovementQuery {
            range: DateRange {
                from,
                to: clock.today,
            },
            category_id: None,
            q: None,
            only_active: false,
            cursor: None,
            limit: 0,
        },
    )
    .unwrap();
    let current: std::collections::HashMap<String, (i64, i64)> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT p.id, COALESCE(pc.qty_milli, 0), COALESCE(pc.value, 0) FROM products p LEFT JOIN product_cost pc ON pc.product_id = p.id WHERE p.deleted_at IS NULL")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(r.page.items.len(), current.len());
    let mut sum = (0i64, 0i64);
    for row in &r.page.items {
        assert_balanced_row(row);
        let (q, v) = current[&row.product_id];
        assert_eq!(
            (row.closing.qty_milli, row.closing.value),
            (q, Some(v)),
            "{}",
            row.name
        );
        sum.0 += q;
        sum.1 += v;
    }
    assert_eq!(r.totals.closing, qv(sum.0, sum.1));
    assert_eq!(r.page.next_cursor, None);
}

#[test]
fn movement_balances_to_current_stock() {
    let fx = move_fixture();
    assert_movement_matches_current(&fx.db, &fx.owner, d("2026-11-01"));
    assert_movement_matches_current(&fx.db, &fx.owner, d("2026-11-05"));
    let fx = two_fixture();
    assert_movement_matches_current(&fx.db, &fx.owner, d("2026-10-01"));
    let fx = coca_fixture();
    assert_movement_matches_current(&fx.db, &fx.owner, d("2026-11-04"));
}

#[test]
fn movement_cancel_goes_to_original_column() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Nước B",
        "chai",
        None,
        vec![unit("chai", 1000, 20_000)],
    );
    stock_in(&mut db, &owner, &a.id, 100_000, 1_000_000);
    backdate_test_opening(&db, &vn("2026-11-01 08:00"));
    let sup = new_supplier(&mut db, &owner);
    let po = purchase_at(
        &mut db,
        &owner,
        &sup,
        &a,
        20_000,
        10_000,
        &vn("2026-11-03 09:00"),
    );
    open_shift_for_test(&mut db, &owner, 0);
    let inv = sell_at(
        &mut db,
        &owner,
        sale(vec![line(&a, 0, 10_000)], 200_000, 0),
        &vn("2026-11-03 10:00"),
    );
    invoices::cancel(&mut db, &owner, &inv.id, "Nhầm hàng").unwrap();
    backdate_doc(&db, Doc::Invoice, &inv.id, &vn("2026-11-04 08:00"));
    orders::cancel(&mut db, &owner, &po).unwrap();
    backdate_doc(&db, Doc::PurchaseOrder, &po, &vn("2026-11-04 09:00"));

    // Ngày huỷ: Nhập −20 (−200.000), Bán −10 (−100.000) — trừ vào cột của chứng từ gốc.
    let r = movement(&db, &owner, range("2026-11-04", "2026-11-04"));
    let row = &r.page.items[0];
    assert_eq!(row.opening, qv(110_000, 1_100_000));
    assert_eq!(row.purchase, qv(-20_000, -200_000));
    assert_eq!(row.sale, qv(-10_000, -100_000));
    assert_eq!(row.closing, qv(100_000, 1_000_000));
    assert_balanced_row(row);
    // Cả hai ngày: triệt tiêu.
    let r = movement(&db, &owner, range("2026-11-03", "2026-11-04"));
    let row = &r.page.items[0];
    assert_eq!(row.purchase, qv(0, 0));
    assert_eq!(row.sale, qv(0, 0));
    assert_eq!(
        (row.opening, row.closing),
        (qv(100_000, 1_000_000), qv(100_000, 1_000_000))
    );
}

#[test]
fn movement_values_need_view_cost() {
    let fx = move_fixture();
    let cashier = actor_for(&fx.db, &fx.ids.cashier_user_id);
    let r = movement(&fx.db, &cashier, range("2026-11-03", "2026-11-06"));
    let row = &r.page.items[0];
    assert!(cols(row).iter().all(|c| c.value.is_none()), "{row:?}");
    assert_eq!(row.cost_adjust, None);
    assert_eq!(row.closing.qty_milli, 112_000);
    assert_eq!(
        r.totals.closing,
        Qv {
            qty_milli: 112_000,
            value: None
        }
    );
    assert_eq!(r.totals.cost_adjust, None);
    // Thủ kho có product.view_cost.
    let keeper = actor_for(&fx.db, &fx.ids.warehouse_user_id);
    let r = movement(&fx.db, &keeper, range("2026-11-03", "2026-11-06"));
    assert_eq!(r.page.items[0].closing, qv(112_000, 1_232_000));
    // Không có product.view → PERMISSION_DENIED.
    let none = actor_with(&fx.db, &fx.ids, &[Permission::ReportSales]);
    assert_eq!(
        movement_report(
            fx.db.conn(),
            &none,
            &clock(),
            &MovementQuery {
                range: range("2026-11-03", "2026-11-06"),
                category_id: None,
                q: None,
                only_active: true,
                cursor: None,
                limit: 50,
            }
        )
        .unwrap_err(),
        denied("product.view")
    );
}

#[test]
fn movement_pages_by_sku_and_totals_cover_all() {
    let fx = two_fixture();
    let q = MovementQuery {
        range: range("2026-11-01", "2026-11-09"),
        category_id: None,
        q: None,
        only_active: false,
        cursor: None,
        limit: 1,
    };
    let p1 = movement_report(fx.db.conn(), &fx.owner, &clock(), &q).unwrap();
    assert_eq!(p1.page.items.len(), 1);
    assert_eq!(p1.page.items[0].sku, "SP000001");
    let p2 = movement_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &MovementQuery {
            cursor: p1.page.next_cursor.clone(),
            ..q.clone()
        },
    )
    .unwrap();
    assert_eq!(p2.page.items[0].sku, "SP000002");
    assert_eq!(p2.page.next_cursor, None);
    // Tổng tính trên mọi hàng, không chỉ trang.
    assert_eq!(p1.totals, p2.totals);
    assert_eq!(
        p1.totals.closing.qty_milli,
        p1.page.items[0].closing.qty_milli + p2.page.items[0].closing.qty_milli
    );
    // Lọc danh mục cha gồm con; tìm theo tên.
    let r = movement_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &MovementQuery {
            category_id: Some(fx.drinks.clone()),
            limit: 50,
            ..q.clone()
        },
    )
    .unwrap();
    let names: Vec<&str> = r.page.items.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Coca lon"]);
    let r = movement_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &MovementQuery {
            q: Some("banh".into()),
            limit: 50,
            ..q
        },
    )
    .unwrap();
    let names: Vec<&str> = r.page.items.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Bánh quy"]);
}

// ===== Task 2: dữ liệu bán hàng mẫu =====

fn demo_db(days: u32) -> (Db, SeedIds, Actor, pos_core::import::DemoSalesReport) {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let today = chrono::Local::now().date_naive();
    let r = load_sample(&mut db, &owner, today).unwrap();
    assert!(r.ok, "{:?}", r.errors);
    let report = demo_sales(&mut db, &owner, today, days).unwrap();
    (db, ids, owner, report)
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn demo_sales_is_consistent() {
    let (mut db, ids, owner, report) = demo_db(10);
    assert_eq!(verify_balances(&db, &owner).unwrap(), vec![]);
    assert_eq!(report.days, 10);
    assert!(report.invoices >= 10 * 15 / 2, "{report:?}");
    assert!(report.returns >= 1, "{report:?}");
    assert_eq!(report.cancelled, 1, "{report:?}");
    assert!(report.debt_invoices >= 1, "{report:?}");
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM invoices"),
        i64::from(report.invoices)
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM invoices WHERE status = 'cancelled'"
        ),
        1
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM sale_returns"),
        i64::from(report.returns)
    );
    assert!(count(&db, "SELECT COUNT(*) FROM invoices WHERE debt_amount > 0") >= 1);
    // Mọi hoá đơn nằm trong 10 ngày gần nhất (giờ máy), trải trên nhiều ngày.
    let clock = ReportClock::local_now();
    let from = clock.today - chrono::Duration::days(9);
    let (lo, _) = bounds(
        &DateRange {
            from,
            to: clock.today,
        },
        &clock,
    );
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let oldest: String = db
        .conn()
        .query_row("SELECT MIN(created_at) FROM invoices", [], |r| r.get(0))
        .unwrap();
    let newest: String = db
        .conn()
        .query_row("SELECT MAX(created_at) FROM invoices", [], |r| r.get(0))
        .unwrap();
    assert!(oldest >= lo, "{oldest} < {lo}");
    assert!(newest <= now, "{newest} > {now}");
    let days_with_sales = count(
        &db,
        "SELECT COUNT(DISTINCT date(created_at, 'localtime')) FROM invoices",
    );
    assert!(days_with_sales >= 9, "{days_with_sales}");
    // Mỗi ngày một ca; mọi ca trừ hôm nay đã chốt.
    assert_eq!(count(&db, "SELECT COUNT(*) FROM shifts"), 10);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM shifts WHERE closed_at IS NULL"),
        1
    );
    // Chạy lần hai: cửa hàng đã có hoá đơn.
    let today = clock.today;
    let e = demo_sales(&mut db, &owner, today, 3).unwrap_err();
    assert_eq!(field_of(&e), Some("sales"));
    let cashier = actor_for(&db, &ids.cashier_user_id);
    assert_eq!(
        demo_sales(&mut db, &cashier, today, 3).unwrap_err(),
        denied("system.settings")
    );
}

#[test]
fn invariants_hold_on_demo_sales() {
    let (db, _ids, owner, _report) = demo_db(10);
    let clock = ReportClock::local_now();
    let r = DateRange {
        from: clock.today - chrono::Duration::days(9),
        to: clock.today,
    };
    let sales = sales_report(
        db.conn(),
        &owner,
        &clock,
        &SalesQuery {
            range: r,
            group: Group::Day,
            filter: SalesFilter::default(),
        },
    )
    .unwrap();
    let t = &sales.totals;
    assert!(t.invoice_count > 0 && t.return_count > 0, "{t:?}");
    assert_eq!(t.profit, Some(t.net - t.cogs.unwrap()));
    let series: Vec<&SalesTotals> = sales.series.iter().map(|p| &p.totals).collect();
    assert_eq!(&sum(&series), t);
    assert_eq!(sales.series.len(), 10);
    let p = sales.payments.as_ref().unwrap();
    assert_eq!(
        p.cash + p.transfer + p.debt - p.refund_cash - p.refund_transfer - p.refund_debt,
        t.net
    );
    for group in [ProductGroup::Product, ProductGroup::Category] {
        let pr = products_report(
            db.conn(),
            &owner,
            &clock,
            &ProductsQuery {
                range: r,
                filter: SalesFilter::default(),
                group,
                sort: ProductSort::Revenue,
                q: None,
                limit: 0,
            },
        )
        .unwrap();
        assert_eq!(&pr.totals, t, "{group:?}");
        let s = |f: fn(&ProductRow) -> i64| pr.rows.iter().map(f).sum::<i64>();
        assert_eq!(s(|r| r.sales), t.sales, "{group:?}");
        assert_eq!(s(|r| r.returns), t.returns);
        assert_eq!(s(|r| r.net), t.net);
        assert_eq!(s(|r| r.cogs.unwrap()), t.cogs.unwrap());
        assert_eq!(s(|r| r.profit.unwrap()), t.profit.unwrap());
        assert!(
            pr.rows
                .iter()
                .all(|r| r.net_milli == r.sold_milli - r.returned_milli)
        );
    }
    assert_movement_matches_current(&db, &owner, r.from);
}

/// Tồn đầu kỳ và nợ đầu kỳ của `load_sample` nằm **trước** ngày bán đầu tiên: xuất nhập tồn của
/// khoảng ngày mẫu không có tồn đầu / cuối âm, nợ đầu kỳ của ngày đầu là nợ nhập từ Excel.
#[test]
fn demo_sales_opening_before_first_day() {
    let (db, _ids, owner, _report) = demo_db(10);
    let clock = ReportClock::local_now();
    let first = clock.today - chrono::Duration::days(9);
    let all = MovementQuery {
        range: DateRange {
            from: first,
            to: clock.today,
        },
        category_id: None,
        q: None,
        only_active: false,
        cursor: None,
        limit: 0,
    };
    for from in [first, first + chrono::Duration::days(4), clock.today] {
        let r = movement_report(
            db.conn(),
            &owner,
            &clock,
            &MovementQuery {
                range: DateRange {
                    from,
                    to: clock.today,
                },
                ..all.clone()
            },
        )
        .unwrap();
        for row in &r.page.items {
            assert!(row.opening.qty_milli >= 0, "{from} {row:?}");
            assert!(row.opening.value.unwrap() >= 0, "{from} {row:?}");
            assert!(row.closing.qty_milli >= 0, "{from} {row:?}");
        }
    }
    let r = movement_report(db.conn(), &owner, &clock, &all).unwrap();
    let opening_import = count(
        &db,
        "SELECT COALESCE(SUM(qty_delta_milli), 0) FROM stock_ledger WHERE ref_type = 'import'",
    );
    assert!(opening_import > 0);
    assert_eq!(r.totals.opening.qty_milli, opening_import);
    let first_lo = bounds(
        &DateRange {
            from: first,
            to: first,
        },
        &clock,
    )
    .0;
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM stock_ledger WHERE ref_type = 'import' \
                 AND created_at >= '{first_lo}'"
            )
        ),
        0
    );
    // Nợ đầu kỳ của khách / NCC (nhập từ Excel) là số đầu kỳ của ngày bán đầu tiên.
    for (party, table) in [
        (Party::Customer, "customer_debt_ledger"),
        (Party::Supplier, "supplier_debt_ledger"),
    ] {
        let imported = count(
            &db,
            &format!("SELECT COALESCE(SUM(delta), 0) FROM {table} WHERE ref_type = 'import'"),
        );
        assert!(imported > 0, "{table}");
        let d = debt_report(
            db.conn(),
            &owner,
            &clock,
            &DebtQuery {
                party,
                range: all.range,
                q: None,
                only_nonzero: false,
            },
        )
        .unwrap();
        assert_eq!(d.totals.opening, imported, "{party:?}");
        assert!(d.rows.iter().all(|r| r.opening >= 0), "{party:?}");
    }
}

// ===== Task 3: công nợ theo kỳ =====

fn new_customer(db: &mut Db, owner: &Actor, name: &str) -> String {
    customers::create(
        db,
        owner,
        NewCustomer {
            code: None,
            name: name.into(),
            phone: Some("0901234567".into()),
            address: None,
            note: None,
        },
    )
    .unwrap()
    .id
}

/// Bán `qty` lon Coca (10.000/lon) ghi nợ hết cho khách `customer`, lùi về `at`.
fn debt_sale(db: &mut Db, owner: &Actor, coca: &Item, customer: &str, qty: i64, at: &str) {
    sell_at(
        db,
        owner,
        Checkout {
            customer_id: Some(customer.into()),
            ..sale(vec![line(coca, 0, qty * 1_000)], 0, 0)
        },
        at,
    );
}

fn debts(db: &Db, actor: &Actor, party: Party, r: DateRange, only_nonzero: bool) -> DebtReport {
    debt_report(
        db.conn(),
        actor,
        &clock(),
        &DebtQuery {
            party,
            range: r,
            q: None,
            only_nonzero,
        },
    )
    .unwrap()
}

fn debt_nums(r: &DebtRow) -> [i64; 4] {
    [r.opening, r.increase, r.decrease, r.closing]
}

/// Khách K: bán nợ 100.000 (01/11), bán nợ 50.000 (03/11), thu 30.000 (04/11), bán nợ 20.000
/// (08/11). Khách L không phát sinh.
fn debt_fixture() -> (Db, SeedIds, Actor, String, String) {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let coca = coca(&mut db, &owner, None);
    stock_in(&mut db, &owner, &coca.id, 48_000, 336_000);
    let shift = open_shift_for_test(&mut db, &owner, 0);
    backdate_doc(&db, Doc::Shift, &shift, &vn("2026-11-01 07:00"));
    let k = new_customer(&mut db, &owner, "Khách K");
    let l = new_customer(&mut db, &owner, "Khách L");
    debt_sale(&mut db, &owner, &coca, &k, 10, &vn("2026-11-01 10:00"));
    debt_sale(&mut db, &owner, &coca, &k, 5, &vn("2026-11-03 10:00"));
    let pay = customer_debt::collect(
        &mut db,
        &owner,
        &k,
        CustomerPayment {
            id: None,
            amount: 30_000,
            method: PayMethod::Cash,
            source: CashSource::StoreFund,
            note: String::new(),
        },
    )
    .unwrap();
    backdate_doc(&db, Doc::CustomerPayment, &pay.id, &vn("2026-11-04 16:00"));
    debt_sale(&mut db, &owner, &coca, &k, 2, &vn("2026-11-08 10:00"));
    (db, ids, owner, k, l)
}

#[test]
fn debt_report_fixture_exact() {
    let (db, ids, owner, k, l) = debt_fixture();
    let balance: i64 = db
        .conn()
        .query_row(
            "SELECT debt_balance FROM customers WHERE id = ?1",
            [&k],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(balance, 140_000);

    let r = debts(
        &db,
        &owner,
        Party::Customer,
        range("2026-11-03", "2026-11-05"),
        true,
    );
    assert_eq!(r.rows.len(), 1, "{r:?}");
    let row = &r.rows[0];
    assert_eq!(row.id, k);
    assert_eq!(row.name, "Khách K");
    assert_eq!(row.phone, "0901234567");
    assert_eq!(debt_nums(row), [100_000, 50_000, 30_000, 120_000]);
    assert_eq!(
        row.last_activity_at.as_deref(),
        Some(vn("2026-11-04 16:00").as_str())
    );
    assert_eq!(
        (
            r.totals.opening,
            r.totals.increase,
            r.totals.decrease,
            r.totals.closing
        ),
        (100_000, 50_000, 30_000, 120_000)
    );

    // Sau lần bán nợ cuối: cuối kỳ = số dư hiện tại.
    let r = debts(
        &db,
        &owner,
        Party::Customer,
        range("2026-11-08", "2026-11-10"),
        true,
    );
    assert_eq!(debt_nums(&r.rows[0]), [120_000, 20_000, 0, 140_000]);
    // Trước mọi phát sinh: không ai có số, nhưng only_nonzero = false vẫn liệt kê cả hai.
    let r = debts(
        &db,
        &owner,
        Party::Customer,
        range("2026-10-01", "2026-10-31"),
        true,
    );
    assert!(r.rows.is_empty());
    let r = debts(
        &db,
        &owner,
        Party::Customer,
        range("2026-11-03", "2026-11-05"),
        false,
    );
    assert_eq!(r.rows.len(), 2);
    assert_eq!(r.rows[1].id, l);
    assert_eq!(debt_nums(&r.rows[1]), [0, 0, 0, 0]);
    assert_eq!(r.rows[1].last_activity_at, None);

    // Tìm theo tên (bỏ dấu).
    let r = debt_report(
        db.conn(),
        &owner,
        &clock(),
        &DebtQuery {
            party: Party::Customer,
            range: range("2026-11-03", "2026-11-05"),
            q: Some("khach l".into()),
            only_nonzero: false,
        },
    )
    .unwrap();
    assert_eq!(r.rows.iter().map(|r| &r.id).collect::<Vec<_>>(), [&l]);

    // Thu ngân (partner.view) xem được công nợ khách; thiếu partner.view thì không.
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let r = debts(
        &db,
        &cashier,
        Party::Customer,
        range("2026-11-03", "2026-11-05"),
        true,
    );
    assert_eq!(r.rows.len(), 1);
    let nobody = actor_with(&db, &ids, &[Permission::ReportSales]);
    let e = debt_report(
        db.conn(),
        &nobody,
        &clock(),
        &DebtQuery {
            party: Party::Customer,
            range: range("2026-11-03", "2026-11-05"),
            q: None,
            only_nonzero: true,
        },
    )
    .unwrap_err();
    assert_eq!(e, denied("partner.view"));
    assert_eq!(field_of(&Party::parse("x").unwrap_err()), Some("party"));
}

#[test]
fn debt_report_suppliers_and_only_nonzero() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = product(
        &mut db,
        &owner,
        "Nước A",
        "chai",
        None,
        vec![unit("chai", 1000, 20_000)],
    );
    let s1 = new_supplier(&mut db, &owner);
    let s2 = suppliers::create(
        &mut db,
        &owner,
        NewSupplier {
            name: "NCC Bánh".into(),
            ..NewSupplier::default()
        },
    )
    .unwrap()
    .id;
    // Nhập nợ 130.000 (03/11), trả nợ 50.000 (04/11), trả hàng trừ nợ 26.000 (05/11 10:00),
    // nhập 65.000 rồi huỷ (05/11 11:00 / 12:00).
    purchase_at(
        &mut db,
        &owner,
        &s1,
        &a,
        10_000,
        13_000,
        &vn("2026-11-03 09:00"),
    );
    let pay = supplier_debt::pay(
        &mut db,
        &owner,
        &s1,
        SupplierPayment {
            id: None,
            amount: 50_000,
            method: PayMethod::Cash,
            note: String::new(),
        },
    )
    .unwrap();
    backdate_doc(&db, Doc::SupplierPayment, &pay.id, &vn("2026-11-04 09:00"));
    let pr = purchase_returns::create(
        &mut db,
        &owner,
        NewPurchaseReturn {
            supplier_id: s1.clone(),
            purchase_order_id: None,
            refund_method: RefundMethod::Debt,
            note: String::new(),
            lines: vec![NewReturnLine {
                product_id: a.id.clone(),
                unit_id: a.units[0].clone(),
                lot_id: None,
                qty_milli: 2_000,
                unit_price: Some(13_000),
            }],
        },
    )
    .unwrap();
    backdate_doc(&db, Doc::PurchaseReturn, &pr.id, &vn("2026-11-05 10:00"));
    let p2 = purchase_at(
        &mut db,
        &owner,
        &s1,
        &a,
        5_000,
        13_000,
        &vn("2026-11-05 11:00"),
    );
    orders::cancel(&mut db, &owner, &p2).unwrap();
    backdate_doc(&db, Doc::PurchaseOrder, &p2, &vn("2026-11-05 12:00"));

    let r = debts(
        &db,
        &owner,
        Party::Supplier,
        range("2026-11-03", "2026-11-05"),
        true,
    );
    assert_eq!(r.rows.len(), 1, "{r:?}");
    assert_eq!(r.rows[0].id, s1);
    // Huỷ phiếu nhập hiện ở cả cột tăng và giảm (T8).
    assert_eq!(debt_nums(&r.rows[0]), [0, 195_000, 141_000, 54_000]);
    let balance: i64 = db
        .conn()
        .query_row(
            "SELECT debt_balance FROM suppliers WHERE id = ?1",
            [&s1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(balance, 54_000);
    // Kỳ sau: đầu kỳ = cuối kỳ trước.
    let r = debts(
        &db,
        &owner,
        Party::Supplier,
        range("2026-11-06", "2026-11-10"),
        true,
    );
    assert_eq!(debt_nums(&r.rows[0]), [54_000, 0, 0, 54_000]);

    let all = debts(
        &db,
        &owner,
        Party::Supplier,
        range("2026-11-03", "2026-11-05"),
        false,
    );
    assert_eq!(
        all.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
        [s1.clone(), s2.clone()]
    );
    assert_eq!(debt_nums(&all.rows[1]), [0, 0, 0, 0]);

    // NCC đã xoá mềm mà không còn số thì bỏ cả khi only_nonzero = false.
    suppliers::delete(&mut db, &owner, &s2).unwrap();
    let all = debts(
        &db,
        &owner,
        Party::Supplier,
        range("2026-11-03", "2026-11-05"),
        false,
    );
    assert_eq!(all.rows.len(), 1);

    // Công nợ NCC là thông tin tài chính: thủ kho (view_cost) xem được, thu ngân thì không.
    let keeper = actor_for(&db, &ids.warehouse_user_id);
    assert_eq!(
        debts(
            &db,
            &keeper,
            Party::Supplier,
            range("2026-11-03", "2026-11-05"),
            true
        )
        .rows
        .len(),
        1
    );
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let e = debt_report(
        db.conn(),
        &cashier,
        &clock(),
        &DebtQuery {
            party: Party::Supplier,
            range: range("2026-11-03", "2026-11-05"),
            q: None,
            only_nonzero: true,
        },
    )
    .unwrap_err();
    assert_eq!(e, denied("product.view_cost"));
}

// ===== Task 3: báo cáo ca =====

#[test]
fn shift_report_needs_view_all_and_sums() {
    let fx = two_fixture();
    backdate_doc(&fx.db, Doc::Shift, &fx.s1, &vn("2026-11-03 07:00"));
    backdate_doc(&fx.db, Doc::Shift, &fx.s2, &vn("2026-11-03 07:30"));
    let q = |device_id: Option<String>| ShiftReportQuery {
        range: range("2026-11-03", "2026-11-04"),
        device_id,
    };
    let rows = shift_report(fx.db.conn(), &fx.owner, &clock(), &q(None)).unwrap();
    // Mới mở trước.
    assert_eq!(
        rows.iter().map(|r| r.shift.id.clone()).collect::<Vec<_>>(),
        [fx.s2.clone(), fx.s1.clone()]
    );
    for row in &rows {
        let rep = report(
            &fx.db,
            &fx.owner,
            range("2026-11-03", "2026-11-04"),
            Group::Day,
            SalesFilter {
                shift_id: Some(row.shift.id.clone()),
                ..filter()
            },
        );
        assert_eq!(
            (row.sales, row.returns, row.net),
            (rep.totals.sales, rep.totals.returns, rep.totals.net),
            "{}",
            row.shift.id
        );
    }
    assert_eq!(
        (rows[0].sales, rows[0].returns, rows[0].net),
        (45_000, 10_000, 35_000)
    );
    assert_eq!(
        (rows[1].sales, rows[1].returns, rows[1].net),
        (35_000, 0, 35_000)
    );
    // Ca kèm tổng tiền như GET /shifts/{id}: tiền mặt HDa 35.000.
    assert_eq!(rows[1].shift.totals.cash_receipts, 35_000);
    assert_eq!(rows[1].shift.totals.invoice_count, 1);

    let rows = shift_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &q(Some(fx.counter.clone())),
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].shift.id, fx.s2);
    // Lọc theo ngày mở ca.
    let rows = shift_report(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &ShiftReportQuery {
            range: range("2026-11-04", "2026-11-05"),
            device_id: None,
        },
    )
    .unwrap();
    assert!(rows.is_empty());

    let e = shift_report(fx.db.conn(), &fx.cashier, &clock(), &q(None)).unwrap_err();
    assert_eq!(e, denied("cash.view_all_shifts"));
    let _ = (&fx.main, &fx.ids);
}

// ===== Task 3: tổng quan =====

#[test]
fn overview_sections_follow_permissions() {
    let fx = two_fixture();
    fx.db
        .conn()
        .execute_batch(
            "UPDATE products SET min_stock_milli = 50000 WHERE name = 'Coca lon'; \
             UPDATE products SET min_stock_milli = 30000 WHERE name = 'Bánh quy';",
        )
        .unwrap();
    let clock = ReportClock::fixed(420, d("2026-11-04"));

    let o = overview(fx.db.conn(), &fx.owner, &clock).unwrap();
    // Hôm nay 04/11: chỉ phiếu trả 10.000 (giá vốn 7.000); hôm qua 03/11: HDa + HDb.
    assert_eq!(
        o.today,
        Some(tot(0, 0, 0, 0, 1, 10_000, -10_000, Some(-7_000)))
    );
    let y = o.yesterday.clone().unwrap();
    assert_eq!(
        (y.invoice_count, y.sales, y.profit),
        (2, 80_000, Some(25_000))
    );
    assert_eq!(o.last_30_days.as_ref().unwrap().len(), 30);
    let low = o.low_stock.as_ref().unwrap();
    assert_eq!(low.count, 2);
    // Coca thiếu 6 lon (còn 44/50), bánh thiếu 12 gói (còn 18/30): thiếu nhiều nhất trước.
    assert_eq!(
        low.top
            .iter()
            .map(|r| (r.name.as_str(), r.qty_milli))
            .collect::<Vec<_>>(),
        [("Bánh quy", 18_000), ("Coca lon", 44_000)]
    );
    assert!(low.top.iter().all(|r| r.below_min && r.value.is_some()));
    assert_eq!(low.top[0].display_units.len(), 1);
    let exp = o.expiring.as_ref().unwrap();
    assert_eq!(
        (exp.expired_count, exp.expiring_count, exp.threshold_days),
        (0, 0, 30)
    );
    let mut open: Vec<String> = o
        .open_shifts
        .as_ref()
        .unwrap()
        .iter()
        .map(|s| s.id.clone())
        .collect();
    open.sort();
    let mut both = vec![fx.s1.clone(), fx.s2.clone()];
    both.sort();
    assert_eq!(open, both);

    // Thu ngân ở Quầy 2: không doanh thu, có hàng thiếu (không giá trị), chỉ ca của quầy mình.
    let o = overview(fx.db.conn(), &fx.cashier, &clock).unwrap();
    assert_eq!((o.today, o.yesterday, o.last_30_days), (None, None, None));
    let low = o.low_stock.unwrap();
    assert_eq!(low.count, 2);
    assert!(
        low.top
            .iter()
            .all(|r| r.value.is_none() && r.unit_cost.is_none())
    );
    assert!(o.expiring.is_some());
    assert_eq!(
        o.open_shifts
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        std::slice::from_ref(&fx.s2)
    );
    // Cùng thu ngân đăng nhập ở két chính: ca của két chính và ca mình mở ở Quầy 2 (như `can_see`).
    let roaming = actor_on(&fx.db, &fx.ids.cashier_user_id, &fx.owner.device_id);
    let mut open: Vec<String> = overview(fx.db.conn(), &roaming, &clock)
        .unwrap()
        .open_shifts
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    open.sort();
    assert_eq!(open, both);

    // Chỉ report.sales: doanh thu không lợi nhuận, không hàng thiếu / hạn dùng / ca.
    let seller = actor_with(&fx.db, &fx.ids, &[Permission::ReportSales]);
    let o = overview(fx.db.conn(), &seller, &clock).unwrap();
    let t = o.today.unwrap();
    assert_eq!((t.net, t.cogs, t.profit), (-10_000, None, None));
    assert_eq!(o.last_30_days.unwrap().len(), 30);
    assert_eq!((o.low_stock, o.expiring, o.open_shifts), (None, None, None));

    // Không quyền nào: mọi phần vắng, không lỗi.
    let nobody = actor_with(&fx.db, &fx.ids, &[]);
    let o = overview(fx.db.conn(), &nobody, &clock).unwrap();
    assert!(o.today.is_none() && o.low_stock.is_none() && o.open_shifts.is_none());
}

#[test]
fn overview_uses_indexes() {
    let (db, _ids) = seeded_db();
    let plan = explain_overview(db.conn()).unwrap().join("\n");
    assert!(plan.contains("products_min_stock_idx"), "{plan}");
    assert!(plan.contains("stock_lots_in_stock_idx"), "{plan}");
    assert!(
        !plan.contains("SCAN p\n") && !plan.ends_with("SCAN p"),
        "{plan}"
    );
}

#[test]
fn overview_today_vs_yesterday() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let coca = coca(&mut db, &owner, None);
    stock_in(&mut db, &owner, &coca.id, 48_000, 336_000);
    let shift = open_shift_for_test(&mut db, &owner, 0);
    backdate_doc(&db, Doc::Shift, &shift, &vn("2026-10-11 07:00"));
    // Ngoài 30 ngày (30 ngày tới 10/11 bắt đầu 12/10).
    sell_at(
        &mut db,
        &owner,
        sale(vec![line(&coca, 0, 4_000)], 40_000, 0),
        &vn("2026-10-11 12:00"),
    );
    sell_at(
        &mut db,
        &owner,
        sale(vec![line(&coca, 0, 1_000)], 10_000, 0),
        &vn("2026-11-09 23:30"),
    );
    sell_at(
        &mut db,
        &owner,
        sale(vec![line(&coca, 0, 2_000)], 20_000, 0),
        &vn("2026-11-10 00:10"),
    );
    let o = overview(db.conn(), &owner, &clock()).unwrap();
    assert_eq!(
        o.today,
        Some(tot(1, 20_000, 0, 20_000, 0, 0, 20_000, Some(14_000)))
    );
    assert_eq!(
        o.yesterday,
        Some(tot(1, 10_000, 0, 10_000, 0, 0, 10_000, Some(7_000)))
    );
    let series = o.last_30_days.unwrap();
    assert_eq!(series.len(), 30);
    assert_eq!(series[0].period.key, "2026-10-12");
    assert_eq!(series[29].period.key, "2026-11-10");
    assert_eq!(
        series.iter().map(|p| p.invoice_count).sum::<i64>(),
        2,
        "hoá đơn 11/10 nằm ngoài 30 ngày"
    );
    // Ngày của biểu đồ (đầu chứng từ) khớp số quét dòng của hôm nay / hôm qua.
    for (p, t) in [
        (&series[29], o.today.unwrap()),
        (&series[28], o.yesterday.unwrap()),
    ] {
        assert_eq!(
            (p.invoice_count, p.sales, p.return_count, p.returns, p.net),
            (t.invoice_count, t.sales, t.return_count, t.returns, t.net)
        );
    }
}

// ===== Task 5: xuất Excel =====

type Book = calamine::Xlsx<std::io::Cursor<Vec<u8>>>;

fn open_book(bytes: Vec<u8>) -> Book {
    calamine::open_workbook_from_rs(std::io::Cursor::new(bytes)).unwrap()
}

/// Giá trị và kiểu của một sheet (toạ độ tuyệt đối `(dòng, cột)` từ 0).
struct XSheet {
    cells: calamine::Range<calamine::Data>,
    styles: calamine::StyleRange,
}

impl XSheet {
    fn get(&self, row: u32, col: u32) -> &calamine::Data {
        self.cells
            .get_value((row, col))
            .unwrap_or(&calamine::Data::Empty)
    }

    fn text(&self, row: u32, col: u32) -> String {
        match self.get(row, col) {
            calamine::Data::String(s) => s.clone(),
            _ => String::new(),
        }
    }

    fn num(&self, row: u32, col: u32) -> f64 {
        match self.get(row, col) {
            calamine::Data::Float(f) => *f,
            calamine::Data::Int(i) => *i as f64,
            other => panic!("ô ({row}, {col}) không phải số: {other:?}"),
        }
    }

    fn format(&self, row: u32, col: u32) -> String {
        self.styles
            .get((row, col))
            .and_then(|s| s.number_format.as_ref())
            .map(|f| f.format_code.clone())
            .unwrap_or_default()
    }

    fn bold(&self, row: u32, col: u32) -> bool {
        self.styles
            .get((row, col))
            .and_then(|s| s.font.as_ref())
            .is_some_and(|f| f.is_bold())
    }

    /// Dòng đầu tiên có ô cột `col` bằng `text`.
    fn row_of(&self, col: u32, text: &str) -> u32 {
        let (h, _) = self.cells.get_size();
        (0..h as u32)
            .find(|&r| self.text(r, col) == text)
            .unwrap_or_else(|| panic!("không thấy {text:?} ở cột {col}"))
    }

    /// Cột có tiêu đề `header` ở dòng `row`.
    fn col_of(&self, row: u32, header: &str) -> u32 {
        let (_, w) = self.cells.get_size();
        (0..w as u32)
            .find(|&c| self.text(row, c) == header)
            .unwrap_or_else(|| panic!("không có cột {header:?} ở dòng {row}"))
    }

    /// Mọi chuỗi của sheet.
    fn strings(&self) -> Vec<String> {
        self.cells
            .used_cells()
            .filter_map(|(_, _, v)| match v {
                calamine::Data::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }
}

fn sheet(book: &mut Book, name: &str) -> XSheet {
    use calamine::Reader;
    XSheet {
        cells: book.worksheet_range(name).unwrap(),
        styles: book.worksheet_style(name).unwrap(),
    }
}

fn excel_day(dt: &calamine::ExcelDateTime) -> NaiveDate {
    let (y, m, day, ..) = dt.to_ymd_hms_milli();
    NaiveDate::from_ymd_opt(i32::from(y), u32::from(m), u32::from(day)).unwrap()
}

fn sheet_names(book: &Book) -> Vec<String> {
    use calamine::Reader;
    book.sheet_names()
}

fn sales_q(r: DateRange) -> SalesQuery {
    SalesQuery {
        range: r,
        group: Group::Day,
        filter: SalesFilter::default(),
    }
}

#[test]
fn sales_xlsx_layout_and_numbers() {
    let fx = coca_fixture();
    let bytes = sales_xlsx(
        fx.db.conn(),
        &fx.owner,
        &clock(),
        &sales_q(range("2026-11-03", "2026-11-05")),
    )
    .unwrap();
    let mut book = open_book(bytes);
    assert_eq!(sheet_names(&book), ["TongHop", "TheoKy"]);

    let s = sheet(&mut book, "TongHop");
    assert_eq!(s.text(0, 0), "Báo cáo doanh thu");
    assert!(s.bold(0, 0));
    assert_eq!(s.text(1, 0), "Từ 03/11/2026 đến 05/11/2026, theo ngày");
    assert!(s.text(2, 0).starts_with("Xuất lúc "), "{}", s.text(2, 0));
    assert!(
        s.text(2, 0).ends_with(" — Chủ cửa hàng"),
        "{}",
        s.text(2, 0)
    );
    let net = s.row_of(0, "Doanh thu thuần");
    assert_eq!(s.get(net, 1), &calamine::Data::Float(208_000.0));
    assert_eq!(s.format(net, 1), "#,##0");
    assert_eq!(s.num(s.row_of(0, "Giá vốn"), 1), 182_000.0);
    assert_eq!(s.num(s.row_of(0, "Lợi nhuận gộp"), 1), 26_000.0);
    let margin = s.row_of(0, "Tỉ suất lợi nhuận");
    assert!((s.num(margin, 1) - 0.125).abs() < 1e-9);
    assert_eq!(s.format(margin, 1), "0.0%");
    // Thanh toán: tiền mặt 210.000 − 3.000 thối, hoàn 9.000; chuyển khoản 10.000.
    let head = s.row_of(0, "Phương thức");
    assert!(s.bold(head, 0), "tiêu đề cột kiểu M2");
    let cash = s.row_of(0, "Tiền mặt");
    assert_eq!(
        [s.num(cash, 1), s.num(cash, 2), s.num(cash, 3)],
        [207_000.0, 9_000.0, 198_000.0]
    );
    // Theo thu ngân: một dòng (chủ) rồi dòng Tổng.
    let head = s.row_of(0, "Thu ngân");
    let net_col = s.col_of(head, "Doanh thu thuần");
    assert_eq!(s.text(head + 1, 0), "Chủ cửa hàng");
    assert_eq!(s.num(head + 1, net_col), 208_000.0);
    assert_eq!(s.text(head + 2, 0), "Tổng");
    assert!(s.bold(head + 2, net_col));
    s.row_of(0, "Quầy");

    let s = sheet(&mut book, "TheoKy");
    assert_eq!(s.text(0, 0), "Doanh thu theo ngày");
    // Dòng 5 là tiêu đề cột (dòng 2–3 phụ đề).
    assert_eq!(s.text(4, 0), "Ngày");
    let net_col = s.col_of(4, "Doanh thu thuần");
    let calamine::Data::DateTime(day) = s.get(5, 0) else {
        panic!("ngày là ô ngày: {:?}", s.get(5, 0));
    };
    assert_eq!(excel_day(day), d("2026-11-03"));
    assert_eq!(s.format(5, 0), "dd/mm/yyyy");
    let days: Vec<f64> = (5..8).map(|r| s.num(r, net_col)).collect();
    assert_eq!(days, [207_000.0, 10_000.0, -9_000.0]);
    assert_eq!(s.text(8, 0), "Tổng");
    assert_eq!(s.num(8, net_col), 208_000.0);
    assert!(s.bold(8, net_col));
    assert_eq!(s.num(8, s.col_of(4, "Số hoá đơn")), 2.0);
}

#[test]
fn xlsx_has_no_cost_columns_for_cashier() {
    let fx = two_fixture();
    let r = range("2026-11-01", "2026-11-10");
    let seller = actor_with(&fx.db, &fx.ids, &[Permission::ReportSales]);
    let cost_words = ["Giá vốn", "Lợi nhuận", "Tỉ suất"];
    let has = |strings: &[String], words: &[&str]| {
        strings.iter().any(|s| words.iter().any(|w| s.contains(w)))
    };

    let mut book = open_book(sales_xlsx(fx.db.conn(), &seller, &clock(), &sales_q(r)).unwrap());
    for name in ["TongHop", "TheoKy"] {
        let s = sheet(&mut book, name);
        assert!(!has(&s.strings(), &cost_words), "{name}: {:?}", s.strings());
        assert!(s.strings().iter().any(|x| x == "Doanh thu thuần"));
    }
    let mut book = open_book(sales_xlsx(fx.db.conn(), &fx.owner, &clock(), &sales_q(r)).unwrap());
    assert!(has(&sheet(&mut book, "TheoKy").strings(), &cost_words));

    let pq = |sort| products_q(r, ProductGroup::Product, sort, 50);
    let mut book = open_book(
        products_xlsx(fx.db.conn(), &seller, &clock(), &pq(ProductSort::Revenue)).unwrap(),
    );
    let s = sheet(&mut book, "HangBanChay");
    assert!(!has(&s.strings(), &cost_words), "{:?}", s.strings());
    assert_eq!(
        products_xlsx(fx.db.conn(), &seller, &clock(), &pq(ProductSort::Profit)).unwrap_err(),
        denied("report.profit")
    );
    assert_eq!(
        sales_xlsx(fx.db.conn(), &fx.cashier, &clock(), &sales_q(r)).unwrap_err(),
        denied("report.sales")
    );

    // Thu ngân (product.view, không product.view_cost): xuất nhập tồn không có cột giá trị.
    let mq = MovementQuery {
        range: r,
        category_id: None,
        q: None,
        only_active: true,
        cursor: None,
        limit: 50,
    };
    let value_words = ["Giá trị", "Giá vốn"];
    let mut book = open_book(movement_xlsx(fx.db.conn(), &fx.cashier, &clock(), &mq).unwrap());
    for name in ["XuatNhapTon", "DuoiDinhMuc", "HanDung"] {
        let s = sheet(&mut book, name);
        assert!(
            !has(&s.strings(), &value_words),
            "{name}: {:?}",
            s.strings()
        );
    }
    let mut book = open_book(movement_xlsx(fx.db.conn(), &fx.owner, &clock(), &mq).unwrap());
    let s = sheet(&mut book, "XuatNhapTon");
    assert!(has(&s.strings(), &["Giá trị đầu kỳ"]));
    let nobody = actor_with(&fx.db, &fx.ids, &[]);
    assert_eq!(
        movement_xlsx(fx.db.conn(), &nobody, &clock(), &mq).unwrap_err(),
        denied("product.view")
    );
}

#[test]
fn movement_xlsx_has_alert_sheets() {
    let fx = two_fixture();
    fx.db
        .conn()
        .execute(
            "UPDATE products SET min_stock_milli = 50000 WHERE name = 'Coca lon'",
            [],
        )
        .unwrap();
    let mut db = fx.db;
    let owner = fx.owner;
    // Sữa theo lô: lô A hết hạn 01/11, lô B hết hạn 20/11 (trong 30 ngày), lô C 01/06/2027.
    let milk = products::create(
        &mut db,
        &owner,
        ProductInput {
            sku: None,
            name: "Sữa hộp".into(),
            category_id: None,
            brand: None,
            base_unit: "hộp".into(),
            track_lot: true,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![unit("hộp", 1000, 8_000)],
        },
    )
    .unwrap();
    for (no, expiry, qty) in [
        ("A", "2026-11-01", 3_000),
        ("B", "2026-11-20", 5_000),
        ("C", "2027-06-01", 7_000),
    ] {
        post_for_test(
            &mut db,
            &owner,
            Movement {
                product_id: &milk.id,
                lot: LotRef::ByExpiry {
                    lot_no: Some(no.into()),
                    expiry_date: expiry.into(),
                },
                qty_delta_milli: qty,
                kind: MovementKind::Opening,
                ref_type: "test",
                ref_id: "opening",
                ref_line_id: None,
                amount: Some(qty * 6),
            },
        );
    }
    let mq = MovementQuery {
        range: range("2026-11-01", "2026-11-10"),
        category_id: None,
        q: None,
        only_active: true,
        cursor: None,
        limit: 50,
    };
    let mut book = open_book(movement_xlsx(db.conn(), &owner, &clock(), &mq).unwrap());
    assert_eq!(
        sheet_names(&book),
        ["XuatNhapTon", "DuoiDinhMuc", "HanDung"]
    );

    let s = sheet(&mut book, "DuoiDinhMuc");
    let head = s.row_of(0, "Mã hàng");
    let name = s.col_of(head, "Tên hàng");
    assert_eq!(s.text(head + 1, name), "Coca lon");
    assert_eq!(s.text(head + 2, name), "");
    assert_eq!(s.num(head + 1, s.col_of(head, "Tồn kho")), 44.0);
    assert_eq!(s.num(head + 1, s.col_of(head, "Còn thiếu")), 6.0);
    assert!(s.strings().iter().any(|x| x == "Giá trị tồn"));

    let s = sheet(&mut book, "HanDung");
    let head = s.row_of(0, "Mã hàng");
    let lot = s.col_of(head, "Số lô");
    let expiry = s.col_of(head, "Hạn dùng");
    assert_eq!(
        [
            s.text(head + 1, lot),
            s.text(head + 2, lot),
            s.text(head + 3, lot)
        ],
        ["A".to_string(), "B".to_string(), String::new()]
    );
    let calamine::Data::DateTime(at) = s.get(head + 1, expiry) else {
        panic!("hạn dùng là ô ngày");
    };
    assert_eq!(excel_day(at), d("2026-11-01"));
    let status = s.col_of(head, "Tình trạng");
    assert_eq!(s.text(head + 1, status), "Đã hết hạn");
    assert_eq!(s.text(head + 2, status), "Sắp hết hạn");
    assert_eq!(s.num(head + 2, s.col_of(head, "Tồn lô")), 5.0);
}

#[test]
fn qty_cells_format_integer_and_fraction() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let coca = coca(&mut db, &owner, None);
    let rice = product(
        &mut db,
        &owner,
        "Gạo",
        "kg",
        None,
        vec![unit("kg", 1000, 20_000)],
    );
    stock_in(&mut db, &owner, &coca.id, 26_000, 182_000);
    stock_in(&mut db, &owner, &rice.id, 1_250, 25_000);
    backdate_test_opening(&db, &vn("2026-11-02 08:00"));
    let mq = MovementQuery {
        range: range("2026-11-01", "2026-11-10"),
        category_id: None,
        q: None,
        only_active: true,
        cursor: None,
        limit: 50,
    };
    let mut book = open_book(movement_xlsx(db.conn(), &owner, &clock(), &mq).unwrap());
    let s = sheet(&mut book, "XuatNhapTon");
    let head = s.row_of(0, "Mã hàng");
    let closing = s.col_of(head, "Tồn cuối kỳ");
    let row = |name: &str| {
        (head + 1..head + 3)
            .find(|&r| s.text(r, 1) == name)
            .unwrap()
    };
    let (coca_row, rice_row) = (row("Coca lon"), row("Gạo"));
    assert_eq!(s.get(coca_row, closing), &calamine::Data::Float(26.0));
    assert_eq!(s.format(coca_row, closing), "#,##0");
    assert_eq!(s.get(rice_row, closing), &calamine::Data::Float(1.25));
    assert_eq!(s.format(rice_row, closing), "#,##0.0##");
    assert_eq!(s.text(rice_row, 2), "kg");
    // Giá trị là tiền; dòng Tổng không cộng số lượng khác đơn vị.
    let value = s.col_of(head, "Giá trị cuối kỳ");
    assert_eq!(s.num(rice_row, value), 25_000.0);
    assert_eq!(s.format(rice_row, value), "#,##0");
    let total = s.row_of(0, "Tổng");
    assert_eq!(s.get(total, closing), &calamine::Data::Empty);
    assert_eq!(s.num(total, value), 207_000.0);
}

// ===== Task 2: hiệu năng một năm (release, bỏ qua mặc định) =====

/// `(p50, p95)` của `runs` lần chạy `f`.
fn timed(
    name: &str,
    runs: usize,
    mut f: impl FnMut(),
) -> (std::time::Duration, std::time::Duration) {
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = std::time::Instant::now();
        f();
        times.push(t.elapsed());
    }
    times.sort();
    let p50 = times[runs / 2];
    let p95 = times[(runs * 95 / 100).min(runs - 1)];
    println!(
        "{name}: p50 {p50:?}, p95 {p95:?}, max {:?}",
        times[runs - 1]
    );
    (p50, p95)
}

#[test]
#[ignore]
fn reports_perf_one_year() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let (mut db, ids) = seeded_db_at(&dir.path().join("pos.db"));
    let owner = actor_for(&db, &ids.owner_user_id);
    let t = Instant::now();
    let report = commit_bytes(&mut db, &owner, &perf_xlsx(20_000)).unwrap();
    assert!(
        report.ok,
        "{:?}",
        &report.errors[..report.errors.len().min(5)]
    );
    println!("nhập 20.000 hàng: {:?}", t.elapsed());
    let t = Instant::now();
    perf_sales(
        &mut db,
        &PerfSales {
            days: 365,
            invoices_per_day: 500,
            lines_per_invoice: 4,
            return_pct: 2.0,
            cancel_pct: 0.5,
        },
    )
    .unwrap();
    println!("chèn 1 năm bán hàng: {:?}", t.elapsed());
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoices"), 182_500);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM invoice_lines"), 730_000);
    println!(
        "phiếu trả {}, huỷ {}",
        count(&db, "SELECT COUNT(*) FROM sale_returns"),
        count(
            &db,
            "SELECT COUNT(*) FROM invoices WHERE status = 'cancelled'"
        )
    );
    // Không sinh change_log cho dữ liệu chèn thẳng; trigger được sinh lại.
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM change_log WHERE table_name = 'invoice_lines'"
        ),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name = 'invoice_lines_cl_ins'"
        ),
        1
    );
    db.conn().execute_batch("ANALYZE").ok();

    let clock = ReportClock::local_now();
    let days = |n: i64| DateRange {
        from: clock.today - chrono::Duration::days(n - 1),
        to: clock.today,
    };
    let conn = db.conn();
    let sales = |r: DateRange, group: Group| {
        let rep = sales_report(
            conn,
            &owner,
            &clock,
            &SalesQuery {
                range: r,
                group,
                filter: SalesFilter::default(),
            },
        )
        .unwrap();
        assert!(rep.totals.invoice_count > 0);
    };
    let (_, p95_overview) = timed("tổng quan hôm nay + 30 ngày", 20, || {
        let o = overview(conn, &owner, &clock).unwrap();
        assert!(o.last_30_days.unwrap().iter().any(|p| p.sales > 0));
        assert!(o.low_stock.is_some() && o.open_shifts.is_some());
    });
    let (_, p95_sales31) = timed("doanh thu 31 ngày theo ngày", 20, || {
        sales(days(31), Group::Day)
    });
    let (_, p95_sales365) = timed("doanh thu 365 ngày theo tháng", 20, || {
        sales(days(365), Group::Month)
    });
    let (_, p95_products) = timed("hàng bán chạy 31 ngày top 50", 20, || {
        let rep = products_report(
            conn,
            &owner,
            &clock,
            &ProductsQuery {
                range: days(31),
                filter: SalesFilter::default(),
                group: ProductGroup::Product,
                sort: ProductSort::Revenue,
                q: None,
                limit: 50,
            },
        )
        .unwrap();
        assert_eq!(rep.rows.len(), 50);
    });
    let (_, p95_movement) = timed(
        "xuất nhập tồn 31 ngày trang đầu + tổng",
        20,
        || {
            let rep = movement_report(
                conn,
                &owner,
                &clock,
                &MovementQuery {
                    range: days(31),
                    category_id: None,
                    q: None,
                    only_active: true,
                    cursor: None,
                    limit: 50,
                },
            )
            .unwrap();
            assert_eq!(rep.page.items.len(), 50);
        },
    );
    assert!(p95_overview < Duration::from_millis(50), "{p95_overview:?}");
    assert!(p95_sales31 < Duration::from_millis(200), "{p95_sales31:?}");
    assert!(
        p95_products < Duration::from_millis(250),
        "{p95_products:?}"
    );
    assert!(
        p95_sales365 < Duration::from_millis(1_500),
        "{p95_sales365:?}"
    );
    assert!(
        p95_movement < Duration::from_millis(500),
        "{p95_movement:?}"
    );
}
