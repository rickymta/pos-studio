use pos_core::auth::{Actor, Permission};
use pos_core::cash::shifts::{self, OpenShift};
use pos_core::cash::{CashSource, PayMethod};
use pos_core::catalog::customers::{self, CustomerPatch, CustomerQuery, NewCustomer};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::import;
use pos_core::sales::customer_debt::{self, CustomerPayment};
use pos_core::testing::{SeedIds, actor_for, seeded_db};
use rust_xlsxwriter::Workbook;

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

fn new_customer(name: &str, phone: &str) -> NewCustomer {
    NewCustomer {
        name: name.into(),
        phone: Some(phone.into()),
        ..Default::default()
    }
}

const H_KH: [&str; 6] = [
    "Mã KH",
    "Tên KH",
    "Điện thoại",
    "Địa chỉ",
    "Ghi chú",
    "Nợ đầu kỳ",
];

/// File chỉ có sheet `KhachHang`; `rows` là (mã, tên, điện thoại, nợ đầu kỳ).
fn khach_hang_file(rows: &[(&str, &str, &str, Option<f64>)]) -> Vec<u8> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("KhachHang").unwrap();
    for (c, h) in H_KH.iter().enumerate() {
        ws.write_string(0, c as u16, *h).unwrap();
    }
    for (r, (code, name, phone, debt)) in rows.iter().enumerate() {
        let r = r as u32 + 1;
        if !code.is_empty() {
            ws.write_string(r, 0, *code).unwrap();
        }
        ws.write_string(r, 1, *name).unwrap();
        ws.write_string(r, 2, *phone).unwrap();
        if let Some(d) = debt {
            ws.write_number(r, 5, *d).unwrap();
        }
    }
    wb.save_to_buffer().unwrap()
}

fn issues(r: &import::ImportReport) -> String {
    r.errors
        .iter()
        .map(|e| format!("{}!{}:{:?} {}", e.sheet, e.row, e.column, e.message))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn customer_crud_and_auto_code() {
    let mut e = env();
    let owner = e.owner.clone();
    let a = customers::create(
        &mut e.db,
        &owner,
        new_customer("Nguyễn Văn A", "0909 123 456"),
    )
    .unwrap();
    let b = customers::create(&mut e.db, &owner, new_customer("Trần Thị B", "")).unwrap();
    assert_eq!(a.code, "KH000001");
    assert_eq!(b.code, "KH000002");
    assert_eq!(a.debt_balance, 0);

    let a2 = customers::update(
        &mut e.db,
        &owner,
        &a.id,
        CustomerPatch {
            phone: Some("0912 000 111".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(a2.phone, "0912 000 111");
    assert_eq!(a2.name, "Nguyễn Văn A");
    let digits: String =
        e.db.conn()
            .query_row(
                "SELECT phone_digits FROM customers WHERE id = ?1",
                [&a.id],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(digits, "0912000111");

    // Mã nhập tay: trùng thì lỗi field `code`.
    let err = customers::create(
        &mut e.db,
        &owner,
        NewCustomer {
            code: Some("kh000001".into()),
            name: "C".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("code"));
    let err = customers::create(&mut e.db, &owner, new_customer("  ", "")).unwrap_err();
    assert_eq!(field_of(&err), Some("name"));

    // Thủ kho có partner.edit; thu ngân cũng có (vai trò dựng sẵn).
    let keeper = e.keeper.clone();
    let c = customers::create(&mut e.db, &keeper, new_customer("Khách kho", "")).unwrap();
    assert_eq!(c.code, "KH000003");
    // Vai trò không có partner.edit / partner.view.
    let mut nobody = e.cashier.clone();
    nobody.permissions.remove(&Permission::PartnerEdit);
    nobody.permissions.remove(&Permission::PartnerView);
    let err = customers::create(&mut e.db, &nobody, new_customer("X", "")).unwrap_err();
    assert_eq!(denied(&err), Some("partner.edit"));
    let err = customers::list(&e.db, &nobody, CustomerQuery::default()).unwrap_err();
    assert_eq!(denied(&err), Some("partner.view"));
    let err = customers::get(&e.db, &nobody, &a.id).unwrap_err();
    assert_eq!(denied(&err), Some("partner.view"));

    customers::delete(&mut e.db, &owner, &b.id).unwrap();
    assert!(matches!(
        customers::get(&e.db, &owner, &b.id),
        Err(CoreError::NotFound)
    ));
    let all = customers::list(&e.db, &e.cashier, CustomerQuery::default()).unwrap();
    assert_eq!(
        all.items
            .iter()
            .map(|c| c.code.as_str())
            .collect::<Vec<_>>(),
        vec!["KH000001", "KH000003"]
    );
    let audits: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action LIKE 'customer.%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(audits, 5);
}

#[test]
fn search_by_phone_prefix_and_name_without_diacritics() {
    let mut e = env();
    let owner = e.owner.clone();
    let a = customers::create(
        &mut e.db,
        &owner,
        new_customer("Nguyễn Văn A", "0909 123 456"),
    )
    .unwrap();
    let b = customers::create(
        &mut e.db,
        &owner,
        new_customer("Lê Thị Bình", "0812 909 000"),
    )
    .unwrap();
    let find = |q: &str| -> Vec<String> {
        customers::list(
            &e.db,
            &e.owner,
            CustomerQuery {
                q: Some(q.into()),
                ..Default::default()
            },
        )
        .unwrap()
        .items
        .into_iter()
        .map(|c| c.id)
        .collect()
    };
    // Toàn chữ số, dài >= 3: chỉ khớp đầu số (B có "909" ở giữa, không khớp).
    assert_eq!(find("0909"), vec![a.id.clone()]);
    assert_eq!(find("081"), vec![b.id.clone()]);
    assert!(find("123").is_empty());
    assert_eq!(find("nguyen"), vec![a.id.clone()]);
    assert_eq!(find("BÌNH"), vec![b.id.clone()]);
    assert_eq!(find("kh000002"), vec![b.id.clone()]);
    // Hai chữ số: tìm theo search_text (khớp một phần).
    assert_eq!(find("09").len(), 2);

    // Phân trang.
    let p1 = customers::list(
        &e.db,
        &e.owner,
        CustomerQuery {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(p1.items[0].id, a.id);
    let p2 = customers::list(
        &e.db,
        &e.owner,
        CustomerQuery {
            limit: 1,
            cursor: p1.next_cursor,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(p2.items[0].id, b.id);
    assert!(p2.next_cursor.is_none());
}

#[test]
fn collect_debt_creates_receipt_and_running_balance() {
    let mut e = env();
    let owner = e.owner.clone();
    let r = import::commit_bytes(
        &mut e.db,
        &owner,
        &khach_hang_file(&[("K1", "Chị Hoa", "0901 111 222", Some(500_000.0))]),
    )
    .unwrap();
    assert!(r.ok, "{}", issues(&r));
    let id: String =
        e.db.conn()
            .query_row("SELECT id FROM customers WHERE code = 'K1'", [], |r| {
                r.get(0)
            })
            .unwrap();
    assert_eq!(
        customers::get(&e.db, &owner, &id).unwrap().debt_balance,
        500_000
    );

    let shift = shifts::open(&mut e.db, &e.cashier, OpenShift::default()).unwrap();
    let pay = |amount| CustomerPayment {
        id: None,
        amount,
        method: PayMethod::Cash,
        source: CashSource::Shift,
        note: String::new(),
    };
    let entry = customer_debt::collect(&mut e.db, &owner, &id, pay(200_000)).unwrap();
    assert!(entry.code.starts_with("PT"));
    assert_eq!(entry.category, "customer_payment");
    assert_eq!(entry.shift_id.as_deref(), Some(shift.id.as_str()));
    assert_eq!(
        customers::get(&e.db, &owner, &id).unwrap().debt_balance,
        300_000
    );
    let partner: (String, String, String) =
        e.db.conn()
            .query_row(
                "SELECT partner_type, partner_id, ref_type FROM cash_entries WHERE id = ?1",
                [&entry.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
    assert_eq!(partner, ("customer".into(), id.clone(), "customer".into()));
    assert_eq!(
        shifts::current(&e.db, &e.cashier)
            .unwrap()
            .unwrap()
            .totals
            .cash_receipts,
        200_000
    );

    // Thu nợ vào quỹ cửa hàng, vượt nợ: số dư âm.
    customer_debt::collect(
        &mut e.db,
        &owner,
        &id,
        CustomerPayment {
            source: CashSource::StoreFund,
            method: PayMethod::Transfer,
            ..pay(400_000)
        },
    )
    .unwrap();

    // Lịch sử: thu ngân (partner.view) xem được.
    let h = customer_debt::history(&e.db, &e.cashier, &id, None, 0).unwrap();
    let rows: Vec<(String, i64, i64)> = h
        .items
        .iter()
        .map(|d| (d.kind.clone(), d.delta, d.balance_after))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("payment".into(), -400_000, -100_000),
            ("payment".into(), -200_000, 300_000),
            ("opening".into(), 500_000, 500_000),
        ]
    );
    assert_eq!(h.items[1].ref_code.as_deref(), Some(entry.code.as_str()));

    let cashier = e.cashier.clone();
    let err = customer_debt::collect(&mut e.db, &cashier, &id, pay(1)).unwrap_err();
    assert_eq!(denied(&err), Some("partner.debt"));
    let err = customer_debt::collect(&mut e.db, &owner, &id, pay(0)).unwrap_err();
    assert_eq!(field_of(&err), Some("amount"));
    assert!(matches!(
        customer_debt::collect(&mut e.db, &owner, "khong-co", pay(1)),
        Err(CoreError::NotFound)
    ));
    let audits: i64 =
        e.db.conn()
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'customer.payment'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(audits, 2);
    let _ = &e.ids;
}

#[test]
fn cannot_delete_customer_with_debt() {
    let mut e = env();
    let owner = e.owner.clone();
    let r = import::commit_bytes(
        &mut e.db,
        &owner,
        &khach_hang_file(&[("K1", "Anh Tư", "", Some(10_000.0))]),
    )
    .unwrap();
    assert!(r.ok, "{}", issues(&r));
    let c = customers::list(&e.db, &owner, CustomerQuery::default())
        .unwrap()
        .items
        .remove(0);
    let err = customers::delete(&mut e.db, &owner, &c.id).unwrap_err();
    assert_eq!(field_of(&err), Some("debt_balance"));
    let only_debt = customers::list(
        &e.db,
        &owner,
        CustomerQuery {
            with_debt_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(only_debt.items.len(), 1);

    customer_debt::collect(
        &mut e.db,
        &owner,
        &c.id,
        CustomerPayment {
            id: None,
            amount: 10_000,
            method: PayMethod::Cash,
            source: CashSource::StoreFund,
            note: "Trả hết".into(),
        },
    )
    .unwrap();
    assert!(
        customers::list(
            &e.db,
            &owner,
            CustomerQuery {
                with_debt_only: true,
                ..Default::default()
            },
        )
        .unwrap()
        .items
        .is_empty()
    );
    customers::delete(&mut e.db, &owner, &c.id).unwrap();
}

// ===== Sửa lỗi review M3 =====

#[test]
fn collect_debt_is_idempotent_by_client_id() {
    let mut e = env();
    let owner = e.owner.clone();
    let lan = customers::create(&mut e.db, &owner, new_customer("Chị Lan", "0901234567")).unwrap();
    let tu = customers::create(&mut e.db, &owner, new_customer("Anh Tư", "0907654321")).unwrap();
    let id = pos_core::ids::new_id();
    let pay = |amount| CustomerPayment {
        id: Some(id.clone()),
        amount,
        method: PayMethod::Cash,
        source: CashSource::StoreFund,
        note: String::new(),
    };
    let first = customer_debt::collect(&mut e.db, &owner, &lan.id, pay(50_000)).unwrap();
    assert_eq!(first.id, id);
    assert!(!first.replayed);
    // Gửi lại sau lỗi mạng: trả phiếu cũ, công nợ chỉ trừ một lần.
    let again = customer_debt::collect(&mut e.db, &owner, &lan.id, pay(70_000)).unwrap();
    assert!(again.replayed);
    assert_eq!(
        (again.code.as_str(), again.amount),
        (first.code.as_str(), 50_000)
    );
    assert_eq!(
        customers::get(&e.db, &owner, &lan.id).unwrap().debt_balance,
        -50_000
    );
    let h = customer_debt::history(&e.db, &owner, &lan.id, None, 0).unwrap();
    assert_eq!(h.items.len(), 1);
    // Cùng id cho khách khác: lỗi, không ghi.
    let err = customer_debt::collect(&mut e.db, &owner, &tu.id, pay(50_000)).unwrap_err();
    assert_eq!(field_of(&err), Some("id"));
    assert_eq!(
        customers::get(&e.db, &owner, &tu.id).unwrap().debt_balance,
        0
    );
    let err = customer_debt::collect(
        &mut e.db,
        &owner,
        &lan.id,
        CustomerPayment {
            id: Some("abc".into()),
            ..pay(1)
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("id"));
}
