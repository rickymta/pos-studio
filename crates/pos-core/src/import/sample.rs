//! Dữ liệu mẫu: nguồn CSV trong `sample-data/` (nhúng sẵn vào bản build) được ghi ra file xlsx
//! theo đúng mẫu nhập, rồi nạp bằng chính bộ nhập Excel ([`super::commit`]).
//!
//! Cột `Hạn dùng` của `ton_dau_ky.csv` ghi dạng tương đối `+Nd` / `-Nd` (số ngày tính từ hôm
//! nay) để file luôn có lô đã hết hạn và lô sắp hết hạn, bất kể nạp vào ngày nào.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, SecondsFormat, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use super::backdate::{Doc, backdate};
use super::read::MAX_PRODUCT_ROWS;
use super::template::{
    Cv, S_DANH_MUC, S_DON_VI, S_HANG_HOA, S_KHACH, S_NCC, S_TON, SHEETS, SheetDef, h,
    write_workbook,
};
use super::{ImportReport, commit_bytes};
use crate::auth::roles::actor_is_owner;
use crate::auth::{Actor, Permission};
use crate::cash::shifts::{self, CloseShift, OpenShift};
use crate::db::{Db, regenerate_change_log_triggers};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::inventory::costing::round_div;
use crate::purchasing::orders::{self, NewPurchase, NewPurchaseLine};
use crate::sales::invoices::{self, Checkout, CheckoutLine, DiscountInput, Invoice};
use crate::sales::returns::{self, NewSaleReturn, NewSaleReturnLine, SaleRefundMethod};
use crate::sales::scale::ean13_check_digit;

/// Nguồn CSV của từng sheet (UTF-8, dòng đầu là tiêu đề trùng tên cột của mẫu Excel).
const SOURCES: [(&str, &str); 6] = [
    (S_DANH_MUC, include_str!("../../sample-data/danh_muc.csv")),
    (S_NCC, include_str!("../../sample-data/nha_cung_cap.csv")),
    (S_KHACH, include_str!("../../sample-data/khach_hang.csv")),
    (S_HANG_HOA, include_str!("../../sample-data/hang_hoa.csv")),
    (S_DON_VI, include_str!("../../sample-data/don_vi.csv")),
    (S_TON, include_str!("../../sample-data/ton_dau_ky.csv")),
];

/// Các cột ghi ra ô số (phần còn lại ghi dạng chữ, kể cả mã vạch và mã PLU).
const NUMERIC: &[&str] = &[
    h::SUP_DEBT,
    h::SALE_PRICE,
    h::COST,
    h::MIN_STOCK,
    h::FACTOR,
    h::QTY,
    h::UNIT_COST,
];

/// `+Nd` / `-Nd` → ngày `dd/mm/yyyy` tính từ `today`; giá trị khác giữ nguyên.
fn resolve_date(raw: &str, today: NaiveDate) -> String {
    let relative = raw
        .strip_suffix('d')
        .filter(|s| s.starts_with(['+', '-']))
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|n| today.checked_add_signed(Duration::days(n)));
    match relative {
        Some(date) => date.format("%d/%m/%Y").to_string(),
        None => raw.to_string(),
    }
}

fn cell(header: &str, raw: &str, today: NaiveDate) -> Cv {
    if raw.is_empty() {
        return Cv::Empty;
    }
    if header == h::EXPIRY {
        return Cv::text(resolve_date(raw, today));
    }
    if NUMERIC.contains(&header) {
        if let Ok(n) = raw.parse::<i64>() {
            return Cv::Int(n);
        }
        if let Ok(f) = raw.parse::<f64>() {
            return Cv::Num(f);
        }
    }
    Cv::text(raw)
}

/// Các dòng dữ liệu của một sheet, theo đúng thứ tự cột của mẫu.
fn sheet_rows(def: &SheetDef, src: &str, today: NaiveDate) -> Vec<Vec<Cv>> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(src.as_bytes());
    let headers = reader.headers().expect("tiêu đề CSV dữ liệu mẫu").clone();
    for hd in &headers {
        assert!(
            def.columns.iter().any(|c| c.header == hd),
            "CSV dữ liệu mẫu của sheet {} có cột lạ \"{hd}\"",
            def.name
        );
    }
    let index: Vec<Option<usize>> = def
        .columns
        .iter()
        .map(|c| headers.iter().position(|hd| hd == c.header))
        .collect();
    reader
        .records()
        .map(|rec| {
            let rec = rec.expect("dòng CSV dữ liệu mẫu");
            def.columns
                .iter()
                .zip(&index)
                .map(|(c, i)| {
                    let raw = i.and_then(|i| rec.get(i)).unwrap_or("");
                    cell(c.header, raw, today)
                })
                .collect()
        })
        .collect()
}

/// File xlsx dữ liệu mẫu theo đúng mẫu nhập, với hạn dùng tương đối tính từ `today`.
pub fn sample_xlsx(today: NaiveDate) -> Vec<u8> {
    let mut sheets: BTreeMap<&str, Vec<Vec<Cv>>> = BTreeMap::new();
    for (name, src) in SOURCES {
        let def = SHEETS
            .iter()
            .find(|d| d.name == name)
            .expect("sheet của dữ liệu mẫu");
        sheets.insert(name, sheet_rows(def, src, today));
    }
    write_workbook(&sheets)
}

/// Nạp dữ liệu mẫu bằng bộ nhập Excel. Chỉ chủ cửa hàng (`PERMISSION_DENIED` `system.settings`),
/// và chỉ khi cửa hàng chưa có hàng hoá nào (`VALIDATION_FAILED` field `catalog`). Không tạo
/// người dùng.
pub fn load_sample(
    db: &mut Db,
    actor: &Actor,
    today: NaiveDate,
) -> Result<ImportReport, CoreError> {
    if !actor_is_owner(db.conn(), actor)? {
        return Err(CoreError::PermissionDenied {
            permission: Permission::SystemSettings.as_str().to_string(),
        });
    }
    let products: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM products WHERE deleted_at IS NULL",
        [],
        |r| r.get(0),
    )?;
    if products > 0 {
        return Err(CoreError::validation("catalog", "Cửa hàng đã có hàng hoá"));
    }
    commit_bytes(db, actor, &sample_xlsx(today))
}

/// Một dòng theo đúng thứ tự cột của sheet `def`; cột không có trong `cells` để trống.
fn row_of(def: &SheetDef, cells: &[(&str, Cv)]) -> Vec<Cv> {
    def.columns
        .iter()
        .map(|c| {
            cells
                .iter()
                .find(|(hd, _)| *hd == c.header)
                .map_or(Cv::Empty, |(_, v)| v.clone())
        })
        .collect()
}

/// EAN-13 hợp lệ tiền tố `893` từ 9 chữ số `n` (`n < 10^9`).
fn perf_ean(n: usize) -> String {
    let first12 = format!("893{n:09}");
    let check = ean13_check_digit(&first12).expect("12 chữ số");
    format!("{first12}{check}")
}

/// File xlsx `n` hàng (tối đa 20.000, giới hạn của bộ nhập) để đo hiệu năng tra hàng bán, theo
/// đúng mẫu nhập và nạp được sau dữ liệu mẫu (mã hàng `PF…`, mã vạch EAN-13 tiền tố `893`
/// không trùng dữ liệu mẫu):
/// - cứ 10 hàng có 1 hàng thêm đơn vị lốc (6) và thùng (24), mỗi đơn vị một mã vạch;
/// - 5% là hàng cân (đơn vị kg, PLU 5 chữ số từ `10001`, không mã vạch);
/// - cứ 7 hàng có 1 hàng theo lô, hai lô (một lô đã hết hạn, một lô còn hạn);
/// - mọi hàng có tồn đầu kỳ.
///
/// PLU dùng được với tem cân cài mặc định (`plu_len` 5).
pub fn perf_xlsx(n: usize) -> Vec<u8> {
    let n = n.min(MAX_PRODUCT_ROWS);
    let def = |name: &str| {
        SHEETS
            .iter()
            .find(|d| d.name == name)
            .expect("sheet của file hiệu năng")
    };
    let (d_hang, d_dv, d_ton) = (def(S_HANG_HOA), def(S_DON_VI), def(S_TON));
    let today = chrono::Local::now().date_naive();
    let date = |days: i64| {
        (today + Duration::days(days))
            .format("%d/%m/%Y")
            .to_string()
    };
    let mut hang = Vec::with_capacity(n);
    let mut don_vi = Vec::new();
    let mut ton = Vec::with_capacity(n);
    let mut plu = 10_000;
    for i in 1..=n {
        let sku = format!("PF{i:06}");
        let weighed = i % 20 == 5;
        let multi = !weighed && i % 10 == 0;
        let track_lot = !weighed && i % 7 == 0;
        let price = 5_000 + (i as i64 % 200) * 500;
        let cost = price * 4 / 5;
        let mut cells = vec![
            (h::SKU, Cv::text(&sku)),
            (h::NAME, Cv::text(format!("Hàng thử hiệu năng {i}"))),
            (h::SALE_PRICE, Cv::Int(price)),
            (h::COST, Cv::Int(cost)),
            (h::TRACK_LOT, Cv::flag(track_lot)),
            (h::WEIGHED, Cv::flag(weighed)),
        ];
        if weighed {
            plu += 1;
            cells.push((h::BASE_UNIT, Cv::text("kg")));
            cells.push((h::PLU, Cv::text(plu.to_string())));
        } else {
            cells.push((h::BASE_UNIT, Cv::text("cái")));
            cells.push((h::BARCODE, Cv::text(perf_ean(i))));
        }
        hang.push(row_of(d_hang, &cells));
        if multi {
            for (name, factor, offset) in [("lốc", 6, 100_000_000), ("thùng", 24, 200_000_000)] {
                don_vi.push(row_of(
                    d_dv,
                    &[
                        (h::SKU, Cv::text(&sku)),
                        (h::UNIT, Cv::text(name)),
                        (h::FACTOR, Cv::Int(factor)),
                        (h::SALE_PRICE, Cv::Int(price * factor * 95 / 100)),
                        (h::COST, Cv::Int(cost * factor)),
                        (h::FOR_SALE, Cv::flag(true)),
                        (h::FOR_PURCHASE, Cv::flag(true)),
                        (h::BARCODE, Cv::text(perf_ean(offset + i))),
                    ],
                ));
            }
        }
        let lots: Vec<(Option<String>, i64)> = if track_lot {
            vec![(Some(date(-5)), 12), (Some(date(60)), 48)]
        } else {
            vec![(None, 100)]
        };
        for (expiry, qty) in lots {
            let mut cells = vec![
                (h::SKU, Cv::text(&sku)),
                (h::QTY, Cv::Int(qty)),
                (h::UNIT_COST, Cv::Int(cost)),
            ];
            if let Some(e) = expiry {
                cells.push((h::EXPIRY, Cv::text(e)));
            }
            ton.push(row_of(d_ton, &cells));
        }
    }
    let mut sheets: BTreeMap<&str, Vec<Vec<Cv>>> = BTreeMap::new();
    sheets.insert(S_HANG_HOA, hang);
    sheets.insert(S_DON_VI, don_vi);
    sheets.insert(S_TON, ton);
    write_workbook(&sheets)
}

// ===== Dữ liệu bán hàng mẫu (T24) =====

/// Bộ sinh số giả ngẫu nhiên xorshift64* với hạt giống cố định: dữ liệu mẫu lặp lại được.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Số nguyên trong `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }

    /// `true` với xác suất `pct` phần trăm.
    fn chance(&mut self, pct: f64) -> bool {
        ((self.next() >> 11) as f64 / (1u64 << 53) as f64) * 100.0 < pct
    }
}

/// UTC ISO mili-giây của `day` lúc `minutes` phút sau nửa đêm giờ máy.
fn local_utc(day: NaiveDate, minutes: i64) -> String {
    let naive = day.and_time(NaiveTime::MIN) + Duration::minutes(minutes);
    let at: DateTime<Utc> = match Local.from_local_datetime(&naive).earliest() {
        Some(t) => t.with_timezone(&Utc),
        None => Utc.from_utc_datetime(&naive),
    };
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DemoSalesReport {
    pub days: u32,
    pub invoices: u32,
    pub returns: u32,
    pub cancelled: u32,
    /// Hoá đơn có ghi nợ khách.
    pub debt_invoices: u32,
    /// Phiếu nhập bổ sung hàng sắp hết.
    pub purchases: u32,
}

struct DemoUnit {
    id: String,
    factor: i64,
    price: i64,
}

struct DemoProduct {
    id: String,
    weighed: bool,
    /// Đơn vị bán, đơn vị cơ bản đứng đầu.
    units: Vec<DemoUnit>,
}

fn demo_catalog(conn: &Connection) -> Result<Vec<DemoProduct>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.is_weighed, u.id, u.factor_milli, u.sale_price FROM products p \
         JOIN product_units u ON u.product_id = p.id AND u.deleted_at IS NULL AND u.for_sale = 1 \
         WHERE p.deleted_at IS NULL AND p.active = 1 AND u.sale_price > 0 \
         ORDER BY p.sku, u.factor_milli, u.id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, bool>(1)?,
            DemoUnit {
                id: r.get(2)?,
                factor: r.get(3)?,
                price: r.get(4)?,
            },
        ))
    })?;
    let mut out: Vec<DemoProduct> = Vec::new();
    for row in rows {
        let (id, weighed, unit) = row?;
        match out.last_mut() {
            Some(p) if p.id == id => p.units.push(unit),
            _ => out.push(DemoProduct {
                id,
                weighed,
                units: vec![unit],
            }),
        }
    }
    // Chỉ giữ hàng có đơn vị cơ bản bán được (để luôn có cách bán lẻ).
    out.retain(|p| p.units.first().is_some_and(|u| u.factor == 1000));
    Ok(out)
}

/// Tồn bán được (phần nghìn đơn vị cơ bản): bỏ lô đã hết hạn.
fn sellable(conn: &Connection, product_id: &str, today: &str) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(sl.qty_milli), 0) FROM stock_lots sl \
         LEFT JOIN lots l ON l.id = sl.lot_id \
         WHERE sl.product_id = ?1 AND sl.deleted_at IS NULL AND sl.qty_milli > 0 \
           AND (sl.lot_id IS NULL OR l.expiry_date >= ?2)",
        params![product_id, today],
        |r| r.get(0),
    )?)
}

/// Các dòng của một hoá đơn mẫu kèm tổng tiền (tính như `checkout`).
fn demo_lines(
    conn: &Connection,
    rng: &mut Rng,
    catalog: &[DemoProduct],
    today: &str,
) -> Result<(Vec<CheckoutLine>, i64), CoreError> {
    let want = match rng.range(1, 10) {
        1..=4 => 1,
        5..=7 => 2,
        8..=9 => 3,
        _ => 4,
    };
    let mut lines: Vec<CheckoutLine> = Vec::new();
    let mut subtotal = 0i64;
    for _ in 0..want * 4 {
        if lines.len() >= want || catalog.is_empty() {
            break;
        }
        let p = &catalog[rng.range(0, catalog.len() as i64 - 1) as usize];
        if lines.iter().any(|l| l.product_id == p.id) {
            continue;
        }
        let stock = sellable(conn, &p.id, today)?;
        // Hiếm khi bán cả lốc / thùng; còn lại bán lẻ 1–3 đơn vị (hàng cân 0,25–1,5 kg).
        let big = (p.units.len() > 1 && rng.chance(5.0))
            .then(|| &p.units[rng.range(1, p.units.len() as i64 - 1) as usize]);
        let (unit, qty) = match big {
            Some(u) if u.factor <= stock => (u, 1000),
            _ => {
                let qty = if p.weighed {
                    rng.range(5, 30) * 50
                } else {
                    match rng.range(1, 10) {
                        1..=7 => 1000,
                        8..=9 => 2000,
                        _ => 3000,
                    }
                };
                (&p.units[0], qty)
            }
        };
        if qty * unit.factor / 1000 > stock {
            continue;
        }
        let gross = round_div(i128::from(qty) * i128::from(unit.price), 1000);
        let discount = rng.chance(8.0).then_some(5u8);
        let line_discount =
            discount.map_or(0, |p| round_div(i128::from(gross) * i128::from(p), 100));
        subtotal += gross - line_discount;
        lines.push(CheckoutLine {
            product_id: p.id.clone(),
            unit_id: unit.id.clone(),
            qty_milli: qty,
            unit_price: None,
            discount: discount.map(DiscountInput::Percent),
            scale_code: None,
        });
    }
    Ok((lines, subtotal))
}

/// Phiếu nhập (ghi nợ NCC) bổ sung các hàng còn dưới 12 đơn vị cơ bản, lùi về `at`.
fn demo_restock(
    db: &mut Db,
    owner: &Actor,
    supplier_id: &str,
    expiry: &str,
    at: &str,
) -> Result<bool, CoreError> {
    let low: Vec<(String, bool, i64)> = {
        let mut stmt = db.conn().prepare(
            "SELECT p.id, p.track_lot, COALESCE((SELECT u.factor_milli FROM product_units u \
                 WHERE u.product_id = p.id AND u.deleted_at IS NULL AND u.is_default_purchase = 1 \
                 LIMIT 1), 1000) \
             FROM products p \
             LEFT JOIN product_cost pc ON pc.product_id = p.id AND pc.deleted_at IS NULL \
             WHERE p.deleted_at IS NULL AND p.active = 1 AND COALESCE(pc.qty_milli, 0) < 12000 \
             ORDER BY p.sku LIMIT 100",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?
    };
    if low.is_empty() {
        return Ok(false);
    }
    let order = orders::create_draft(
        db,
        owner,
        NewPurchase {
            supplier_id: Some(supplier_id.to_string()),
            note: "Nhập bổ sung (dữ liệu mẫu)".into(),
        },
    )?;
    let mut added = 0;
    for (product_id, track_lot, factor) in low {
        // Đủ ít nhất 24 đơn vị cơ bản, theo đơn vị nhập mặc định.
        let units = (24_000 + factor - 1) / factor;
        let line = NewPurchaseLine {
            product_id,
            unit_id: None,
            qty_milli: units * 1000,
            unit_price: None,
            discount: 0,
            lot_no: None,
            expiry_date: track_lot.then(|| expiry.to_string()),
            request_id: None,
            merge: false,
        };
        if orders::add_line(db, owner, &order.id, line).is_ok() {
            added += 1;
        }
    }
    if added == 0 {
        orders::cancel(db, owner, &order.id)?;
        return Ok(false);
    }
    orders::complete(db, owner, &order.id)?;
    backdate(db.conn(), Doc::PurchaseOrder, &order.id, at)?;
    Ok(true)
}

fn round_up(x: i64, step: i64) -> i64 {
    (x + step - 1) / step * step
}

/// Bán hàng mẫu `days` ngày tới `today` (cũ trước) qua đúng `checkout` rồi lùi giờ từng chứng
/// từ, nên tồn kho, giá vốn, sổ quỹ và công nợ khớp nhau. Mỗi ngày: mở ca máy chính 500.000,
/// 15–40 hoá đơn từ hàng có sẵn (có lốc / thùng, giảm giá dòng và cả đơn, chuyển khoản, ghi nợ
/// khách), cứ 3 ngày 1 phiếu trả, 1 hoá đơn huỷ ở ngày giữa đợt, chốt ca 21:30; cứ 7 ngày nhập bổ
/// sung hàng sắp hết (ghi nợ NCC đầu tiên). Ca hôm nay để mở và chỉ có hoá đơn tới giờ hiện tại.
/// Tồn đầu kỳ và nợ đầu kỳ đã nhập từ Excel được lùi về 18:00 hôm trước ngày đầu tiên.
///
/// Chỉ chủ cửa hàng (`PERMISSION_DENIED` `system.settings`), `days` trong `1..=365` (field
/// `days`), cửa hàng phải có hàng (field `catalog`) và chưa có hoá đơn (field `sales`).
pub fn demo_sales(
    db: &mut Db,
    owner: &Actor,
    today: NaiveDate,
    days: u32,
) -> Result<DemoSalesReport, CoreError> {
    if !actor_is_owner(db.conn(), owner)? {
        return Err(CoreError::PermissionDenied {
            permission: Permission::SystemSettings.as_str().to_string(),
        });
    }
    if !(1..=365).contains(&days) {
        return Err(CoreError::validation("days", "từ 1 đến 365 ngày"));
    }
    let invoices_count: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM invoices", [], |r| r.get(0))?;
    if invoices_count > 0 {
        return Err(CoreError::validation("sales", "Cửa hàng đã có hoá đơn"));
    }
    let catalog = demo_catalog(db.conn())?;
    if catalog.is_empty() {
        return Err(CoreError::validation(
            "catalog",
            "Cửa hàng chưa có hàng hoá để bán",
        ));
    }
    let customers: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT id FROM customers WHERE deleted_at IS NULL ORDER BY code LIMIT 8")?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    let supplier: Option<String> = db
        .conn()
        .query_row(
            "SELECT id FROM suppliers WHERE deleted_at IS NULL ORDER BY code LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    // FEFO và hạn dùng tính theo ngày thật (giờ máy), không theo ngày đã lùi.
    let real_today = Local::now().date_naive();
    let real_today_s = real_today.format("%Y-%m-%d").to_string();
    let expiry = (real_today + Duration::days(180))
        .format("%Y-%m-%d")
        .to_string();

    let mut rng = Rng(0x5EED_2026_0611_0001);
    let mut report = DemoSalesReport {
        days,
        ..DemoSalesReport::default()
    };
    let first = today - Duration::days(i64::from(days) - 1);
    // Tồn đầu kỳ / nợ đầu kỳ của lần nhập Excel (`load_sample`) ghi "bây giờ": lùi về tối hôm
    // trước ngày bán đầu tiên, để xuất nhập tồn và công nợ của các ngày mẫu có số đầu kỳ đúng.
    let opening_at = local_utc(first - Duration::days(1), 18 * 60);
    let batches: Vec<String> = {
        let mut stmt = db.conn().prepare(
            "SELECT ref_id FROM stock_ledger WHERE ref_type = 'import' AND ref_id IS NOT NULL \
             UNION SELECT ref_id FROM customer_debt_ledger \
               WHERE ref_type = 'import' AND ref_id IS NOT NULL \
             UNION SELECT ref_id FROM supplier_debt_ledger \
               WHERE ref_type = 'import' AND ref_id IS NOT NULL",
        )?;
        stmt.query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?
    };
    for batch in &batches {
        backdate(db.conn(), Doc::Import, batch, &opening_at)?;
    }
    let cancel_day = days / 2;
    for idx in 0..days {
        let day = first + Duration::days(i64::from(idx));
        let is_today = day == today;
        let now = now_utc();
        if idx > 0
            && idx % 7 == 0
            && let Some(sup) = &supplier
            && demo_restock(db, owner, sup, &expiry, &local_utc(day, 7 * 60))?
        {
            report.purchases += 1;
        }
        let shift = shifts::open(
            db,
            owner,
            OpenShift {
                opening_cash: 500_000,
                note: String::new(),
            },
        )?
        .id;
        backdate(db.conn(), Doc::Shift, &shift, &local_utc(day, 7 * 60 + 5))?;

        let n = rng.range(15, 40);
        let return_after = (idx % 3 == 2).then_some(n / 3);
        let mut sold: Vec<(Invoice, i64)> = Vec::new();
        let mut returned: Option<String> = None;
        for k in 0..n {
            let minutes = 7 * 60 + 30 + k * 13 * 60 / n + rng.range(0, 8);
            let at = local_utc(day, minutes);
            if is_today && at > now {
                break;
            }
            let (lines, subtotal) = demo_lines(db.conn(), &mut rng, &catalog, &real_today_s)?;
            if lines.is_empty() {
                continue;
            }
            let header = rng
                .chance(10.0)
                .then_some(if rng.chance(50.0) { 2u8 } else { 5 });
            let total = subtotal
                - header.map_or(0, |p| round_div(i128::from(subtotal) * i128::from(p), 100));
            let mut c = Checkout {
                id: new_id(),
                customer_id: None,
                lines,
                discount: header.map(DiscountInput::Percent),
                paid_cash: 0,
                paid_transfer: 0,
                note: String::new(),
                expected_total: None,
            };
            let r = rng.range(1, 100);
            if r <= 60 {
                let step = [1_000, 10_000, 50_000][rng.range(0, 2) as usize];
                c.paid_cash = round_up(total, step);
                if !customers.is_empty() && rng.chance(10.0) {
                    c.customer_id =
                        Some(customers[rng.range(0, customers.len() as i64 - 1) as usize].clone());
                }
            } else if r <= 82 {
                c.paid_transfer = total;
            } else if r <= 92 || customers.is_empty() {
                c.paid_cash = total / 2 / 1_000 * 1_000;
                c.paid_transfer = total - c.paid_cash;
            } else {
                c.customer_id =
                    Some(customers[rng.range(0, customers.len() as i64 - 1) as usize].clone());
                c.paid_cash = total * rng.range(0, 6) / 10 / 1_000 * 1_000;
            }
            let inv = match invoices::checkout(db, owner, c) {
                Ok(r) => r.invoice,
                // Tồn đổi giữa lúc chọn hàng và lúc bán (lô hết hạn…): bỏ hoá đơn này.
                Err(CoreError::StockInsufficient { .. } | CoreError::LotExpired { .. }) => {
                    continue;
                }
                Err(e) => return Err(e),
            };
            backdate(db.conn(), Doc::Invoice, &inv.id, &at)?;
            report.invoices += 1;
            if inv.debt_amount > 0 {
                report.debt_invoices += 1;
            }
            sold.push((inv, minutes));

            if return_after == Some(k)
                && let Some((first_inv, _)) = sold.first()
            {
                let l = &first_inv.lines[0];
                let (ret, _) = returns::create(
                    db,
                    owner,
                    NewSaleReturn {
                        id: new_id(),
                        invoice_id: first_inv.id.clone(),
                        lines: vec![NewSaleReturnLine {
                            invoice_line_id: l.id.clone(),
                            qty_milli: l.qty_milli.min(1000),
                        }],
                        refund_method: SaleRefundMethod::Cash,
                        note: "Khách đổi ý (dữ liệu mẫu)".into(),
                    },
                )?;
                backdate(
                    db.conn(),
                    Doc::SaleReturn,
                    &ret.id,
                    &local_utc(day, minutes + 10),
                )?;
                returned = Some(first_inv.id.clone());
                report.returns += 1;
            }
        }
        if idx == cancel_day
            && let Some((inv, minutes)) = sold.last()
            && returned.as_deref() != Some(inv.id.as_str())
        {
            let at = local_utc(day, minutes + 25);
            if !(is_today && at > now) {
                invoices::cancel(db, owner, &inv.id, "Khách đổi ý, huỷ hoá đơn")?;
                backdate(db.conn(), Doc::Invoice, &inv.id, &at)?;
                report.cancelled += 1;
            }
        }
        if !is_today {
            let expected = shifts::get(db, owner, &shift)?.totals.expected_cash;
            // Thỉnh thoảng lệch vài nghìn khi đếm két.
            let counted = if idx % 5 == 4 {
                (expected - 2_000).max(0)
            } else {
                expected
            };
            shifts::close(
                db,
                owner,
                &shift,
                CloseShift {
                    counted_cash: counted.max(0),
                    handed_to_store_fund: 0,
                    note: String::new(),
                },
            )?;
            backdate(db.conn(), Doc::Shift, &shift, &local_utc(day, 21 * 60 + 30))?;
        }
    }
    // Các lần lùi giờ sinh `change_log` ngoài `Db::write`: bỏ qua, không dịch thành sự kiện.
    db.skip_pending_events();
    Ok(report)
}

// ===== Dữ liệu bán hàng để đo hiệu năng =====

/// Tham số [`perf_sales`]: `return_pct` / `cancel_pct` là phần trăm số hoá đơn.
#[derive(Debug, Clone, PartialEq)]
pub struct PerfSales {
    pub days: u32,
    pub invoices_per_day: u32,
    pub lines_per_invoice: u32,
    pub return_pct: f64,
    pub cancel_pct: f64,
}

struct PerfItem {
    product_id: String,
    unit_id: String,
    sku: String,
    name: String,
    unit_name: String,
    price: i64,
    cost: i64,
}

/// Bảng nghiệp vụ mà [`perf_sales`] chèn thẳng (tạm bỏ trigger `change_log`).
const PERF_TABLES: [&str; 6] = [
    "shifts",
    "invoices",
    "invoice_lines",
    "stock_ledger",
    "sale_returns",
    "sale_return_lines",
];

/// **Chỉ để đo hiệu năng.** Chèn thẳng `days` ngày bán hàng tới hôm nay (giờ máy): mỗi ngày một
/// ca (đã chốt) của máy chính, `invoices_per_day` hoá đơn × `lines_per_invoice` dòng (hàng không
/// cân, đơn vị cơ bản, 1–3 cái), bút toán kho `sale`, `return_pct`% hoá đơn có phiếu trả dòng đầu,
/// `cancel_pct`% hoá đơn bị huỷ (kèm `sale_cancel`). Không qua `checkout`: không cập nhật tồn,
/// giá vốn, sổ quỹ (sổ kho **không** khớp số dư). Một giao dịch; tạm bỏ trigger `change_log` của
/// các bảng trên rồi sinh lại.
pub fn perf_sales(db: &mut Db, p: &PerfSales) -> Result<(), CoreError> {
    if p.days == 0 || p.invoices_per_day == 0 || p.lines_per_invoice == 0 {
        return Err(CoreError::validation(
            "days",
            "số ngày / hoá đơn / dòng phải > 0",
        ));
    }
    let conn = db.conn();
    let device_id: String = conn
        .query_row(
            "SELECT id FROM devices WHERE kind = 'main' AND deleted_at IS NULL \
             ORDER BY created_at LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(CoreError::SetupRequired)?;
    let cashier: Option<String> = conn
        .query_row(
            "SELECT u.id FROM users u JOIN roles r ON r.id = u.role_id \
             WHERE r.code = 'owner' AND u.deleted_at IS NULL ORDER BY u.created_at LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let items: Vec<PerfItem> = {
        let mut stmt = conn.prepare(
            "SELECT p.id, u.id, p.sku, p.name, u.name, u.sale_price, \
                    COALESCE(pc.last_unit_cost, 0) \
             FROM products p \
             JOIN product_units u ON u.product_id = p.id AND u.factor_milli = 1000 \
                  AND u.for_sale = 1 AND u.deleted_at IS NULL \
             LEFT JOIN product_cost pc ON pc.product_id = p.id AND pc.deleted_at IS NULL \
             WHERE p.deleted_at IS NULL AND p.is_weighed = 0 AND u.sale_price > 0 \
             ORDER BY p.sku, u.id",
        )?;
        stmt.query_map([], |r| {
            Ok(PerfItem {
                product_id: r.get(0)?,
                unit_id: r.get(1)?,
                sku: r.get(2)?,
                name: r.get(3)?,
                unit_name: r.get(4)?,
                price: r.get(5)?,
                cost: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?
    };
    if items.is_empty() {
        return Err(CoreError::validation(
            "catalog",
            "Cửa hàng chưa có hàng hoá",
        ));
    }
    let seq: i64 = conn.query_row(
        "SELECT COUNT(*) FROM invoices WHERE code LIKE 'HDP%'",
        [],
        |r| r.get(0),
    )?;
    let today = Local::now().date_naive();
    let first = today - Duration::days(i64::from(p.days) - 1);
    let actor = Actor::system(device_id.clone());
    db.write(&actor, |ctx| {
        let tx = ctx.tx;
        for t in PERF_TABLES {
            tx.execute_batch(&format!(
                "DROP TRIGGER IF EXISTS \"{t}_cl_ins\"; DROP TRIGGER IF EXISTS \"{t}_cl_upd\";"
            ))?;
        }
        let store = ctx.store_id.as_str();
        let mut ins_shift = tx.prepare(
            "INSERT INTO shifts(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, device_id, opened_by, opened_at, opening_cash, closed_by, \
             closed_at, expected_cash, counted_cash, diff) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?3, 0, ?7, ?4, 0, 0, 0)",
        )?;
        let mut ins_inv = tx.prepare(
            "INSERT INTO invoices(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, shift_id, device_id, cashier_id, subtotal, discount, \
             total, paid_cash, paid_transfer, status, cancelled_at) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?5, ?8, ?9, 0, ?9, ?10, ?11, ?12, ?13)",
        )?;
        let mut ins_line = tx.prepare(
            "INSERT INTO invoice_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, invoice_id, product_id, unit_id, sku, product_name, unit_name, \
             factor_milli, qty_milli, base_qty_milli, list_price, unit_price, discount, \
             line_total, alloc_discount, net_total, cost_value, sort) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1000, ?12, ?12, ?13, ?13, \
             ?14, ?15, 0, ?15, ?16, ?17)",
        )?;
        let mut ins_ledger = tx.prepare(
            "INSERT INTO stock_ledger(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, qty_delta_milli, value_delta, kind, ref_type, ref_id, \
             ref_line_id, user_id, device_id) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?5)",
        )?;
        let mut ins_ret = tx.prepare(
            "INSERT INTO sale_returns(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, code, invoice_id, refund_method, total, refund_cash, status, \
             shift_id, device_id, created_by) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 'cash', ?8, ?8, 'completed', ?9, ?5, ?10)",
        )?;
        let mut ins_ret_line = tx.prepare(
            "INSERT INTO sale_return_lines(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, return_id, invoice_line_id, product_id, unit_id, qty_milli, \
             base_qty_milli, amount, cost_value) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11, ?12)",
        )?;

        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut n_inv = seq;
        let mut n_ret = 0i64;
        let per_day = i64::from(p.invoices_per_day);
        let fmt = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Millis, true);
        for d in 0..p.days {
            let day = first + Duration::days(i64::from(d));
            let open: DateTime<Utc> = DateTime::parse_from_rfc3339(&local_utc(day, 7 * 60))
                .expect("giờ hợp lệ")
                .with_timezone(&Utc);
            let s = ctx.stamp();
            let shift_id = new_id();
            ins_shift.execute(params![
                shift_id,
                store,
                fmt(open),
                fmt(open + Duration::minutes(14 * 60 + 30)),
                s.row_version,
                device_id,
                cashier
            ])?;
            for k in 0..per_day {
                let at = open + Duration::milliseconds(30 * 60_000 + k * 14 * 3_600_000 / per_day);
                let at_s = fmt(at);
                let s = ctx.stamp();
                let inv_id = new_id();
                let cancel = rng.chance(p.cancel_pct);
                let ret = !cancel && rng.chance(p.return_pct);
                n_inv += 1;
                let mut lines: Vec<(String, &PerfItem, i64, i64, i64)> = Vec::new();
                let mut total = 0i64;
                for _ in 0..p.lines_per_invoice {
                    let it = &items[rng.range(0, items.len() as i64 - 1) as usize];
                    let qty = rng.range(1, 3) * 1000;
                    let gross = it.price * qty / 1000;
                    let discount = if rng.chance(10.0) { gross / 20 } else { 0 };
                    let cost = it.cost * qty / 1000;
                    total += gross - discount;
                    lines.push((new_id(), it, qty, discount, cost));
                }
                let transfer = rng.chance(20.0);
                ins_inv.execute(params![
                    inv_id,
                    store,
                    at_s,
                    s.row_version,
                    device_id,
                    format!("HDP{n_inv:08}"),
                    shift_id,
                    cashier,
                    total,
                    if transfer { 0 } else { total },
                    if transfer { total } else { 0 },
                    if cancel { "cancelled" } else { "completed" },
                    cancel.then(|| fmt(at + Duration::hours(1)))
                ])?;
                for (i, (line_id, it, qty, discount, cost)) in lines.iter().enumerate() {
                    let gross = it.price * qty / 1000;
                    ins_line.execute(params![
                        line_id,
                        store,
                        at_s,
                        s.row_version,
                        device_id,
                        inv_id,
                        it.product_id,
                        it.unit_id,
                        it.sku,
                        it.name,
                        it.unit_name,
                        qty,
                        it.price,
                        discount,
                        gross - discount,
                        cost,
                        i as i64
                    ])?;
                    ins_ledger.execute(params![
                        new_id(),
                        store,
                        at_s,
                        s.row_version,
                        device_id,
                        it.product_id,
                        -qty,
                        -cost,
                        "sale",
                        "invoice",
                        inv_id,
                        line_id,
                        cashier
                    ])?;
                    if cancel {
                        ins_ledger.execute(params![
                            new_id(),
                            store,
                            fmt(at + Duration::hours(1)),
                            s.row_version,
                            device_id,
                            it.product_id,
                            qty,
                            cost,
                            "sale_cancel",
                            "invoice",
                            inv_id,
                            line_id,
                            cashier
                        ])?;
                    }
                }
                if ret {
                    let (line_id, it, qty, discount, cost) = &lines[0];
                    let amount = it.price * qty / 1000 - discount;
                    let ret_at = fmt(at + Duration::minutes(30));
                    let ret_id = new_id();
                    n_ret += 1;
                    ins_ret.execute(params![
                        ret_id,
                        store,
                        ret_at,
                        s.row_version,
                        device_id,
                        format!("THP{:08}", seq + n_ret),
                        inv_id,
                        amount,
                        shift_id,
                        cashier
                    ])?;
                    let ret_line = new_id();
                    ins_ret_line.execute(params![
                        ret_line,
                        store,
                        ret_at,
                        s.row_version,
                        device_id,
                        ret_id,
                        line_id,
                        it.product_id,
                        it.unit_id,
                        qty,
                        amount,
                        cost
                    ])?;
                    ins_ledger.execute(params![
                        new_id(),
                        store,
                        ret_at,
                        s.row_version,
                        device_id,
                        it.product_id,
                        qty,
                        cost,
                        "sale_return",
                        "sale_return",
                        ret_id,
                        ret_line,
                        cashier
                    ])?;
                }
            }
        }
        regenerate_change_log_triggers(tx)?;
        Ok(())
    })
}
