//! M7 Task 2: kiểm tra toàn vẹn và dựng lại số dư / chỉ mục tìm / số chứng từ.

use pos_core::auth::{Actor, Permission};
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::{Db, ReadDb};
use pos_core::error::CoreError;
use pos_core::import::{demo_sales, load_sample};
use pos_core::integrity::{self, SeqIssue, rebuild_doc_sequences};
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine};
use pos_core::testing::{
    SeedIds, actor_for, open_shift_for_test, post_for_test, seeded_db, seeded_db_at,
};

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn exec(db: &Db, sql: &str) {
    db.conn().execute_batch(sql).unwrap();
}

/// Cửa hàng mẫu: dữ liệu mẫu + 3 ngày bán (hoá đơn, trả, huỷ, nợ khách, nhập ghi nợ NCC).
fn demo_db() -> (Db, SeedIds, Actor) {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let today = chrono::Local::now().date_naive();
    let r = load_sample(&mut db, &owner, today).unwrap();
    assert!(r.ok, "{:?}", r.errors);
    demo_sales(&mut db, &owner, today, 3).unwrap();
    (db, ids, owner)
}

/// Có `system.backup` nhưng không có `product.view_cost`.
fn backup_only(db: &Db, ids: &SeedIds) -> Actor {
    let mut a = actor_for(db, &ids.cashier_user_id);
    a.permissions.insert(Permission::SystemBackup);
    assert!(!a.permissions.contains(&Permission::ProductViewCost));
    a
}

#[test]
fn clean_db_is_ok() {
    let (db, _ids, owner) = demo_db();
    assert!(count(&db, "SELECT COUNT(*) FROM invoices") > 5);
    for quick in [true, false] {
        let r = integrity::check(db.conn(), &owner, quick).unwrap();
        assert!(r.ok, "{r:#?}");
        assert_eq!(r.quick, quick);
        assert_eq!(r.sqlite, vec!["ok".to_string()]);
        assert_eq!(r.foreign_keys.total, 0);
        assert!(r.foreign_keys.samples.is_empty());
        assert!(r.stock.is_empty());
        assert!(r.customer_debt.is_empty());
        assert!(r.supplier_debt.is_empty());
        assert_eq!(r.search_index, None);
        assert!(r.sequences.is_empty());
        assert!(r.duration_ms >= 0);
        assert!(r.checked_at.ends_with('Z'));
    }
    // Dữ liệu mẫu nhập sẵn mã SP000001… mà không tăng dãy SP: không phải lỗi (cấp mã bỏ qua mã
    // đã có), "Dựng lại" không đụng tới; chỉ nâng khi nâng máy dự phòng.
    let mut db = db;
    let rep = integrity::repair(&mut db, &owner).unwrap();
    assert!(rep.sequences.is_empty(), "{rep:?}");
    let raised = rebuild_doc_sequences(db.conn(), 100).unwrap();
    assert!(raised.iter().any(|(p, _, _)| p == "SP"), "{raised:?}");
}

#[test]
fn detects_stock_mismatch_and_hides_value_without_view_cost() {
    let (db, ids, owner) = demo_db();
    let (pid, sku, name): (String, String, String) = db
        .conn()
        .query_row(
            "SELECT p.id, p.sku, p.name FROM products p JOIN stock_lots s ON s.product_id = p.id \
             WHERE s.lot_id IS NULL AND s.deleted_at IS NULL ORDER BY p.id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    exec(
        &db,
        &format!(
            "UPDATE stock_lots SET qty_milli = qty_milli + 2000 WHERE product_id = '{pid}' \
             AND lot_id IS NULL; \
             UPDATE product_cost SET value = value + 777 WHERE product_id = '{pid}';"
        ),
    );
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(!r.ok);
    assert_eq!(r.stock.len(), 2, "{:#?}", r.stock);
    for s in &r.stock {
        assert_eq!(s.product_id, pid);
        assert_eq!(s.sku, sku);
        assert_eq!(s.name, name);
        assert_eq!(s.lot_id, None);
        assert_eq!(s.lot_no, None);
    }
    // Dòng theo sản phẩm (giá trị lệch 777, tồn đúng) có giá trị cho người xem được giá vốn.
    let by_product = r
        .stock
        .iter()
        .find(|s| s.expected_value.is_some())
        .expect("dòng theo sản phẩm");
    assert_eq!(
        by_product.actual_value.unwrap() - by_product.expected_value.unwrap(),
        777
    );
    let by_lot = r.stock.iter().find(|s| s.expected_value.is_none()).unwrap();
    assert_eq!(by_lot.actual_qty_milli - by_lot.expected_qty_milli, 2000);

    let r = integrity::check(db.conn(), &backup_only(&db, &ids), true).unwrap();
    assert_eq!(r.stock.len(), 2);
    assert!(
        r.stock
            .iter()
            .all(|s| s.expected_value.is_none() && s.actual_value.is_none())
    );
}

#[test]
fn detects_stock_mismatch_on_lot() {
    let (db, _ids, owner) = demo_db();
    let (pid, lot_id, lot_no): (String, String, Option<String>) = db
        .conn()
        .query_row(
            "SELECT s.product_id, s.lot_id, l.lot_no FROM stock_lots s JOIN lots l ON l.id = s.lot_id \
             WHERE s.deleted_at IS NULL ORDER BY s.id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("dữ liệu mẫu có hàng theo lô");
    exec(
        &db,
        &format!("UPDATE stock_lots SET qty_milli = qty_milli - 1000 WHERE lot_id = '{lot_id}';"),
    );
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert_eq!(r.stock.len(), 1, "{:#?}", r.stock);
    assert_eq!(r.stock[0].product_id, pid);
    assert_eq!(r.stock[0].lot_id.as_deref(), Some(lot_id.as_str()));
    assert_eq!(r.stock[0].lot_no, lot_no);
}

#[test]
fn detects_debt_mismatch() {
    let (db, _ids, owner) = demo_db();
    let (cid, ccode): (String, String) = db
        .conn()
        .query_row(
            "SELECT id, code FROM customers ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let sid: String = db
        .conn()
        .query_row("SELECT id FROM suppliers ORDER BY id LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    exec(
        &db,
        &format!(
            "UPDATE customers SET debt_balance = debt_balance + 5000 WHERE id = '{cid}'; \
             UPDATE suppliers SET debt_balance = debt_balance - 3000 WHERE id = '{sid}';"
        ),
    );
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(!r.ok);
    assert_eq!(r.customer_debt.len(), 1);
    let c = &r.customer_debt[0];
    assert_eq!(
        (c.id.as_str(), c.code.as_str()),
        (cid.as_str(), ccode.as_str())
    );
    assert_eq!(c.actual - c.expected, 5000);
    assert_eq!(r.supplier_debt.len(), 1);
    assert_eq!(r.supplier_debt[0].id, sid);
    assert_eq!(
        r.supplier_debt[0].actual - r.supplier_debt[0].expected,
        -3000
    );
}

#[test]
fn detects_search_index_mismatch() {
    let (db, _ids, owner) = demo_db();
    let products = count(
        &db,
        "SELECT COUNT(*) FROM products WHERE deleted_at IS NULL",
    );
    exec(
        &db,
        "DELETE FROM product_search WHERE product_id = \
         (SELECT id FROM products WHERE deleted_at IS NULL ORDER BY id LIMIT 1);",
    );
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(!r.ok);
    let s = r.search_index.expect("lệch chỉ mục tìm");
    assert_eq!(s.products, products);
    assert_eq!(s.indexed, products - 1);
}

/// Hàng "Nước" mã tay `ABC`, tồn 1.000 chai; mở ca chủ; trả `(product_id, unit_id)`.
fn water(db: &mut Db, owner: &Actor) -> (String, String) {
    let p = products::create(
        db,
        owner,
        ProductInput {
            sku: Some("ABC".into()),
            name: "Nước".into(),
            category_id: None,
            brand: None,
            base_unit: "chai".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![ProductUnitInput {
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
            }],
        },
    )
    .unwrap();
    post_for_test(
        db,
        owner,
        Movement {
            product_id: &p.id,
            lot: LotRef::None,
            qty_delta_milli: 1_000_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(5_000_000),
        },
    );
    open_shift_for_test(db, owner, 0);
    (p.id, p.units[0].id.clone())
}

fn sell(db: &mut Db, owner: &Actor, item: &(String, String)) -> String {
    invoices::checkout(
        db,
        owner,
        Checkout {
            id: pos_core::ids::new_id(),
            customer_id: None,
            lines: vec![CheckoutLine {
                product_id: item.0.clone(),
                unit_id: item.1.clone(),
                qty_milli: 1_000,
                unit_price: None,
                discount: None,
                scale_code: None,
            }],
            discount: None,
            paid_cash: 10_000,
            paid_transfer: 0,
            note: String::new(),
            expected_total: None,
        },
    )
    .unwrap()
    .invoice
    .code
}

#[test]
fn detects_sequence_behind() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let item = water(&mut db, &owner);
    let codes: Vec<String> = (0..5).map(|_| sell(&mut db, &owner, &item)).collect();
    assert_eq!(codes.last().unwrap(), "HD000005");
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(r.ok, "{r:#?}");
    exec(
        &db,
        "UPDATE doc_sequences SET next_value = 1 WHERE prefix = 'HD';",
    );
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(!r.ok);
    // Mã hàng tay "ABC" không khớp dạng SP + số nên không tính.
    assert_eq!(
        r.sequences,
        vec![SeqIssue {
            prefix: "HD".into(),
            next_value: 1,
            max_used: 5
        }]
    );
    // Thiếu hẳn dòng doc_sequences cũng là lỗi (lần cấp kế tiếp sẽ ra số 1).
    exec(&db, "DELETE FROM doc_sequences WHERE prefix = 'HD';");
    let r = integrity::check(db.conn(), &owner, true).unwrap();
    assert_eq!(r.sequences.len(), 1);
    assert_eq!(r.sequences[0].next_value, 1);
}

#[test]
fn detects_fk_violation() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let item = water(&mut db, &owner);
    sell(&mut db, &owner, &item);
    exec(
        &db,
        "PRAGMA foreign_keys = OFF; \
         UPDATE invoice_lines SET product_id = 'khong-co-hang' \
         WHERE rowid = (SELECT MIN(rowid) FROM invoice_lines); \
         PRAGMA foreign_keys = ON;",
    );
    let r = integrity::check(db.conn(), &owner, false).unwrap();
    assert!(!r.ok);
    assert_eq!(r.foreign_keys.total, 1);
    assert_eq!(r.foreign_keys.samples.len(), 1);
    assert_eq!(r.foreign_keys.samples[0].table, "invoice_lines");
    assert_eq!(r.foreign_keys.samples[0].parent, "products");
    assert!(r.foreign_keys.samples[0].rowid.is_some());
}

#[test]
fn repair_rebuilds_balances_and_is_audited() {
    let (mut db, _ids, owner) = demo_db();
    exec(
        &db,
        "UPDATE stock_lots SET qty_milli = qty_milli + 3000 \
           WHERE id = (SELECT id FROM stock_lots WHERE deleted_at IS NULL ORDER BY id LIMIT 1); \
         UPDATE product_cost SET qty_milli = qty_milli - 1000, value = value + 99 \
           WHERE id = (SELECT id FROM product_cost ORDER BY id LIMIT 1); \
         UPDATE customers SET debt_balance = debt_balance + 1234 \
           WHERE id = (SELECT id FROM customers ORDER BY id LIMIT 1); \
         UPDATE suppliers SET debt_balance = debt_balance + 4321 \
           WHERE id = (SELECT id FROM suppliers ORDER BY id LIMIT 1); \
         DELETE FROM product_search WHERE product_id = \
           (SELECT id FROM products WHERE deleted_at IS NULL ORDER BY id DESC LIMIT 1); \
         UPDATE doc_sequences SET next_value = 1 WHERE prefix = 'HD';",
    );
    // Một dòng stock_lots bị mất hẳn (xoá mềm): sửa phải thêm lại dòng.
    let lost: (String, String) = db
        .conn()
        .query_row(
            "SELECT id, product_id FROM stock_lots WHERE deleted_at IS NULL AND qty_milli <> 0 \
             ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    exec(
        &db,
        &format!(
            "UPDATE stock_lots SET deleted_at = '2020-01-01T00:00:00.000Z' WHERE id = '{}';",
            lost.0
        ),
    );
    let max_used: i64 = count(
        &db,
        "SELECT MAX(CAST(substr(code, 3) AS INTEGER)) FROM invoices WHERE code LIKE 'HD%'",
    );
    let before = integrity::check(db.conn(), &owner, true).unwrap();
    assert!(!before.ok);
    let seq_before = count(&db, "SELECT MAX(seq) FROM change_log");

    let rep = integrity::repair(&mut db, &owner).unwrap();
    assert_eq!(rep.stock_rows, 2, "{rep:?}");
    assert_eq!(rep.cost_rows, 1, "{rep:?}");
    assert_eq!(rep.customers, 1);
    assert_eq!(rep.suppliers, 1);
    assert!(rep.search_rebuilt);
    assert_eq!(rep.sequences, vec![("HD".to_string(), 1, max_used + 1)]);

    let after = integrity::check(db.conn(), &owner, false).unwrap();
    assert!(after.ok, "{after:#?}");
    // Sửa đi qua Db::write: change_log có dòng cho từng bảng → bản sao / client nhận được.
    for table in [
        "stock_lots",
        "product_cost",
        "customers",
        "suppliers",
        "audit_log",
    ] {
        assert!(
            count(
                &db,
                &format!(
                    "SELECT COUNT(*) FROM change_log WHERE seq > {seq_before} \
                     AND table_name = '{table}'"
                )
            ) >= 1,
            "{table}"
        );
    }
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'integrity.repair'"
        ),
        1
    );
    let events = db.take_events();
    assert!(!events.is_empty());

    // Lần hai: không còn gì để sửa, không ghi gì.
    let seq_mid = count(&db, "SELECT MAX(seq) FROM change_log");
    let rep = integrity::repair(&mut db, &owner).unwrap();
    assert_eq!(rep.stock_rows, 0);
    assert_eq!(rep.cost_rows, 0);
    assert_eq!(rep.customers, 0);
    assert_eq!(rep.suppliers, 0);
    assert!(!rep.search_rebuilt);
    assert!(rep.sequences.is_empty());
    assert_eq!(count(&db, "SELECT MAX(seq) FROM change_log"), seq_mid);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'integrity.repair'"
        ),
        1
    );
}

#[test]
fn rebuild_doc_sequences_raise_only_with_gap() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let item = water(&mut db, &owner);
    for _ in 0..5 {
        sell(&mut db, &owner, &item);
    }
    let next = |db: &Db| {
        count(
            db,
            "SELECT next_value FROM doc_sequences WHERE prefix = 'HD'",
        )
    };
    assert_eq!(next(&db), 6);
    let changed = rebuild_doc_sequences(db.conn(), 100).unwrap();
    assert!(changed.contains(&("HD".to_string(), 6, 106)), "{changed:?}");
    assert_eq!(next(&db), 106);
    // Mã kế tiếp sau khi nhảy = max + 101.
    assert_eq!(sell(&mut db, &owner, &item), "HD000106");
    // Đang lớn hơn thì giữ nguyên.
    exec(
        &db,
        "UPDATE doc_sequences SET next_value = 500 WHERE prefix = 'HD';",
    );
    let changed = rebuild_doc_sequences(db.conn(), 100).unwrap();
    assert!(!changed.iter().any(|(p, _, _)| p == "HD"), "{changed:?}");
    assert_eq!(next(&db), 500);
    // gap 0: chỉ đưa về max + 1 khi đang tụt.
    exec(
        &db,
        "UPDATE doc_sequences SET next_value = 2 WHERE prefix = 'HD';",
    );
    let changed = rebuild_doc_sequences(db.conn(), 0).unwrap();
    assert_eq!(changed, vec![("HD".to_string(), 2, 107)]);
}

#[test]
fn integrity_requires_system_backup() {
    let (mut db, ids) = seeded_db();
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let denied = |e: CoreError| {
        assert!(
            matches!(&e, CoreError::PermissionDenied { permission } if permission == "system.backup"),
            "{e:?}"
        )
    };
    denied(integrity::check(db.conn(), &cashier, true).unwrap_err());
    denied(integrity::repair(&mut db, &cashier).unwrap_err());
    // Có system.backup (không cần system.settings) là đủ.
    let a = backup_only(&db, &ids);
    assert!(integrity::check(db.conn(), &a, true).unwrap().ok);
    integrity::repair(&mut db, &a).unwrap();
}

#[test]
fn check_runs_on_read_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pos.db");
    let (mut db, ids) = seeded_db_at(&path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let item = water(&mut db, &owner);
    sell(&mut db, &owner, &item);
    let read = ReadDb::open(&path).unwrap();
    let r = integrity::check(read.conn(), &owner, false).unwrap();
    assert!(r.ok, "{r:#?}");
    // Lệch qua kết nối ghi thấy ngay ở kết nối đọc.
    exec(&db, "UPDATE customers SET debt_balance = 1 WHERE 0;");
    exec(
        &db,
        "UPDATE product_cost SET value = value + 1 WHERE id = (SELECT MIN(id) FROM product_cost);",
    );
    let r = integrity::check(read.conn(), &owner, true).unwrap();
    assert_eq!(r.stock.len(), 1);
}
