use pos_core::auth::Actor;
use pos_core::cash::book::{self, CashQuery, Fund};
use pos_core::cash::shifts::{self, CloseShift, OpenShift, ShiftQuery};
use pos_core::cash::{self, CashKind, CashSource, ManualCashEntry, PayMethod};
use pos_core::catalog::customers::{self, NewCustomer};
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::purchasing::orders::{self, NewPurchase, NewPurchaseLine, PurchaseHeaderPatch};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine, DiscountInput};
use pos_core::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use pos_core::testing::{SeedIds, actor_for, actor_on, add_device, post_for_test, seeded_db};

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
    ids: SeedIds,
    owner: Actor,
    cashier: Actor,
    keeper: Actor,
}

fn env() -> Env {
    let (db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let keeper = actor_for(&db, &ids.warehouse_user_id);
    Env {
        db,
        ids,
        owner,
        cashier,
        keeper,
    }
}

fn open(db: &mut Db, actor: &Actor, cash: i64) -> shifts::Shift {
    shifts::open(
        db,
        actor,
        OpenShift {
            opening_cash: cash,
            note: String::new(),
        },
    )
    .unwrap()
}

fn manual(
    kind: CashKind,
    method: PayMethod,
    amount: i64,
    source: CashSource,
    note: &str,
) -> ManualCashEntry {
    ManualCashEntry {
        id: None,
        kind,
        method,
        amount,
        source,
        partner_type: None,
        partner_id: None,
        note: note.into(),
    }
}

fn close(counted: i64, handed: i64) -> CloseShift {
    CloseShift {
        counted_cash: counted,
        handed_to_store_fund: handed,
        note: String::new(),
    }
}

fn store_balance(e: &Env) -> i64 {
    book::book(
        &e.db,
        &e.owner,
        CashQuery {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap()
    .store_fund_cash_balance
    .expect("chủ xem được số dư quỹ cửa hàng")
}

#[test]
fn one_open_shift_per_device() {
    let mut e = env();
    let s = open(&mut e.db, &e.cashier, 500_000);
    assert_eq!(s.opening_cash, 500_000);
    assert_eq!(s.device_id, e.ids.device_id);
    assert_eq!(s.opened_by.as_deref(), Some(e.ids.cashier_user_id.as_str()));
    assert_eq!(s.opened_by_name.as_deref(), Some("Thu ngân"));
    assert_eq!(s.device_name, "Máy chính");
    assert!(s.closed_at.is_none());

    // Cùng két, người khác cũng không mở thêm ca được.
    let err = shifts::open(&mut e.db, &e.owner, OpenShift::default()).unwrap_err();
    assert_eq!(field_of(&err), Some("shift"));

    let dev2 = add_device(&mut e.db, "Quầy 2");
    let cashier2 = actor_on(&e.db, &e.ids.cashier_user_id, &dev2);
    let s2 = open(&mut e.db, &cashier2, 0);
    assert_eq!(s2.device_name, "Quầy 2");
    assert_eq!(
        shifts::current(&e.db, &cashier2).unwrap().map(|s| s.id),
        Some(s2.id)
    );
    assert_eq!(
        shifts::current(&e.db, &e.cashier).unwrap().map(|s| s.id),
        Some(s.id)
    );

    let err = shifts::open(
        &mut e.db,
        &e.owner,
        OpenShift {
            opening_cash: -1,
            note: String::new(),
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("opening_cash"));
}

#[test]
fn expected_cash_diff_and_handover() {
    let mut e = env();
    let s = open(&mut e.db, &e.cashier, 500_000);
    let owner = e.owner.clone();
    for (kind, method, amount) in [
        (CashKind::Receipt, PayMethod::Cash, 200_000),
        (CashKind::Payment, PayMethod::Cash, 50_000),
        (CashKind::Receipt, PayMethod::Transfer, 300_000),
    ] {
        let entry = cash::create_manual(
            &mut e.db,
            &owner,
            manual(kind, method, amount, CashSource::Shift, "thu chi tay"),
        )
        .unwrap();
        assert_eq!(entry.shift_id.as_deref(), Some(s.id.as_str()));
        assert_eq!(
            entry.category,
            if kind == CashKind::Receipt {
                "other_receipt"
            } else {
                "other_payment"
            }
        );
    }
    let cur = shifts::current(&e.db, &e.cashier).unwrap().unwrap();
    assert_eq!(cur.totals.cash_receipts, 200_000);
    assert_eq!(cur.totals.cash_payments, 50_000);
    assert_eq!(cur.totals.transfer_receipts, 300_000);
    assert_eq!(cur.totals.transfer_payments, 0);
    assert_eq!(cur.totals.invoice_count, 0);
    assert_eq!(cur.totals.expected_cash, 650_000);
    assert_eq!(cur.expected_cash, None);

    let before = store_balance(&e);
    let err = shifts::close(&mut e.db, &e.cashier, &s.id, close(640_000, 640_001)).unwrap_err();
    assert_eq!(field_of(&err), Some("handed_to_store_fund"));

    let closed = shifts::close(&mut e.db, &e.cashier, &s.id, close(640_000, 600_000)).unwrap();
    assert_eq!(closed.expected_cash, Some(650_000));
    assert_eq!(closed.counted_cash, Some(640_000));
    assert_eq!(closed.diff, Some(-10_000));
    assert_eq!(closed.handed_to_store_fund, 600_000);
    assert_eq!(
        closed.closed_by.as_deref(),
        Some(e.ids.cashier_user_id.as_str())
    );
    assert!(closed.closed_at.is_some());
    // Phiếu nộp quỹ không làm đổi tổng của ca.
    assert_eq!(closed.totals.expected_cash, 650_000);
    assert_eq!(store_balance(&e), before + 600_000);
    assert!(shifts::current(&e.db, &e.cashier).unwrap().is_none());

    let rows: Vec<(String, Option<String>, i64)> = {
        let mut stmt =
            e.db.conn()
                .prepare(
                    "SELECT kind, shift_id, amount FROM cash_entries \
                 WHERE category = 'fund_transfer' AND ref_type = 'shift' AND ref_id = ?1 \
                 ORDER BY kind",
                )
                .unwrap();
        stmt.query_map([&s.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        rows,
        vec![
            ("payment".to_string(), Some(s.id.clone()), 600_000),
            ("receipt".to_string(), None, 600_000),
        ]
    );

    // Sổ quỹ cửa hàng có phiếu thu nộp quỹ, ref_code là tên két + giờ mở ca.
    let store = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            fund: Fund::Store,
            ..Default::default()
        },
    )
    .unwrap();
    let pt = &store.page.items[0];
    assert_eq!(pt.category, "fund_transfer");
    assert!(pt.ref_code.as_deref().unwrap().starts_with("Máy chính "));
    assert_eq!(pt.created_by_name.as_deref(), Some("Thu ngân"));

    let err = shifts::close(&mut e.db, &e.owner, &s.id, close(1, 0)).unwrap_err();
    assert_eq!(field_of(&err), Some("status"));

    let audits: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action IN ('shift.open', 'shift.close') \
             AND entity_id = ?1",
                [&s.id],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(audits, 2);

    // Ca mới sau khi chốt.
    let s2 = open(&mut e.db, &e.cashier, 40_000);
    assert_ne!(s2.id, s.id);
}

#[test]
fn cashiers_share_shift_on_same_device() {
    let mut e = env();
    let s = open(&mut e.db, &e.cashier, 100_000);
    let closed = shifts::close(&mut e.db, &e.owner, &s.id, close(100_000, 0)).unwrap();
    assert_eq!(closed.closed_by_name.as_deref(), Some("Chủ cửa hàng"));
    assert_eq!(closed.diff, Some(0));

    let dev2 = add_device(&mut e.db, "Quầy 2");
    let cashier2 = actor_on(&e.db, &e.ids.cashier_user_id, &dev2);
    let s2 = open(&mut e.db, &cashier2, 0);
    let err = shifts::close(&mut e.db, &e.cashier, &s2.id, close(0, 0)).unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    // Chủ có cash.view_all_shifts: chốt được ca của két khác.
    shifts::close(&mut e.db, &e.owner, &s2.id, close(0, 0)).unwrap();
}

#[test]
fn source_shift_requires_open_shift() {
    let mut e = env();
    let owner = e.owner.clone();
    let err = cash::create_manual(
        &mut e.db,
        &owner,
        manual(
            CashKind::Receipt,
            PayMethod::Cash,
            10_000,
            CashSource::Shift,
            "x",
        ),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("source"));
    let entry = cash::create_manual(
        &mut e.db,
        &owner,
        manual(
            CashKind::Payment,
            PayMethod::Cash,
            10_000,
            CashSource::StoreFund,
            "Mua văn phòng phẩm",
        ),
    )
    .unwrap();
    assert_eq!(entry.shift_id, None);
    assert!(entry.code.starts_with("PC"));
    assert_eq!(entry.note, "Mua văn phòng phẩm");

    // Kiểm tra đầu vào.
    for (input, field) in [
        (
            manual(
                CashKind::Receipt,
                PayMethod::Cash,
                0,
                CashSource::StoreFund,
                "x",
            ),
            "amount",
        ),
        (
            manual(
                CashKind::Receipt,
                PayMethod::Cash,
                1,
                CashSource::StoreFund,
                "  ",
            ),
            "note",
        ),
        (
            ManualCashEntry {
                partner_type: Some("bank".into()),
                ..manual(
                    CashKind::Receipt,
                    PayMethod::Cash,
                    1,
                    CashSource::StoreFund,
                    "x",
                )
            },
            "partner_type",
        ),
        (
            ManualCashEntry {
                partner_type: Some("supplier".into()),
                partner_id: Some("khong-co".into()),
                ..manual(
                    CashKind::Receipt,
                    PayMethod::Cash,
                    1,
                    CashSource::StoreFund,
                    "x",
                )
            },
            "partner_id",
        ),
    ] {
        let err = cash::create_manual(&mut e.db, &owner, input).unwrap_err();
        assert_eq!(field_of(&err), Some(field), "{err:?}");
    }
    let audits: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'cash.manual'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(audits, 1);
}

fn product(e: &mut Env) -> String {
    let unit = ProductUnitInput {
        id: None,
        name: "chai".into(),
        factor_milli: 1000,
        sale_price: 10_000,
        last_purchase_price: Some(5_000),
        for_purchase: true,
        for_sale: true,
        is_default_purchase: true,
        is_default_sale: true,
        barcodes: vec![],
    };
    products::create(
        &mut e.db,
        &e.owner.clone(),
        ProductInput {
            sku: None,
            name: "Nước suối".into(),
            category_id: None,
            brand: None,
            base_unit: "chai".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![unit],
        },
    )
    .unwrap()
    .id
}

#[test]
fn legacy_m2_entries_stay_in_store_fund() {
    let mut e = env();
    let s = open(&mut e.db, &e.owner, 0);
    let p = product(&mut e);
    let owner = e.owner.clone();
    let o = orders::create_draft(
        &mut e.db,
        &owner,
        NewPurchase {
            supplier_id: None,
            note: String::new(),
        },
    )
    .unwrap();
    orders::add_line(
        &mut e.db,
        &owner,
        &o.id,
        NewPurchaseLine {
            product_id: p,
            unit_id: None,
            qty_milli: 2000,
            unit_price: Some(5_000),
            discount: 0,
            lot_no: None,
            expiry_date: None,
            request_id: None,
            merge: false,
        },
    )
    .unwrap();
    orders::update_header(
        &mut e.db,
        &owner,
        &o.id,
        PurchaseHeaderPatch {
            paid: Some(10_000),
            ..Default::default()
        },
    )
    .unwrap();
    let o = orders::complete(&mut e.db, &owner, &o.id).unwrap();

    let shift_id: Option<String> = e
        .db
        .conn()
        .query_row(
            "SELECT shift_id FROM cash_entries WHERE ref_type = 'purchase_order' AND ref_id = ?1",
            [&o.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(shift_id, None);

    let store = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            fund: Fund::Store,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(store.page.items.len(), 1);
    let pc = &store.page.items[0];
    assert_eq!(pc.ref_code.as_deref(), Some(o.code.as_str()));
    assert_eq!(pc.kind, CashKind::Payment);
    assert_eq!(pc.amount, 10_000);
    assert_eq!(store.store_fund_cash_balance, Some(-10_000));

    let in_shift = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            fund: Fund::Shift(s.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(in_shift.page.items.is_empty());
    assert_eq!(in_shift.totals, Default::default());
    assert_eq!(
        shifts::current(&e.db, &e.owner)
            .unwrap()
            .unwrap()
            .totals
            .cash_payments,
        0
    );
}

#[test]
fn cash_book_filters_paging_and_totals() {
    let mut e = env();
    let owner = e.owner.clone();
    // 7 phiếu: ngày 1 có 4, ngày 2 có 3.
    let specs = [
        (CashKind::Receipt, PayMethod::Cash, 100, "2026-01-01"),
        (CashKind::Receipt, PayMethod::Transfer, 200, "2026-01-01"),
        (CashKind::Payment, PayMethod::Cash, 30, "2026-01-01"),
        (CashKind::Payment, PayMethod::Transfer, 40, "2026-01-01"),
        (CashKind::Receipt, PayMethod::Cash, 1_000, "2026-01-02"),
        (CashKind::Payment, PayMethod::Cash, 500, "2026-01-02"),
        (CashKind::Receipt, PayMethod::Transfer, 2_000, "2026-01-02"),
    ];
    for (kind, method, amount, date) in specs {
        let entry = cash::create_manual(
            &mut e.db,
            &owner,
            manual(kind, method, amount, CashSource::StoreFund, "phiếu tay"),
        )
        .unwrap();
        e.db.conn()
            .execute(
                "UPDATE cash_entries SET entry_date = ?1 WHERE id = ?2",
                [date, &entry.id],
            )
            .unwrap();
    }

    let q = |from: Option<&str>, to: Option<&str>| CashQuery {
        from: from.map(Into::into),
        to: to.map(Into::into),
        ..Default::default()
    };
    let all = book::book(&e.db, &e.owner, q(None, None)).unwrap();
    assert_eq!(all.page.items.len(), 7);
    assert_eq!(
        all.totals,
        book::CashTotals {
            receipts_cash: 1_100,
            payments_cash: 530,
            receipts_transfer: 2_200,
            payments_transfer: 40,
        }
    );
    assert_eq!(all.store_fund_cash_balance, Some(570));
    // Mới nhất trước.
    assert_eq!(all.page.items[0].amount, 2_000);
    assert_eq!(
        all.page.items[0].created_by_name.as_deref(),
        Some("Chủ cửa hàng")
    );

    let day1 = book::book(&e.db, &e.owner, q(Some("2026-01-01"), Some("2026-01-01"))).unwrap();
    assert_eq!(day1.page.items.len(), 4);
    assert_eq!(day1.totals.receipts_cash, 100);
    let day2 = book::book(&e.db, &e.owner, q(Some("2026-01-02"), None)).unwrap();
    assert_eq!(day2.page.items.len(), 3);
    assert_eq!(day2.totals.payments_cash, 500);
    // Bộ lọc không làm đổi số dư quỹ.
    assert_eq!(day2.store_fund_cash_balance, Some(570));

    let receipts = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            kind: Some(CashKind::Receipt),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(receipts.page.items.len(), 4);
    assert_eq!(receipts.totals.payments_cash, 0);
    let transfers = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            method: Some(PayMethod::Transfer),
            category: Some("other_receipt".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(transfers.page.items.len(), 2);
    assert_eq!(transfers.totals.receipts_transfer, 2_200);

    let mut cursor = None;
    let mut pages = Vec::new();
    let mut seen = Vec::new();
    loop {
        let b = book::book(
            &e.db,
            &e.owner,
            CashQuery {
                cursor: cursor.clone(),
                limit: 3,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(b.totals, all.totals);
        pages.push(b.page.items.len());
        seen.extend(b.page.items.iter().map(|i| i.id.clone()));
        cursor = b.page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(pages, vec![3, 3, 1]);
    assert_eq!(
        seen,
        all.page
            .items
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>()
    );

    let err = book::book(&e.db, &e.owner, q(Some("01/01/2026"), None)).unwrap_err();
    assert_eq!(field_of(&err), Some("from"));
}

#[test]
fn shift_and_cash_permissions() {
    let mut e = env();
    let err = shifts::open(&mut e.db, &e.keeper, OpenShift::default()).unwrap_err();
    assert_eq!(denied(&err), Some("cash.shift"));
    let err = shifts::current(&e.db, &e.keeper).unwrap_err();
    assert_eq!(denied(&err), Some("cash.shift"));

    let s = open(&mut e.db, &e.cashier, 0);
    let err = book::book(&e.db, &e.cashier, CashQuery::default()).unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    let err = book::book(
        &e.db,
        &e.cashier,
        CashQuery {
            fund: Fund::Store,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    let own = book::book(
        &e.db,
        &e.cashier,
        CashQuery {
            fund: Fund::Shift(s.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(own.page.items.is_empty());

    let cashier = e.cashier.clone();
    let err = cash::create_manual(
        &mut e.db,
        &cashier,
        manual(
            CashKind::Receipt,
            PayMethod::Cash,
            1,
            CashSource::Shift,
            "x",
        ),
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("cash.entry"));

    // Ca của két khác: thu ngân không xem được, không xem được sổ của ca đó.
    let dev2 = add_device(&mut e.db, "Quầy 2");
    let owner2 = actor_on(&e.db, &e.ids.owner_user_id, &dev2);
    let s2 = open(&mut e.db, &owner2, 0);
    let err = shifts::get(&e.db, &e.cashier, &s2.id).unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    let err = book::book(
        &e.db,
        &e.cashier,
        CashQuery {
            fund: Fund::Shift(s2.id.clone()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    assert_eq!(shifts::get(&e.db, &e.cashier, &s.id).unwrap().id, s.id);
    assert_eq!(shifts::get(&e.db, &e.owner, &s2.id).unwrap().id, s2.id);

    // Danh sách: thu ngân chỉ thấy ca của két mình (hoặc ca mình mở); chủ thấy hết.
    let mine = shifts::list(&e.db, &e.cashier, ShiftQuery::default()).unwrap();
    assert_eq!(
        mine.items.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
        vec![s.id.clone()]
    );
    let everything = shifts::list(&e.db, &e.owner, ShiftQuery::default()).unwrap();
    assert_eq!(everything.items.len(), 2);
    assert_eq!(everything.items[0].id, s2.id);
    let by_device = shifts::list(
        &e.db,
        &e.owner,
        ShiftQuery {
            device_id: Some(dev2.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(by_device.items.len(), 1);
    let paged = shifts::list(
        &e.db,
        &e.owner,
        ShiftQuery {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(paged.items.len(), 1);
    let rest = shifts::list(
        &e.db,
        &e.owner,
        ShiftQuery {
            limit: 1,
            cursor: paged.next_cursor,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(rest.items[0].id, s.id);
    assert!(rest.next_cursor.is_none());
    let err = shifts::list(&e.db, &e.keeper, ShiftQuery::default()).unwrap_err();
    assert_eq!(denied(&err), Some("cash.shift"));
}

// ===== Sửa lỗi review M3 =====

#[test]
fn manual_entry_is_idempotent_by_client_id() {
    let mut e = env();
    let owner = e.owner.clone();
    let id = pos_core::ids::new_id();
    let input = || ManualCashEntry {
        id: Some(id.clone()),
        ..manual(
            CashKind::Payment,
            PayMethod::Cash,
            30_000,
            CashSource::StoreFund,
            "Mua túi nilon",
        )
    };
    let first = cash::create_manual(&mut e.db, &owner, input()).unwrap();
    assert_eq!(first.id, id);
    assert!(!first.replayed);
    // Gửi lại (vd. sau lỗi mạng), kể cả khác nội dung: trả phiếu cũ, không ghi thêm.
    let again = cash::create_manual(
        &mut e.db,
        &owner,
        ManualCashEntry {
            amount: 99_000,
            ..input()
        },
    )
    .unwrap();
    assert!(again.replayed);
    assert_eq!(
        (again.code.as_str(), again.amount),
        (first.code.as_str(), 30_000)
    );
    let n: i64 =
        e.db.conn()
            .query_row("SELECT COUNT(*) FROM cash_entries", [], |r| r.get(0))
            .unwrap();
    assert_eq!(n, 1);
    assert_eq!(store_balance(&e), -30_000);

    let err = cash::create_manual(
        &mut e.db,
        &owner,
        ManualCashEntry {
            id: Some("khong-phai-uuid".into()),
            ..input()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("id"));
}

#[test]
fn fund_all_totals_skip_shift_handover_and_cashier_cannot_see_store_balance() {
    let mut e = env();
    let s = open(&mut e.db, &e.cashier, 100_000);
    let cashier = e.cashier.clone();
    shifts::close(&mut e.db, &cashier, &s.id, close(100_000, 80_000)).unwrap();

    let all = book::book(&e.db, &e.owner, CashQuery::default()).unwrap();
    // Hai phiếu nộp quỹ (PC của ca, PT của quỹ) vẫn có trong danh sách…
    assert_eq!(
        all.page
            .items
            .iter()
            .filter(|i| i.category == "fund_transfer")
            .count(),
        2
    );
    // …nhưng tổng của "tất cả quỹ" không đếm trùng tiền chỉ chuyển từ két sang quỹ.
    assert_eq!((all.totals.receipts_cash, all.totals.payments_cash), (0, 0));
    assert_eq!(all.store_fund_cash_balance, Some(80_000));
    // Lọc từng quỹ hoặc lọc đúng category thì vẫn thấy.
    let store = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            fund: Fund::Store,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(store.totals.receipts_cash, 80_000);
    let shift = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            fund: Fund::Shift(s.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(shift.totals.payments_cash, 80_000);
    let transfers = book::book(
        &e.db,
        &e.owner,
        CashQuery {
            category: Some("fund_transfer".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        (
            transfers.totals.receipts_cash,
            transfers.totals.payments_cash
        ),
        (80_000, 80_000)
    );

    // Thu ngân chỉ xem sổ ca của két mình: không thấy số dư quỹ cửa hàng.
    let own = book::book(
        &e.db,
        &e.cashier,
        CashQuery {
            fund: Fund::Shift(s.id.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(own.store_fund_cash_balance, None);
    assert_eq!(own.totals.payments_cash, 80_000);
}

// ===== M6: tóm tắt chốt ca =====

fn item(e: &mut Env, name: &str, price: i64) -> (String, String) {
    let unit = ProductUnitInput {
        id: None,
        name: "cái".into(),
        factor_milli: 1000,
        sale_price: price,
        last_purchase_price: None,
        for_purchase: true,
        for_sale: true,
        is_default_purchase: true,
        is_default_sale: true,
        barcodes: vec![],
    };
    let p = products::create(
        &mut e.db,
        &e.owner.clone(),
        ProductInput {
            sku: None,
            name: name.into(),
            category_id: None,
            brand: None,
            base_unit: "cái".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![unit],
        },
    )
    .unwrap();
    let owner = e.owner.clone();
    post_for_test(
        &mut e.db,
        &owner,
        Movement {
            product_id: &p.id,
            lot: LotRef::None,
            qty_delta_milli: 100_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(100 * price / 2),
        },
    );
    (p.id, p.units[0].id.clone())
}

fn sell_line(item: &(String, String), qty: i64, discount: Option<i64>) -> CheckoutLine {
    CheckoutLine {
        product_id: item.0.clone(),
        unit_id: item.1.clone(),
        qty_milli: qty * 1_000,
        unit_price: None,
        discount: discount.map(DiscountInput::Amount),
        scale_code: None,
    }
}

fn checkout(
    lines: Vec<CheckoutLine>,
    customer_id: Option<String>,
    paid_cash: i64,
    paid_transfer: i64,
) -> Checkout {
    Checkout {
        id: pos_core::ids::new_id(),
        customer_id,
        lines,
        discount: None,
        paid_cash,
        paid_transfer,
        note: String::new(),
        expected_total: None,
    }
}

#[test]
fn shift_summary_exact() {
    let mut e = env();
    let water = item(&mut e, "Nước suối", 10_000);
    let cake = item(&mut e, "Bánh", 10_000);
    let owner = e.owner.clone();
    let k = customers::create(
        &mut e.db,
        &owner,
        NewCustomer {
            code: None,
            name: "Khách K".into(),
            phone: None,
            address: None,
            note: None,
        },
    )
    .unwrap()
    .id;
    let s = open(&mut e.db, &owner, 500_000);
    // HD1: 1 nước giảm 1.000 (9.000) + 20 bánh giảm 2.000 (198.000) = 207.000; đưa 210.000.
    let hd1 = invoices::checkout(
        &mut e.db,
        &owner,
        checkout(
            vec![
                sell_line(&water, 1, Some(1_000)),
                sell_line(&cake, 20, Some(2_000)),
            ],
            None,
            210_000,
            0,
        ),
    )
    .unwrap()
    .invoice;
    assert_eq!((hd1.total, hd1.change_amount), (207_000, 3_000));
    // HD2: chuyển khoản 10.000; HD3: ghi nợ 30.000.
    invoices::checkout(
        &mut e.db,
        &owner,
        checkout(vec![sell_line(&water, 1, None)], None, 0, 10_000),
    )
    .unwrap();
    let hd3 = invoices::checkout(
        &mut e.db,
        &owner,
        checkout(vec![sell_line(&cake, 3, None)], Some(k), 0, 0),
    )
    .unwrap()
    .invoice;
    assert_eq!(hd3.debt_amount, 30_000);
    // Trả nước của HD1: 9.000 tiền mặt.
    returns::create(
        &mut e.db,
        &owner,
        NewSaleReturn {
            id: pos_core::ids::new_id(),
            invoice_id: hd1.id.clone(),
            lines: vec![NewSaleReturnLine {
                invoice_line_id: hd1.lines[0].id.clone(),
                qty_milli: 1_000,
            }],
            refund_method: SaleRefundMethod::Cash,
            note: String::new(),
        },
    )
    .unwrap();
    // Phiếu chi tay 50.000 từ két.
    cash::create_manual(
        &mut e.db,
        &owner,
        manual(
            CashKind::Payment,
            PayMethod::Cash,
            50_000,
            CashSource::Shift,
            "Mua đá",
        ),
    )
    .unwrap();
    // Chốt: đếm 640.000, nộp quỹ 100.000 (phiếu nộp quỹ không vào tóm tắt).
    let closed = shifts::close(&mut e.db, &owner, &s.id, close(640_000, 100_000)).unwrap();
    assert_eq!(
        (closed.expected_cash, closed.diff),
        (Some(648_000), Some(-8_000))
    );

    let sum = shifts::summary(e.db.conn(), &owner, &s.id).unwrap();
    assert_eq!(sum.shift.id, s.id);
    assert_eq!(sum.shift.expected_cash, Some(648_000));
    assert_eq!(sum.shift.counted_cash, Some(640_000));
    assert_eq!(sum.shift.diff, Some(-8_000));
    assert_eq!(sum.shift.totals.expected_cash, 648_000);
    let t = &sum.sales;
    assert_eq!(
        (t.invoice_count, t.gross, t.discount, t.sales),
        (3, 250_000, 3_000, 247_000)
    );
    assert_eq!((t.return_count, t.returns, t.net), (1, 9_000, 238_000));
    assert_eq!((t.cogs, t.profit), (None, None));
    let p = &sum.payments;
    assert_eq!(
        (
            p.cash,
            p.transfer,
            p.debt,
            p.refund_cash,
            p.refund_transfer,
            p.refund_debt
        ),
        (207_000, 10_000, 30_000, 9_000, 0, 0)
    );
    let lines: Vec<(CashKind, PayMethod, &str, i64, i64)> = sum
        .cash_lines
        .iter()
        .map(|l| (l.kind, l.method, l.category.as_str(), l.count, l.amount))
        .collect();
    assert_eq!(
        lines,
        [
            (
                CashKind::Payment,
                PayMethod::Cash,
                "other_payment",
                1,
                50_000
            ),
            (CashKind::Payment, PayMethod::Cash, "sale_return", 1, 9_000),
            (CashKind::Receipt, PayMethod::Cash, "sale", 1, 207_000),
            (CashKind::Receipt, PayMethod::Transfer, "sale", 1, 10_000),
        ]
    );
}

#[test]
fn shift_summary_visibility() {
    let mut e = env();
    let cashier = e.cashier.clone();
    let s = open(&mut e.db, &cashier, 0);
    let dev2 = add_device(&mut e.db, "Quầy 2");
    let owner2 = actor_on(&e.db, &e.ids.owner_user_id, &dev2);
    let s2 = open(&mut e.db, &owner2, 0);
    // Thu ngân xem được ca két mình (không cần quyền báo cáo), không xem được ca két khác.
    let mine = shifts::summary(e.db.conn(), &e.cashier, &s.id).unwrap();
    assert_eq!(mine.sales.invoice_count, 0);
    assert!(mine.cash_lines.is_empty());
    let err = shifts::summary(e.db.conn(), &e.cashier, &s2.id).unwrap_err();
    assert_eq!(denied(&err), Some("cash.view_all_shifts"));
    assert_eq!(
        shifts::summary(e.db.conn(), &e.owner, &s2.id)
            .unwrap()
            .shift
            .id,
        s2.id
    );
    let err = shifts::summary(e.db.conn(), &e.keeper, &s.id).unwrap_err();
    assert_eq!(denied(&err), Some("cash.shift"));
    assert_eq!(
        shifts::summary(e.db.conn(), &e.owner, "khong-co").unwrap_err(),
        CoreError::NotFound
    );
}
