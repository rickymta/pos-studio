use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};
use chrono::NaiveDate;
use pos_core::auth::{Actor, Permission};
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::Db;
use pos_core::error::CoreError;
use pos_core::import::{self, ImportReport};
use pos_core::testing::{actor_for, seeded_db};
use rust_xlsxwriter::Workbook;

// ===== Dựng file xlsx trong test =====

#[derive(Clone)]
enum X {
    T(&'static str),
    N(f64),
    E,
}
use X::{E, N, T};

const H_DANHMUC: [&str; 3] = ["Ngành hàng", "Danh mục cha", "Danh mục"];
const H_NCC: [&str; 7] = [
    "Mã NCC",
    "Tên NCC",
    "Điện thoại",
    "Địa chỉ",
    "Mã số thuế",
    "Ghi chú",
    "Nợ đầu kỳ",
];
const H_HANGHOA: [&str; 15] = [
    "Mã hàng",
    "Tên hàng",
    "Ngành hàng",
    "Danh mục",
    "Thương hiệu",
    "Đơn vị cơ bản",
    "Mã vạch",
    "Giá bán",
    "Giá nhập",
    "Theo lô (C/K)",
    "Hàng cân (C/K)",
    "Mã PLU",
    "Tồn tối thiểu",
    "Mô tả",
    "Đang kinh doanh (C/K)",
];
const H_DONVI: [&str; 10] = [
    "Mã hàng",
    "Đơn vị",
    "Quy đổi (số đơn vị cơ bản)",
    "Giá bán",
    "Giá nhập",
    "Dùng để bán (C/K)",
    "Dùng để nhập (C/K)",
    "Mặc định bán (C/K)",
    "Mặc định nhập (C/K)",
    "Mã vạch",
];
const H_KH: [&str; 6] = [
    "Mã KH",
    "Tên KH",
    "Điện thoại",
    "Địa chỉ",
    "Ghi chú",
    "Nợ đầu kỳ",
];
const H_TON: [&str; 5] = [
    "Mã hàng",
    "Số lô",
    "Hạn dùng",
    "Số lượng (đơn vị cơ bản)",
    "Giá vốn / đơn vị cơ bản",
];

fn hdr(h: &[&'static str]) -> Vec<X> {
    h.iter().map(|s| T(s)).collect()
}

fn build(sheets: Vec<(&str, Vec<Vec<X>>)>) -> Vec<u8> {
    let mut wb = Workbook::new();
    for (name, rows) in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(name).unwrap();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                match cell {
                    T(s) => {
                        ws.write_string(r as u32, c as u16, *s).unwrap();
                    }
                    N(n) => {
                        ws.write_number(r as u32, c as u16, *n).unwrap();
                    }
                    E => {}
                }
            }
        }
    }
    wb.save_to_buffer().unwrap()
}

fn serial(y: i32, m: u32, d: u32) -> f64 {
    let base = NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
    (NaiveDate::from_ymd_opt(y, m, d).unwrap() - base).num_days() as f64
}

/// Hàng đủ dữ liệu: 2 ngành, 3 danh mục, 2 NCC, 3 hàng, tồn đầu kỳ và nợ đầu kỳ.
fn full_sheets(with_opening: bool) -> Vec<(&'static str, Vec<Vec<X>>)> {
    let mut danh_muc = vec![hdr(&H_DANHMUC)];
    danh_muc.push(vec![T("Thực phẩm"), E, T("Đồ uống")]);
    danh_muc.push(vec![T("Thực phẩm"), T("Đồ uống"), T("Nước ngọt")]);
    danh_muc.push(vec![T("Gia dụng"), E, T("Giấy")]);

    let mut ncc = vec![hdr(&H_NCC)];
    ncc.push(vec![
        T("NCC01"),
        T("Công ty A"),
        T("0901000001"),
        T("1 Lê Lợi"),
        T("0312345678"),
        E,
        if with_opening { N(500_000.0) } else { E },
    ]);
    ncc.push(vec![T("NCC02"), T("Công ty B")]);

    let mut hang = vec![hdr(&H_HANGHOA)];
    hang.push(vec![
        T("SP1"),
        T("Coca 330ml"),
        T("Thực phẩm"),
        T("Nước ngọt"),
        T("Coca"),
        T("chai"),
        T("8934588000011"),
        N(10_000.0),
        N(7_000.0),
        T("C"),
    ]);
    hang.push(vec![
        T("SP2"),
        T("Gạo ST25"),
        T("Thực phẩm"),
        T("Đồ uống"),
        E,
        T("kg"),
        E,
        N(30_000.0),
        N(20_000.0),
        T("K"),
        T("C"),
        T("1234"),
    ]);
    hang.push(vec![
        T("SP3"),
        T("Giấy vệ sinh"),
        T("Gia dụng"),
        T("Giấy"),
        E,
        T("cuộn"),
        T("8930000000017"),
        N(5_000.0),
        N(3_000.0),
    ]);

    let mut don_vi = vec![hdr(&H_DONVI)];
    don_vi.push(vec![
        T("SP3"),
        T("lốc"),
        N(6.0),
        N(28_000.0),
        N(17_000.0),
        T("C"),
        T("C"),
        E,
        E,
        T("8930000000024;8930000000031"),
    ]);
    don_vi.push(vec![
        T("SP3"),
        T("thùng"),
        N(48.0),
        N(220_000.0),
        N(130_000.0),
        T("C"),
        T("C"),
        E,
        T("C"),
    ]);

    let mut out = vec![
        ("DanhMuc", danh_muc),
        ("NhaCungCap", ncc),
        ("HangHoa", hang),
        ("DonVi", don_vi),
    ];
    if with_opening {
        let mut ton = vec![hdr(&H_TON)];
        ton.push(vec![
            T("SP1"),
            T("L1"),
            T("31/01/2027"),
            N(24.0),
            N(7_000.0),
        ]);
        ton.push(vec![
            T("SP1"),
            T("L2"),
            N(serial(2027, 3, 15)),
            N(12.0),
            N(7_500.0),
        ]);
        ton.push(vec![T("SP2"), E, E, N(12.5), N(20_000.0)]);
        ton.push(vec![T("SP3"), E, E, N(100.0), N(2_500.0)]);
        out.push(("TonDauKy", ton));
    }
    out
}

fn count(db: &Db, sql: &str) -> i64 {
    db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn snapshot(db: &Db) -> (i64, i64, i64, i64, i64) {
    (
        count(db, "SELECT COUNT(*) FROM change_log"),
        count(db, "SELECT COUNT(*) FROM products"),
        count(db, "SELECT COUNT(*) FROM stock_ledger"),
        count(db, "SELECT COUNT(*) FROM supplier_debt_ledger"),
        count(db, "SELECT COUNT(*) FROM industries"),
    )
}

fn issues(r: &ImportReport) -> String {
    r.errors
        .iter()
        .map(|e| format!("{}!{}:{:?} {}", e.sheet, e.row, e.column, e.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn read_sheet(bytes: &[u8], name: &str) -> Vec<Vec<String>> {
    let mut wb: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(bytes.to_vec())).unwrap();
    let range = wb.worksheet_range(name).unwrap();
    range
        .rows()
        .map(|r| {
            r.iter()
                .map(|c| match c {
                    Data::Empty => String::new(),
                    Data::String(s) => s.clone(),
                    Data::Float(f) => f.to_string(),
                    Data::Int(i) => i.to_string(),
                    other => format!("{other:?}"),
                })
                .collect()
        })
        .collect()
}

// ===== Test =====

#[test]
fn template_has_exact_sheets_and_headers() {
    let bytes = import::template_xlsx();
    let wb: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(bytes.clone())).unwrap();
    assert_eq!(
        wb.sheet_names(),
        vec![
            "DanhMuc",
            "NhaCungCap",
            "KhachHang",
            "HangHoa",
            "DonVi",
            "TonDauKy",
            "HuongDan"
        ]
    );
    let expect: [(&str, Vec<&str>); 6] = [
        ("DanhMuc", H_DANHMUC.to_vec()),
        ("NhaCungCap", H_NCC.to_vec()),
        ("KhachHang", H_KH.to_vec()),
        ("HangHoa", H_HANGHOA.to_vec()),
        ("DonVi", H_DONVI.to_vec()),
        ("TonDauKy", H_TON.to_vec()),
    ];
    for (name, headers) in expect {
        let rows = read_sheet(&bytes, name);
        assert_eq!(rows.len(), 1, "{name} chỉ có dòng tiêu đề");
        assert_eq!(rows[0], headers, "{name}");
    }
    // Sheet hướng dẫn có giải thích cho từng cột.
    let guide = read_sheet(&bytes, "HuongDan");
    assert!(guide.len() > 30, "HuongDan có {} dòng", guide.len());
}

#[test]
fn import_full_catalog_with_opening_stock_and_debt() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let file = build(full_sheets(true));

    let pre = import::preview_bytes(&db, &owner, &file).unwrap();
    assert!(pre.ok, "{}", issues(&pre));
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM products"),
        0,
        "preview không ghi"
    );

    let r = import::commit_bytes(&mut db, &owner, &file).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.industries_created, 2);
    assert_eq!(r.counts.categories_created, 3);
    assert_eq!(r.counts.suppliers_created, 2);
    assert_eq!(r.counts.suppliers_updated, 0);
    assert_eq!(r.counts.products_created, 3);
    assert_eq!(r.counts.products_updated, 0);
    assert_eq!(r.counts.opening_stock_rows, 4);
    assert_eq!(r.counts.opening_debt_rows, 1);
    assert_eq!(pre.counts.products_created, 3);

    // Danh mục: "Nước ngọt" nằm dưới "Đồ uống".
    let parent: Option<String> = db
        .conn()
        .query_row(
            "SELECT p.name FROM categories c JOIN categories p ON p.id = c.parent_id \
             WHERE c.name = 'Nước ngọt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(parent.as_deref(), Some("Đồ uống"));

    // Nợ NCC.
    let debt: i64 = db
        .conn()
        .query_row(
            "SELECT debt_balance FROM suppliers WHERE code = 'NCC01'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(debt, 500_000);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM supplier_debt_ledger WHERE kind = 'opening' AND delta = 500000"
        ),
        1
    );

    // Tồn và giá vốn: SP1 = 24 x 7000 + 12 x 7500 = 258000 cho 36 chai.
    let cost = |sku: &str| -> (i64, i64) {
        db.conn()
            .query_row(
                "SELECT c.qty_milli, c.value FROM product_cost c JOIN products p \
                 ON p.id = c.product_id WHERE p.sku = ?1",
                [sku],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(cost("SP1"), (36_000, 258_000));
    assert_eq!(cost("SP2"), (12_500, 250_000));
    assert_eq!(cost("SP3"), (100_000, 250_000));
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM stock_lots l JOIN lots x ON x.id = l.lot_id \
             WHERE x.expiry_date IN ('2027-01-31', '2027-03-15')"
        ),
        2
    );
    assert!(
        pos_core::inventory::ledger::verify_balances(&db, &owner)
            .unwrap()
            .is_empty()
    );

    // Hàng SP3: đơn vị quy đổi, mã vạch, đơn vị nhập mặc định là thùng.
    let sp3 = pos_core::catalog::search::search_products(&db, &owner, Default::default()).unwrap();
    let id3 = sp3
        .items
        .iter()
        .find(|p| p.sku == "SP3")
        .unwrap()
        .id
        .clone();
    let p3 = products::get(&db, &owner, &id3).unwrap();
    assert_eq!(p3.units.len(), 3);
    let thung = p3.units.iter().find(|u| u.name == "thùng").unwrap();
    assert_eq!(thung.factor_milli, 48_000);
    assert!(thung.is_default_purchase);
    let loc = p3.units.iter().find(|u| u.name == "lốc").unwrap();
    assert_eq!(loc.barcodes.len(), 2);
    let sp2_id = sp3
        .items
        .iter()
        .find(|p| p.sku == "SP2")
        .unwrap()
        .id
        .clone();
    let p2 = products::get(&db, &owner, &sp2_id).unwrap();
    assert!(p2.is_weighed);
    assert_eq!(p2.scale_plu.as_deref(), Some("1234"));
}

#[test]
fn second_import_same_file_is_idempotent_or_reports() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let file = build(full_sheets(true));
    assert!(import::commit_bytes(&mut db, &owner, &file).unwrap().ok);

    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &owner, &file).unwrap();
    assert!(!r.ok);
    assert_eq!(snapshot(&db), before, "lần 2 lỗi nên không ghi gì");
    assert_eq!(r.counts.products_updated, 3);
    assert_eq!(r.counts.products_created, 0);
    let on = |sheet: &str| r.errors.iter().filter(|e| e.sheet == sheet).count();
    assert_eq!(on("TonDauKy"), 4, "{}", issues(&r));
    assert_eq!(on("NhaCungCap"), 1, "{}", issues(&r));
    assert!(r.errors.iter().all(|e| e.row >= 2));

    // Bỏ tồn / nợ đầu kỳ thì chạy lại được: chỉ cập nhật.
    let again = import::commit_bytes(&mut db, &owner, &build(full_sheets(false))).unwrap();
    assert!(again.ok, "{}", issues(&again));
    assert_eq!(again.counts.products_created, 0);
    assert_eq!(again.counts.products_updated, 3);
    assert_eq!(again.counts.suppliers_updated, 2);
    assert_eq!(again.counts.suppliers_created, 0);
    assert_eq!(again.counts.industries_created, 0);
    assert_eq!(again.counts.categories_created, 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM products"), 3);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM product_units"), 5);
}

#[test]
fn dirty_file_is_read_or_reported_precisely() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);

    let hang = vec![
        // Tiêu đề lộn xộn: khoảng trắng và hoa thường.
        vec![
            T("  mã HÀNG "),
            T("TÊN hàng"),
            T("đơn vị  cơ bản"),
            T("Giá bán"),
            T("Theo lô (c/k)"),
        ],
        vec![T("A1"), T("Bánh"), T("gói"), T("12.000"), T("Có")],
        vec![],
        vec![T("A2"), T("Kẹo"), T("gói"), N(5000.0), T("x")],
    ];
    let ton = vec![
        vec![
            T("mã hàng"),
            T("số lô"),
            T("hạn dùng"),
            T("Số lượng (đơn vị cơ bản)"),
            T("Giá vốn / đơn vị cơ bản"),
        ],
        vec![T("A1"), T("L1"), T("31/01/2027"), T("24.000"), T("7.000")],
        vec![],
        vec![T("A2"), E, N(serial(2027, 2, 28)), T("1.234,5"), N(100.0)],
    ];
    let junk = vec![vec![T("ghi chú linh tinh")], vec![T("khác")]];
    let file = build(vec![
        ("Ghi chu", junk.clone()),
        ("HangHoa", hang.clone()),
        ("TonDauKy", ton),
    ]);
    let r = import::commit_bytes(&mut db, &owner, &file).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.products_created, 2);
    assert_eq!(r.counts.opening_stock_rows, 2);
    let q: i64 = db
        .conn()
        .query_row(
            "SELECT c.qty_milli FROM product_cost c JOIN products p ON p.id = c.product_id \
             WHERE p.sku = 'A1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        q, 24_000_000,
        "\"24.000\" theo kiểu Việt Nam là hai mươi bốn nghìn"
    );
    let price: i64 = db
        .conn()
        .query_row(
            "SELECT u.sale_price FROM product_units u JOIN products p ON p.id = u.product_id \
             WHERE p.sku = 'A1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(price, 12_000);
    let q2: i64 = db
        .conn()
        .query_row(
            "SELECT c.qty_milli FROM product_cost c JOIN products p ON p.id = c.product_id \
             WHERE p.sku = 'A2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(q2, 1_234_500);

    // Ngày không tồn tại, và số kiểu Anh mơ hồ, báo đúng sheet / dòng / cột.
    let (mut db2, ids2) = seeded_db();
    let owner2 = actor_for(&db2, &ids2.owner_user_id);
    let bad_ton = vec![
        hdr(&H_TON),
        vec![T("A1"), T("L1"), T("31/01/2027"), N(1.0), N(1.0)],
        vec![T("A1"), T("L2"), T("31/02/2027"), N(1.0), N(1.0)],
        vec![T("A1"), T("L3"), T("01/03/2027"), T("1,234.5"), N(1.0)],
    ];
    let file = build(vec![("HangHoa", hang), ("TonDauKy", bad_ton)]);
    let r = import::commit_bytes(&mut db2, &owner2, &file).unwrap();
    assert!(!r.ok);
    let hit = |row: u32, col: &str| {
        r.errors
            .iter()
            .any(|e| e.sheet == "TonDauKy" && e.row == row && e.column.as_deref() == Some(col))
    };
    assert!(hit(3, "Hạn dùng"), "{}", issues(&r));
    assert!(hit(4, "Số lượng (đơn vị cơ bản)"), "{}", issues(&r));
    assert_eq!(count(&db2, "SELECT COUNT(*) FROM products"), 0);
}

#[test]
fn errors_roll_back_everything() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut sheets = full_sheets(true);
    // Dòng cuối của HangHoa thiếu đơn vị cơ bản.
    sheets[2].1.push(vec![T("SP9"), T("Hàng lỗi"), E, E, E, E]);
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &owner, &build(sheets)).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors.iter().any(|e| e.sheet == "HangHoa"
            && e.row == 5
            && e.column.as_deref() == Some("Đơn vị cơ bản")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM categories"), 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM suppliers"), 0);
}

#[test]
fn import_permissions() {
    let (mut db, ids) = seeded_db();
    let keeper = actor_for(&db, &ids.warehouse_user_id);
    let owner = actor_for(&db, &ids.owner_user_id);
    let file = build(full_sheets(true));
    for r in [
        import::preview_bytes(&db, &keeper, &file).map(|_| ()),
        import::commit_bytes(&mut db, &keeper, &file).map(|_| ()),
    ] {
        match r {
            Err(CoreError::PermissionDenied { permission }) => {
                assert_eq!(permission, "product.import")
            }
            other => panic!("cần PERMISSION_DENIED, nhận {other:?}"),
        }
    }

    // Có product.import nhưng thiếu stocktake.balance / partner.debt.
    let mut limited: Actor = owner.clone();
    limited.permissions.remove(&Permission::StocktakeBalance);
    limited.permissions.remove(&Permission::PartnerDebt);
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &limited, &file).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors.iter().any(|e| e.sheet == "TonDauKy"),
        "{}",
        issues(&r)
    );
    assert!(
        r.errors.iter().any(|e| e.sheet == "NhaCungCap"),
        "{}",
        issues(&r)
    );
    assert!(
        r.errors
            .iter()
            .any(|e| e.message.contains("stocktake.balance")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);

    // File không có tồn / nợ đầu kỳ thì vai trò hạn chế vẫn nhập được.
    let r = import::commit_bytes(&mut db, &limited, &build(full_sheets(false))).unwrap();
    assert!(r.ok, "{}", issues(&r));

    // Thiếu product.view_cost: cột Giá nhập có giá trị khác giá hiện tại bị từ chối ở đúng dòng.
    let mut no_cost = owner.clone();
    no_cost.permissions.remove(&Permission::ProductViewCost);
    let mut sheets = full_sheets(false);
    sheets[2].1[1][8] = N(9_999.0); // SP1 đổi giá nhập
    let r = import::commit_bytes(&mut db, &no_cost, &build(sheets)).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors
            .iter()
            .any(|e| e.sheet == "HangHoa" && e.row == 2 && e.message.contains("product.view_cost")),
        "{}",
        issues(&r)
    );
}

#[test]
fn non_xlsx_rejected() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    for e in [
        import::preview_bytes(&db, &owner, b"hello").unwrap_err(),
        import::commit_bytes(&mut db, &owner, b"hello").unwrap_err(),
    ] {
        assert_eq!(field_of(&e), Some("file"), "{e:?}");
    }
}

fn unit(
    name: &str,
    factor: i64,
    price: i64,
    cost: i64,
    bc: &[&str],
    default: bool,
) -> ProductUnitInput {
    ProductUnitInput {
        id: None,
        name: name.into(),
        factor_milli: factor,
        sale_price: price,
        last_purchase_price: Some(cost),
        for_purchase: true,
        for_sale: true,
        is_default_purchase: default,
        is_default_sale: default,
        barcodes: bc.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn export_then_import_roundtrip() {
    let (mut a, ids_a) = seeded_db();
    let owner_a = actor_for(&a, &ids_a.owner_user_id);
    // Nguồn: nạp bằng chính file mẫu, thêm một hàng không phân loại và một hàng ngừng bán.
    // Hai danh mục cùng tên "Khác" dưới hai cha khác nhau, mỗi nơi một hàng (M2-R13).
    let mut sheets = full_sheets(false);
    sheets[0]
        .1
        .push(vec![T("Thực phẩm"), T("Nước ngọt"), T("Khác")]);
    sheets[0].1.push(vec![T("Thực phẩm"), E, T("Bánh kẹo")]);
    sheets[0]
        .1
        .push(vec![T("Thực phẩm"), T("Bánh kẹo"), T("Khác")]);
    sheets[2].1.push(vec![
        T("SP7"),
        T("Nước chanh"),
        T("Thực phẩm"),
        T("Đồ uống > Nước ngọt > Khác"),
        E,
        T("chai"),
    ]);
    sheets[2].1.push(vec![
        T("SP8"),
        T("Kẹo dẻo"),
        T("Thực phẩm"),
        T("Bánh kẹo  >  Khác"),
        E,
        T("gói"),
    ]);
    let first = import::commit_bytes(&mut a, &owner_a, &build(sheets)).unwrap();
    assert!(first.ok, "{}", issues(&first));
    products::create(
        &mut a,
        &owner_a,
        ProductInput {
            sku: Some("SP9".into()),
            name: "Hàng ngừng bán".into(),
            category_id: None,
            brand: Some("Hiệu X".into()),
            base_unit: "hộp".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 2_500,
            description: Some("mô tả".into()),
            active: false,
            units: vec![
                unit("hộp", 1000, 15_000, 9_000, &["0012345678905"], true),
                unit("thùng", 12_000, 170_000, 100_000, &[], false),
            ],
        },
    )
    .unwrap();

    let bytes = import::export_products_xlsx(&a, &owner_a).unwrap();
    // Xuất ra có đúng các sheet mẫu.
    for (name, headers) in [
        ("DanhMuc", H_DANHMUC.to_vec()),
        ("HangHoa", H_HANGHOA.to_vec()),
        ("DonVi", H_DONVI.to_vec()),
    ] {
        assert_eq!(read_sheet(&bytes, name)[0], headers);
    }
    assert_eq!(read_sheet(&bytes, "HangHoa").len(), 7);

    let (mut b, ids_b) = seeded_db();
    let owner_b = actor_for(&b, &ids_b.owner_user_id);
    let pre = import::preview_bytes(&b, &owner_b, &bytes).unwrap();
    assert!(pre.ok, "{}", issues(&pre));
    let r = import::commit_bytes(&mut b, &owner_b, &bytes).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.products_created, 6);

    // (ngành, đường dẫn danh mục) của một hàng, đi ngược từ danh mục lên gốc.
    let category_path = |db: &Db, sku: &str| -> (String, String) {
        let cat: Option<String> = db
            .conn()
            .query_row(
                "SELECT category_id FROM products WHERE sku = ?1",
                [sku],
                |r| r.get(0),
            )
            .unwrap();
        let Some(mut id) = cat else {
            return (String::new(), String::new());
        };
        let mut parts = Vec::new();
        let industry: String;
        loop {
            let (name, parent, ind): (String, Option<String>, String) = db
                .conn()
                .query_row(
                    "SELECT c.name, c.parent_id, i.name FROM categories c \
                     JOIN industries i ON i.id = c.industry_id WHERE c.id = ?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            parts.push(name);
            match parent {
                Some(p) => id = p,
                None => {
                    industry = ind;
                    break;
                }
            }
        }
        parts.reverse();
        (industry, parts.join(" > "))
    };
    let dump = |db: &Db, owner: &Actor| -> Vec<serde_json::Value> {
        let page =
            pos_core::catalog::search::search_products(db, owner, Default::default()).unwrap();
        let mut out: Vec<_> = page
            .items
            .iter()
            .map(|it| {
                let p = products::get(db, owner, &it.id).unwrap();
                let mut units: Vec<_> = p
                    .units
                    .iter()
                    .map(|u| {
                        let mut bc = u.barcodes.clone();
                        bc.sort();
                        serde_json::json!([
                            u.name,
                            u.factor_milli,
                            u.sale_price,
                            u.last_purchase_price,
                            u.for_sale,
                            u.for_purchase,
                            u.is_default_sale,
                            u.is_default_purchase,
                            bc
                        ])
                    })
                    .collect();
                units.sort_by_key(|v| v[1].as_i64());
                serde_json::json!([
                    category_path(db, &p.sku),
                    p.sku,
                    p.name,
                    p.brand,
                    p.base_unit,
                    p.track_lot,
                    p.is_weighed,
                    p.scale_plu,
                    p.min_stock_milli,
                    p.description,
                    p.active,
                    units
                ])
            })
            .collect();
        out.sort_by_key(|v| v[1].as_str().unwrap().to_string());
        out
    };
    assert_eq!(dump(&a, &owner_a), dump(&b, &owner_b));
    assert_eq!(
        category_path(&b, "SP7"),
        (
            "Thực phẩm".to_string(),
            "Đồ uống > Nước ngọt > Khác".to_string()
        )
    );
    assert_eq!(
        category_path(&b, "SP8"),
        ("Thực phẩm".to_string(), "Bánh kẹo > Khác".to_string())
    );
    // Export ghi đường dẫn đầy đủ cho danh mục có cha.
    let hang = read_sheet(&bytes, "HangHoa");
    let cell = |sku: &str| hang.iter().find(|r| r[0] == sku).unwrap()[3].clone();
    assert_eq!(cell("SP7"), "Đồ uống > Nước ngọt > Khác");
    assert_eq!(cell("SP2"), "Đồ uống", "danh mục gốc chỉ ghi tên");
    assert_eq!(
        count(&b, "SELECT COUNT(*) FROM categories"),
        count(&a, "SELECT COUNT(*) FROM categories")
    );

    // Thiếu product.view_cost thì cột Giá nhập để trống.
    let mut no_cost = owner_a.clone();
    no_cost.permissions.remove(&Permission::ProductViewCost);
    let redacted = import::export_products_xlsx(&a, &no_cost).unwrap();
    let rows = read_sheet(&redacted, "HangHoa");
    assert!(rows.iter().skip(1).all(|r| r[8].is_empty()), "{rows:?}");
    let rows = read_sheet(&redacted, "DonVi");
    assert!(rows.iter().skip(1).all(|r| r[4].is_empty()), "{rows:?}");

    // Xuất cần product.view.
    let mut blind = owner_a.clone();
    blind.permissions.remove(&Permission::ProductView);
    assert!(matches!(
        import::export_products_xlsx(&a, &blind),
        Err(CoreError::PermissionDenied { .. })
    ));
}

#[test]
fn ambiguous_or_unknown_category_is_reported_on_the_row() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let danh_muc = vec![
        hdr(&H_DANHMUC),
        vec![T("Thực phẩm"), E, T("Đồ uống")],
        vec![T("Thực phẩm"), E, T("Bánh kẹo")],
        vec![T("Thực phẩm"), T("Đồ uống"), T("Khác")],
        vec![T("Thực phẩm"), T("Bánh kẹo"), T("Khác")],
    ];
    let hang = vec![
        hdr(&H_HANGHOA),
        vec![T("A"), T("Hàng A"), T("Thực phẩm"), T("Khác"), E, T("cái")],
        vec![
            T("B"),
            T("Hàng B"),
            T("Thực phẩm"),
            T("Không có"),
            E,
            T("cái"),
        ],
        vec![
            T("C"),
            T("Hàng C"),
            T("Ngành lạ"),
            T("Đồ uống"),
            E,
            T("cái"),
        ],
        vec![
            T("D"),
            T("Hàng D"),
            T("Thực phẩm"),
            T("Đồ uống"),
            E,
            T("cái"),
        ],
    ];
    let r = import::commit_bytes(
        &mut db,
        &owner,
        &build(vec![("DanhMuc", danh_muc), ("HangHoa", hang)]),
    )
    .unwrap();
    assert!(!r.ok);
    let col = |row: u32| {
        r.errors
            .iter()
            .find(|e| e.sheet == "HangHoa" && e.row == row)
            .and_then(|e| e.column.clone())
    };
    assert_eq!(col(2).as_deref(), Some("Danh mục"), "{}", issues(&r));
    assert_eq!(col(3).as_deref(), Some("Danh mục"));
    assert_eq!(col(4).as_deref(), Some("Ngành hàng"));
    assert_eq!(col(5), None, "dòng hợp lệ không có lỗi");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM categories"), 0);
}

#[test]
fn update_through_import_keeps_price_permission_rules() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    assert!(
        import::commit_bytes(&mut db, &owner, &build(full_sheets(false)))
            .unwrap()
            .ok
    );

    let mut no_price = owner.clone();
    no_price.permissions.remove(&Permission::ProductEditPrice);

    // Giữ nguyên giá: không cần product.edit_price.
    let r = import::commit_bytes(&mut db, &no_price, &build(full_sheets(false))).unwrap();
    assert!(r.ok, "{}", issues(&r));

    // Đổi giá bán SP1: bị chặn ở đúng dòng, và không có gì được ghi.
    let mut sheets = full_sheets(false);
    sheets[2].1[1][7] = N(11_000.0);
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &no_price, &build(sheets.clone())).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors.iter().any(|e| e.sheet == "HangHoa"
            && e.row == 2
            && e.message.contains("product.edit_price")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);

    // Chủ cửa hàng đổi được, đơn vị giữ nguyên id.
    let unit_id = |db: &Db| -> String {
        db.conn()
            .query_row(
                "SELECT u.id FROM product_units u JOIN products p ON p.id = u.product_id \
                 WHERE p.sku = 'SP1' AND u.factor_milli = 1000",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let id_before = unit_id(&db);
    let r = import::commit_bytes(&mut db, &owner, &build(sheets)).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(unit_id(&db), id_before);
    let price: i64 = db
        .conn()
        .query_row(
            "SELECT sale_price FROM product_units WHERE id = ?1",
            [&id_before],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(price, 11_000);
}

#[test]
fn supplier_rows_need_partner_edit() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut no_partner = owner.clone();
    no_partner.permissions.remove(&Permission::PartnerEdit);
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &no_partner, &build(full_sheets(false))).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors
            .iter()
            .any(|e| e.sheet == "NhaCungCap" && e.message.contains("partner.edit")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);

    // Không có dòng NhaCungCap thì không cần partner.edit.
    let mut sheets = full_sheets(false);
    sheets.retain(|(n, _)| *n != "NhaCungCap");
    let r = import::commit_bytes(&mut db, &no_partner, &build(sheets)).unwrap();
    assert!(r.ok, "{}", issues(&r));
}

#[test]
fn category_path_resolution_and_errors() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let danh_muc = vec![
        hdr(&H_DANHMUC),
        vec![T("Thực phẩm"), E, T("Đồ uống")],
        vec![T("Thực phẩm"), E, T("Bánh kẹo")],
        vec![T("Thực phẩm"), T("Đồ uống"), T("Khác")],
        vec![T("Thực phẩm"), T("Bánh kẹo"), T("Khác")],
    ];
    let row = |sku: &'static str, cat: &'static str| {
        vec![T(sku), T("Hàng"), T("Thực phẩm"), T(cat), E, T("cái")]
    };
    let hang = vec![
        hdr(&H_HANGHOA),
        row("A", "Khác"),               // 2: mơ hồ, gợi ý đường dẫn
        row("B", "Đồ uống > Không có"), // 3: thiếu phần "Không có"
        row("C", "Đồ uống >  > Khác"),  // 4: phần trống
        row("D", "Khác > Khác"),        // 5: "Khác" không phải danh mục gốc
        row("E", " bánh KẸO>khác "),    // 6: hợp lệ, không phân biệt hoa thường / khoảng trắng
        row("F", "Đồ uống"),            // 7: hợp lệ
    ];
    let r = import::commit_bytes(
        &mut db,
        &owner,
        &build(vec![("DanhMuc", danh_muc), ("HangHoa", hang)]),
    )
    .unwrap();
    assert!(!r.ok);
    let msg = |row: u32| {
        r.errors
            .iter()
            .find(|e| {
                e.sheet == "HangHoa" && e.row == row && e.column.as_deref() == Some("Danh mục")
            })
            .map(|e| e.message.clone())
    };
    assert!(msg(2).unwrap().contains("Cha > Khác"), "{}", issues(&r));
    assert!(msg(3).unwrap().contains("\"Không có\""), "{}", issues(&r));
    assert!(msg(4).is_some());
    assert!(msg(5).unwrap().contains("\"Khác\""));
    assert!(msg(6).is_none() && msg(7).is_none(), "{}", issues(&r));
    assert_eq!(count(&db, "SELECT COUNT(*) FROM products"), 0);
}

// ===== Dữ liệu mẫu (Task 7) =====

fn sample_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, 10).unwrap()
}

fn ean13_ok(code: &str) -> bool {
    if code.len() != 13 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let d: Vec<u32> = code.bytes().map(|b| u32::from(b - b'0')).collect();
    let sum: u32 = d[..12]
        .iter()
        .enumerate()
        .map(|(i, v)| if i % 2 == 1 { v * 3 } else { *v })
        .sum();
    (10 - sum % 10) % 10 == d[12]
}

#[test]
fn sample_imports_cleanly_and_meets_minimums() {
    use pos_core::inventory::stock::{self, ExpiringQuery, StockQuery};

    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let today = sample_day();
    let r = import::load_sample(&mut db, &owner, today).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert!(r.errors.is_empty());
    assert!(r.counts.products_created >= 200, "{:?}", r.counts);
    assert_eq!(r.counts.suppliers_created, 8);
    assert!(r.counts.opening_debt_rows >= 2);

    let n = |sql: &str| count(&db, sql);
    assert!(n("SELECT COUNT(*) FROM products WHERE deleted_at IS NULL") >= 200);
    assert!(n("SELECT COUNT(*) FROM categories WHERE deleted_at IS NULL") >= 25);
    let industries = n("SELECT COUNT(*) FROM industries WHERE deleted_at IS NULL");
    assert!((5..=8).contains(&industries), "{industries} ngành");
    assert_eq!(
        n("SELECT COUNT(*) FROM suppliers WHERE deleted_at IS NULL"),
        8
    );
    assert!(n("SELECT COUNT(*) FROM suppliers WHERE debt_balance > 0") >= 2);
    // Lốc / thùng.
    assert!(
        n("SELECT COUNT(DISTINCT product_id) FROM product_units \
           WHERE factor_milli > 1000 AND deleted_at IS NULL")
            >= 20
    );
    // Hàng theo lô có tồn, mỗi hàng 1–3 lô.
    let per_product: Vec<i64> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT COUNT(*) FROM stock_lots sl JOIN products p ON p.id = sl.product_id \
                 WHERE p.track_lot = 1 AND sl.qty_milli > 0 GROUP BY sl.product_id",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(
        per_product.len() >= 15,
        "{} hàng theo lô",
        per_product.len()
    );
    assert!(per_product.iter().all(|c| (1..=3).contains(c)));
    // Hàng cân: đơn vị kg, PLU 4–6 chữ số.
    let weighed: Vec<(String, String)> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT base_unit, scale_plu FROM products WHERE is_weighed = 1")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(weighed.len() >= 5);
    assert!(
        weighed
            .iter()
            .all(|(u, plu)| u == "kg" && (4..=6).contains(&plu.len()))
    );

    // Lô đã hết hạn và lô sắp hết hạn (theo ngưỡng cài đặt).
    let lots = stock::expiring_on(
        &db,
        &owner,
        ExpiringQuery {
            include_expired: true,
            within_days: None,
        },
        today,
    )
    .unwrap();
    assert!(lots.iter().any(|l| l.days_left == -5), "có lô -5d");
    assert!(lots.iter().any(|l| l.days_left == 10), "có lô +10d");

    // Dưới tồn tối thiểu.
    let low = stock::list_stock(
        &db,
        &owner,
        StockQuery {
            below_min_only: true,
            limit: 200,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        low.items.len() >= 5,
        "{} hàng dưới tối thiểu",
        low.items.len()
    );

    assert!(
        pos_core::inventory::ledger::verify_balances(&db, &owner)
            .unwrap()
            .is_empty()
    );
    // Không tạo người dùng.
    assert_eq!(n("SELECT COUNT(*) FROM users"), 3);
}

#[test]
fn sample_barcodes_are_valid_ean13_not_scale_prefix() {
    let bytes = import::sample_xlsx(sample_day());
    let mut codes = Vec::new();
    for sheet in ["HangHoa", "DonVi"] {
        let rows = read_sheet(&bytes, sheet);
        let c = rows[0].iter().position(|h| h == "Mã vạch").unwrap();
        for row in &rows[1..] {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            codes.extend(
                cell.split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from),
            );
        }
    }
    assert!(codes.len() >= 200, "{} mã vạch", codes.len());
    for code in &codes {
        assert!(ean13_ok(code), "mã {code} sai số kiểm tra EAN-13");
        assert!(!code.starts_with('2'), "mã {code} trùng tiền tố mã cân");
    }
    let mut unique = codes.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), codes.len(), "mã vạch trùng nhau");
}

#[test]
fn sample_refused_when_catalog_not_empty_or_not_owner() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let keeper = actor_for(&db, &ids.warehouse_user_id);

    let err = import::load_sample(&mut db, &keeper, sample_day()).unwrap_err();
    assert!(
        matches!(&err, CoreError::PermissionDenied { permission } if permission == "system.settings"),
        "{err:?}"
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM products"), 0);

    products::create(
        &mut db,
        &owner,
        ProductInput {
            sku: Some("X1".into()),
            name: "Hàng có sẵn".into(),
            category_id: None,
            brand: None,
            base_unit: "cái".into(),
            track_lot: false,
            is_weighed: false,
            scale_plu: None,
            min_stock_milli: 0,
            description: None,
            active: true,
            units: vec![unit("cái", 1000, 1_000, 500, &[], true)],
        },
    )
    .unwrap();
    let before = snapshot(&db);
    let err = import::load_sample(&mut db, &owner, sample_day()).unwrap_err();
    assert_eq!(field_of(&err), Some("catalog"), "{err:?}");
    assert_eq!(snapshot(&db), before);
}

#[test]
fn relative_dates_resolve_against_today() {
    let bytes = import::sample_xlsx(sample_day());
    let rows = read_sheet(&bytes, "TonDauKy");
    let c = rows[0].iter().position(|h| h == "Hạn dùng").unwrap();
    let dates: Vec<&str> = rows[1..]
        .iter()
        .filter_map(|r| r.get(c))
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    assert!(!dates.is_empty());
    assert!(
        dates.contains(&"20/01/2027"),
        "+10d → 20/01/2027: {dates:?}"
    );
    assert!(dates.contains(&"05/01/2027"), "-5d → 05/01/2027");
    assert!(
        dates.iter().all(|d| !d.contains('d')),
        "không còn ngày tương đối"
    );
}

// ===== Khách hàng =====

fn kh_sheet(rows: Vec<Vec<X>>) -> Vec<(&'static str, Vec<Vec<X>>)> {
    let mut sheet = vec![hdr(&H_KH)];
    sheet.extend(rows);
    vec![("KhachHang", sheet)]
}

fn kh_rows(with_debt: bool) -> Vec<Vec<X>> {
    vec![
        vec![
            T("KH-A"),
            T("Nguyễn Thị Lan"),
            T("0909 214 357"),
            T("18 Nguyễn Trãi"),
            T("Khách quen"),
            if with_debt { N(150_000.0) } else { E },
        ],
        vec![T("KH-B"), T("Trần Văn Hùng"), T("0918 335 712")],
        vec![T("KH-C"), T("Quán cơm Bà Sáu"), E, E, E, N(0.0)],
    ]
}

#[test]
fn import_customers_with_opening_debt() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let r = import::commit_bytes(&mut db, &owner, &build(kh_sheet(kh_rows(true)))).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.customers_created, 3);
    assert_eq!(r.counts.customers_updated, 0);
    assert_eq!(r.counts.opening_customer_debt_rows, 1);
    assert_eq!(r.counts.opening_debt_rows, 0);
    assert_eq!(
        count(
            &db,
            "SELECT debt_balance FROM customers WHERE code = 'KH-A'"
        ),
        150_000
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM customer_debt_ledger WHERE kind = 'opening' \
             AND ref_type = 'import'"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM customers WHERE phone_digits = '0909214357'"
        ),
        1
    );

    // Nhập lại cùng file: khách đã có phát sinh công nợ nên dòng nợ đầu kỳ bị từ chối.
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &owner, &build(kh_sheet(kh_rows(true)))).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors.iter().any(|e| e.sheet == "KhachHang"
            && e.row == 2
            && e.column.as_deref() == Some("Nợ đầu kỳ")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);

    // Bỏ nợ đầu kỳ: cập nhật cả 3 khách theo mã (không phân biệt hoa thường).
    let mut rows = kh_rows(false);
    rows[1][0] = T("kh-b");
    rows[1][1] = T("Trần Văn Hùng (mới)");
    let r = import::commit_bytes(&mut db, &owner, &build(kh_sheet(rows))).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.customers_updated, 3);
    assert_eq!(r.counts.customers_created, 0);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM customers WHERE name = 'Trần Văn Hùng (mới)' AND code = 'KH-B'"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT debt_balance FROM customers WHERE code = 'KH-A'"
        ),
        150_000
    );

    // Trống Mã KH: luôn tạo mới với mã tự sinh; mã lặp trong file bị báo lỗi.
    let r = import::commit_bytes(
        &mut db,
        &owner,
        &build(kh_sheet(vec![
            vec![E, T("Khách lẻ")],
            vec![E, T("Khách lẻ")],
        ])),
    )
    .unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.customers_created, 2);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM customers WHERE code LIKE 'KH0000%'"
        ),
        2
    );
    let r = import::preview_bytes(
        &db,
        &owner,
        &build(kh_sheet(vec![vec![T("X1"), T("A")], vec![T("x1"), T("B")]])),
    )
    .unwrap();
    assert!(!r.ok);
    assert!(
        r.errors
            .iter()
            .any(|e| e.row == 3 && e.message.contains("lặp")),
        "{}",
        issues(&r)
    );
}

#[test]
fn import_customer_debt_requires_partner_debt() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let mut limited: Actor = owner.clone();
    limited.permissions.remove(&Permission::PartnerDebt);
    assert!(limited.permissions.contains(&Permission::ProductImport));
    assert!(limited.permissions.contains(&Permission::PartnerEdit));
    let before = snapshot(&db);
    let r = import::commit_bytes(&mut db, &limited, &build(kh_sheet(kh_rows(true)))).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors.iter().any(|e| e.sheet == "KhachHang"
            && e.column.as_deref() == Some("Nợ đầu kỳ")
            && e.message.contains("partner.debt")),
        "{}",
        issues(&r)
    );
    assert_eq!(snapshot(&db), before);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM customers"), 0);

    // Không có nợ đầu kỳ thì nhập được.
    let r = import::commit_bytes(&mut db, &limited, &build(kh_sheet(kh_rows(false)))).unwrap();
    assert!(r.ok, "{}", issues(&r));

    // Thiếu partner.edit thì cả sheet bị từ chối.
    let mut no_edit = owner.clone();
    no_edit.permissions.remove(&Permission::PartnerEdit);
    let r = import::preview_bytes(&db, &no_edit, &build(kh_sheet(kh_rows(false)))).unwrap();
    assert!(!r.ok);
    assert!(
        r.errors
            .iter()
            .any(|e| e.sheet == "KhachHang" && e.message.contains("partner.edit")),
        "{}",
        issues(&r)
    );
}

#[test]
fn sample_includes_customers() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let r = import::load_sample(&mut db, &owner, sample_day()).unwrap();
    assert!(r.ok, "{}", issues(&r));
    assert_eq!(r.counts.customers_created, 20);
    assert_eq!(r.counts.opening_customer_debt_rows, 4);
    assert_eq!(
        count(
            &db,
            "SELECT SUM(debt_balance) FROM customers WHERE deleted_at IS NULL"
        ),
        1_755_000
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(DISTINCT phone_digits) FROM customers WHERE length(phone_digits) >= 10"
        ),
        20
    );
}
