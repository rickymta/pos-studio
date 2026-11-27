//! Dữ liệu mẫu: nguồn CSV trong `sample-data/` (nhúng sẵn vào bản build) được ghi ra file xlsx
//! theo đúng mẫu nhập, rồi nạp bằng chính bộ nhập Excel ([`super::commit`]).
//!
//! Cột `Hạn dùng` của `ton_dau_ky.csv` ghi dạng tương đối `+Nd` / `-Nd` (số ngày tính từ hôm
//! nay) để file luôn có lô đã hết hạn và lô sắp hết hạn, bất kể nạp vào ngày nào.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};

use super::read::MAX_PRODUCT_ROWS;
use super::template::{
    Cv, S_DANH_MUC, S_DON_VI, S_HANG_HOA, S_KHACH, S_NCC, S_TON, SHEETS, SheetDef, h,
    write_workbook,
};
use super::{ImportReport, commit_bytes};
use crate::auth::roles::actor_is_owner;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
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
