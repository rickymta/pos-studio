//! M7 Task 1: gói sao lưu `.posbak`, kho ảnh chung, giữ N bản, cài đặt, sao lưu trước migration.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::backup::settings::{self as backup_settings, check_dir_writable};
use pos_core::backup::{
    BackupKind, BackupSettings, BackupSource, Manifest, backup_before_migrate, create_backup,
    extract_db, list_backups, prune, prune_except, read_manifest, restore_images,
};
use pos_core::catalog::images;
use pos_core::catalog::products::{self, ProductInput, ProductUnitInput};
use pos_core::db::{Db, snapshot_to};
use pos_core::error::CoreError;
use pos_core::import::load_sample;
use pos_core::inventory::ledger::{LotRef, Movement, MovementKind};
use pos_core::sales::invoices::{self, Checkout, CheckoutLine};
use pos_core::testing::{
    actor_for, open_shift_for_test, post_for_test, seeded_db, seeded_db_at, synced_tables,
    table_digest,
};
use rusqlite::{Connection, OpenFlags};

const APP: &str = "0.1.0-test";

fn field_of(e: &CoreError) -> Option<&str> {
    match e {
        CoreError::ValidationFailed { field, .. } => Some(field),
        _ => None,
    }
}

fn png() -> Vec<u8> {
    let img = RgbImage::from_fn(64, 48, |x, y| Rgb([(x * 4) as u8, (y * 5) as u8, 90]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// Thư mục dữ liệu giả lập: `<tmp>/data/pos.db`, `<tmp>/data/images`, `<tmp>/backups`.
struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    db_path: PathBuf,
    images: PathBuf,
    backups: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    Env {
        db_path: data.join("pos.db"),
        images: data.join("images"),
        backups: root.join("backups"),
        root,
        _tmp: tmp,
    }
}

/// CSDL trên file đã setup + dữ liệu mẫu + một ảnh hàng; trả `(db, id ảnh)`.
fn sample_db_with_image(e: &Env) -> (Db, String) {
    let (mut db, ids) = seeded_db_at(&e.db_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let r = load_sample(&mut db, &owner, chrono::Local::now().date_naive()).unwrap();
    assert!(r.ok, "{:?}", r.errors);
    let pid: String = db
        .conn()
        .query_row(
            "SELECT id FROM products WHERE deleted_at IS NULL ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let prepared = images::prepare(&png()).unwrap();
    let img = images::add_image(&mut db, &owner, &e.images, &pid, prepared).unwrap();
    (db, img.id)
}

fn open_ro(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn quick_check(conn: &Connection) -> String {
    conn.query_row("PRAGMA quick_check", [], |r| r.get(0))
        .unwrap()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Mọi bảng so sánh: bảng đồng bộ + `change_log` + `doc_sequences`.
fn compared_tables(conn: &Connection) -> Vec<String> {
    let mut t = synced_tables(conn);
    t.push("change_log".into());
    t.push("doc_sequences".into());
    t
}

// ===== Ảnh chụp nhất quán trong lúc ghi =====

fn water(db: &mut Db, owner: &pos_core::auth::Actor) -> (String, String) {
    let p = products::create(
        db,
        owner,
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
            qty_delta_milli: 1_000_000_000,
            kind: MovementKind::Opening,
            ref_type: "test",
            ref_id: "opening",
            ref_line_id: None,
            amount: Some(5_000_000_000),
        },
    );
    (p.id, p.units[0].id.clone())
}

#[test]
fn snapshot_is_consistent_while_writing() {
    let e = env();
    let (mut db, ids) = seeded_db_at(&e.db_path);
    let owner = actor_for(&db, &ids.owner_user_id);
    let (pid, uid) = water(&mut db, &owner);
    open_shift_for_test(&mut db, &owner, 0);

    let stop = Arc::new(AtomicBool::new(false));
    let sold = Arc::new(AtomicUsize::new(0));
    let writer = {
        let (stop, sold, path, user) = (
            stop.clone(),
            sold.clone(),
            e.db_path.clone(),
            ids.owner_user_id.clone(),
        );
        std::thread::spawn(move || {
            let mut db = Db::open(&path).unwrap();
            let actor = actor_for(&db, &user);
            while !stop.load(Ordering::Relaxed) {
                invoices::checkout(
                    &mut db,
                    &actor,
                    Checkout {
                        id: pos_core::ids::new_id(),
                        customer_id: None,
                        lines: vec![CheckoutLine {
                            product_id: pid.clone(),
                            unit_id: uid.clone(),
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
                .unwrap();
                sold.fetch_add(1, Ordering::Relaxed);
            }
        })
    };

    // Chờ luồng ghi chạy rồi mới chụp.
    while sold.load(Ordering::Relaxed) < 3 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut invoices_seen = Vec::new();
    for i in 0..5 {
        let dest = e.root.join(format!("snap-{i}.db"));
        let src = Connection::open(&e.db_path).unwrap();
        snapshot_to(&src, &dest).unwrap();
        drop(src);
        let snap = open_ro(&dest);
        assert_eq!(quick_check(&snap), "ok");
        let mode: String = snap
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "delete", "bản chụp không ở chế độ WAL");
        // Số dư khớp sổ (không có lần ghi "nửa vời").
        assert_eq!(
            count(
                &snap,
                "SELECT COUNT(*) FROM product_cost pc WHERE pc.qty_milli <> \
                 (SELECT COALESCE(SUM(qty_delta_milli), 0) FROM stock_ledger l \
                  WHERE l.product_id = pc.product_id AND l.deleted_at IS NULL) \
                 OR pc.value <> (SELECT COALESCE(SUM(value_delta), 0) FROM stock_ledger l \
                  WHERE l.product_id = pc.product_id AND l.deleted_at IS NULL)"
            ),
            0
        );
        assert_eq!(
            count(
                &snap,
                "SELECT COUNT(*) FROM stock_lots s WHERE s.qty_milli <> \
                 (SELECT COALESCE(SUM(qty_delta_milli), 0) FROM stock_ledger l \
                  WHERE l.product_id = s.product_id AND l.deleted_at IS NULL \
                  AND COALESCE(l.lot_id, '') = COALESCE(s.lot_id, ''))"
            ),
            0
        );
        // Mỗi hoá đơn có đủ dòng sổ kho và phiếu thu.
        let inv = count(&snap, "SELECT COUNT(*) FROM invoices");
        assert_eq!(
            count(
                &snap,
                "SELECT COUNT(DISTINCT ref_id) FROM stock_ledger WHERE kind = 'sale'"
            ),
            inv
        );
        // `change_log` liền mạch: số dòng = seq lớn nhất.
        assert_eq!(
            count(&snap, "SELECT COUNT(*) FROM change_log"),
            count(&snap, "SELECT COALESCE(MAX(seq), 0) FROM change_log")
        );
        invoices_seen.push(inv);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert!(
        invoices_seen.windows(2).all(|w| w[0] <= w[1]),
        "{invoices_seen:?}"
    );
    assert!(
        invoices_seen.last() > invoices_seen.first(),
        "luồng ghi phải chạy trong lúc chụp: {invoices_seen:?}"
    );
    drop(db);
}

// ===== Tạo / đọc gói =====

#[test]
fn create_backup_roundtrip() {
    let e = env();
    let (db, image_id) = sample_db_with_image(&e);
    let store_id = db.store_id().unwrap();
    let info = create_backup(
        BackupSource::File(&e.db_path),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        false,
        APP,
    )
    .unwrap();
    assert!(info.path.is_file());

    let list = list_backups(&e.backups).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].file_name, info.file_name);
    assert_eq!(
        list[0].size_bytes,
        std::fs::metadata(&info.path).unwrap().len()
    );
    let m = list[0].manifest.clone().unwrap();
    assert_eq!(m, read_manifest(&info.path).unwrap());
    assert_eq!(m.format, 1);
    assert_eq!(m.app_version, APP);
    assert_eq!(m.store_id.as_deref(), Some(store_id.as_str()));
    assert_eq!(m.store_name.as_deref(), Some("Tạp hoá Test"));
    assert_eq!(m.schema_version, 8);
    assert_eq!(m.kind, BackupKind::Manual);
    assert_eq!(m.main_epoch, 1);
    assert_eq!(m.generation, pos_core::db::generation(db.conn()).unwrap());
    assert!(!m.images_included);
    let mut expected_images = vec![format!("{image_id}.jpg"), format!("{image_id}_thumb.jpg")];
    expected_images.sort();
    let mut got = m.images.clone();
    got.sort();
    assert_eq!(got, expected_images);
    // Ảnh nằm ở kho ảnh chung, không có file tạm sót lại.
    for name in &expected_images {
        assert!(e.backups.join("images").join(name).is_file(), "{name}");
    }
    let leftovers: Vec<_> = std::fs::read_dir(&e.backups)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let out = e.root.join("extracted.db");
    let em = extract_db(&info.path, &out).unwrap();
    assert_eq!(em, m);
    let restored = open_ro(&out);
    assert_eq!(quick_check(&restored), "ok");
    let tables = compared_tables(db.conn());
    assert!(tables.len() >= 35);
    for t in &tables {
        assert_eq!(
            table_digest(&restored, t),
            table_digest(db.conn(), t),
            "bảng {t} khác bản gốc"
        );
    }
}

#[test]
fn backup_with_images_included_is_self_contained() {
    let e = env();
    let (_db, image_id) = sample_db_with_image(&e);
    let info = create_backup(
        BackupSource::File(&e.db_path),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        true,
        APP,
    )
    .unwrap();
    let m = info.manifest.clone().unwrap();
    assert!(m.images_included);
    assert_eq!(m.images.len(), 2);
    // Ảnh nằm trong gói, không trong kho ảnh chung.
    assert!(!e.backups.join("images").exists());
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&info.path).unwrap()).unwrap();
    let names: Vec<String> = zip.file_names().map(|n| n.unwrap().to_string()).collect();
    assert!(
        names.contains(&format!("images/{image_id}.jpg")),
        "{names:?}"
    );
    assert!(names.contains(&format!("images/{image_id}_thumb.jpg")));
    let mut original = Vec::new();
    zip.by_name(&format!("images/{image_id}.jpg"))
        .unwrap()
        .read_to_end(&mut original)
        .unwrap();
    assert_eq!(
        original,
        std::fs::read(e.images.join(format!("{image_id}.jpg"))).unwrap()
    );

    // Chép riêng gói sang thư mục khác (USB) → vẫn lấy đủ ảnh.
    let usb = e.root.join("usb");
    std::fs::create_dir_all(&usb).unwrap();
    let copied = usb.join(&info.file_name);
    std::fs::copy(&info.path, &copied).unwrap();
    let target = e.root.join("new-images");
    let r = restore_images(&copied, &target).unwrap();
    assert_eq!(r.copied, 2);
    assert!(r.missing.is_empty());
    assert_eq!(
        std::fs::read(target.join(format!("{image_id}_thumb.jpg"))).unwrap(),
        std::fs::read(e.images.join(format!("{image_id}_thumb.jpg"))).unwrap()
    );
    // Lần hai: ảnh đã có, không chép lại.
    let r = restore_images(&copied, &target).unwrap();
    assert_eq!(r.copied, 0);

    // Gói không kèm ảnh, chép riêng → thiếu ảnh; có kho ảnh chung bên cạnh → đủ.
    let pooled = create_backup(
        BackupSource::File(&e.db_path),
        &e.images,
        &e.backups,
        BackupKind::Daily,
        false,
        APP,
    )
    .unwrap();
    let lone = usb.join(&pooled.file_name);
    std::fs::copy(&pooled.path, &lone).unwrap();
    let r = restore_images(&lone, &e.root.join("img-lone")).unwrap();
    assert_eq!(r.copied, 0);
    assert_eq!(r.missing.len(), 2);
    let r = restore_images(&pooled.path, &e.root.join("img-pool")).unwrap();
    assert_eq!(r.copied, 2);
    assert!(r.missing.is_empty());
}

/// Gói giả: `manifest` + `pos.db` tuỳ ý (để test hỏng / giữ N bản).
fn write_fake(path: &Path, manifest_json: &[u8], db: &[u8]) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", o).unwrap();
    z.write_all(manifest_json).unwrap();
    z.start_file("pos.db", o).unwrap();
    z.write_all(db).unwrap();
    z.finish().unwrap();
}

fn read_entry(path: &Path, name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut out = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
    out
}

#[test]
fn corrupted_archive_rejected() {
    let e = env();
    let (_db, _ids) = seeded_db_at(&e.db_path);
    let info = create_backup(
        BackupSource::File(&e.db_path),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        false,
        APP,
    )
    .unwrap();
    let manifest = read_entry(&info.path, "manifest.json");
    let mut db = read_entry(&info.path, "pos.db");

    // Một byte trong pos.db bị sửa → SHA-256 lệch → field file, file đích bị xoá.
    let mid = db.len() / 2;
    db[mid] ^= 0x5a;
    let bad = e.backups.join("posbak-bad-db.posbak");
    write_fake(&bad, &manifest, &db);
    let out = e.root.join("x.db");
    let err = extract_db(&bad, &out).unwrap_err();
    assert_eq!(field_of(&err), Some("file"), "{err:?}");
    assert!(!out.exists());

    // Byte hỏng ngay trong dữ liệu nén của gói thật.
    let mut raw = std::fs::read(&info.path).unwrap();
    let at = raw.len() / 2;
    raw[at] ^= 0xff;
    let flipped = e.root.join("flipped.posbak");
    std::fs::write(&flipped, &raw).unwrap();
    let err = extract_db(&flipped, &out).unwrap_err();
    assert_eq!(field_of(&err), Some("file"), "{err:?}");
    assert!(!out.exists());

    // Manifest hỏng / không phải zip → vẫn liệt kê, kèm lỗi.
    let broken = e.backups.join("posbak-broken-manifest.posbak");
    write_fake(&broken, b"{khong phai json", &db);
    std::fs::write(e.backups.join("posbak-not-zip.posbak"), b"hello").unwrap();
    let list = list_backups(&e.backups).unwrap();
    assert_eq!(list.len(), 4);
    let errs: Vec<&str> = list
        .iter()
        .filter(|i| i.manifest.is_err())
        .map(|i| i.file_name.as_str())
        .collect();
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(errs.contains(&"posbak-broken-manifest.posbak"));
    assert!(errs.contains(&"posbak-not-zip.posbak"));
    for name in ["posbak-broken-manifest.posbak", "posbak-not-zip.posbak"] {
        let err = extract_db(&e.backups.join(name), &out).unwrap_err();
        assert_eq!(field_of(&err), Some("file"), "{err:?}");
    }
    // Gói thật vẫn giải nén được.
    extract_db(&info.path, &out).unwrap();
}

fn fake_manifest(kind: BackupKind, created_at: &str, images: &[&str]) -> Manifest {
    Manifest {
        format: 1,
        app_version: APP.into(),
        schema_version: 8,
        store_id: Some("0190aaaa-bbbb-7ccc-8ddd-eeeeffff0000".into()),
        store_name: Some("Test".into()),
        generation: "g".into(),
        main_epoch: 1,
        kind,
        created_at: created_at.into(),
        db_size: 3,
        db_sha256: "x".into(),
        images: images.iter().map(|s| s.to_string()).collect(),
        images_included: false,
    }
}

#[test]
fn prune_keeps_n_auto_and_10_special_and_gcs_pool() {
    let e = env();
    let dir = &e.backups;
    std::fs::create_dir_all(dir.join("images")).unwrap();
    for name in ["old.jpg", "keep.jpg", "orphan.jpg"] {
        std::fs::write(dir.join("images").join(name), b"jpg").unwrap();
    }
    let at = |day: u32, hour: u32| format!("2026-10-{day:02}T{hour:02}:00:00.000Z");
    // 35 bản hằng ngày (1/10 → 4/11 giả lập bằng giờ), bản cũ nhất nhắc old.jpg, mới nhất keep.jpg.
    for i in 0..35u32 {
        let created = if i < 28 {
            at(i + 1, 22)
        } else {
            format!("2026-11-{:02}T22:00:00.000Z", i - 27)
        };
        let images: &[&str] = match i {
            0 => &["old.jpg"],
            34 => &["keep.jpg"],
            _ => &[],
        };
        let kind = if i % 2 == 0 {
            BackupKind::Daily
        } else {
            BackupKind::ShiftClose
        };
        let m = fake_manifest(kind, &created, images);
        write_fake(
            &dir.join(format!("posbak-auto-{i:02}.posbak")),
            &serde_json::to_vec(&m).unwrap(),
            b"abc",
        );
    }
    for i in 0..12u32 {
        let m = fake_manifest(BackupKind::Manual, &at(i + 1, 10), &[]);
        write_fake(
            &dir.join(format!("posbak-manual-{i:02}.posbak")),
            &serde_json::to_vec(&m).unwrap(),
            b"abc",
        );
    }
    let r = prune(dir, 30, 10).unwrap();
    let mut removed = r.removed.clone();
    removed.sort();
    let mut expected: Vec<String> = (0..5)
        .map(|i| format!("posbak-auto-{i:02}.posbak"))
        .chain((0..2).map(|i| format!("posbak-manual-{i:02}.posbak")))
        .collect();
    expected.sort();
    assert_eq!(removed, expected);
    let left = list_backups(dir).unwrap();
    assert_eq!(left.len(), 40);
    // Mới nhất trước.
    assert_eq!(left[0].file_name, "posbak-auto-34.posbak");
    assert_eq!(r.images_removed, 2);
    assert!(!dir.join("images/old.jpg").exists());
    assert!(!dir.join("images/orphan.jpg").exists());
    assert!(dir.join("images/keep.jpg").exists());

    // Gói đọc không được: giữ nguyên, và không dọn kho ảnh (không biết nó cần ảnh nào).
    std::fs::write(dir.join("posbak-zz-broken.posbak"), b"x").unwrap();
    std::fs::write(dir.join("images/unknown.jpg"), b"jpg").unwrap();
    let r = prune(dir, 30, 10).unwrap();
    assert!(r.removed.is_empty());
    assert_eq!(r.images_removed, 0);
    assert!(dir.join("posbak-zz-broken.posbak").exists());
    assert!(dir.join("images/unknown.jpg").exists());
}

/// Giờ máy lùi: bản vừa tạo có `created_at` cũ nhất nhưng không bị xoá; gói đang khôi phục (bản
/// đặc biệt cũ nhất) cũng không bị xoá, ảnh nó nhắc tới trong kho ảnh chung còn nguyên.
#[test]
fn prune_except_keeps_protected_archives_and_their_images() {
    let e = env();
    let dir = &e.backups;
    std::fs::create_dir_all(dir.join("images")).unwrap();
    std::fs::write(dir.join("images").join("only-oldest.jpg"), b"jpg").unwrap();
    let write = |name: &str, kind: BackupKind, created: &str, images: &[&str]| {
        let m = fake_manifest(kind, created, images);
        write_fake(&dir.join(name), &serde_json::to_vec(&m).unwrap(), b"abc");
    };
    for d in 10..13u32 {
        write(
            &format!("posbak-daily-{d}.posbak"),
            BackupKind::Daily,
            &format!("2026-11-{d:02}T22:00:00.000Z"),
            &[],
        );
    }
    // "Vừa tạo" khi giờ máy lùi về tháng 10.
    write(
        "posbak-just-made.posbak",
        BackupKind::Daily,
        "2026-10-01T22:00:00.000Z",
        &[],
    );
    write(
        "posbak-restoring.posbak",
        BackupKind::Manual,
        "2026-09-01T10:00:00.000Z",
        &["only-oldest.jpg"],
    );
    write(
        "posbak-manual-new.posbak",
        BackupKind::Manual,
        "2026-11-20T10:00:00.000Z",
        &[],
    );

    // Không bảo vệ: bản "vừa tạo" và gói cũ nhất bị xoá (lỗi cũ).
    let probe = e.root.join("probe");
    std::fs::create_dir_all(&probe).unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), probe.join(entry.file_name())).unwrap();
        }
    }
    let r = prune(&probe, 2, 1).unwrap();
    assert!(r.removed.contains(&"posbak-just-made.posbak".to_string()));
    assert!(r.removed.contains(&"posbak-restoring.posbak".to_string()));

    let r = prune_except(
        dir,
        2,
        1,
        &["posbak-just-made.posbak", "posbak-restoring.posbak"],
    )
    .unwrap();
    let mut removed = r.removed.clone();
    removed.sort();
    assert_eq!(removed, vec!["posbak-daily-10.posbak".to_string()]);
    for kept in [
        "posbak-just-made.posbak",
        "posbak-restoring.posbak",
        "posbak-daily-11.posbak",
        "posbak-daily-12.posbak",
        "posbak-manual-new.posbak",
    ] {
        assert!(dir.join(kept).is_file(), "{kept}");
    }
    assert!(dir.join("images/only-oldest.jpg").is_file());
}

#[test]
fn backup_settings_validation() {
    let (mut db, ids) = seeded_db();
    let owner = actor_for(&db, &ids.owner_user_id);
    let cashier = actor_for(&db, &ids.cashier_user_id);
    let d = backup_settings::get(db.conn());
    assert_eq!(d, BackupSettings::default());
    assert!(d.enabled);
    assert_eq!(d.dir, None);
    assert_eq!(d.keep, 30);
    assert_eq!(d.daily_at, "22:00");
    assert!(d.on_shift_close);

    let ok = |_: &Path| -> Result<(), String> { Ok(()) };
    let try_with =
        |db: &mut Db, s: BackupSettings| backup_settings::update(db, &owner, s, ok).unwrap_err();
    for keep in [0, 366] {
        let err = try_with(&mut db, BackupSettings { keep, ..d.clone() });
        assert_eq!(field_of(&err), Some("keep"), "{keep}");
    }
    for at in ["25:00", "7:5", "07:60", "0700", "ab:cd", ""] {
        let err = try_with(
            &mut db,
            BackupSettings {
                daily_at: at.into(),
                ..d.clone()
            },
        );
        assert_eq!(field_of(&err), Some("daily_at"), "{at}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("khong-co");
    for dir in ["relative/dir".to_string(), missing.display().to_string()] {
        let err = try_with(
            &mut db,
            BackupSettings {
                dir: Some(dir.clone()),
                ..d.clone()
            },
        );
        assert_eq!(field_of(&err), Some("dir"), "{dir}");
    }
    let err = backup_settings::update(
        &mut db,
        &owner,
        BackupSettings {
            dir: Some(tmp.path().display().to_string()),
            ..d.clone()
        },
        |_| Err("không ghi được".into()),
    )
    .unwrap_err();
    assert_eq!(field_of(&err), Some("dir"));
    let err = backup_settings::update(&mut db, &cashier, d.clone(), ok).unwrap_err();
    assert!(
        matches!(&err, CoreError::PermissionDenied { permission } if permission == "system.backup"),
        "{err:?}"
    );

    let new = BackupSettings {
        enabled: false,
        dir: Some(format!("  {}  ", tmp.path().display())),
        keep: 7,
        daily_at: "06:30".into(),
        on_shift_close: false,
    };
    let saved = backup_settings::update(&mut db, &owner, new, check_dir_writable).unwrap();
    assert_eq!(
        saved.dir.as_deref(),
        Some(tmp.path().display().to_string().as_str())
    );
    assert_eq!(backup_settings::get(db.conn()), saved);
    assert!(!tmp.path().join(".posstudio-write-test").exists());
    assert_eq!(
        count(
            db.conn(),
            "SELECT COUNT(*) FROM audit_log WHERE action = 'settings.backup'"
        ),
        1
    );
    // Thư mục rỗng = mặc định.
    let saved = backup_settings::update(
        &mut db,
        &owner,
        BackupSettings {
            dir: Some("   ".into()),
            ..saved
        },
        ok,
    )
    .unwrap();
    assert_eq!(saved.dir, None);
}

fn setup_old(path: &Path) -> String {
    let mut db = Db::open_at_version_for_test(path, 7).unwrap();
    setup_store(
        &mut db,
        SetupInput {
            store_name: "Tạp hoá Cũ".into(),
            owner_username: "chu".into(),
            owner_display_name: "Chủ".into(),
            owner_password: "matkhau123".into(),
            device_name: "Máy chính".into(),
        },
    )
    .unwrap()
    .store_id
}

#[test]
fn backup_before_migrate_only_when_older() {
    let e = env();
    // Không có file → không làm gì.
    assert!(
        backup_before_migrate(&e.db_path, &e.images, &e.backups, APP)
            .unwrap()
            .is_none()
    );
    let store_id = setup_old(&e.db_path);
    let info = backup_before_migrate(&e.db_path, &e.images, &e.backups, APP)
        .unwrap()
        .expect("CSDL cũ hơn → sao lưu");
    let m = info.manifest.clone().unwrap();
    assert_eq!(m.kind, BackupKind::PreMigrate);
    assert_eq!(m.schema_version, 7);
    assert_eq!(m.store_id.as_deref(), Some(store_id.as_str()));
    assert_eq!(m.store_name.as_deref(), Some("Tạp hoá Cũ"));
    assert!(info.file_name.ends_with("-pre_migrate.posbak"));
    // Gói giải nén được, đúng phiên bản cũ.
    let out = e.root.join("old.db");
    extract_db(&info.path, &out).unwrap();
    assert_eq!(
        count(
            &open_ro(&out),
            "SELECT COUNT(*) FROM users WHERE username = 'chu'"
        ),
        1
    );

    // Đã nâng cấp → không sao lưu nữa.
    drop(Db::open(&e.db_path).unwrap());
    assert!(
        backup_before_migrate(&e.db_path, &e.images, &e.backups, APP)
            .unwrap()
            .is_none()
    );
    assert_eq!(list_backups(&e.backups).unwrap().len(), 1);
}

#[test]
fn backup_file_name_format() {
    let e = env();
    // Nguồn là kết nối có sẵn (CSDL bộ nhớ).
    let (db, ids) = seeded_db();
    let info = create_backup(
        BackupSource::Conn(db.conn()),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        false,
        APP,
    )
    .unwrap();
    let name = &info.file_name;
    assert!(name.is_ascii(), "{name}");
    let parts: Vec<&str> = name.trim_end_matches(".posbak").split('-').collect();
    assert_eq!(parts.len(), 5, "{name}");
    assert_eq!(parts[0], "posbak");
    assert_eq!(parts[1], &ids.store_id[ids.store_id.len() - 8..]);
    assert_eq!(parts[2].len(), 8);
    assert!(parts[2].chars().all(|c| c.is_ascii_digit()));
    assert_eq!(parts[3].len(), 6);
    assert!(parts[3].chars().all(|c| c.is_ascii_digit()));
    assert_eq!(parts[4], "manual");
    assert!(name.ends_with(".posbak"));
    let today = chrono::Local::now().format("%Y%m%d").to_string();
    assert_eq!(parts[2], today);

    // Hai bản cùng giây không ghi đè nhau.
    let again = create_backup(
        BackupSource::Conn(db.conn()),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        false,
        APP,
    )
    .unwrap();
    assert_ne!(again.file_name, info.file_name);
    assert!(again.file_name.is_ascii());
    assert_eq!(list_backups(&e.backups).unwrap().len(), 2);
    let m = again.manifest.unwrap();
    assert_eq!(m.kind, BackupKind::Manual);
    assert_eq!(m.store_id.as_deref(), Some(ids.store_id.as_str()));
}

// ===== Khôi phục (Task 5) =====

#[test]
fn prepare_restore_checks_store_and_schema() {
    use pos_core::backup::restore::{CurrentIdentity, current_identity_from_file, prepare_restore};
    let e = env();
    let (db, ids) = seeded_db_at(&e.db_path);
    drop(db);
    let info = create_backup(
        BackupSource::File(&e.db_path),
        &e.images,
        &e.backups,
        BackupKind::Manual,
        false,
        APP,
    )
    .unwrap();
    let work = e.root.join("work");

    // Đã thiết lập, cùng cửa hàng → nhận.
    let current = current_identity_from_file(&e.db_path).unwrap();
    assert_eq!(current.store_id.as_deref(), Some(ids.store_id.as_str()));
    assert_eq!(current.main_epoch, 1);
    assert_eq!(
        current.main_device.as_ref().map(|d| d.id.as_str()),
        Some(ids.device_id.as_str())
    );
    let p = prepare_restore(&info.path, &work, &current).unwrap();
    assert!(p.db_path.is_file());
    assert_eq!(p.manifest.kind, BackupKind::Manual);

    // Cửa hàng khác → field file, không để lại file tạm.
    let other = CurrentIdentity {
        store_id: Some("0190ffff-ffff-7fff-8fff-ffffffffffff".into()),
        ..current.clone()
    };
    let err = prepare_restore(&info.path, &work, &other).unwrap_err();
    assert_eq!(field_of(&err), Some("file"), "{err:?}");
    assert!(format!("{err:?}").contains("cửa hàng khác"), "{err:?}");
    assert!(!work.join("pos.db").exists());

    // Máy chưa thiết lập → nhận bản của bất kỳ cửa hàng nào.
    prepare_restore(&info.path, &work, &CurrentIdentity::default()).unwrap();

    // Bản của phiên bản CSDL mới hơn ứng dụng → SCHEMA_TOO_NEW (chưa giải nén).
    let mut newer: serde_json::Value =
        serde_json::from_slice(&read_entry(&info.path, "manifest.json")).unwrap();
    newer["schema_version"] = serde_json::json!(pos_core::db::supported_schema_version() + 1);
    let fake = e.backups.join("posbak-newer.posbak");
    write_fake(
        &fake,
        newer.to_string().as_bytes(),
        &read_entry(&info.path, "pos.db"),
    );
    let err = prepare_restore(&fake, &e.root.join("work2"), &current).unwrap_err();
    assert!(matches!(err, CoreError::SchemaTooNew { .. }), "{err:?}");
}

#[test]
fn finalize_restored_resets_identity() {
    use pos_core::backup::restore::{CarryOver, MainDevice, current_identity, finalize_restored};
    let e = env();
    let (mut db, ids) = seeded_db_at(&e.db_path);
    let (counter_id, _) = pos_core::testing::add_paired_device(&mut db, "Quầy 1");
    db.conn()
        .execute(
            "INSERT INTO sessions(id, user_id, device_id, token_hash, created_at, expires_at) \
             VALUES ('s1', ?1, ?2, 'h1', '2026-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
            [&ids.owner_user_id, &ids.device_id],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO device_presence(device_id, last_seen_at) VALUES (?1, 'x')",
            [&ids.device_id],
        )
        .unwrap();
    let generation = pos_core::db::generation(db.conn()).unwrap();
    let manifest = fake_manifest(BackupKind::Daily, "2026-11-30T15:00:00.000Z", &[]);

    // Máy này là quầy 1 (máy chính mới), kỷ nguyên tối thiểu 5.
    let this = MainDevice {
        id: counter_id.clone(),
        name: "Quầy 1".into(),
        token_hash: "hash-cua-may-nay".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    let epoch = finalize_restored(
        &mut db,
        Some(&this),
        5,
        false,
        &CarryOver::default(),
        Some(&ids.owner_user_id),
        "posbak-a.posbak",
        &manifest,
    )
    .unwrap();
    assert_eq!(epoch.epoch, 5);
    let conn = db.conn();
    assert_eq!(count(conn, "SELECT COUNT(*) FROM sessions"), 0);
    assert_eq!(count(conn, "SELECT COUNT(*) FROM device_presence"), 0);
    assert_ne!(pos_core::db::generation(conn).unwrap(), generation);
    let stored = pos_core::store::main_epoch(conn);
    assert_eq!(stored.epoch, 5);
    assert_eq!(stored.device_id.as_deref(), Some(counter_id.as_str()));
    let (kind, hash, revoked): (String, String, Option<String>) = conn
        .query_row(
            "SELECT kind, token_hash, revoked_at FROM devices WHERE id = ?1",
            [&counter_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((kind.as_str(), hash.as_str()), ("main", "hash-cua-may-nay"));
    assert!(revoked.is_none());
    let (kind, revoked): (String, Option<String>) = conn
        .query_row(
            "SELECT kind, revoked_at FROM devices WHERE id = ?1",
            [&ids.device_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "counter");
    assert!(revoked.is_some());
    let (user, after): (Option<String>, String) = conn
        .query_row(
            "SELECT user_id, after_json FROM audit_log WHERE action = 'backup.restore'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(user.as_deref(), Some(ids.owner_user_id.as_str()));
    let after: serde_json::Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after["file"], "posbak-a.posbak");
    assert_eq!(after["kind"], "daily");
    assert_eq!(after["created_at"], "2026-11-30T15:00:00.000Z");
    // Danh tính đọc lại: máy chính là quầy 1.
    let cur = current_identity(conn, None).unwrap();
    assert_eq!(cur.main_device.map(|d| d.id), Some(counter_id.clone()));

    // Máy chính chưa có trong bản → thêm dòng; các máy chính cũ bị thu hồi.
    let (mut db2, _) = seeded_db_at(&e.root.join("second.db"));
    let newcomer = MainDevice {
        id: pos_core::ids::new_id(),
        name: "Máy mới".into(),
        token_hash: "hash-moi".into(),
        created_at: "2026-02-01T00:00:00.000Z".into(),
    };
    let none = CarryOver::default();
    let epoch = finalize_restored(
        &mut db2,
        Some(&newcomer),
        0,
        true,
        &none,
        None,
        "b",
        &manifest,
    )
    .unwrap();
    assert_eq!(epoch.epoch, 2);
    assert_eq!(
        count(
            db2.conn(),
            "SELECT COUNT(*) FROM devices WHERE kind = 'main' AND revoked_at IS NULL"
        ),
        1
    );
    // Khôi phục lúc chưa thiết lập: giữ máy chính của bản, kỷ nguyên + 1.
    let (mut db3, ids3) = seeded_db_at(&e.root.join("third.db"));
    let epoch = finalize_restored(&mut db3, None, 0, true, &none, None, "c", &manifest).unwrap();
    assert_eq!(epoch.epoch, 2);
    assert_eq!(epoch.device_id.as_deref(), Some(ids3.device_id.as_str()));
}

/// Khôi phục tại chỗ một bản cũ hơn: số chứng từ đã cấp sau lúc sao lưu không bị cấp lại, thiết bị
/// đã thu hồi và người dùng đã khoá sau lúc sao lưu vẫn bị thu hồi / khoá.
#[test]
fn finalize_restored_carries_sequences_revocations_and_inactive_users() {
    use pos_core::backup::restore::{
        current_identity, current_identity_from_file, finalize_restored,
    };
    let e = env();
    // "Bản sao lưu": quầy 1 còn hiệu lực, thu ngân còn hoạt động, HD tới 5, PN tới 9.
    let (mut db, ids) = seeded_db_at(&e.db_path);
    let (counter_id, _) = pos_core::testing::add_paired_device(&mut db, "Quầy 1");
    db.conn()
        .execute_batch(
            "INSERT INTO doc_sequences(prefix, next_value) VALUES ('HD', 5), ('PN', 9) \
             ON CONFLICT(prefix) DO UPDATE SET next_value = excluded.next_value",
        )
        .unwrap();
    let cashier: String = db
        .conn()
        .query_row(
            "SELECT id FROM users WHERE username = 'thu_ngan'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(db);
    let backup_copy = e.root.join("backup-copy.db");
    std::fs::copy(&e.db_path, &backup_copy).unwrap();

    // "Hiện tại" (sau lúc sao lưu): HD đã tới 40, quầy 1 bị thu hồi, thu ngân bị khoá.
    {
        let db = Db::open(&e.db_path).unwrap();
        db.conn()
            .execute_batch(&format!(
                "UPDATE doc_sequences SET next_value = 40 WHERE prefix = 'HD'; \
                 UPDATE doc_sequences SET next_value = 3 WHERE prefix = 'PN'; \
                 UPDATE devices SET revoked_at = '2026-12-01T00:00:00.000Z' \
                 WHERE id = '{counter_id}'; \
                 UPDATE users SET active = 0 WHERE id = '{cashier}';"
            ))
            .unwrap();
    }
    let current = current_identity_from_file(&e.db_path).unwrap();
    assert!(
        current
            .carry
            .doc_sequences
            .contains(&("HD".to_string(), 40))
    );
    assert_eq!(current.carry.inactive_users, vec![cashier.clone()]);

    let mut restored = Db::open(&backup_copy).unwrap();
    let manifest = fake_manifest(BackupKind::Manual, "2026-11-30T15:00:00.000Z", &[]);
    finalize_restored(
        &mut restored,
        current.main_device.as_ref(),
        current.main_epoch,
        false,
        &current.carry,
        Some(&ids.owner_user_id),
        "posbak-cu.posbak",
        &manifest,
    )
    .unwrap();
    let conn = restored.conn();
    let next = |prefix: &str| -> i64 {
        conn.query_row(
            "SELECT next_value FROM doc_sequences WHERE prefix = ?1",
            [prefix],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(next("HD"), 40, "số đã cấp sau lúc sao lưu không bị cấp lại");
    assert_eq!(next("PN"), 9, "dãy của bản cao hơn thì giữ");
    let revoked: Option<String> = conn
        .query_row(
            "SELECT revoked_at FROM devices WHERE id = ?1",
            [&counter_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(revoked.as_deref(), Some("2026-12-01T00:00:00.000Z"));
    let active: i64 = conn
        .query_row("SELECT active FROM users WHERE id = ?1", [&cashier], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(active, 0);
    // Máy chính đang chạy vẫn là máy chính, không bị thu hồi.
    let cur = current_identity(conn, None).unwrap();
    assert_eq!(cur.main_device.map(|d| d.id), Some(ids.device_id.clone()));
    assert!(
        cur.carry
            .revoked_devices
            .iter()
            .all(|(id, _)| id != &ids.device_id)
    );
    // Thay đổi đi qua `change_log` (đồng bộ tới quầy / máy dự phòng).
    assert!(
        count(
            conn,
            &format!(
                "SELECT COUNT(*) FROM change_log WHERE table_name = 'devices' AND row_id = '{counter_id}'"
            )
        ) > 0
    );
}
