//! Đọc file xlsx thành các dòng có kiểu, kèm lỗi theo từng ô. Không đụng tới DB.

use std::collections::HashMap;
use std::io::Cursor;

use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use chrono::{Datelike, Duration, NaiveDate};
use unicode_normalization::UnicodeNormalization;

use super::ImportIssue;
use super::template::{
    S_DANH_MUC, S_DON_VI, S_HANG_HOA, S_KHACH, S_NCC, S_TON, SHEETS, SheetDef, h,
};
use crate::error::CoreError;

/// Tối đa số dòng của sheet `HangHoa`.
pub(crate) const MAX_PRODUCT_ROWS: usize = 20_000;
const MAX_MONEY: i64 = 1_000_000_000_000;
/// Giới hạn số lượng (milli) để cộng dồn không tràn.
const MAX_MILLI: i64 = 1_000_000_000_000_000;

#[derive(Debug, Clone)]
pub(crate) struct CategoryRow {
    pub row: u32,
    pub bad: bool,
    pub industry: String,
    pub parent: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct SupplierRow {
    pub row: u32,
    pub bad: bool,
    pub code: Option<String>,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub tax_code: Option<String>,
    pub note: String,
    /// Nợ đầu kỳ (> 0); ô trống hoặc 0 là `None`.
    pub opening_debt: Option<i64>,
}

#[derive(Debug, Clone)]
pub(crate) struct CustomerRow {
    pub row: u32,
    pub bad: bool,
    pub code: Option<String>,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub note: String,
    /// Nợ đầu kỳ (> 0); ô trống hoặc 0 là `None`.
    pub opening_debt: Option<i64>,
}

#[derive(Debug, Clone)]
pub(crate) struct ProductRow {
    pub row: u32,
    pub bad: bool,
    pub sku: String,
    pub name: String,
    pub industry: Option<String>,
    pub category: Option<String>,
    pub brand: Option<String>,
    pub base_unit: String,
    pub barcodes: Vec<String>,
    pub sale_price: i64,
    pub cost: Option<i64>,
    pub track_lot: bool,
    pub is_weighed: bool,
    pub plu: Option<String>,
    pub min_stock_milli: i64,
    pub description: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct UnitRow {
    pub row: u32,
    pub bad: bool,
    pub sku: String,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub cost: Option<i64>,
    pub for_sale: bool,
    pub for_purchase: bool,
    pub default_sale: bool,
    pub default_purchase: bool,
    pub barcodes: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct OpeningRow {
    pub row: u32,
    pub bad: bool,
    pub sku: String,
    pub lot_no: Option<String>,
    /// `YYYY-MM-DD`.
    pub expiry: Option<String>,
    pub qty_milli: i64,
    pub unit_cost: i64,
}

#[derive(Debug, Default)]
pub struct ParsedWorkbook {
    pub(crate) categories: Vec<CategoryRow>,
    pub(crate) suppliers: Vec<SupplierRow>,
    pub(crate) customers: Vec<CustomerRow>,
    pub(crate) products: Vec<ProductRow>,
    pub(crate) units: Vec<UnitRow>,
    pub(crate) opening: Vec<OpeningRow>,
    /// Lỗi đọc: thiếu cột, ô sai định dạng, ô bắt buộc trống.
    pub(crate) issues: Vec<ImportIssue>,
}

// ===== Chuẩn hoá và phân tích giá trị ô =====

/// So sánh tiêu đề: NFC, bỏ khoảng trắng thừa, không phân biệt hoa thường.
pub(crate) fn norm_header(s: &str) -> String {
    s.nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn cell_text(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Data::DateTime(dt) => cell_text(&Data::Float(dt.as_f64())),
        Data::Error(e) => format!("{e:?}"),
    }
}

fn is_blank(d: &Data) -> bool {
    cell_text(d).is_empty()
}

/// Số thập phân đã tách: dấu, phần nguyên, phần lẻ (đã bỏ số 0 cuối).
struct Decimal {
    neg: bool,
    int: String,
    frac: String,
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `1.234.567`: nhóm đầu 1–3 chữ số, các nhóm sau đúng 3 chữ số.
fn is_grouped(s: &str) -> bool {
    let mut parts = s.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    if !(1..=3).contains(&first.len()) || !all_digits(first) {
        return false;
    }
    let mut any = false;
    for p in parts {
        any = true;
        if p.len() != 3 || !all_digits(p) {
            return false;
        }
    }
    any
}

/// Số kiểu Việt Nam: `.` ngăn hàng nghìn, `,` là dấu thập phân (`24.000`, `24,5`, `1.234,5`).
/// Dạng kiểu Anh (`1,234.5`) bị từ chối vì mơ hồ.
fn parse_decimal_text(raw: &str) -> Result<Decimal, String> {
    let compact: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{a0}')
        .collect();
    let (neg, body) = match compact.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, compact.strip_prefix('+').unwrap_or(&compact)),
    };
    let bad = || {
        format!(
            "\"{}\" không phải số hợp lệ (dùng dấu chấm ngăn hàng nghìn và dấu phẩy thập phân, ví dụ 1.234,5)",
            raw.trim()
        )
    };
    let (int_part, frac_part): (String, String) = match (body.rfind('.'), body.rfind(',')) {
        (Some(dot), Some(comma)) => {
            if dot > comma {
                return Err(format!(
                    "\"{}\" mơ hồ: hãy viết số theo kiểu Việt Nam (1.234,5) hoặc nhập số thuần",
                    raw.trim()
                ));
            }
            let int = &body[..comma];
            if !is_grouped(int) {
                return Err(bad());
            }
            (int.replace('.', ""), body[comma + 1..].to_string())
        }
        (None, Some(comma)) => {
            if body.matches(',').count() > 1 {
                return Err(bad());
            }
            (body[..comma].to_string(), body[comma + 1..].to_string())
        }
        (Some(dot), None) => {
            if is_grouped(body) {
                (body.replace('.', ""), String::new())
            } else if body.matches('.').count() == 1 {
                (body[..dot].to_string(), body[dot + 1..].to_string())
            } else {
                return Err(bad());
            }
        }
        (None, None) => (body.to_string(), String::new()),
    };
    if !all_digits(&int_part) || !(frac_part.is_empty() || all_digits(&frac_part)) {
        return Err(bad());
    }
    Ok(Decimal {
        neg,
        int: int_part,
        frac: frac_part.trim_end_matches('0').to_string(),
    })
}

/// Tiền (VND): số nguyên; ô trống là `None`.
pub(crate) fn parse_money(d: &Data) -> Result<Option<i64>, String> {
    let int_range = |v: i64| {
        if v.abs() > MAX_MONEY {
            Err("giá trị vượt giới hạn cho phép".to_string())
        } else {
            Ok(Some(v))
        }
    };
    match d {
        Data::Empty => Ok(None),
        Data::Int(i) => int_range(*i),
        Data::Float(f) => {
            if !f.is_finite() || f.abs() > 1e15 {
                return Err("giá trị vượt giới hạn cho phép".into());
            }
            if (f - f.round()).abs() > 1e-9 {
                return Err("tiền phải là số nguyên".into());
            }
            int_range(f.round() as i64)
        }
        Data::DateTime(_) => Err("không phải số".into()),
        other => {
            let t = cell_text(other);
            if t.is_empty() {
                return Ok(None);
            }
            let dec = parse_decimal_text(&t)?;
            if !dec.frac.is_empty() {
                return Err("tiền phải là số nguyên".into());
            }
            let v: i64 = dec
                .int
                .parse()
                .map_err(|_| "giá trị vượt giới hạn cho phép".to_string())?;
            int_range(if dec.neg { -v } else { v })
        }
    }
}

/// Số lượng theo phần nghìn (milli): tối đa 3 chữ số thập phân; ô trống là `None`.
pub(crate) fn parse_milli(d: &Data) -> Result<Option<i64>, String> {
    let range = |v: i64| {
        if v.abs() > MAX_MILLI {
            Err("giá trị vượt giới hạn cho phép".to_string())
        } else {
            Ok(Some(v))
        }
    };
    let too_fine = || "tối đa 3 chữ số thập phân".to_string();
    match d {
        Data::Empty => Ok(None),
        Data::Int(i) => range(i.saturating_mul(1000)),
        Data::Float(f) => {
            if !f.is_finite() || f.abs() > 1e12 {
                return Err("giá trị vượt giới hạn cho phép".into());
            }
            let scaled = f * 1000.0;
            if (scaled - scaled.round()).abs() > 1e-6 {
                return Err(too_fine());
            }
            range(scaled.round() as i64)
        }
        Data::DateTime(_) => Err("không phải số".into()),
        other => {
            let t = cell_text(other);
            if t.is_empty() {
                return Ok(None);
            }
            let dec = parse_decimal_text(&t)?;
            if dec.frac.len() > 3 {
                return Err(too_fine());
            }
            let int: i64 = dec
                .int
                .parse()
                .map_err(|_| "giá trị vượt giới hạn cho phép".to_string())?;
            let frac: i64 = format!("{:0<3}", dec.frac).parse().unwrap_or(0);
            let v = int
                .checked_mul(1000)
                .and_then(|x| x.checked_add(frac))
                .ok_or_else(|| "giá trị vượt giới hạn cho phép".to_string())?;
            range(if dec.neg { -v } else { v })
        }
    }
}

/// `C`, `K`, `Có`, `Không`, `x` hoặc ô trống (`default`).
pub(crate) fn parse_flag(d: &Data, default: bool) -> Result<bool, String> {
    if let Data::Bool(b) = d {
        return Ok(*b);
    }
    let t = cell_text(d);
    if t.is_empty() {
        return Ok(default);
    }
    match norm_header(&t).as_str() {
        "c" | "có" | "co" | "x" | "1" | "true" | "y" | "yes" => Ok(true),
        "k" | "không" | "khong" | "0" | "false" | "n" | "no" => Ok(false),
        _ => Err(format!(
            "\"{t}\" không hợp lệ (chỉ nhận C, K, Có, Không, x hoặc để trống)"
        )),
    }
}

/// Ngày Excel (số), `dd/mm/yyyy` hoặc `yyyy-mm-dd`; trả `YYYY-MM-DD`. Ô trống là `None`.
pub(crate) fn parse_date(d: &Data) -> Result<Option<String>, String> {
    let from_serial = |f: f64| -> Result<Option<String>, String> {
        if !f.is_finite() || !(1.0..2_958_466.0).contains(&f) {
            return Err("ngày Excel không hợp lệ".into());
        }
        let base = NaiveDate::from_ymd_opt(1899, 12, 30).expect("ngày gốc Excel");
        let date = base
            .checked_add_signed(Duration::days(f.floor() as i64))
            .ok_or_else(|| "ngày Excel không hợp lệ".to_string())?;
        Ok(Some(date.format("%Y-%m-%d").to_string()))
    };
    match d {
        Data::Empty => Ok(None),
        Data::DateTime(dt) => from_serial(dt.as_f64()),
        Data::Float(f) => from_serial(*f),
        Data::Int(i) => from_serial(*i as f64),
        other => {
            let t = cell_text(other);
            let t = t.split(['T', ' ']).next().unwrap_or("").trim();
            if t.is_empty() {
                return Ok(None);
            }
            let bad =
                || format!("\"{t}\" không phải ngày hợp lệ (dùng dd/mm/yyyy hoặc yyyy-mm-dd)");
            let date = ["%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y"]
                .iter()
                .find_map(|f| NaiveDate::parse_from_str(t, f).ok())
                .ok_or_else(bad)?;
            if !(1900..=2200).contains(&date.year()) {
                return Err(bad());
            }
            Ok(Some(date.format("%Y-%m-%d").to_string()))
        }
    }
}

fn split_barcodes(s: &str) -> Vec<String> {
    s.split(';')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(String::from)
        .collect()
}

// ===== Đọc một dòng =====

struct Table {
    cols: HashMap<String, usize>,
    /// `(số dòng Excel 1-based, các ô)` của dòng dữ liệu không rỗng.
    rows: Vec<(u32, Vec<Data>)>,
}

struct RowReader<'a> {
    sheet: &'static str,
    row: u32,
    cols: &'a HashMap<String, usize>,
    cells: &'a [Data],
    issues: &'a mut Vec<ImportIssue>,
    bad: bool,
}

impl RowReader<'_> {
    fn cell(&self, header: &str) -> &Data {
        static EMPTY: Data = Data::Empty;
        self.cols
            .get(&norm_header(header))
            .and_then(|i| self.cells.get(*i))
            .unwrap_or(&EMPTY)
    }

    fn fail(&mut self, header: &str, message: impl Into<String>) {
        self.bad = true;
        self.issues.push(ImportIssue {
            sheet: self.sheet.to_string(),
            row: self.row,
            column: Some(header.to_string()),
            message: message.into(),
        });
    }

    fn text(&self, header: &str) -> String {
        cell_text(self.cell(header))
    }

    fn opt_text(&self, header: &str) -> Option<String> {
        Some(self.text(header)).filter(|s| !s.is_empty())
    }

    fn required(&mut self, header: &str) -> String {
        let t = self.text(header);
        if t.is_empty() {
            self.fail(header, "bắt buộc phải có giá trị");
        }
        t
    }

    fn money(&mut self, header: &str) -> Option<i64> {
        match parse_money(self.cell(header)) {
            Ok(v) => v,
            Err(m) => {
                self.fail(header, m);
                None
            }
        }
    }

    fn milli(&mut self, header: &str) -> Option<i64> {
        match parse_milli(self.cell(header)) {
            Ok(v) => v,
            Err(m) => {
                self.fail(header, m);
                None
            }
        }
    }

    fn flag(&mut self, header: &str, default: bool) -> bool {
        match parse_flag(self.cell(header), default) {
            Ok(v) => v,
            Err(m) => {
                self.fail(header, m);
                default
            }
        }
    }

    fn date(&mut self, header: &str) -> Option<String> {
        match parse_date(self.cell(header)) {
            Ok(v) => v,
            Err(m) => {
                self.fail(header, m);
                None
            }
        }
    }
}

/// Đọc từng dòng của `table` bằng `f`, dòng nào `f` đánh dấu lỗi thì gắn `bad`.
fn each_row<T>(
    sheet: &'static str,
    table: &Table,
    issues: &mut Vec<ImportIssue>,
    mut f: impl FnMut(&mut RowReader) -> T,
) -> Vec<(T, u32, bool)> {
    table
        .rows
        .iter()
        .map(|(row, cells)| {
            let mut rr = RowReader {
                sheet,
                row: *row,
                cols: &table.cols,
                cells,
                issues,
                bad: false,
            };
            let v = f(&mut rr);
            (v, *row, rr.bad)
        })
        .collect()
}

fn read_error(what: &str) -> CoreError {
    CoreError::validation("file", what)
}

/// Mở sheet theo tên (bỏ khoảng trắng / hoa thường); sheet vắng hoặc rỗng là `None`.
fn load_table(
    wb: &mut Xlsx<Cursor<&[u8]>>,
    def: &SheetDef,
    issues: &mut Vec<ImportIssue>,
) -> Result<Option<Table>, CoreError> {
    let Some(actual) = wb
        .sheet_names()
        .into_iter()
        .find(|n| norm_header(n) == norm_header(def.name))
    else {
        return Ok(None);
    };
    let range = wb
        .worksheet_range(&actual)
        .map_err(|_| read_error(&format!("không đọc được sheet {}", def.name)))?;
    let Some((start_row, _)) = range.start() else {
        return Ok(None);
    };
    let mut rows = range.rows();
    let Some(header) = rows.next() else {
        return Ok(None);
    };
    let header_row = start_row + 1;
    let mut cols = HashMap::new();
    for (i, cell) in header.iter().enumerate() {
        let key = norm_header(&cell_text(cell));
        if !key.is_empty() {
            cols.entry(key).or_insert(i);
        }
    }
    let mut missing = false;
    for c in def.columns.iter().filter(|c| c.required) {
        if !cols.contains_key(&norm_header(c.header)) {
            missing = true;
            issues.push(ImportIssue {
                sheet: def.name.to_string(),
                row: header_row,
                column: Some(c.header.to_string()),
                message: "thiếu cột bắt buộc".into(),
            });
        }
    }
    if missing {
        return Ok(None);
    }
    let data = rows
        .enumerate()
        .filter(|(_, r)| !r.iter().all(is_blank))
        .map(|(i, r)| (start_row + i as u32 + 2, r.to_vec()))
        .collect();
    Ok(Some(Table { cols, rows: data }))
}

/// Đọc cả file. Lỗi chung của file (không phải xlsx, quá lớn, quá nhiều dòng) trả
/// `VALIDATION_FAILED` ở trường `file`; lỗi theo ô nằm trong `ParsedWorkbook::issues`.
pub fn parse(bytes: &[u8]) -> Result<ParsedWorkbook, CoreError> {
    if bytes.is_empty() {
        return Err(read_error("file rỗng"));
    }
    if bytes.len() > super::MAX_FILE_BYTES {
        return Err(read_error("file quá lớn (tối đa 10 MB)"));
    }
    let mut wb: Xlsx<Cursor<&[u8]>> = open_workbook_from_rs(Cursor::new(bytes))
        .map_err(|_| read_error("không phải file Excel .xlsx hợp lệ"))?;
    let mut out = ParsedWorkbook::default();
    let mut tables: HashMap<&str, Option<Table>> = HashMap::new();
    for def in SHEETS {
        let t = load_table(&mut wb, def, &mut out.issues)?;
        tables.insert(def.name, t);
    }
    if tables.values().all(Option::is_none) && out.issues.is_empty() {
        return Err(read_error(
            "không tìm thấy sheet dữ liệu nào (DanhMuc, NhaCungCap, KhachHang, HangHoa, DonVi, \
             TonDauKy)",
        ));
    }
    if let Some(t) = &tables[S_HANG_HOA]
        && t.rows.len() > MAX_PRODUCT_ROWS
    {
        return Err(read_error("sheet HangHoa tối đa 20.000 dòng"));
    }

    if let Some(t) = &tables[S_DANH_MUC] {
        out.categories = each_row(S_DANH_MUC, t, &mut out.issues, |r| {
            (
                r.required(h::INDUSTRY),
                r.opt_text(h::PARENT),
                r.opt_text(h::CATEGORY),
            )
        })
        .into_iter()
        .map(|((industry, parent, name), row, bad)| CategoryRow {
            row,
            bad,
            industry,
            parent,
            name,
        })
        .collect();
    }

    if let Some(t) = &tables[S_NCC] {
        out.suppliers = each_row(S_NCC, t, &mut out.issues, |r| {
            let debt = r.money(h::SUP_DEBT);
            if debt.is_some_and(|d| d < 0) {
                r.fail(h::SUP_DEBT, "nợ đầu kỳ không được âm");
            }
            SupplierRow {
                row: r.row,
                bad: false,
                code: r.opt_text(h::SUP_CODE),
                name: r.required(h::SUP_NAME),
                phone: r.text(h::SUP_PHONE),
                address: r.text(h::SUP_ADDRESS),
                tax_code: r.opt_text(h::SUP_TAX),
                note: r.text(h::SUP_NOTE),
                opening_debt: debt.filter(|d| *d > 0),
            }
        })
        .into_iter()
        .map(|(mut s, _, bad)| {
            s.bad = bad;
            s
        })
        .collect();
    }

    if let Some(t) = &tables[S_KHACH] {
        out.customers = each_row(S_KHACH, t, &mut out.issues, |r| {
            let debt = r.money(h::CUS_DEBT);
            if debt.is_some_and(|d| d < 0) {
                r.fail(h::CUS_DEBT, "nợ đầu kỳ không được âm");
            }
            CustomerRow {
                row: r.row,
                bad: false,
                code: r.opt_text(h::CUS_CODE),
                name: r.required(h::CUS_NAME),
                phone: r.text(h::CUS_PHONE),
                address: r.text(h::CUS_ADDRESS),
                note: r.text(h::CUS_NOTE),
                opening_debt: debt.filter(|d| *d > 0),
            }
        })
        .into_iter()
        .map(|(mut c, _, bad)| {
            c.bad = bad;
            c
        })
        .collect();
    }

    if let Some(t) = &tables[S_HANG_HOA] {
        out.products = each_row(S_HANG_HOA, t, &mut out.issues, |r| {
            let sale_price = r.money(h::SALE_PRICE);
            if sale_price.is_some_and(|p| p < 0) {
                r.fail(h::SALE_PRICE, "giá không được âm");
            }
            let cost = r.money(h::COST);
            if cost.is_some_and(|p| p < 0) {
                r.fail(h::COST, "giá không được âm");
            }
            let min_stock = r.milli(h::MIN_STOCK);
            if min_stock.is_some_and(|p| p < 0) {
                r.fail(h::MIN_STOCK, "không được âm");
            }
            ProductRow {
                row: r.row,
                bad: false,
                sku: r.required(h::SKU),
                name: r.required(h::NAME),
                industry: r.opt_text(h::INDUSTRY),
                category: r.opt_text(h::CATEGORY),
                brand: r.opt_text(h::BRAND),
                base_unit: r.required(h::BASE_UNIT),
                barcodes: split_barcodes(&r.text(h::BARCODE)),
                sale_price: sale_price.unwrap_or(0),
                cost,
                track_lot: r.flag(h::TRACK_LOT, false),
                is_weighed: r.flag(h::WEIGHED, false),
                plu: r.opt_text(h::PLU),
                min_stock_milli: min_stock.unwrap_or(0),
                description: r.opt_text(h::DESCRIPTION),
                active: r.flag(h::ACTIVE, true),
            }
        })
        .into_iter()
        .map(|(mut p, _, bad)| {
            p.bad = bad;
            p
        })
        .collect();
    }

    if let Some(t) = &tables[S_DON_VI] {
        out.units = each_row(S_DON_VI, t, &mut out.issues, |r| {
            let factor = r.milli(h::FACTOR);
            if factor.is_none() {
                r.fail(h::FACTOR, "bắt buộc phải có giá trị");
            } else if factor.is_some_and(|f| f <= 0) {
                r.fail(h::FACTOR, "phải lớn hơn 0");
            }
            let sale_price = r.money(h::SALE_PRICE);
            if sale_price.is_some_and(|p| p < 0) {
                r.fail(h::SALE_PRICE, "giá không được âm");
            }
            let cost = r.money(h::COST);
            if cost.is_some_and(|p| p < 0) {
                r.fail(h::COST, "giá không được âm");
            }
            UnitRow {
                row: r.row,
                bad: false,
                sku: r.required(h::SKU),
                name: r.required(h::UNIT),
                factor_milli: factor.unwrap_or(0),
                sale_price: sale_price.unwrap_or(0),
                cost,
                for_sale: r.flag(h::FOR_SALE, false),
                for_purchase: r.flag(h::FOR_PURCHASE, false),
                default_sale: r.flag(h::DEFAULT_SALE, false),
                default_purchase: r.flag(h::DEFAULT_PURCHASE, false),
                barcodes: split_barcodes(&r.text(h::BARCODE)),
            }
        })
        .into_iter()
        .map(|(mut u, _, bad)| {
            u.bad = bad;
            u
        })
        .collect();
    }

    if let Some(t) = &tables[S_TON] {
        out.opening = each_row(S_TON, t, &mut out.issues, |r| {
            let qty = r.milli(h::QTY);
            if qty.is_none() {
                r.fail(h::QTY, "bắt buộc phải có giá trị");
            } else if qty.is_some_and(|q| q <= 0) {
                r.fail(h::QTY, "số lượng phải lớn hơn 0");
            }
            let cost = r.money(h::UNIT_COST);
            if cost.is_none() {
                r.fail(h::UNIT_COST, "bắt buộc phải có giá trị");
            } else if cost.is_some_and(|c| c < 0) {
                r.fail(h::UNIT_COST, "giá vốn không được âm");
            }
            OpeningRow {
                row: r.row,
                bad: false,
                sku: r.required(h::SKU),
                lot_no: r.opt_text(h::LOT),
                expiry: r.date(h::EXPIRY),
                qty_milli: qty.unwrap_or(0),
                unit_cost: cost.unwrap_or(0),
            }
        })
        .into_iter()
        .map(|(mut o, _, bad)| {
            o.bad = bad;
            o
        })
        .collect();
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Data {
        Data::String(v.to_string())
    }

    #[test]
    fn money_formats() {
        assert_eq!(parse_money(&Data::Empty), Ok(None));
        assert_eq!(parse_money(&Data::Float(24000.0)), Ok(Some(24_000)));
        assert_eq!(parse_money(&s("24000")), Ok(Some(24_000)));
        assert_eq!(parse_money(&s("24.000")), Ok(Some(24_000)));
        assert_eq!(parse_money(&s("1.234.567")), Ok(Some(1_234_567)));
        assert_eq!(parse_money(&s(" 12 000 ")), Ok(Some(12_000)));
        assert!(parse_money(&s("24,5")).is_err(), "tiền không có phần lẻ");
        assert!(parse_money(&s("1,234.5")).is_err());
        assert!(parse_money(&Data::Float(10.5)).is_err());
        assert!(parse_money(&s("abc")).is_err());
        assert!(parse_money(&s("2000000000000000")).is_err());
    }

    #[test]
    fn quantity_formats() {
        assert_eq!(parse_milli(&s("24.000")), Ok(Some(24_000_000)));
        assert_eq!(parse_milli(&s("24,5")), Ok(Some(24_500)));
        assert_eq!(parse_milli(&s("1.234,5")), Ok(Some(1_234_500)));
        assert_eq!(parse_milli(&s("0,125")), Ok(Some(125)));
        assert_eq!(parse_milli(&s("24.5")), Ok(Some(24_500)));
        assert_eq!(parse_milli(&Data::Float(12.5)), Ok(Some(12_500)));
        assert_eq!(parse_milli(&Data::Int(3)), Ok(Some(3_000)));
        assert!(parse_milli(&s("1,234.5")).is_err());
        assert!(parse_milli(&s("1,0005")).is_err());
        assert!(parse_milli(&Data::Float(0.0004)).is_err());
    }

    #[test]
    fn flags_and_dates() {
        assert_eq!(parse_flag(&s("Có"), false), Ok(true));
        assert_eq!(parse_flag(&s(" k "), true), Ok(false));
        assert_eq!(parse_flag(&s("X"), false), Ok(true));
        assert_eq!(parse_flag(&Data::Empty, true), Ok(true));
        assert!(parse_flag(&s("maybe"), false).is_err());
        assert_eq!(parse_date(&s("31/01/2027")), Ok(Some("2027-01-31".into())));
        assert_eq!(parse_date(&s("2027-01-31")), Ok(Some("2027-01-31".into())));
        assert_eq!(
            parse_date(&Data::Float(46_419.0)),
            Ok(Some("2027-02-01".into()))
        );
        assert!(parse_date(&s("31/02/2027")).is_err());
        assert!(parse_date(&s("1/2/27")).is_err());
    }
}
