//! Xuất báo cáo ra Excel (spec 7.10, T11): một sheet mỗi bảng, tiêu đề tiếng Việt, khoảng ngày,
//! bộ lọc, giờ xuất, dòng **Tổng**. Tiền `#,##0`, số lượng nguyên `#,##0` / lẻ `#,##0.0##`, phần
//! trăm `0.0%`, ngày là ngày Excel thật `dd/mm/yyyy`.
//!
//! Mỗi hàm gọi đúng hàm báo cáo JSON (cùng quyền, cùng lọc trường): thiếu quyền thì **không có
//! cột** đó (không phải cột trống). Danh sách lấy đủ (không phân trang).

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{Connection, OptionalExtension};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatBorder, Workbook, Worksheet};

use super::debts::{DebtQuery, Party, debt_report};
use super::movement::{MovementQuery, Qv, movement_report};
use super::overview::low_stock;
use super::products::{ProductGroup, ProductSort, ProductsQuery, products_report};
use super::range::{DateRange, Group, ReportClock};
use super::sales::{PartyRow, SalesQuery, sales_report};
use super::shifts::{ShiftReportQuery, shift_report};
use super::{SalesFilter, SalesTotals, read_tx};
use crate::auth::Actor;
use crate::error::CoreError;
use crate::import::template::header_format;
use crate::inventory::costing::round_div;
use crate::inventory::settings;
use crate::inventory::stock::expiring_lots;

/// Định dạng số của một cột. Ô trống của dòng Tổng lấy định dạng (viền, đậm) theo cột.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColKind {
    Text,
    Date,
    /// VND, `#,##0`.
    Money,
    /// Số lượng / số đếm: nguyên `#,##0`, lẻ `#,##0.0##`.
    Qty,
    /// `0.0%`.
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Col {
    pub header: &'static str,
    pub width: f64,
    pub kind: ColKind,
}

const fn col(header: &'static str, width: f64, kind: ColKind) -> Col {
    Col {
        header,
        width,
        kind,
    }
}

const fn money(header: &'static str) -> Col {
    col(header, 15.0, ColKind::Money)
}

const fn qty(header: &'static str) -> Col {
    col(header, 11.0, ColKind::Qty)
}

const fn text(header: &'static str, width: f64) -> Col {
    col(header, width, ColKind::Text)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cell {
    Empty,
    Text(String),
    Date(NaiveDate),
    Int(i64),
    /// Phần nghìn đơn vị (`qty_milli`).
    Milli(i64),
    /// Phần vạn (`margin_bp`).
    Bp(i64),
}

impl Cell {
    fn text(s: impl Into<String>) -> Cell {
        let s = s.into();
        if s.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(s)
        }
    }

    fn opt_int(v: Option<i64>) -> Cell {
        v.map_or(Cell::Empty, Cell::Int)
    }
}

/// Một bảng của sheet: tiêu đề nhỏ (tuỳ chọn), dòng tiêu đề cột, dữ liệu, dòng Tổng.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Table {
    pub heading: Option<String>,
    pub cols: Vec<Col>,
    pub rows: Vec<Vec<Cell>>,
    pub totals: Option<Vec<Cell>>,
}

/// Một sheet: tiêu đề (dòng 1), phụ đề (từ dòng 2), một dòng trống, rồi các bảng. Sheet chỉ có
/// một bảng thì cố định dưới dòng tiêu đề cột và có autofilter.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sheet {
    pub name: &'static str,
    pub title: String,
    pub subtitle: Vec<String>,
    pub tables: Vec<Table>,
}

#[derive(Clone, Copy)]
enum NumFmt {
    Text = 0,
    Date = 1,
    Int = 2,
    Frac = 3,
    Pct = 4,
}

fn num_fmt(kind: ColKind, cell: &Cell) -> NumFmt {
    match cell {
        Cell::Text(_) => NumFmt::Text,
        Cell::Date(_) => NumFmt::Date,
        Cell::Int(_) => NumFmt::Int,
        Cell::Milli(m) if m % 1000 == 0 => NumFmt::Int,
        Cell::Milli(_) => NumFmt::Frac,
        Cell::Bp(_) => NumFmt::Pct,
        Cell::Empty => match kind {
            ColKind::Text => NumFmt::Text,
            ColKind::Date => NumFmt::Date,
            ColKind::Money | ColKind::Qty => NumFmt::Int,
            ColKind::Percent => NumFmt::Pct,
        },
    }
}

/// Mã định dạng số của Excel theo [`NumFmt`].
const NUM_FORMATS: [&str; 5] = ["General", "dd/mm/yyyy", "#,##0", "#,##0.0##", "0.0%"];

struct Formats {
    title: Format,
    subtitle: Format,
    heading: Format,
    header: Format,
    /// `[định dạng số][0 = thường, 1 = dòng Tổng]`.
    cells: Vec<[Format; 2]>,
}

impl Formats {
    fn new() -> Formats {
        let cells = NUM_FORMATS
            .iter()
            .map(|code| {
                let base = Format::new().set_num_format(*code);
                let total = base.clone().set_bold().set_border_top(FormatBorder::Thin);
                [base, total]
            })
            .collect();
        Formats {
            title: Format::new().set_bold().set_font_size(14.0),
            subtitle: Format::new().set_italic(),
            heading: Format::new().set_bold().set_font_size(12.0),
            header: header_format(),
            cells,
        }
    }

    fn cell(&self, f: NumFmt, total: bool) -> &Format {
        &self.cells[f as usize][usize::from(total)]
    }
}

fn write_row(ws: &mut Worksheet, f: &Formats, row: u32, cols: &[Col], cells: &[Cell], total: bool) {
    for (c, column) in cols.iter().enumerate() {
        let cell = cells.get(c).unwrap_or(&Cell::Empty);
        let fmt = f.cell(num_fmt(column.kind, cell), total);
        let c = c as u16;
        // Lỗi của rust_xlsxwriter chỉ khi vượt giới hạn dòng / cột của Excel hoặc chuỗi quá dài.
        let _ = match cell {
            Cell::Empty if total => ws.write_blank(row, c, fmt).map(|_| ()),
            Cell::Empty => Ok(()),
            Cell::Text(s) => ws.write_string_with_format(row, c, s, fmt).map(|_| ()),
            Cell::Date(d) => {
                let dt = ExcelDateTime::from_ymd(
                    u16::try_from(chrono::Datelike::year(d)).unwrap_or(1900),
                    chrono::Datelike::month(d) as u8,
                    chrono::Datelike::day(d) as u8,
                );
                match dt {
                    Ok(dt) => ws.write_datetime_with_format(row, c, &dt, fmt).map(|_| ()),
                    Err(_) => ws
                        .write_string_with_format(row, c, dmy(*d), fmt)
                        .map(|_| ()),
                }
            }
            Cell::Int(n) => ws
                .write_number_with_format(row, c, *n as f64, fmt)
                .map(|_| ()),
            Cell::Milli(m) => ws
                .write_number_with_format(row, c, *m as f64 / 1000.0, fmt)
                .map(|_| ()),
            Cell::Bp(b) => ws
                .write_number_with_format(row, c, *b as f64 / 10_000.0, fmt)
                .map(|_| ()),
        };
    }
}

/// Ghi các sheet ra file `.xlsx` trong bộ nhớ.
pub(crate) fn write(sheets: &[Sheet]) -> Vec<u8> {
    let mut wb = Workbook::new();
    let f = Formats::new();
    for sheet in sheets {
        let ws = wb.add_worksheet();
        let _ = ws.set_name(sheet.name);
        let _ = ws.write_string_with_format(0, 0, &sheet.title, &f.title);
        for (i, line) in sheet.subtitle.iter().enumerate() {
            let _ = ws.write_string_with_format(1 + i as u32, 0, line, &f.subtitle);
        }
        let ncols = sheet.tables.iter().map(|t| t.cols.len()).max().unwrap_or(0);
        for c in 0..ncols {
            let width = sheet
                .tables
                .iter()
                .filter_map(|t| t.cols.get(c).map(|col| col.width))
                .fold(8.0, f64::max);
            let _ = ws.set_column_width(c as u16, width);
        }
        let single = sheet.tables.len() == 1;
        let mut row = sheet.subtitle.len() as u32 + 2;
        for (i, t) in sheet.tables.iter().enumerate() {
            if i > 0 {
                row += 1;
            }
            if let Some(h) = &t.heading {
                let _ = ws.write_string_with_format(row, 0, h, &f.heading);
                row += 1;
            }
            let header_row = row;
            for (c, column) in t.cols.iter().enumerate() {
                let _ = ws.write_string_with_format(row, c as u16, column.header, &f.header);
            }
            let _ = ws.set_row_height(row, 30);
            row += 1;
            for cells in &t.rows {
                write_row(ws, &f, row, &t.cols, cells, false);
                row += 1;
            }
            let last_data = row - 1;
            if let Some(cells) = &t.totals {
                write_row(ws, &f, row, &t.cols, cells, true);
                row += 1;
            }
            if single && !t.cols.is_empty() {
                let _ = ws.set_freeze_panes(header_row + 1, 0);
                let _ = ws.autofilter(header_row, 0, last_data, t.cols.len() as u16 - 1);
            }
        }
    }
    wb.save_to_buffer().expect("ghi xlsx vào bộ nhớ")
}

// ===== Phụ đề =====

fn dmy(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

/// "ngày 03/11/2026" / "từ 01/11/2026 đến 30/11/2026".
fn range_phrase(r: &DateRange) -> String {
    if r.from == r.to {
        format!("ngày {}", dmy(r.from))
    } else {
        format!("từ {} đến {}", dmy(r.from), dmy(r.to))
    }
}

/// "Ngày 03/11/2026" / "Từ 01/11/2026 đến 30/11/2026".
fn range_line(r: &DateRange) -> String {
    let p = range_phrase(r);
    let mut chars = p.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Giờ máy của một mốc UTC ISO.
fn local_dt(clock: &ReportClock, utc_iso: &str) -> Option<NaiveDateTime> {
    let at = DateTime::parse_from_rfc3339(utc_iso).ok()?.naive_utc();
    Some(at + Duration::minutes(i64::from(clock.offset_minutes)))
}

fn local_hm(clock: &ReportClock, utc_iso: &str) -> String {
    local_dt(clock, utc_iso).map_or_else(String::new, |t| t.format("%d/%m/%Y %H:%M").to_string())
}

fn name_of(conn: &Connection, sql: &str, id: &str) -> Result<String, CoreError> {
    Ok(conn
        .query_row(sql, [id], |r| r.get::<_, String>(0))
        .optional()?
        .unwrap_or_else(|| id.to_string()))
}

fn user_name(conn: &Connection, id: &str) -> Result<String, CoreError> {
    name_of(conn, "SELECT display_name FROM users WHERE id = ?1", id)
}

fn device_name(conn: &Connection, id: &str) -> Result<String, CoreError> {
    name_of(conn, "SELECT name FROM devices WHERE id = ?1", id)
}

/// "Xuất lúc 30/11/2026 21:05 — Chủ cửa hàng".
fn exported_line(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
) -> Result<String, CoreError> {
    let now = Utc::now().naive_utc() + Duration::minutes(i64::from(clock.offset_minutes));
    let who = match &actor.user_id {
        Some(id) => user_name(conn, id)?,
        None => "Hệ thống".to_string(),
    };
    Ok(format!("Xuất lúc {} — {who}", now.format("%d/%m/%Y %H:%M")))
}

fn some_trimmed(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// "Lọc: ca …; thu ngân …; quầy …; danh mục …" hoặc `None` khi không lọc.
fn filter_line(
    conn: &Connection,
    clock: &ReportClock,
    f: &SalesFilter,
    extra: &[String],
) -> Result<Option<String>, CoreError> {
    let mut parts = Vec::new();
    if let Some(id) = some_trimmed(&f.shift_id) {
        let shift: Option<(Option<String>, String)> = conn
            .query_row(
                "SELECT d.name, s.opened_at FROM shifts s \
                 LEFT JOIN devices d ON d.id = s.device_id WHERE s.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        parts.push(match shift {
            Some((device, opened)) => format!(
                "ca {} mở {}",
                device.unwrap_or_default(),
                local_hm(clock, &opened)
            ),
            None => format!("ca {id}"),
        });
    }
    if let Some(id) = some_trimmed(&f.cashier_id) {
        parts.push(format!("thu ngân {}", user_name(conn, id)?));
    }
    if let Some(id) = some_trimmed(&f.device_id) {
        parts.push(format!("quầy {}", device_name(conn, id)?));
    }
    if let Some(id) = some_trimmed(&f.category_id) {
        let name = name_of(conn, "SELECT name FROM categories WHERE id = ?1", id)?;
        parts.push(format!("danh mục {name} (gồm danh mục con)"));
    }
    parts.extend(extra.iter().cloned());
    Ok((!parts.is_empty()).then(|| format!("Lọc: {}", parts.join("; "))))
}

fn search_part(q: &Option<String>) -> Vec<String> {
    some_trimmed(q)
        .map(|s| vec![format!("tìm \"{s}\"")])
        .unwrap_or_default()
}

fn margin(profit: i64, net: i64) -> Cell {
    if net == 0 {
        Cell::Empty
    } else {
        Cell::Bp(round_div(i128::from(profit) * 10_000, i128::from(net)))
    }
}

// ===== Doanh thu =====

const SALES_COLS: [Col; 7] = [
    qty("Số hoá đơn"),
    money("Tiền hàng"),
    money("Giảm giá"),
    money("Doanh thu"),
    qty("Số phiếu trả"),
    money("Trả hàng"),
    money("Doanh thu thuần"),
];

const PROFIT_COLS: [Col; 3] = [
    money("Giá vốn"),
    money("Lợi nhuận gộp"),
    col("Tỉ suất lợi nhuận", 11.0, ColKind::Percent),
];

fn sales_cols(lead: &[Col], with_profit: bool) -> Vec<Col> {
    let mut cols = lead.to_vec();
    cols.extend(SALES_COLS);
    if with_profit {
        cols.extend(PROFIT_COLS);
    }
    cols
}

fn totals_cells(t: &SalesTotals) -> Vec<Cell> {
    let mut cells = vec![
        Cell::Int(t.invoice_count),
        Cell::Int(t.gross),
        Cell::Int(t.discount),
        Cell::Int(t.sales),
        Cell::Int(t.return_count),
        Cell::Int(t.returns),
        Cell::Int(t.net),
    ];
    if let (Some(cogs), Some(profit)) = (t.cogs, t.profit) {
        cells.extend([Cell::Int(cogs), Cell::Int(profit), margin(profit, t.net)]);
    }
    cells
}

fn with_lead(lead: Vec<Cell>, rest: Vec<Cell>) -> Vec<Cell> {
    let mut cells = lead;
    cells.extend(rest);
    cells
}

fn group_label(g: Group) -> &'static str {
    match g {
        Group::Day => "theo ngày",
        Group::Week => "theo tuần (thứ Hai đầu tuần)",
        Group::Month => "theo tháng",
    }
}

fn party_table(heading: &str, lead: &'static str, rows: &[PartyRow], t: &SalesTotals) -> Table {
    let with_profit = t.cogs.is_some();
    Table {
        heading: Some(heading.to_string()),
        cols: sales_cols(&[text(lead, 24.0)], with_profit),
        rows: rows
            .iter()
            .map(|p| with_lead(vec![Cell::text(p.name.clone())], totals_cells(&p.totals)))
            .collect(),
        totals: Some(with_lead(vec![Cell::text("Tổng")], totals_cells(t))),
    }
}

/// Báo cáo doanh thu: sheet `TongHop` (tổng, theo phương thức thanh toán, theo thu ngân, theo
/// quầy) và `TheoKy`. Cần `report.sales`; cột giá vốn / lợi nhuận / tỉ suất chỉ khi có
/// `report.profit`.
pub fn sales_xlsx(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &SalesQuery,
) -> Result<Vec<u8>, CoreError> {
    read_tx(conn, |conn| {
        let r = sales_report(conn, actor, clock, q)?;
        let t = &r.totals;
        let with_profit = t.cogs.is_some();
        let mut subtitle = vec![format!(
            "{}, {}",
            range_line(&q.range),
            group_label(q.group)
        )];
        subtitle.extend(filter_line(conn, clock, &q.filter, &[])?);
        subtitle.push(exported_line(conn, actor, clock)?);

        let kv = |k: &str, v: Cell| vec![Cell::text(k), v];
        let mut summary = vec![
            kv("Số hoá đơn", Cell::Int(t.invoice_count)),
            kv("Tiền hàng", Cell::Int(t.gross)),
            kv("Giảm giá", Cell::Int(t.discount)),
            kv("Doanh thu", Cell::Int(t.sales)),
            kv("Số phiếu trả", Cell::Int(t.return_count)),
            kv("Trả hàng", Cell::Int(t.returns)),
            kv("Doanh thu thuần", Cell::Int(t.net)),
        ];
        if let (Some(cogs), Some(profit)) = (t.cogs, t.profit) {
            summary.push(kv("Giá vốn", Cell::Int(cogs)));
            summary.push(kv("Lợi nhuận gộp", Cell::Int(profit)));
            summary.push(kv("Tỉ suất lợi nhuận", margin(profit, t.net)));
        }
        let mut tables = vec![Table {
            heading: Some("Tổng hợp".into()),
            cols: vec![text("Chỉ tiêu", 24.0), money("Giá trị")],
            rows: summary,
            totals: None,
        }];
        if let Some(p) = &r.payments {
            let row = |name: &str, paid: i64, refund: i64| {
                vec![
                    Cell::text(name),
                    Cell::Int(paid),
                    Cell::Int(refund),
                    Cell::Int(paid - refund),
                ]
            };
            let (paid, refund) = (
                p.cash + p.transfer + p.debt,
                p.refund_cash + p.refund_transfer + p.refund_debt,
            );
            tables.push(Table {
                heading: Some("Theo phương thức thanh toán".into()),
                cols: vec![
                    text("Phương thức", 24.0),
                    money("Thu khi bán"),
                    money("Hoàn khi trả hàng"),
                    money("Còn lại"),
                ],
                rows: vec![
                    row("Tiền mặt", p.cash, p.refund_cash),
                    row("Chuyển khoản", p.transfer, p.refund_transfer),
                    row("Ghi nợ", p.debt, p.refund_debt),
                ],
                totals: Some(row("Tổng", paid, refund)),
            });
        }
        tables.push(party_table("Theo thu ngân", "Thu ngân", &r.by_cashier, t));
        tables.push(party_table("Theo quầy", "Quầy", &r.by_device, t));

        let lead: Vec<Col> = match q.group {
            Group::Day => vec![col("Ngày", 12.0, ColKind::Date)],
            Group::Week | Group::Month => vec![
                col("Từ ngày", 12.0, ColKind::Date),
                col("Đến ngày", 12.0, ColKind::Date),
            ],
        };
        let total_lead = match q.group {
            Group::Day => vec![Cell::text("Tổng")],
            Group::Week | Group::Month => vec![Cell::text("Tổng"), Cell::Empty],
        };
        let series = Table {
            heading: None,
            rows: r
                .series
                .iter()
                .map(|p| {
                    let lead = match q.group {
                        Group::Day => vec![Cell::Date(p.period.start)],
                        Group::Week | Group::Month => {
                            vec![Cell::Date(p.period.start), Cell::Date(p.period.end)]
                        }
                    };
                    with_lead(lead, totals_cells(&p.totals))
                })
                .collect(),
            cols: sales_cols(&lead, with_profit),
            totals: Some(with_lead(total_lead, totals_cells(t))),
        };
        Ok(write(&[
            Sheet {
                name: "TongHop",
                title: "Báo cáo doanh thu".into(),
                subtitle: subtitle.clone(),
                tables,
            },
            Sheet {
                name: "TheoKy",
                title: format!("Doanh thu {}", group_label(q.group)),
                subtitle,
                tables: vec![series],
            },
        ]))
    })
}

// ===== Hàng bán chạy =====

/// Hàng bán chạy (sheet `HangBanChay`), mọi dòng (không giới hạn). Cần `report.sales`; cột giá
/// vốn / lợi nhuận / tỉ suất chỉ khi có `report.profit` (`sort = profit` cần quyền đó).
pub fn products_xlsx(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &ProductsQuery,
) -> Result<Vec<u8>, CoreError> {
    let q = ProductsQuery {
        limit: 0,
        ..q.clone()
    };
    read_tx(conn, |conn| {
        let r = products_report(conn, actor, clock, &q)?;
        let with_profit = r.totals.cogs.is_some();
        let by_product = q.group == ProductGroup::Product;
        let sort = match q.sort {
            ProductSort::Qty => "số lượng",
            ProductSort::Revenue => "doanh thu thuần",
            ProductSort::Profit => "lợi nhuận gộp",
        };
        let mut subtitle = vec![format!(
            "{}, {}, sắp theo {sort}",
            range_line(&q.range),
            if by_product {
                "theo hàng"
            } else {
                "theo danh mục"
            }
        )];
        subtitle.extend(filter_line(conn, clock, &q.filter, &search_part(&q.q))?);
        subtitle.push(exported_line(conn, actor, clock)?);

        let mut cols = if by_product {
            vec![
                text("Mã hàng", 14.0),
                text("Tên hàng", 36.0),
                text("ĐVT", 9.0),
                qty("SL bán"),
                qty("SL trả"),
                qty("SL thuần"),
            ]
        } else {
            vec![text("Danh mục", 30.0)]
        };
        cols.extend([
            money("Doanh thu"),
            money("Trả hàng"),
            money("Doanh thu thuần"),
        ]);
        if with_profit {
            cols.extend(PROFIT_COLS);
        }
        let money_cells = |sales: i64, returns: i64, net: i64, cogs: Option<i64>| {
            let mut cells = vec![Cell::Int(sales), Cell::Int(returns), Cell::Int(net)];
            if let Some(cogs) = cogs {
                cells.extend([
                    Cell::Int(cogs),
                    Cell::Int(net - cogs),
                    margin(net - cogs, net),
                ]);
            }
            cells
        };
        let rows: Vec<Vec<Cell>> = r
            .rows
            .iter()
            .map(|p| {
                let lead = if by_product {
                    vec![
                        Cell::text(p.sku.clone().unwrap_or_default()),
                        Cell::text(p.name.clone()),
                        Cell::text(p.base_unit.clone().unwrap_or_default()),
                        Cell::Milli(p.sold_milli),
                        Cell::Milli(p.returned_milli),
                        Cell::Milli(p.net_milli),
                    ]
                } else {
                    vec![Cell::text(p.name.clone())]
                };
                with_lead(lead, money_cells(p.sales, p.returns, p.net, p.cogs))
            })
            .collect();
        // Tổng của các dòng (bằng tổng báo cáo khi không tìm); số lượng khác đơn vị nên bỏ.
        let sum = |f: fn(&super::products::ProductRow) -> i64| r.rows.iter().map(f).sum::<i64>();
        let cogs = with_profit.then(|| sum(|p| p.cogs.unwrap_or(0)));
        let lead = if by_product {
            vec![
                Cell::text("Tổng"),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
            ]
        } else {
            vec![Cell::text("Tổng")]
        };
        let totals = with_lead(
            lead,
            money_cells(sum(|p| p.sales), sum(|p| p.returns), sum(|p| p.net), cogs),
        );
        Ok(write(&[Sheet {
            name: "HangBanChay",
            title: "Hàng bán chạy".into(),
            subtitle,
            tables: vec![Table {
                heading: None,
                cols,
                rows,
                totals: Some(totals),
            }],
        }]))
    })
}

// ===== Xuất nhập tồn =====

/// `(cột số lượng, cột giá trị)` theo thứ tự của [`MovementRow`](super::movement::MovementRow).
const MOVEMENT_COLS: [(&str, &str); 6] = [
    ("Tồn đầu kỳ", "Giá trị đầu kỳ"),
    ("Nhập", "Giá trị nhập"),
    ("Trả NCC", "Giá trị trả NCC"),
    ("Bán", "Giá vốn bán"),
    ("Khách trả", "Giá trị khách trả"),
    ("Kiểm kho", "Giá trị kiểm kho"),
];

fn qv_cells(cells: &mut Vec<Cell>, v: &Qv, with_cost: bool, with_qty: bool) {
    cells.push(if with_qty {
        Cell::Milli(v.qty_milli)
    } else {
        Cell::Empty
    });
    if with_cost {
        cells.push(Cell::opt_int(v.value));
    }
}

/// Xuất nhập tồn (sheet `XuatNhapTon`, mọi hàng), hàng dưới mức tối thiểu (`DuoiDinhMuc`) và lô
/// đã / sắp hết hạn (`HanDung`) tính tới hiện tại, toàn cửa hàng. Cần `product.view`; cột giá trị
/// chỉ khi có `product.view_cost`.
pub fn movement_xlsx(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &MovementQuery,
) -> Result<Vec<u8>, CoreError> {
    let q = MovementQuery {
        cursor: None,
        limit: 0,
        ..q.clone()
    };
    read_tx(conn, |conn| {
        let r = movement_report(conn, actor, clock, &q)?;
        let with_cost = r.totals.cost_adjust.is_some();
        let exported = exported_line(conn, actor, clock)?;
        let mut subtitle = vec![format!(
            "{}, số lượng theo đơn vị cơ bản",
            range_line(&q.range)
        )];
        let f = SalesFilter {
            category_id: q.category_id.clone(),
            ..SalesFilter::default()
        };
        let mut extra = search_part(&q.q);
        if !q.only_active {
            extra.push("cả hàng không phát sinh".into());
        }
        subtitle.extend(filter_line(conn, clock, &f, &extra)?);
        subtitle.push(exported.clone());

        let mut cols = vec![
            text("Mã hàng", 14.0),
            text("Tên hàng", 36.0),
            text("ĐVT", 9.0),
        ];
        for (q_header, v_header) in MOVEMENT_COLS {
            cols.push(qty(q_header));
            if with_cost {
                cols.push(money(v_header));
            }
        }
        if with_cost {
            cols.push(money("Điều chỉnh giá vốn"));
        }
        cols.push(qty("Tồn cuối kỳ"));
        if with_cost {
            cols.push(money("Giá trị cuối kỳ"));
        }
        let cells_of = |lead: Vec<Cell>,
                        parts: [&Qv; 6],
                        cost_adjust: Option<i64>,
                        closing: &Qv,
                        with_qty: bool| {
            let mut cells = lead;
            for p in parts {
                qv_cells(&mut cells, p, with_cost, with_qty);
            }
            if with_cost {
                cells.push(Cell::opt_int(cost_adjust));
            }
            qv_cells(&mut cells, closing, with_cost, with_qty);
            cells
        };
        let rows = r
            .page
            .items
            .iter()
            .map(|m| {
                cells_of(
                    vec![
                        Cell::text(m.sku.clone()),
                        Cell::text(m.name.clone()),
                        Cell::text(m.base_unit.clone()),
                    ],
                    [
                        &m.opening,
                        &m.purchase,
                        &m.purchase_return,
                        &m.sale,
                        &m.sale_return,
                        &m.adjust,
                    ],
                    m.cost_adjust,
                    &m.closing,
                    true,
                )
            })
            .collect();
        let t = &r.totals;
        // Số lượng của các hàng khác đơn vị không cộng được: dòng Tổng chỉ có giá trị.
        let totals = cells_of(
            vec![Cell::text("Tổng"), Cell::Empty, Cell::Empty],
            [
                &t.opening,
                &t.purchase,
                &t.purchase_return,
                &t.sale,
                &t.sale_return,
                &t.adjust,
            ],
            t.cost_adjust,
            &t.closing,
            false,
        );

        // Cảnh báo tính tới hiện tại, toàn cửa hàng.
        let now_line = "Toàn cửa hàng, tính tới lúc xuất".to_string();
        let low = low_stock(conn, with_cost, usize::MAX)?;
        let mut low_cols = vec![
            text("Mã hàng", 14.0),
            text("Tên hàng", 36.0),
            text("ĐVT", 9.0),
            qty("Tồn kho"),
            qty("Tồn tối thiểu"),
            qty("Còn thiếu"),
        ];
        if with_cost {
            low_cols.push(money("Giá trị tồn"));
        }
        let low_rows = low
            .top
            .iter()
            .map(|s| {
                let mut cells = vec![
                    Cell::text(s.sku.clone()),
                    Cell::text(s.name.clone()),
                    Cell::text(s.base_unit.clone()),
                    Cell::Milli(s.qty_milli),
                    Cell::Milli(s.min_stock_milli),
                    Cell::Milli(s.min_stock_milli - s.qty_milli),
                ];
                if with_cost {
                    cells.push(Cell::opt_int(s.value));
                }
                cells
            })
            .collect();

        let threshold = settings::get_conn(conn).expiry_warning_days;
        let lots = expiring_lots(conn, threshold, true, clock.today)?;
        let lot_rows = lots
            .iter()
            .map(|l| {
                let expiry = NaiveDate::parse_from_str(&l.expiry_date, "%Y-%m-%d")
                    .map_or_else(|_| Cell::text(l.expiry_date.clone()), Cell::Date);
                let status = match l.days_left {
                    d if d < 0 => "Đã hết hạn",
                    0 => "Hết hạn hôm nay",
                    _ => "Sắp hết hạn",
                };
                vec![
                    Cell::text(l.sku.clone()),
                    Cell::text(l.name.clone()),
                    Cell::text(l.lot_no.clone().unwrap_or_default()),
                    expiry,
                    Cell::Int(l.days_left),
                    Cell::Milli(l.qty_milli),
                    Cell::text(l.base_unit.clone()),
                    Cell::text(status),
                ]
            })
            .collect();

        Ok(write(&[
            Sheet {
                name: "XuatNhapTon",
                title: "Báo cáo xuất – nhập – tồn".into(),
                subtitle,
                tables: vec![Table {
                    heading: None,
                    cols,
                    rows,
                    totals: Some(totals),
                }],
            },
            Sheet {
                name: "DuoiDinhMuc",
                title: "Hàng dưới mức tồn tối thiểu".into(),
                subtitle: vec![now_line.clone(), exported.clone()],
                tables: vec![Table {
                    heading: None,
                    cols: low_cols,
                    rows: low_rows,
                    totals: None,
                }],
            },
            Sheet {
                name: "HanDung",
                title: "Lô đã / sắp hết hạn".into(),
                subtitle: vec![
                    format!(
                        "{now_line}: lô còn tồn đã hết hạn hoặc hết hạn trong {threshold} ngày tới"
                    ),
                    exported,
                ],
                tables: vec![Table {
                    heading: None,
                    cols: vec![
                        text("Mã hàng", 14.0),
                        text("Tên hàng", 36.0),
                        text("Số lô", 14.0),
                        col("Hạn dùng", 12.0, ColKind::Date),
                        qty("Còn (ngày)"),
                        qty("Tồn lô"),
                        text("ĐVT", 9.0),
                        text("Tình trạng", 16.0),
                    ],
                    rows: lot_rows,
                    totals: None,
                }],
            },
        ]))
    })
}

// ===== Công nợ =====

/// Công nợ khách (sheet `CongNoKhach`) hoặc NCC (`CongNoNCC`): đầu kỳ, phát sinh tăng / giảm,
/// cuối kỳ. Cần `partner.view` (NCC cần thêm `product.view_cost`).
pub fn debts_xlsx(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &DebtQuery,
) -> Result<Vec<u8>, CoreError> {
    read_tx(conn, |conn| {
        let r = debt_report(conn, actor, clock, q)?;
        let (name, title, who, sign) = match q.party {
            Party::Customer => (
                "CongNoKhach",
                "Công nợ khách hàng",
                "Mã khách",
                "Số dương: khách nợ cửa hàng",
            ),
            Party::Supplier => (
                "CongNoNCC",
                "Công nợ nhà cung cấp",
                "Mã NCC",
                "Số dương: cửa hàng nợ nhà cung cấp",
            ),
        };
        let mut extra = search_part(&q.q);
        if !q.only_nonzero {
            extra.push("cả đối tác không có số dư / phát sinh".into());
        }
        let mut subtitle = vec![format!("{}. {sign}", range_line(&q.range))];
        subtitle.extend(filter_line(conn, clock, &SalesFilter::default(), &extra)?);
        subtitle.push(exported_line(conn, actor, clock)?);
        let rows = r
            .rows
            .iter()
            .map(|d| {
                vec![
                    Cell::text(d.code.clone()),
                    Cell::text(d.name.clone()),
                    Cell::text(d.phone.clone()),
                    Cell::Int(d.opening),
                    Cell::Int(d.increase),
                    Cell::Int(d.decrease),
                    Cell::Int(d.closing),
                    d.last_activity_at
                        .as_deref()
                        .and_then(|at| local_dt(clock, at))
                        .map_or(Cell::Empty, |t| Cell::Date(t.date())),
                ]
            })
            .collect();
        let t = &r.totals;
        Ok(write(&[Sheet {
            name,
            title: title.into(),
            subtitle,
            tables: vec![Table {
                heading: None,
                cols: vec![
                    text(who, 12.0),
                    text("Tên", 30.0),
                    text("Điện thoại", 13.0),
                    money("Nợ đầu kỳ"),
                    money("Phát sinh tăng"),
                    money("Phát sinh giảm"),
                    money("Nợ cuối kỳ"),
                    col("Giao dịch gần nhất", 12.0, ColKind::Date),
                ],
                rows,
                totals: Some(vec![
                    Cell::text("Tổng"),
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Int(t.opening),
                    Cell::Int(t.increase),
                    Cell::Int(t.decrease),
                    Cell::Int(t.closing),
                    Cell::Empty,
                ]),
            }],
        }]))
    })
}

// ===== Ca làm việc =====

/// Báo cáo ca (sheet `CaLamViec`), mới mở trước. Cần `cash.view_all_shifts`.
pub fn shifts_xlsx(
    conn: &Connection,
    actor: &Actor,
    clock: &ReportClock,
    q: &ShiftReportQuery,
) -> Result<Vec<u8>, CoreError> {
    read_tx(conn, |conn| {
        let list = shift_report(conn, actor, clock, q)?;
        let mut subtitle = vec![format!("Ca mở {}", range_phrase(&q.range))];
        let f = SalesFilter {
            device_id: q.device_id.clone(),
            ..SalesFilter::default()
        };
        subtitle.extend(filter_line(conn, clock, &f, &[])?);
        subtitle.push(exported_line(conn, actor, clock)?);
        let mut sum = [0i64; 6];
        let rows = list
            .iter()
            .map(|row| {
                let s = &row.shift;
                let opened = local_dt(clock, &s.opened_at);
                let expected = s.expected_cash.unwrap_or(s.totals.expected_cash);
                for (acc, v) in sum.iter_mut().zip([
                    s.totals.invoice_count,
                    row.sales,
                    row.returns,
                    row.net,
                    s.diff.unwrap_or(0),
                    s.handed_to_store_fund,
                ]) {
                    *acc += v;
                }
                vec![
                    Cell::text(s.device_name.clone()),
                    opened.map_or(Cell::Empty, |t| Cell::Date(t.date())),
                    Cell::text(opened.map_or_else(String::new, |t| t.format("%H:%M").to_string())),
                    Cell::text(s.opened_by_name.clone().unwrap_or_default()),
                    Cell::text(match &s.closed_at {
                        Some(at) => local_hm(clock, at),
                        None => "Đang mở".into(),
                    }),
                    Cell::text(s.closed_by_name.clone().unwrap_or_default()),
                    Cell::Int(s.totals.invoice_count),
                    Cell::Int(row.sales),
                    Cell::Int(row.returns),
                    Cell::Int(row.net),
                    Cell::Int(s.opening_cash),
                    Cell::Int(expected),
                    Cell::opt_int(s.counted_cash),
                    Cell::opt_int(s.diff),
                    Cell::Int(s.handed_to_store_fund),
                    Cell::text(s.note.clone()),
                ]
            })
            .collect();
        let [count, sales, returns, net, diff, handed] = sum;
        Ok(write(&[Sheet {
            name: "CaLamViec",
            title: "Báo cáo ca làm việc".into(),
            subtitle,
            tables: vec![Table {
                heading: None,
                cols: vec![
                    text("Quầy", 18.0),
                    col("Ngày", 12.0, ColKind::Date),
                    text("Mở lúc", 8.0),
                    text("Người mở", 18.0),
                    text("Chốt lúc", 17.0),
                    text("Người chốt", 18.0),
                    qty("Số hoá đơn"),
                    money("Doanh thu"),
                    money("Trả hàng"),
                    money("Doanh thu thuần"),
                    money("Tiền đầu ca"),
                    money("Tiền mặt phải có"),
                    money("Tiền đếm được"),
                    money("Chênh lệch"),
                    money("Nộp về quỹ"),
                    text("Ghi chú", 30.0),
                ],
                rows,
                totals: Some(vec![
                    Cell::text("Tổng"),
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Int(count),
                    Cell::Int(sales),
                    Cell::Int(returns),
                    Cell::Int(net),
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Int(diff),
                    Cell::Int(handed),
                    Cell::Empty,
                ]),
            }],
        }]))
    })
}
