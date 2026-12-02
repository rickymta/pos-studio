//! M7 Task 6: bản sao theo `change_log` (lô tới đầu, ảnh chụp, áp lô idempotent) và nâng bản
//! sao thành máy chính.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use pos_core::auth::Actor;
use pos_core::auth::users::{UserPatch, update_user};
use pos_core::cash::{CashSource, PayMethod};
use pos_core::catalog::images::{self, ImageSize, image_path};
use pos_core::catalog::products::{self, Product, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::ids::new_id;
use pos_core::import::{demo_sales, load_sample};
use pos_core::inventory::ledger::LotRef;
use pos_core::purchasing::orders::{self, NewPurchase, NewPurchaseLine};
use pos_core::replica::{
    self, Batch, ClientPos, Plan, PromoteInput, ReplicaDb, plan_with_limit, write_snapshot,
};
use pos_core::sales::customer_debt::{self, CustomerPayment};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine};
use pos_core::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use pos_core::stocktake::{self, NewStocktake, StocktakeScan};
use pos_core::testing::{
    SEED_PASSWORD, SeedIds, actor_for, add_device, add_paired_device, seeded_db, seeded_db_at,
    synced_tables, table_digest,
};
use rusqlite::{Connection, OpenFlags};

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn png() -> Vec<u8> {
    let img = RgbImage::from_fn(40, 30, |x, y| Rgb([(x * 6) as u8, (y * 8) as u8, 120]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// Máy chính `<tmp>/main/pos.db` (+ `images`), máy dự phòng `<tmp>/standby` (+ `images`).
struct Env {
    _tmp: tempfile::TempDir,
    main_path: PathBuf,
    main_images: PathBuf,
    standby: PathBuf,
    standby_images: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("main");
    let standby = tmp.path().join("standby");
    std::fs::create_dir_all(main.join("images")).unwrap();
    std::fs::create_dir_all(standby.join("images")).unwrap();
    Env {
        main_path: main.join("pos.db"),
        main_images: main.join("images"),
        standby_images: standby.join("images"),
        standby,
        _tmp: tmp,
    }
}

fn ro(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn head(conn: &Connection) -> i64 {
    count(conn, "SELECT COALESCE(MAX(seq), 0) FROM change_log")
}

fn generation(conn: &Connection) -> String {
    conn.query_row("SELECT generation FROM db_identity", [], |r| r.get(0))
        .unwrap()
}

/// Chụp máy chính và cài vào thư mục máy dự phòng.
fn snapshot_install(e: &Env) -> ReplicaDb {
    let inc = e.standby.join("pos.db.incoming");
    let info = write_snapshot(&e.main_path, &inc).unwrap();
    ReplicaDb::install_snapshot(&e.standby, &inc, &info.sha256, "http://main.test").unwrap()
}

/// Chép file ảnh còn thiếu từ máy chính (thay cho `images_req` qua mạng).
fn fetch_images(e: &Env, rep: &ReplicaDb, ids: &[String]) {
    for id in rep.missing_images(&e.standby_images, ids) {
        for size in [ImageSize::Full, ImageSize::Thumb] {
            std::fs::copy(
                image_path(&e.main_images, &id, size),
                image_path(&e.standby_images, &id, size),
            )
            .unwrap();
        }
    }
}

/// Một vòng đồng bộ như `Replicator`: kế hoạch theo vị trí của bản sao rồi chụp / áp.
fn sync(e: &Env, rep: Option<ReplicaDb>) -> (ReplicaDb, &'static str) {
    let pos = rep.as_ref().map(|r| r.position().unwrap());
    let plan = replica::plan(&ro(&e.main_path), pos.as_ref()).unwrap();
    match plan {
        Plan::Snapshot { .. } => {
            if let Some(r) = rep {
                r.close().unwrap();
            }
            (snapshot_install(e), "snapshot")
        }
        Plan::UpToDate { .. } => (rep.unwrap(), "up_to_date"),
        Plan::Batch(b) => {
            let mut r = rep.unwrap();
            r.apply(&b).unwrap();
            fetch_images(e, &r, &b.image_ids);
            (r, "batch")
        }
    }
}

/// Bảng so: mọi bảng đồng bộ + `change_log`.
fn assert_same(main: &Connection, rep: &Connection) {
    let mut tables = synced_tables(main);
    assert!(tables.len() >= 33, "{tables:?}");
    assert_eq!(tables, synced_tables(rep));
    tables.push("change_log".into());
    for t in tables {
        assert_eq!(table_digest(main, &t), table_digest(rep, &t), "bảng {t}");
    }
}

fn demo_main(e: &Env, days: u32) -> (Db, SeedIds, Actor) {
    let (mut db, ids) = seeded_db_at(&e.main_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let today = chrono::Local::now().date_naive();
    let r = load_sample(&mut db, &owner, today).unwrap();
    assert!(r.ok, "{:?}", r.errors);
    if days > 0 {
        demo_sales(&mut db, &owner, today, days).unwrap();
    }
    (db, ids, owner)
}

fn input_of(
    p: &Product,
    price_delta: i64,
    barcodes: impl Fn(usize) -> Vec<String>,
) -> ProductInput {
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
            .enumerate()
            .map(|(i, u)| ProductUnitInput {
                id: Some(u.id.clone()),
                name: u.name.clone(),
                factor_milli: u.factor_milli,
                sale_price: u.sale_price + price_delta,
                last_purchase_price: None,
                for_purchase: u.for_purchase,
                for_sale: u.for_sale,
                is_default_purchase: u.is_default_purchase,
                is_default_sale: u.is_default_sale,
                barcodes: barcodes(i),
            })
            .collect(),
    }
}

fn simple_product(db: &mut Db, owner: &Actor, name: &str, barcode: &str) -> Product {
    products::create(
        db,
        owner,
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
            units: vec![ProductUnitInput {
                id: None,
                name: "cái".into(),
                factor_milli: 1000,
                sale_price: 12_000,
                last_purchase_price: Some(8_000),
                for_purchase: true,
                for_sale: true,
                is_default_purchase: true,
                is_default_sale: true,
                barcodes: vec![barcode.into()],
            }],
        },
    )
    .unwrap()
}

/// Hàng bán được (không lô, không cân, đơn vị cơ bản) còn nhiều tồn: `(product_id, unit_id)`.
fn sellable(db: &Db, n: usize) -> Vec<(String, String)> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT p.id, u.id FROM products p \
             JOIN product_units u ON u.product_id = p.id AND u.deleted_at IS NULL \
                  AND u.for_sale = 1 AND u.factor_milli = 1000 \
             JOIN stock_lots s ON s.product_id = p.id AND s.lot_id IS NULL \
                  AND s.deleted_at IS NULL \
             WHERE p.deleted_at IS NULL AND p.track_lot = 0 AND p.is_weighed = 0 \
                   AND p.active = 1 AND s.qty_milli >= 50000 \
             ORDER BY p.id LIMIT ?1",
        )
        .unwrap();
    let rows: Vec<(String, String)> = stmt
        .query_map([n as i64], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), n, "dữ liệu mẫu phải có đủ hàng bán được");
    rows
}

fn checkout(
    db: &mut Db,
    owner: &Actor,
    item: &(String, String),
    customer: Option<&str>,
    paid_cash: i64,
) -> invoices::Invoice {
    invoices::checkout(
        db,
        owner,
        Checkout {
            id: new_id(),
            customer_id: customer.map(str::to_string),
            lines: vec![CheckoutLine {
                product_id: item.0.clone(),
                unit_id: item.1.clone(),
                qty_milli: 2_000,
                unit_price: None,
                discount: None,
                scale_code: None,
            }],
            discount: None,
            paid_cash,
            paid_transfer: 0,
            note: String::new(),
            expected_total: None,
        },
    )
    .unwrap()
    .invoice
}

// ===== Kế hoạch =====

#[test]
fn plan_snapshot_when_no_position_generation_schema_or_backlog() {
    let e = env();
    let (mut db, _ids) = seeded_db_at(&e.main_path);
    let conn = ro(&e.main_path);
    let reason = |p: Plan| match p {
        Plan::Snapshot { reason } => reason,
        other => panic!("mong đợi Snapshot, nhận {other:?}"),
    };
    assert_eq!(reason(replica::plan(&conn, None).unwrap()), "no_position");
    let pos = ClientPos {
        generation: generation(&conn),
        schema_version: pos_core::db::supported_schema_version(),
        last_seq: head(&conn),
    };
    assert_eq!(
        replica::plan(&conn, Some(&pos)).unwrap(),
        Plan::UpToDate {
            head_seq: pos.last_seq
        }
    );
    let other_gen = ClientPos {
        generation: "khac".into(),
        ..pos.clone()
    };
    assert_eq!(
        reason(replica::plan(&conn, Some(&other_gen)).unwrap()),
        "generation"
    );
    let other_schema = ClientPos {
        schema_version: pos.schema_version - 1,
        ..pos.clone()
    };
    assert_eq!(
        reason(replica::plan(&conn, Some(&other_schema)).unwrap()),
        "schema_version"
    );
    let ahead = ClientPos {
        last_seq: pos.last_seq + 1,
        ..pos.clone()
    };
    assert_eq!(reason(replica::plan(&conn, Some(&ahead)).unwrap()), "ahead");

    add_device(&mut db, "Quầy 1");
    add_device(&mut db, "Quầy 2");
    let backlog = head(&conn) - pos.last_seq;
    assert!(backlog >= 2);
    assert_eq!(
        reason(plan_with_limit(&conn, Some(&pos), backlog - 1).unwrap()),
        "backlog"
    );
    match plan_with_limit(&conn, Some(&pos), backlog).unwrap() {
        Plan::Batch(b) => {
            assert_eq!(b.from_seq, pos.last_seq);
            assert_eq!(b.last_seq, head(&conn));
        }
        other => panic!("mong đợi Batch, nhận {other:?}"),
    }
}

#[test]
fn batch_reads_to_head_in_one_snapshot() {
    let e = env();
    let (mut db, ids) = seeded_db_at(&e.main_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let conn = ro(&e.main_path);
    let pos = ClientPos {
        generation: generation(&conn),
        schema_version: pos_core::db::supported_schema_version(),
        last_seq: head(&conn),
    };
    let p = simple_product(&mut db, &owner, "Bánh quy", "BQ0001");
    let p = products::update(
        &mut db,
        &owner,
        &p.id,
        input_of(&p, 1_000, |_| vec!["BQ0001".into()]),
    )
    .unwrap();
    let p = products::update(
        &mut db,
        &owner,
        &p.id,
        input_of(&p, 500, |_| vec!["BQ0001".into()]),
    )
    .unwrap();
    assert_eq!(p.units[0].sale_price, 13_500);
    let img = images::add_image(
        &mut db,
        &owner,
        &e.main_images,
        &p.id,
        images::prepare(&png()).unwrap(),
    )
    .unwrap();

    let b: Batch = match replica::plan(&conn, Some(&pos)).unwrap() {
        Plan::Batch(b) => b,
        other => panic!("mong đợi Batch, nhận {other:?}"),
    };
    assert_eq!(b.generation, pos.generation);
    assert_eq!(b.from_seq, pos.last_seq);
    assert_eq!(b.last_seq, head(&conn));
    // `change_log` nguyên văn, liên tục tới đầu.
    let expected: Vec<(i64, String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT seq, table_name, row_id, row_version FROM change_log WHERE seq > ?1 \
                 ORDER BY seq",
            )
            .unwrap();
        stmt.query_map([pos.last_seq], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    let got: Vec<(i64, String, String, String)> = b
        .change_log
        .iter()
        .map(|c| {
            (
                c.seq,
                c.table_name.clone(),
                c.row_id.clone(),
                c.row_version.clone(),
            )
        })
        .collect();
    assert_eq!(got, expected);
    // Dòng là trạng thái hiện tại (giá sau lần sửa thứ hai), mỗi dòng một lần.
    let units = b
        .tables
        .iter()
        .find(|t| t.table == "product_units")
        .unwrap();
    assert_eq!(units.rows.len(), 1);
    let price_col = units.cols.iter().position(|c| c == "sale_price").unwrap();
    assert_eq!(units.rows[0][price_col], replica::SqlValue::Int(13_500));
    assert_eq!(b.image_ids, vec![img.id.clone()]);
    // Lô đi qua JSON được (giao thức WS).
    let json = serde_json::to_string(&b).unwrap();
    let back: Batch = serde_json::from_str(&json).unwrap();
    assert_eq!(back, b);
}

// ===== Bản sao giống máy chính =====

#[test]
fn replica_matches_main_after_random_ops() {
    let e = env();
    let (mut db, ids, owner) = demo_main(&e, 3);
    let (rep, how) = sync(&e, None);
    assert_eq!(how, "snapshot");
    assert_same(db.conn(), rep.conn());
    let mut rep = Some(rep);

    let items = sellable(&db, 4);
    let customer: String = db
        .conn()
        .query_row(
            "SELECT id FROM customers WHERE deleted_at IS NULL ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let supplier: String = db
        .conn()
        .query_row(
            "SELECT id FROM suppliers WHERE deleted_at IS NULL ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();

    type Op = Box<dyn Fn(&mut Db, &mut Vec<invoices::Invoice>)>;
    let mut ops: Vec<Op> = Vec::new();
    for i in 0..20 {
        let item = items[i % items.len()].clone();
        let customer = customer.clone();
        let owner = owner.clone();
        ops.push(Box::new(move |db, sold| {
            let inv = if i == 5 {
                // Ghi nợ khách (thu nợ ở dưới).
                checkout(db, &owner, &item, Some(&customer), 0)
            } else {
                checkout(db, &owner, &item, None, 1_000_000)
            };
            sold.push(inv);
        }));
    }
    {
        let owner = owner.clone();
        ops.push(Box::new(move |db, sold| {
            invoices::cancel(db, &owner, &sold[1].id, "khách đổi ý").unwrap();
        }));
    }
    {
        let owner = owner.clone();
        ops.push(Box::new(move |db, sold| {
            let inv = &sold[2];
            returns::create(
                db,
                &owner,
                NewSaleReturn {
                    id: new_id(),
                    invoice_id: inv.id.clone(),
                    lines: vec![NewSaleReturnLine {
                        invoice_line_id: inv.lines[0].id.clone(),
                        qty_milli: 1_000,
                    }],
                    refund_method: SaleRefundMethod::Cash,
                    note: String::new(),
                },
            )
            .unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let item = items[0].clone();
        ops.push(Box::new(move |db, _| {
            let po = orders::create_draft(
                db,
                &owner,
                NewPurchase {
                    supplier_id: Some(supplier.clone()),
                    note: String::new(),
                },
            )
            .unwrap();
            orders::add_line(
                db,
                &owner,
                &po.id,
                NewPurchaseLine {
                    product_id: item.0.clone(),
                    unit_id: None,
                    qty_milli: 12_000,
                    unit_price: None,
                    discount: 0,
                    lot_no: None,
                    expiry_date: None,
                    request_id: None,
                    merge: false,
                },
            )
            .unwrap();
            orders::complete(db, &owner, &po.id).unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let item = items[1].clone();
        ops.push(Box::new(move |db, _| {
            let st = stocktake::create(db, &owner, NewStocktake::default()).unwrap();
            stocktake::scan(
                db,
                &owner,
                &st.id,
                StocktakeScan {
                    barcode: None,
                    product_id: Some(item.0.clone()),
                    unit_id: None,
                    lot: LotRef::None,
                    qty_milli: 7_000,
                    request_id: None,
                },
            )
            .unwrap();
            stocktake::balance(db, &owner, &st.id).unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let cashier = ids.cashier_user_id.clone();
        ops.push(Box::new(move |db, _| {
            update_user(
                db,
                &owner,
                &cashier,
                UserPatch {
                    display_name: Some("Thu ngân ca sáng".into()),
                    role_id: None,
                    active: None,
                },
            )
            .unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let item = items[2].clone();
        let dir = e.main_images.clone();
        ops.push(Box::new(move |db, _| {
            images::add_image(db, &owner, &dir, &item.0, images::prepare(&png()).unwrap()).unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let item = items[3].clone();
        ops.push(Box::new(move |db, _| {
            let p = products::get(db, &owner, &item.0).unwrap();
            let keep = p.units.clone();
            products::update(
                db,
                &owner,
                &p.id,
                input_of(&p, 2_000, |i| keep[i].barcodes.clone()),
            )
            .unwrap();
        }));
    }
    {
        let owner = owner.clone();
        let customer = customer.clone();
        ops.push(Box::new(move |db, _| {
            customer_debt::collect(
                db,
                &owner,
                &customer,
                CustomerPayment {
                    id: None,
                    amount: 1_000,
                    method: PayMethod::Cash,
                    source: CashSource::Shift,
                    note: String::new(),
                },
            )
            .unwrap();
        }));
    }

    let mut sold = Vec::new();
    let mut batches = 0;
    for (i, op) in ops.iter().enumerate() {
        op(&mut db, &mut sold);
        if i % 3 == 2 {
            let (r, how) = sync(&e, rep.take());
            assert_eq!(how, "batch");
            batches += 1;
            rep = Some(r);
        }
    }
    let (r, _) = sync(&e, rep.take());
    let (r, how) = sync(&e, Some(r));
    assert_eq!(how, "up_to_date");
    assert!(batches >= 9);
    assert_same(db.conn(), r.conn());
    assert_eq!(r.state().unwrap().last_seq, head(db.conn()));
    // Ảnh mới có trên đĩa máy dự phòng.
    let img_id: String = db
        .conn()
        .query_row(
            "SELECT id FROM product_images WHERE product_id = ?1",
            [&items[2].0],
            |r| r.get(0),
        )
        .unwrap();
    assert!(image_path(&e.standby_images, &img_id, ImageSize::Full).is_file());
    assert!(
        r.missing_images(&e.standby_images, std::slice::from_ref(&img_id))
            .is_empty()
    );
}

#[test]
fn apply_is_idempotent_and_checks_continuity() {
    let e = env();
    let (mut db, ids, owner) = demo_main(&e, 1);
    let mut rep = snapshot_install(&e);
    let items = sellable(&db, 1);
    checkout(&mut db, &owner, &items[0], None, 1_000_000);
    add_device(&mut db, "Quầy 2");
    let pos = rep.position().unwrap();
    let b = match replica::plan(&ro(&e.main_path), Some(&pos)).unwrap() {
        Plan::Batch(b) => b,
        other => panic!("{other:?}"),
    };
    rep.apply(&b).unwrap();
    assert_same(db.conn(), rep.conn());
    let before: Vec<String> = ["invoices", "stock_lots", "change_log"]
        .iter()
        .map(|t| table_digest(rep.conn(), t))
        .collect();
    rep.apply(&b).unwrap();
    let after: Vec<String> = ["invoices", "stock_lots", "change_log"]
        .iter()
        .map(|t| table_digest(rep.conn(), t))
        .collect();
    assert_eq!(before, after);
    assert_eq!(rep.state().unwrap().last_seq, b.last_seq);

    // Lô hở (bắt đầu sau vị trí) → chụp lại.
    let owner2 = actor_for(&db, &ids.owner_user_id);
    checkout(&mut db, &owner2, &items[0], None, 1_000_000);
    let mut gap = match replica::plan(&ro(&e.main_path), Some(&rep.position().unwrap())).unwrap() {
        Plan::Batch(b) => b,
        other => panic!("{other:?}"),
    };
    gap.from_seq += 1;
    gap.change_log.remove(0);
    let err = rep.apply(&gap).unwrap_err();
    assert_eq!(field_of(&err), Some("seq"), "{err:?}");
    // Khác thế hệ → chụp lại.
    let mut other = b.clone();
    other.generation = "khac".into();
    other.from_seq = rep.state().unwrap().last_seq;
    assert_eq!(field_of(&rep.apply(&other).unwrap_err()), Some("seq"));
    // Lô lùi (đầu < vị trí) → chụp lại.
    let mut stale = b.clone();
    stale.last_seq -= 1;
    assert_eq!(field_of(&rep.apply(&stale).unwrap_err()), Some("seq"));
    // Bảng lạ → field table, không đổi gì.
    let mut strange = b.clone();
    strange.tables[0].table = "sqlite_master".into();
    assert_eq!(field_of(&rep.apply(&strange).unwrap_err()), Some("table"));
    assert_eq!(rep.state().unwrap().last_seq, b.last_seq);
}

#[test]
fn unique_swap_applies() {
    let e = env();
    let (mut db, ids) = seeded_db_at(&e.main_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let a = simple_product(&mut db, &owner, "Hàng A", "MAAAA1");
    let b = simple_product(&mut db, &owner, "Hàng B", "MBBBB2");
    let mut rep = snapshot_install(&e);
    // Đổi chéo qua mã tạm: A → tạm, B → mã của A, A → mã cũ của B (một lô).
    let a = products::update(
        &mut db,
        &owner,
        &a.id,
        input_of(&a, 0, |_| vec!["MTEMP9".into()]),
    )
    .unwrap();
    products::update(
        &mut db,
        &owner,
        &b.id,
        input_of(&b, 0, |_| vec!["MAAAA1".into()]),
    )
    .unwrap();
    products::update(
        &mut db,
        &owner,
        &a.id,
        input_of(&a, 0, |_| vec!["MBBBB2".into()]),
    )
    .unwrap();
    let batch = match replica::plan(&ro(&e.main_path), Some(&rep.position().unwrap())).unwrap() {
        Plan::Batch(b) => b,
        other => panic!("{other:?}"),
    };
    rep.apply(&batch).unwrap();
    assert_same(db.conn(), rep.conn());
    let owner_of = |code: &str| -> String {
        rep.conn()
            .query_row(
                "SELECT product_id FROM product_barcodes WHERE barcode = ?1 \
                 AND deleted_at IS NULL",
                [code],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(owner_of("MAAAA1"), b.id);
    assert_eq!(owner_of("MBBBB2"), a.id);
    // Nâng: chỉ mục UNIQUE tạo lại được trên dữ liệu đã đổi chéo.
    let path = rep.path().to_path_buf();
    rep.close().unwrap();
    let (sid, _) = {
        // Thiết bị dự phòng phải có trong bản sao: ghép nối trên máy chính rồi đồng bộ.
        let (sid, tok) = add_paired_device(&mut db, "Quầy dự phòng");
        let (r, how) = sync(&e, ReplicaDb::open(&e.standby).unwrap());
        assert_eq!(how, "batch");
        r.close().unwrap();
        (sid, tok)
    };
    let report = replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    assert!(report.integrity.ok, "{:#?}", report.integrity);
}

#[test]
fn replica_has_no_change_log_triggers_and_unique_indexes_saved() {
    let e = env();
    let (db, _ids) = seeded_db_at(&e.main_path);
    let rep = snapshot_install(&e);
    let main_uniques: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index' \
                 AND sql LIKE 'CREATE UNIQUE INDEX%' ORDER BY name",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(main_uniques.len() >= 20, "{main_uniques:?}");
    let c = rep.conn();
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE '%_cl_%'"
        ),
        0
    );
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' \
             AND sql LIKE 'CREATE UNIQUE INDEX%'"
        ),
        0
    );
    let saved: String = c
        .query_row("SELECT unique_indexes_json FROM replica_state", [], |r| {
            r.get(0)
        })
        .unwrap();
    let saved: Vec<serde_json::Value> = serde_json::from_str(&saved).unwrap();
    let names: Vec<String> = saved
        .iter()
        .map(|v| v["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, main_uniques);
    assert!(saved.iter().all(|v| {
        v["sql"]
            .as_str()
            .unwrap()
            .starts_with("CREATE UNIQUE INDEX")
    }));
    assert_eq!(count(c, "PRAGMA foreign_keys"), 0);
    let mode: String = c
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    let st = rep.state().unwrap();
    assert_eq!(st.generation, generation(db.conn()));
    assert_eq!(st.last_seq, head(db.conn()));
    assert_eq!(st.store_id, db.store_id());
    assert_eq!(st.source_url.as_deref(), Some("http://main.test"));
    assert_eq!(st.schema_version, pos_core::db::supported_schema_version());
}

#[test]
fn install_snapshot_rejects_bad_sha_and_keeps_old() {
    let e = env();
    let (mut db, _ids) = seeded_db_at(&e.main_path);
    let rep = snapshot_install(&e);
    let old = rep.state().unwrap();
    rep.close().unwrap();
    add_device(&mut db, "Quầy mới");

    let inc = e.standby.join("pos.db.incoming");
    write_snapshot(&e.main_path, &inc).unwrap();
    let err = ReplicaDb::install_snapshot(&e.standby, &inc, &"0".repeat(64), "http://x")
        .err()
        .unwrap();
    assert_eq!(field_of(&err), Some("snapshot"), "{err:?}");
    assert!(!inc.exists(), "file tạm phải bị xoá");
    let rep = ReplicaDb::open(&e.standby).unwrap().unwrap();
    assert_eq!(rep.state().unwrap(), old);
    rep.close().unwrap();

    // Phiên bản CSDL khác ứng dụng → field schema_version, bản cũ còn nguyên.
    let info = write_snapshot(&e.main_path, &inc).unwrap();
    assert_eq!(info.seq, head(db.conn()));
    {
        let c = Connection::open(&inc).unwrap();
        c.pragma_update(None, "user_version", 7).unwrap();
    }
    let (sha, _) = {
        use sha2::{Digest, Sha256};
        let bytes = std::fs::read(&inc).unwrap();
        let h = Sha256::digest(&bytes);
        (
            h.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            bytes.len(),
        )
    };
    let err = ReplicaDb::install_snapshot(&e.standby, &inc, &sha, "http://x")
        .err()
        .unwrap();
    assert_eq!(field_of(&err), Some("schema_version"), "{err:?}");
    let rep = ReplicaDb::open(&e.standby).unwrap().unwrap();
    assert_eq!(rep.state().unwrap(), old);
    rep.close().unwrap();

    // Ảnh chụp đúng thì thay được.
    let info = write_snapshot(&e.main_path, &inc).unwrap();
    let rep = ReplicaDb::install_snapshot(&e.standby, &inc, &info.sha256, "http://x").unwrap();
    assert_eq!(rep.state().unwrap().last_seq, info.seq);
    assert!(info.seq > old.last_seq);
}

// ===== Nâng =====

/// Máy chính có dữ liệu mẫu + bán 2 ngày, quầy dự phòng đã ghép nối, `settings.standby`, một
/// phiên; bản sao đồng bộ tới đầu. Trả `(db máy chính, ids, id máy dự phòng, đường dẫn bản sao)`.
fn promoted_setup(e: &Env) -> (Db, SeedIds, String, PathBuf) {
    let (mut db, ids, owner) = demo_main(e, 2);
    let (sid, _tok) = add_paired_device(&mut db, "Quầy dự phòng");
    let main_id = actor_for(&db, &ids.owner_user_id).device_id;
    db.write(&owner, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'standby', ?6)",
            rusqlite::params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                serde_json::json!({ "device_id": sid, "since": s.now }).to_string()
            ],
        )?;
        Ok(())
    })
    .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions(id, user_id, device_id, token_hash, created_at, expires_at) \
             VALUES ('s1', ?1, ?2, 'h', '2026-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
            [&ids.owner_user_id, &main_id],
        )
        .unwrap();
    let (rep, _) = sync(e, None);
    let items = sellable(&db, 1);
    checkout(&mut db, &owner, &items[0], None, 1_000_000);
    let (rep, how) = sync(e, Some(rep));
    assert_eq!(how, "batch");
    assert_same(db.conn(), rep.conn());
    let path = rep.path().to_path_buf();
    rep.close().unwrap();
    (db, ids, sid, path)
}

#[test]
fn promote_rebuilds_everything() {
    let e = env();
    let (db, ids, sid, path) = promoted_setup(&e);
    let main_id = actor_for(&db, &ids.owner_user_id).device_id;
    let main_gen = generation(db.conn());
    let max_hd: i64 = db
        .conn()
        .query_row(
            "SELECT MAX(CAST(substr(code, 3) AS INTEGER)) FROM invoices WHERE code LIKE 'HD%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let main_uniques = count(
        db.conn(),
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND sql LIKE 'CREATE UNIQUE INDEX%'",
    );
    let synced = synced_tables(db.conn()).len() as i64;
    drop(db);

    let report = replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    assert!(report.integrity.ok, "{:#?}", report.integrity);
    assert_eq!(report.repaired, None);
    assert_eq!(report.epoch, 2);
    assert_ne!(report.generation, main_gen);
    assert_eq!(report.revoked_devices, vec![main_id.clone()]);
    assert!(
        report
            .sequences
            .iter()
            .any(|(p, _, n)| p == "HD" && *n == max_hd + 101)
    );

    let p = Db::open(&path).unwrap();
    let c = p.conn();
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' \
             AND sql LIKE 'CREATE UNIQUE INDEX%'"
        ),
        main_uniques
    );
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE '%\\_cl\\_ins' ESCAPE '\\'"
        ),
        synced
    );
    assert_eq!(
        count(c, "SELECT COUNT(*) FROM product_search"),
        count(c, "SELECT COUNT(*) FROM products WHERE deleted_at IS NULL")
    );
    assert_eq!(
        count(
            c,
            "SELECT next_value FROM doc_sequences WHERE prefix = 'HD'"
        ),
        max_hd + 101
    );
    assert_eq!(count(c, "SELECT COUNT(*) FROM sessions"), 0);
    assert_eq!(count(c, "SELECT COUNT(*) FROM replica_state"), 0);
    let kind_of = |id: &str| -> (String, Option<String>) {
        c.query_row(
            "SELECT kind, revoked_at FROM devices WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(kind_of(&sid), ("main".to_string(), None));
    let (k, revoked) = kind_of(&main_id);
    assert_eq!(k, "counter");
    assert!(revoked.is_some());
    let epoch = pos_core::store::main_epoch(c);
    assert_eq!(epoch.epoch, 2);
    assert_eq!(epoch.device_id.as_deref(), Some(sid.as_str()));
    assert_eq!(generation(c), report.generation);
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'standby.promote'"
        ),
        1
    );
    assert_eq!(
        count(
            c,
            "SELECT COUNT(*) FROM settings WHERE key = 'standby' AND deleted_at IS NULL"
        ),
        0
    );
    assert_eq!(count(c, "PRAGMA foreign_keys"), 1);
}

#[test]
fn promote_repairs_balance_mismatch() {
    let e = env();
    let (db, ids, sid, path) = promoted_setup(&e);
    drop(db);
    {
        let c = Connection::open(&path).unwrap();
        c.execute(
            "UPDATE stock_lots SET qty_milli = qty_milli + 5000 \
             WHERE id = (SELECT id FROM stock_lots WHERE deleted_at IS NULL ORDER BY id LIMIT 1)",
            [],
        )
        .unwrap();
    }
    let report = replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    let repaired = report.repaired.expect("phải dựng lại số dư");
    assert!(repaired.stock_rows >= 1, "{repaired:?}");
    assert!(report.integrity.ok, "{:#?}", report.integrity);
    let p = Db::open(&path).unwrap();
    assert_eq!(
        count(
            p.conn(),
            "SELECT COUNT(*) FROM audit_log WHERE action = 'integrity.repair'"
        ),
        1
    );
}

#[test]
fn change_log_seq_continues_after_promote() {
    let e = env();
    let (db, ids, sid, path) = promoted_setup(&e);
    let copied = head(db.conn());
    drop(db);
    replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    let mut p = Db::open(&path).unwrap();
    let after_promote = head(p.conn());
    assert!(
        after_promote > copied,
        "nâng ghi change_log sau mọi seq đã sao"
    );
    let first: i64 = p
        .conn()
        .query_row(
            "SELECT MIN(seq) FROM change_log WHERE seq > ?1",
            [copied],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(first, copied + 1);
    add_device(&mut p, "Quầy sau nâng");
    let new_seq: i64 = p
        .conn()
        .query_row(
            "SELECT MAX(seq) FROM change_log WHERE table_name = 'devices'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(new_seq > after_promote);
}

#[test]
fn promote_rejects_unknown_device_and_inconsistent_replica() {
    let e = env();
    let (db, ids, sid, path) = promoted_setup(&e);
    drop(db);
    let err = replica::promote(
        &path,
        PromoteInput {
            this_device_id: "khong-co",
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("device_id"), "{err:?}");
    // Bản sao không đổi: vẫn mở được như bản sao, nâng với thiết bị đúng vẫn được.
    let rep = ReplicaDb::open(&e.standby).unwrap().unwrap();
    assert_eq!(
        count(
            rep.conn(),
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE '%_cl_%'"
        ),
        0
    );
    rep.close().unwrap();
    replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap();
    // Đã nâng: không còn là bản sao.
    let again = replica::promote(
        &path,
        PromoteInput {
            this_device_id: &sid,
            by_user: &ids.owner_user_id,
            seq_gap: 100,
        },
    );
    assert_eq!(field_of(&again.unwrap_err()), Some("replica"));
    assert_eq!(
        field_of(&ReplicaDb::open(&e.standby).err().unwrap()),
        Some("replica")
    );

    // Bản sao vi phạm UNIQUE (hai mã vạch trùng) → field replica, bản sao không đổi.
    let e2 = env();
    let (db2, ids2, sid2, path2) = promoted_setup(&e2);
    drop(db2);
    {
        let c = Connection::open(&path2).unwrap();
        c.execute(
            "UPDATE users SET username = 'chu' WHERE username = 'thu_ngan'",
            [],
        )
        .unwrap();
    }
    let err = replica::promote(
        &path2,
        PromoteInput {
            this_device_id: &sid2,
            by_user: &ids2.owner_user_id,
            seq_gap: 100,
        },
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("replica"), "{err:?}");
    let rep = ReplicaDb::open(&e2.standby).unwrap().unwrap();
    assert_eq!(
        count(
            rep.conn(),
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'users_username_uq'"
        ),
        0
    );
}

#[test]
fn verify_owner_cases() {
    let (db, ids) = seeded_db();
    let c = db.conn();
    assert_eq!(
        replica::verify_owner(c, "chu", SEED_PASSWORD).unwrap(),
        ids.owner_user_id
    );
    assert_eq!(
        replica::verify_owner(c, "CHU", SEED_PASSWORD).unwrap(),
        ids.owner_user_id
    );
    assert!(matches!(
        replica::verify_owner(c, "chu", "sai-mat-khau"),
        Err(CoreError::InvalidCredentials)
    ));
    assert!(matches!(
        replica::verify_owner(c, "khong_co", SEED_PASSWORD),
        Err(CoreError::InvalidCredentials)
    ));
    assert!(matches!(
        replica::verify_owner(c, "thu_ngan", SEED_PASSWORD),
        Err(CoreError::PermissionDenied { .. })
    ));
    c.execute("UPDATE users SET active = 0 WHERE username = 'chu'", [])
        .unwrap();
    assert!(matches!(
        replica::verify_owner(c, "chu", SEED_PASSWORD),
        Err(CoreError::InvalidCredentials)
    ));
}

// ===== Hiệu năng (release, bỏ qua mặc định) =====

#[test]
#[ignore]
fn safety_perf_one_year() {
    use pos_core::backup::{BackupKind, BackupSource, create_backup};
    use pos_core::import::{PerfSales, commit_bytes, perf_sales, perf_xlsx};
    use pos_core::testing::open_shift_for_test;
    use std::time::Instant;

    let e = env();
    let (mut db, ids) = seeded_db_at(&e.main_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let t = Instant::now();
    let r = commit_bytes(&mut db, &owner, &perf_xlsx(20_000)).unwrap();
    assert!(r.ok, "{:?}", &r.errors[..r.errors.len().min(5)]);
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
    println!("dựng dữ liệu 1 năm: {:?}", t.elapsed());
    println!(
        "kích thước pos.db: {} MB",
        std::fs::metadata(&e.main_path).unwrap().len() / 1_048_576
    );

    let t = Instant::now();
    let info = create_backup(
        BackupSource::File(&e.main_path),
        &e.main_images,
        &e._tmp.path().join("backups"),
        BackupKind::Manual,
        false,
        "perf",
    )
    .unwrap();
    println!(
        "sao lưu (chụp + gói): {:?}, {} MB",
        t.elapsed(),
        info.size_bytes / 1_048_576
    );

    let t = Instant::now();
    let inc = e.standby.join("pos.db.incoming");
    let snap = write_snapshot(&e.main_path, &inc).unwrap();
    println!("ảnh chụp bản sao: {:?}", t.elapsed());
    let t = Instant::now();
    let mut rep = ReplicaDb::install_snapshot(&e.standby, &inc, &snap.sha256, "perf").unwrap();
    println!("cài ảnh chụp: {:?}", t.elapsed());

    open_shift_for_test(&mut db, &owner, 0);
    let items = sellable(&db, 20);
    let sell_until = |db: &mut Db, rows: i64| {
        let start = head(db.conn());
        let mut i = 0;
        while head(db.conn()) - start < rows {
            checkout(db, &owner, &items[i % items.len()], None, 10_000_000);
            i += 1;
        }
    };
    for (label, rows) in [("1 phút bán", 60), ("5.000 dòng", 5_000)] {
        sell_until(&mut db, rows);
        let conn = ro(&e.main_path);
        let t = Instant::now();
        let b = match replica::plan(&conn, Some(&rep.position().unwrap())).unwrap() {
            Plan::Batch(b) => b,
            other => panic!("{other:?}"),
        };
        let planned = t.elapsed();
        let t = Instant::now();
        rep.apply(&b).unwrap();
        println!(
            "lô {label} ({} dòng change_log): đọc {planned:?}, áp {:?}",
            b.change_log.len(),
            t.elapsed()
        );
    }
}
