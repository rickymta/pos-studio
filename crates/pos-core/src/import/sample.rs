//! Dữ liệu mẫu: nguồn CSV trong `sample-data/` (nhúng sẵn vào bản build) được ghi ra file xlsx
//! theo đúng mẫu nhập, rồi nạp bằng chính bộ nhập Excel ([`super::commit`]).
//!
//! Cột `Hạn dùng` của `ton_dau_ky.csv` ghi dạng tương đối `+Nd` / `-Nd` (số ngày tính từ hôm
//! nay) để file luôn có lô đã hết hạn và lô sắp hết hạn, bất kể nạp vào ngày nào.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};

use super::template::{
    Cv, S_DANH_MUC, S_DON_VI, S_HANG_HOA, S_KHACH, S_NCC, S_TON, SHEETS, SheetDef, h,
    write_workbook,
};
use super::{ImportReport, commit_bytes};
use crate::auth::roles::actor_is_owner;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;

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
