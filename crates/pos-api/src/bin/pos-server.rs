//! Máy chủ POS Studio chạy độc lập:
//! `pos-server --data-dir <dir> [--port 47615] [--mdns] [--print-openapi]
//! [--print-pairing-code] [--dev-cors-origin <origin>]… [--seed-demo [--force]
//! [--perf-products <n> [--perf-sales-days <n>]] [--demo-sales <n>]]`;
//! `pos-server --data-dir <dir> --restore <file.posbak>` (khôi phục khi server tắt rồi thoát);
//! `pos-server --data-dir <dir> --pair <url> --pairing-code <mã> [--device-name <tên>]` (ghép máy
//! này làm quầy phụ của máy chính `url`, ghi `<dir>/device.json`, rồi thoát);
//! `pos-server --data-dir <dir> --standby-of <url>` (máy dự phòng: kéo bản sao của máy chính
//! vào `<dir>/standby` bằng token trong `<dir>/device.json`, in trạng thái mỗi lần đổi);
//! `pos-server --data-dir <dir> --promote-standby --owner <tên> --password <mật khẩu>
//! [--port <cổng>] [--guard-peer <url>]… [--mdns]` (nâng bản sao `<dir>/standby` thành máy chính
//! rồi phục vụ như máy chính; chỉ khi máy chính cũ đã tắt).
//!
//! Máy chính dò máy chính khác của cùng cửa hàng (chặn hai máy chính, V12) qua `--guard-peer
//! <url>` (lặp được) hoặc mDNS khi có `--mdns`; không có cả hai thì chỉ kiểm file đánh dấu.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pos_api::{
    GuardMode, ServeError, ServerConfig, now_ms, openapi, pairing_qr, serve, validate_cors_origin,
};
use pos_core::auth::Actor;
use pos_core::auth::devices::{DeviceKind, PairingCode, issue_pairing_code, list_devices};
use pos_core::auth::roles::list_roles;
use pos_core::auth::session::{Credential, authenticate, login, logout};
use pos_core::auth::setup::{SetupInput, setup_store};
use pos_core::auth::users::{NewUser, create_user};
use pos_core::db::Db;
use pos_core::import::{
    DemoSalesReport, ImportReport, PerfSales, commit_bytes, demo_sales, load_sample, perf_sales,
    perf_xlsx,
};

const DEFAULT_PORT: u16 = 47615;
const USAGE: &str = "Cách dùng: pos-server --data-dir <dir> [--port 47615] [--mdns] \
                     [--print-openapi] [--print-pairing-code] \
                     [--dev-cors-origin http://<ip>:1420]... \
                     [--seed-demo [--force] [--perf-products <n> \
                     [--perf-sales-days <n>]] [--demo-sales <n>]] \
                     | --data-dir <dir> --restore <file.posbak> \
                     | --data-dir <dir> --pair http://<ip>:<cổng> --pairing-code <mã> \
                     [--device-name <tên>] \
                     | --data-dir <dir> --standby-of http://<ip>:<cổng> \
                     | --data-dir <dir> --promote-standby --owner <tên> --password <mật khẩu> \
                     [--port <cổng>] [--guard-peer http://<ip>:<cổng>]... [--mdns]";

/// Tên thiết bị mặc định của `--pair`.
const DEFAULT_PAIR_NAME: &str = "Máy dự phòng";
/// Thư mục bản sao trong `--data-dir` của `--standby-of`.
#[cfg(feature = "replica")]
const STANDBY_DIR: &str = "standby";
/// Thư mục bản sao mà `--promote-standby` nâng (cùng chỗ `--standby-of` ghi).
const PROMOTE_STANDBY_DIR: &str = "standby";

/// Mật khẩu dev của các tài khoản demo do `--seed-demo` tạo.
const DEMO_PASSWORD: &str = "matkhau123";
const DEMO_CASHIER_PIN: &str = "1234";

struct Args {
    data_dir: Option<PathBuf>,
    port: u16,
    print_openapi: bool,
    /// In một mã ghép nối mới khi khởi động (chỉ để dev / e2e).
    print_pairing_code: bool,
    /// Quảng bá mDNS `_posstudio._tcp` (mặc định tắt khi dev).
    mdns: bool,
    /// Origin CORS thêm (lặp được), để thử giao diện trên trình duyệt của điện thoại thật (A21).
    dev_cors_origins: Vec<String>,
    seed_demo: bool,
    force: bool,
    /// Số hàng thử hiệu năng nạp thêm sau dữ liệu mẫu (`--perf-products`), tối đa 20.000.
    perf_products: Option<usize>,
    /// Số ngày bán hàng thử hiệu năng chèn thẳng (`--perf-sales-days`), tối đa 730.
    perf_sales_days: Option<u32>,
    /// Số ngày bán hàng mẫu bán thật qua thanh toán (`--demo-sales`), tối đa 365.
    demo_sales: Option<u32>,
    /// Khôi phục gói `.posbak` vào thư mục dữ liệu (server phải đang tắt) rồi thoát (V22).
    restore: Option<PathBuf>,
    /// Ghép máy này làm quầy phụ của máy chính ở URL này (`--pair`).
    pair: Option<String>,
    pairing_code: Option<String>,
    device_name: Option<String>,
    /// Chạy `Replicator` theo máy chính ở URL này (`--standby-of`).
    standby_of: Option<String>,
    /// Nâng bản sao `<data-dir>/standby` thành máy chính rồi phục vụ (`--promote-standby`).
    promote_standby: bool,
    owner: Option<String>,
    password: Option<String>,
    /// Máy chính khác cần dò (chặn hai máy chính, lặp được).
    guard_peers: Vec<String>,
}

/// Đọc giá trị số nguyên của `flag` trong `range`.
fn parse_count<T>(
    it: &mut impl Iterator<Item = String>,
    flag: &str,
    range: std::ops::RangeInclusive<T>,
) -> Result<T, String>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display,
{
    let n: T = it
        .next()
        .ok_or_else(|| format!("{flag} cần một giá trị"))?
        .parse()
        .map_err(|_| format!("{flag} phải là số nguyên dương"))?;
    if !range.contains(&n) {
        return Err(format!("{flag} từ {} đến {}", range.start(), range.end()));
    }
    Ok(n)
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        data_dir: None,
        port: DEFAULT_PORT,
        print_openapi: false,
        print_pairing_code: false,
        mdns: false,
        dev_cors_origins: Vec::new(),
        seed_demo: false,
        force: false,
        perf_products: None,
        perf_sales_days: None,
        demo_sales: None,
        restore: None,
        pair: None,
        pairing_code: None,
        device_name: None,
        standby_of: None,
        promote_standby: false,
        owner: None,
        password: None,
        guard_peers: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data-dir" => {
                args.data_dir = Some(it.next().ok_or("--data-dir cần một giá trị")?.into());
            }
            "--port" => {
                args.port = it
                    .next()
                    .ok_or("--port cần một giá trị")?
                    .parse()
                    .map_err(|_| "--port phải là số từ 0 đến 65535")?;
            }
            "--print-openapi" => args.print_openapi = true,
            "--print-pairing-code" => args.print_pairing_code = true,
            "--mdns" => args.mdns = true,
            "--dev-cors-origin" => {
                let origin = it.next().ok_or("--dev-cors-origin cần một giá trị")?;
                args.dev_cors_origins.push(validate_cors_origin(&origin)?);
            }
            "--seed-demo" => args.seed_demo = true,
            "--restore" => {
                args.restore = Some(it.next().ok_or("--restore cần một giá trị")?.into());
            }
            "--pair" => args.pair = Some(it.next().ok_or("--pair cần một giá trị")?),
            "--pairing-code" => {
                args.pairing_code = Some(it.next().ok_or("--pairing-code cần một giá trị")?);
            }
            "--device-name" => {
                args.device_name = Some(it.next().ok_or("--device-name cần một giá trị")?);
            }
            "--standby-of" => {
                args.standby_of = Some(it.next().ok_or("--standby-of cần một giá trị")?);
            }
            "--promote-standby" => args.promote_standby = true,
            "--owner" => args.owner = Some(it.next().ok_or("--owner cần một giá trị")?),
            "--password" => args.password = Some(it.next().ok_or("--password cần một giá trị")?),
            "--guard-peer" => {
                let url = it.next().ok_or("--guard-peer cần một giá trị")?;
                if pos_api::http_lite::split_url(&url).is_none() {
                    return Err("--guard-peer cần địa chỉ dạng http://<ip>:<cổng>".into());
                }
                args.guard_peers
                    .push(url.trim().trim_end_matches('/').to_string());
            }
            "--force" => args.force = true,
            "--perf-products" => {
                args.perf_products = Some(parse_count(&mut it, "--perf-products", 1..=20_000)?);
            }
            "--perf-sales-days" => {
                args.perf_sales_days = Some(parse_count(&mut it, "--perf-sales-days", 1..=730)?);
            }
            "--demo-sales" => {
                args.demo_sales = Some(parse_count(&mut it, "--demo-sales", 1..=365)?);
            }
            other => return Err(format!("tham số không hợp lệ: {other}")),
        }
    }
    if args.restore.is_some()
        && (args.seed_demo || args.print_pairing_code || args.mdns || args.print_openapi)
    {
        return Err("--restore không dùng cùng --seed-demo, --print-*, --mdns".into());
    }
    let others = args.seed_demo
        || args.print_pairing_code
        || args.mdns
        || args.print_openapi
        || args.restore.is_some()
        || args.promote_standby
        || !args.guard_peers.is_empty()
        || !args.dev_cors_origins.is_empty();
    for (flag, url) in [("--pair", &args.pair), ("--standby-of", &args.standby_of)] {
        if let Some(url) = url {
            if others {
                return Err(format!("{flag} không dùng cùng tham số khác của máy chính"));
            }
            if pos_api::http_lite::split_url(url).is_none() {
                return Err(format!("{flag} cần địa chỉ dạng http://<ip>:<cổng>"));
            }
        }
    }
    if args.pair.is_some() && args.standby_of.is_some() {
        return Err("--pair và --standby-of chạy riêng từng lần".into());
    }
    if args.pair.is_some() != args.pairing_code.is_some() {
        return Err("--pair cần --pairing-code (và ngược lại)".into());
    }
    if args.device_name.is_some() && args.pair.is_none() {
        return Err("--device-name chỉ dùng cùng --pair".into());
    }
    if args.promote_standby != (args.owner.is_some() && args.password.is_some())
        || (!args.promote_standby && (args.owner.is_some() || args.password.is_some()))
    {
        return Err("--promote-standby cần --owner và --password (và ngược lại)".into());
    }
    if args.promote_standby && (args.seed_demo || args.print_pairing_code || args.restore.is_some())
    {
        return Err(
            "--promote-standby không dùng cùng --seed-demo, --print-pairing-code, --restore".into(),
        );
    }
    if !args.guard_peers.is_empty() && (args.seed_demo || args.restore.is_some()) {
        return Err("--guard-peer không dùng cùng --seed-demo, --restore".into());
    }
    if args.force && !args.seed_demo {
        return Err("--force chỉ dùng cùng --seed-demo".into());
    }
    if args.perf_products.is_some() && !args.seed_demo {
        return Err("--perf-products chỉ dùng cùng --seed-demo".into());
    }
    if args.demo_sales.is_some() && !args.seed_demo {
        return Err("--demo-sales chỉ dùng cùng --seed-demo".into());
    }
    if args.perf_sales_days.is_some() && args.perf_products.is_none() {
        return Err("--perf-sales-days chỉ dùng cùng --perf-products".into());
    }
    if args.perf_sales_days.is_some() && args.demo_sales.is_some() {
        // Bán mẫu thật và dữ liệu chèn thẳng (sổ kho không khớp) không trộn chung một CSDL.
        return Err("--perf-sales-days không dùng cùng --demo-sales".into());
    }
    if args.print_pairing_code && args.seed_demo {
        return Err("--print-pairing-code không dùng cùng --seed-demo".into());
    }
    if args.mdns && args.seed_demo {
        return Err("--mdns không dùng cùng --seed-demo".into());
    }
    if !args.dev_cors_origins.is_empty() && args.seed_demo {
        return Err("--dev-cors-origin không dùng cùng --seed-demo".into());
    }
    Ok(args)
}

/// Xoá `pos.db*` (kèm `-wal`, `-shm`) và `images/` trong đúng thư mục `dir`.
fn wipe_data_dir(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("pos.db") && entry.file_type()?.is_file() {
            std::fs::remove_file(entry.path())?;
        }
    }
    let images = dir.join("images");
    if images.is_dir() {
        std::fs::remove_dir_all(&images)?;
    }
    let token = dir.join(DEV_DEVICE_TOKEN_FILE);
    if token.is_file() {
        std::fs::remove_file(token)?;
    }
    Ok(())
}

/// Token thiết bị "Máy chính" của dữ liệu demo. `vite.config.ts` đọc file này khi chạy `pnpm dev`
/// trên trình duyệt để giao diện đăng nhập được (trên trình duyệt không có bước setup trao token).
const DEV_DEVICE_TOKEN_FILE: &str = "device-token.txt";

/// Phần thêm của dữ liệu demo ngoài dữ liệu mẫu.
#[derive(Clone, Copy)]
struct DemoExtras {
    /// Số hàng thử hiệu năng ([`perf_xlsx`]).
    perf_products: Option<usize>,
    /// Số ngày bán hàng thử hiệu năng chèn thẳng ([`perf_sales`], sổ kho không khớp).
    perf_sales_days: Option<u32>,
    /// Số ngày bán hàng mẫu qua thanh toán thật ([`demo_sales`]).
    demo_sales: Option<u32>,
}

/// Hoá đơn / ngày của `--perf-sales-days` (như phép đo hiệu năng một năm của lõi).
const PERF_INVOICES_PER_DAY: u32 = 500;

/// Tạo thư mục dữ liệu demo: cửa hàng "Tạp hoá Mẫu", chủ `chu`, `thu_ngan`, `thu_kho`, rồi nạp
/// dữ liệu mẫu bằng actor của chủ; rồi các phần thêm của `extras`.
fn seed_demo(
    dir: &Path,
    force: bool,
    extras: DemoExtras,
) -> Result<(ImportReport, Option<DemoSalesReport>), String> {
    let db_path = dir.join("pos.db");
    if db_path.exists() {
        if !force {
            return Err(format!(
                "Thư mục {} đã có dữ liệu (pos.db). Thêm --force để xoá và tạo lại.",
                dir.display()
            ));
        }
        wipe_data_dir(dir).map_err(|e| format!("không xoá được dữ liệu cũ: {e}"))?;
    }
    std::fs::create_dir_all(dir.join("images"))
        .map_err(|e| format!("không tạo được thư mục dữ liệu: {e}"))?;
    let result = populate_demo(dir, &db_path, extras);
    if result.is_err() {
        // Không để lại pos.db dở dang (lần sau phải dùng --force, máy chủ dev chạy trên CSDL thiếu).
        // CSDL đã đóng khi `populate_demo` trả về nên xoá được cả trên Windows.
        let _ = wipe_data_dir(dir);
    }
    result
}

fn populate_demo(
    dir: &Path,
    db_path: &Path,
    extras: DemoExtras,
) -> Result<(ImportReport, Option<DemoSalesReport>), String> {
    let fail = |what: &str, e: pos_core::error::CoreError| format!("{what}: {e}");
    let mut db = Db::open(db_path).map_err(|e| fail("không mở được CSDL", e))?;
    let setup = setup_store(
        &mut db,
        SetupInput {
            store_name: "Tạp hoá Mẫu".into(),
            owner_username: "chu".into(),
            owner_display_name: "Chủ cửa hàng".into(),
            owner_password: DEMO_PASSWORD.into(),
            device_name: "Máy chính".into(),
        },
    )
    .map_err(|e| fail("không setup được cửa hàng", e))?;

    // Actor của chủ dựng qua đúng luồng đăng nhập, rồi đăng xuất khi xong.
    let session = login(
        &mut db,
        &setup.device_token,
        "chu",
        Credential::Password(DEMO_PASSWORD.into()),
        now_ms(),
    )
    .map_err(|e| fail("không đăng nhập được tài khoản chủ", e))?;
    let owner = authenticate(
        &mut db,
        &setup.device_token,
        &session.session_token,
        now_ms(),
    )
    .map_err(|e| fail("không xác thực được tài khoản chủ", e))?;

    let roles = list_roles(&db, &owner).map_err(|e| fail("không đọc được vai trò", e))?;
    let role_id = |code: &str| -> Result<String, String> {
        roles
            .iter()
            .find(|r| r.code.as_deref() == Some(code))
            .map(|r| r.id.clone())
            .ok_or_else(|| format!("thiếu vai trò dựng sẵn {code}"))
    };
    for (username, display_name, code, pin) in [
        ("thu_ngan", "Thu ngân", "cashier", Some(DEMO_CASHIER_PIN)),
        ("thu_kho", "Thủ kho", "warehouse", None),
    ] {
        create_user(
            &mut db,
            &owner,
            NewUser {
                username: username.into(),
                display_name: display_name.into(),
                password: DEMO_PASSWORD.into(),
                role_id: role_id(code)?,
                pin: pin.map(String::from),
            },
        )
        .map_err(|e| fail(&format!("không tạo được tài khoản {username}"), e))?;
    }

    let today = chrono::Local::now().date_naive();
    let report =
        load_sample(&mut db, &owner, today).map_err(|e| fail("không nạp được dữ liệu mẫu", e))?;
    check_report("dữ liệu mẫu", &report)?;
    if let Some(n) = extras.perf_products {
        let perf = commit_bytes(&mut db, &owner, &perf_xlsx(n))
            .map_err(|e| fail("không nạp được hàng thử hiệu năng", e))?;
        check_report("hàng thử hiệu năng", &perf)?;
        println!(
            "Đã nạp thêm {} hàng thử hiệu năng",
            perf.counts.products_created
        );
    }
    if let Some(days) = extras.perf_sales_days {
        perf_sales(
            &mut db,
            &PerfSales {
                days,
                invoices_per_day: PERF_INVOICES_PER_DAY,
                lines_per_invoice: 4,
                return_pct: 2.0,
                cancel_pct: 0.5,
            },
        )
        .map_err(|e| fail("không chèn được bán hàng thử hiệu năng", e))?;
        println!(
            "Đã chèn {days} ngày bán hàng thử hiệu năng ({PERF_INVOICES_PER_DAY} hoá đơn / ngày; \
             sổ kho không khớp, chỉ để đo tốc độ)"
        );
    }
    let sales = match extras.demo_sales {
        Some(days) => Some(
            demo_sales(&mut db, &owner, today, days)
                .map_err(|e| fail("không tạo được bán hàng mẫu", e))?,
        ),
        None => None,
    };
    logout(&mut db, &session.session_token).map_err(|e| fail("không đăng xuất được", e))?;
    std::fs::write(dir.join(DEV_DEVICE_TOKEN_FILE), &setup.device_token)
        .map_err(|e| format!("không ghi được token thiết bị: {e}"))?;
    Ok((report, sales))
}

/// Tạo một mã ghép nối mới bằng actor hệ thống của máy chính (chỉ để dev / e2e: ghép quầy phụ
/// mà không cần mở trang Thiết bị). Mở DB riêng rồi đóng ngay, trước khi server mở DB. Trả mã
/// kèm `store_id` (để dựng chuỗi QR khi đã biết cổng).
fn issue_dev_pairing_code(dir: &Path) -> Result<(PairingCode, String), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("không tạo được thư mục dữ liệu: {e}"))?;
    let mut db = Db::open(&dir.join("pos.db")).map_err(|e| format!("không mở được CSDL: {e}"))?;
    let main = list_devices(&db, &Actor::system(String::new()))
        .map_err(|e| format!("không đọc được thiết bị: {e}"))?
        .into_iter()
        .find(|d| d.kind == DeviceKind::Main)
        .ok_or("cửa hàng chưa được thiết lập")?;
    let store_id = db.store_id().ok_or("cửa hàng chưa được thiết lập")?;
    let code = issue_pairing_code(&mut db, &Actor::system(main.id), None, now_ms())
        .map_err(|e| format!("không tạo được mã: {e}"))?;
    Ok((code, store_id))
}

/// Dòng in ra cho `--print-pairing-code`: mã và chuỗi QR (dán vào ô nhập tay của giao diện điện
/// thoại trên trình duyệt). Chuỗi QR dev có thêm `127.0.0.1` sau các địa chỉ LAN, để máy dev
/// không có mạng LAN vẫn thử được.
fn dev_pairing_lines(code: &PairingCode, store_id: &str, port: u16) -> String {
    let mut addresses = pos_api::discovery::lan_addresses(port);
    addresses.truncate(pairing_qr::MAX_ADDRESSES - 1);
    addresses.push(format!("127.0.0.1:{port}"));
    format!(
        "Mã ghép nối: {} (hết hạn {})\nChuỗi QR: {}",
        code.code,
        code.expires_at,
        pairing_qr::payload(store_id, &code.code, &addresses)
    )
}

/// Lỗi kèm tối đa 20 dòng lỗi đầu nếu file nhập `what` không nạp được.
fn check_report(what: &str, report: &ImportReport) -> Result<(), String> {
    if !report.ok {
        let lines: Vec<String> = report
            .errors
            .iter()
            .take(20)
            .map(|i| {
                format!(
                    "  {} dòng {} {}: {}",
                    i.sheet,
                    i.row,
                    i.column.as_deref().unwrap_or(""),
                    i.message
                )
            })
            .collect();
        return Err(format!(
            "{what} có lỗi, không nạp được:\n{}",
            lines.join("\n")
        ));
    }
    Ok(())
}

fn print_seed_summary(dir: &Path, r: &ImportReport, sales: Option<&DemoSalesReport>) {
    let c = &r.counts;
    println!("Đã tạo dữ liệu demo tại {}", dir.display());
    println!("  Cửa hàng: Tạp hoá Mẫu");
    println!("  Ngành hàng mới: {}", c.industries_created);
    println!("  Danh mục mới: {}", c.categories_created);
    println!("  Nhà cung cấp mới: {}", c.suppliers_created);
    println!("  Hàng hoá mới: {}", c.products_created);
    println!("  Dòng tồn đầu kỳ: {}", c.opening_stock_rows);
    println!("  Nhà cung cấp có nợ đầu kỳ: {}", c.opening_debt_rows);
    if let Some(s) = sales {
        println!(
            "  Bán hàng mẫu {} ngày: {} hoá đơn ({} ghi nợ, {} huỷ), {} phiếu trả, {} phiếu nhập bổ sung",
            s.days, s.invoices, s.debt_invoices, s.cancelled, s.returns, s.purchases
        );
    }
    println!("Tài khoản đăng nhập (mật khẩu đều là {DEMO_PASSWORD}):");
    println!("  chu       Chủ cửa hàng");
    println!("  thu_ngan  Thu ngân (PIN {DEMO_CASHIER_PIN})");
    println!("  thu_kho   Thủ kho");
    println!(
        "Token thiết bị máy chính: {} (pnpm dev đọc file này; khởi động lại vite sau khi seed)",
        dir.join(DEV_DEVICE_TOKEN_FILE).display()
    );
}

/// `--restore`: khôi phục khi server tắt (`pos.db` không được mở bởi tiến trình nào khác).
fn restore_cli(data_dir: &Path, archive: &Path) -> ExitCode {
    let archive = match archive.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("không mở được {}: {e}", archive.display());
            return ExitCode::FAILURE;
        }
    };
    match pos_api::restore::restore_offline(data_dir, &archive) {
        Ok(r) => {
            println!(
                "[pos-server] đã khôi phục {} (bản {} lúc {}, cửa hàng {}), kỷ nguyên máy chính {}",
                r.file_name,
                r.manifest.kind.as_str(),
                r.manifest.created_at,
                r.manifest.store_name.as_deref().unwrap_or("?"),
                r.main_epoch
            );
            if let Some(pre) = &r.pre_restore {
                println!(
                    "[pos-server] dữ liệu trước khi khôi phục: {}",
                    pre.path.display()
                );
            }
            println!(
                "[pos-server] ảnh: lấy về {}, thiếu {}. Mọi người cần đăng nhập lại.",
                r.images.copied,
                r.images.missing.len()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[pos-server] không khôi phục được: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--pair`: ghép nối rồi thoát.
async fn pair_cli(data_dir: &Path, url: &str, code: &str, name: &str) -> ExitCode {
    match pos_api::replica::pair_device(url, code, name, data_dir).await {
        Ok(c) => {
            println!(
                "[pos-server] đã ghép nối \"{name}\" (thiết bị {}, cửa hàng {}); token ở {}",
                c.device_id,
                c.store_id,
                data_dir.join(pos_api::replica::DEVICE_FILE).display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[pos-server] {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--promote-standby`: nâng `<data-dir>/standby` (token trong `<data-dir>/device.json`).
async fn promote_cli(data_dir: &Path, owner: &str, password: &str, guard: &GuardMode) -> bool {
    let creds = match pos_api::replica::load_credentials(data_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "[pos-server] không đọc được {}: {e} (máy này chưa ghép nối làm quầy phụ)",
                data_dir.join(pos_api::replica::DEVICE_FILE).display()
            );
            return false;
        }
    };
    let token = creds.device_token.clone();
    let req = pos_api::promote::PromoteRequest {
        data_dir: data_dir.to_path_buf(),
        standby_dir: data_dir.join(PROMOTE_STANDBY_DIR),
        main_url: None,
        store_id: creds.store_id,
        device_id: creds.device_id,
        username: owner.to_string(),
        password: password.to_string(),
        guard: guard.clone(),
    };
    match pos_api::promote::promote_standby(req, async {}).await {
        Ok(p) => {
            let r = &p.report;
            println!(
                "[pos-server] đã nâng máy dự phòng: kỷ nguyên máy chính {}, thế hệ {}; thu hồi {} \
                 máy chính cũ; số chứng từ nhảy {} dãy; toàn vẹn {}{}",
                r.epoch,
                r.generation,
                r.revoked_devices.len(),
                r.sequences.len(),
                if r.integrity.ok { "ổn" } else { "có lỗi" },
                if r.repaired.is_some() {
                    " (đã dựng lại số dư từ sổ)"
                } else {
                    ""
                }
            );
            println!(
                "[pos-server] bản sao lưu trước khi nâng: {}",
                p.pre_promote.path.display()
            );
            // Giao diện dev trên trình duyệt (vite) đọc token máy chính ở đây (như --seed-demo).
            if let Err(e) = std::fs::write(data_dir.join(DEV_DEVICE_TOKEN_FILE), token) {
                eprintln!("[pos-server] không ghi được {DEV_DEVICE_TOKEN_FILE}: {e}");
            }
            true
        }
        Err(e) => {
            eprintln!("[pos-server] không nâng được: {e}");
            false
        }
    }
}

/// `--standby-of` khi bản dựng không có feature `replica`.
#[cfg(not(feature = "replica"))]
async fn standby_cli(_data_dir: &Path, _url: &str) -> ExitCode {
    eprintln!("[pos-server] bản dựng này không có feature `replica` (--standby-of)");
    ExitCode::FAILURE
}

/// `--standby-of`: chạy `Replicator` tới Ctrl+C, in trạng thái mỗi lần đổi.
#[cfg(feature = "replica")]
async fn standby_cli(data_dir: &Path, url: &str) -> ExitCode {
    use pos_api::replica::client::{ReplicatorConfig, spawn};
    let creds = match pos_api::replica::load_credentials(data_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "[pos-server] không đọc được {}: {e} (chạy --pair trước)",
                data_dir.join(pos_api::replica::DEVICE_FILE).display()
            );
            return ExitCode::FAILURE;
        }
    };
    let dir = data_dir.join(STANDBY_DIR);
    let handle = spawn(ReplicatorConfig {
        server_url: url.to_string(),
        device_id: creds.device_id,
        device_token: creds.device_token,
        dir: dir.clone(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        backoff_max: std::time::Duration::from_secs(30),
    });
    eprintln!(
        "[pos-server] máy dự phòng của {url}, bản sao ở {}",
        dir.display()
    );
    let mut status = handle.status.clone();
    let printer = tokio::spawn(async move {
        let mut last_state = None;
        while status.changed().await.is_ok() {
            let s = status.borrow_and_update().clone();
            // Đang nhận ảnh chụp: chỉ in khi đổi trạng thái hoặc mỗi ~10%.
            let key = match &s.state {
                pos_api::replica::client::ReplicaRunState::Snapshot { received, total } => {
                    format!("snapshot {}", received * 10 / (*total).max(1))
                }
                other => format!("{other:?} {:?} {:?} {:?}", s.last_seq, s.head_seq, s.error),
            };
            if last_state.as_ref() == Some(&key) {
                continue;
            }
            last_state = Some(key);
            match serde_json::to_string(&s) {
                Ok(json) => println!("[standby] {json}"),
                Err(e) => eprintln!("[standby] {e}"),
            }
        }
    });
    if let Err(e) = tokio::signal::ctrl_c().await {
        eprintln!("không lắng nghe được Ctrl+C: {e}");
        std::future::pending::<()>().await;
    }
    handle.stop().await;
    let _ = printer.await;
    ExitCode::SUCCESS
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if args.print_openapi {
        match serde_json::to_string_pretty(&openapi()) {
            Ok(json) => {
                println!("{json}");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("không sinh được OpenAPI: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let Some(data_dir) = args.data_dir else {
        eprintln!("thiếu --data-dir <dir>");
        return ExitCode::from(2);
    };
    if let Some(archive) = &args.restore {
        return restore_cli(&data_dir, archive);
    }
    if let (Some(url), Some(code)) = (&args.pair, &args.pairing_code) {
        let name = args.device_name.as_deref().unwrap_or(DEFAULT_PAIR_NAME);
        return pair_cli(&data_dir, url, code, name).await;
    }
    if let Some(url) = &args.standby_of {
        return standby_cli(&data_dir, url).await;
    }
    let guard = if !args.guard_peers.is_empty() {
        GuardMode::Peers(args.guard_peers.clone())
    } else if args.mdns {
        GuardMode::Mdns
    } else {
        GuardMode::Off
    };
    if args.promote_standby {
        let (Some(owner), Some(password)) = (&args.owner, &args.password) else {
            return ExitCode::from(2);
        };
        if !promote_cli(&data_dir, owner, password, &guard).await {
            return ExitCode::FAILURE;
        }
    }
    if args.seed_demo {
        let extras = DemoExtras {
            perf_products: args.perf_products,
            perf_sales_days: args.perf_sales_days,
            demo_sales: args.demo_sales,
        };
        return match seed_demo(&data_dir, args.force, extras) {
            Ok((report, sales)) => {
                print_seed_summary(&data_dir, &report, sales.as_ref());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let pairing = args
        .print_pairing_code
        .then(|| issue_dev_pairing_code(&data_dir));
    let bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, args.port));
    let config = ServerConfig {
        data_dir,
        bind,
        advertise: args.mdns,
        dev_cors_origins: args.dev_cors_origins.clone(),
        safety: pos_api::SafetyConfig {
            guard,
            ..pos_api::SafetyConfig::default()
        },
    };
    let handle = match serve(config).await {
        Ok(h) => h,
        Err(e) => {
            match e.downcast_ref::<ServeError>() {
                Some(ServeError::MainSuperseded { .. }) => eprintln!(
                    "{e}\nMáy này đã được thay bằng máy chính mới: cài lại làm quầy phụ (xoá \
                     pos.db và main-superseded.json trong thư mục dữ liệu rồi ghép nối)."
                ),
                Some(ServeError::AnotherMainRunning { .. }) => eprintln!(
                    "{e}\nTắt máy chính kia (hoặc dùng máy này làm quầy phụ) rồi chạy lại."
                ),
                None => eprintln!("không khởi động được server: {e}"),
            }
            return ExitCode::FAILURE;
        }
    };
    eprintln!("pos-server đang chạy tại http://{}", handle.local_addr);
    if args.mdns {
        let lan = pos_api::discovery::lan_addresses(handle.local_addr.port());
        eprintln!(
            "quảng bá mDNS _posstudio._tcp; địa chỉ LAN: {}",
            lan.join(", ")
        );
    }
    if !args.dev_cors_origins.is_empty() {
        eprintln!(
            "CORS dev cho phép thêm: {}",
            args.dev_cors_origins.join(", ")
        );
    }
    match pairing {
        Some(Ok((code, store_id))) => {
            println!(
                "{}",
                dev_pairing_lines(&code, &store_id, handle.local_addr.port())
            );
        }
        Some(Err(e)) => eprintln!("không in được mã ghép nối: {e}"),
        None => {}
    }
    if let Err(e) = tokio::signal::ctrl_c().await {
        // Không có console (chạy nền/dịch vụ): không tắt, chạy tới khi bị kết thúc.
        eprintln!("không lắng nghe được Ctrl+C: {e}");
        std::future::pending::<()>().await;
    }
    handle
        .shutdown_and_wait(std::time::Duration::from_secs(5))
        .await;
    ExitCode::SUCCESS
}
