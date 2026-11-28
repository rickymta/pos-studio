//! Định nghĩa các sheet / cột của file Excel nhập xuất, và bộ ghi file dùng chung cho
//! file mẫu, file xuất và file dữ liệu mẫu.

use std::collections::BTreeMap;

use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, Workbook, Worksheet};

// ===== Tên sheet =====

pub(crate) const S_DANH_MUC: &str = "DanhMuc";
pub(crate) const S_NCC: &str = "NhaCungCap";
pub(crate) const S_KHACH: &str = "KhachHang";
pub(crate) const S_HANG_HOA: &str = "HangHoa";
pub(crate) const S_DON_VI: &str = "DonVi";
pub(crate) const S_TON: &str = "TonDauKy";
pub(crate) const S_HUONG_DAN: &str = "HuongDan";

// ===== Tiêu đề cột (dùng khi đọc, ghi và báo lỗi) =====

pub(crate) mod h {
    // DanhMuc
    pub const INDUSTRY: &str = "Ngành hàng";
    pub const PARENT: &str = "Danh mục cha";
    pub const CATEGORY: &str = "Danh mục";
    // NhaCungCap
    pub const SUP_CODE: &str = "Mã NCC";
    pub const SUP_NAME: &str = "Tên NCC";
    pub const SUP_PHONE: &str = "Điện thoại";
    pub const SUP_ADDRESS: &str = "Địa chỉ";
    pub const SUP_TAX: &str = "Mã số thuế";
    pub const SUP_NOTE: &str = "Ghi chú";
    pub const SUP_DEBT: &str = "Nợ đầu kỳ";
    // KhachHang (Điện thoại, Địa chỉ, Ghi chú, Nợ đầu kỳ trùng tên cột với NhaCungCap)
    pub const CUS_CODE: &str = "Mã KH";
    pub const CUS_NAME: &str = "Tên KH";
    pub const CUS_PHONE: &str = SUP_PHONE;
    pub const CUS_ADDRESS: &str = SUP_ADDRESS;
    pub const CUS_NOTE: &str = SUP_NOTE;
    pub const CUS_DEBT: &str = SUP_DEBT;
    // HangHoa
    pub const SKU: &str = "Mã hàng";
    pub const NAME: &str = "Tên hàng";
    pub const BRAND: &str = "Thương hiệu";
    pub const BASE_UNIT: &str = "Đơn vị cơ bản";
    pub const BARCODE: &str = "Mã vạch";
    pub const SALE_PRICE: &str = "Giá bán";
    pub const COST: &str = "Giá nhập";
    pub const TRACK_LOT: &str = "Theo lô (C/K)";
    pub const WEIGHED: &str = "Hàng cân (C/K)";
    pub const PLU: &str = "Mã PLU";
    pub const MIN_STOCK: &str = "Tồn tối thiểu";
    pub const DESCRIPTION: &str = "Mô tả";
    pub const ACTIVE: &str = "Đang kinh doanh (C/K)";
    // DonVi
    pub const UNIT: &str = "Đơn vị";
    pub const FACTOR: &str = "Quy đổi (số đơn vị cơ bản)";
    pub const FOR_SALE: &str = "Dùng để bán (C/K)";
    pub const FOR_PURCHASE: &str = "Dùng để nhập (C/K)";
    pub const DEFAULT_SALE: &str = "Mặc định bán (C/K)";
    pub const DEFAULT_PURCHASE: &str = "Mặc định nhập (C/K)";
    // TonDauKy
    pub const LOT: &str = "Số lô";
    pub const EXPIRY: &str = "Hạn dùng";
    pub const QTY: &str = "Số lượng (đơn vị cơ bản)";
    pub const UNIT_COST: &str = "Giá vốn / đơn vị cơ bản";
}

pub(crate) struct ColDef {
    pub header: &'static str,
    pub width: f64,
    /// Thiếu cột này (hoặc để trống ô) là lỗi.
    pub required: bool,
    pub help: &'static str,
}

pub(crate) struct SheetDef {
    pub name: &'static str,
    pub help: &'static str,
    pub columns: &'static [ColDef],
}

const fn col(header: &'static str, width: f64, required: bool, help: &'static str) -> ColDef {
    ColDef {
        header,
        width,
        required,
        help,
    }
}

/// Mọi sheet dữ liệu theo thứ tự trong file (sheet `HuongDan` luôn nằm cuối).
pub(crate) const SHEETS: &[SheetDef] = &[
    SheetDef {
        name: S_DANH_MUC,
        help: "Ngành hàng và danh mục. Ngành hoặc danh mục chưa có sẽ được tạo mới.",
        columns: &[
            col(
                h::INDUSTRY,
                22.0,
                true,
                "Tên ngành hàng, ví dụ Thực phẩm. Để trống cột Danh mục để chỉ tạo ngành.",
            ),
            col(
                h::PARENT,
                22.0,
                false,
                "Tên danh mục cha trong cùng ngành (để trống nếu là danh mục gốc). Danh mục cha chưa có sẽ được tạo như danh mục gốc.",
            ),
            col(h::CATEGORY, 26.0, false, "Tên danh mục."),
        ],
    },
    SheetDef {
        name: S_NCC,
        help: "Nhà cung cấp. Có Mã NCC thì cập nhật nhà cung cấp cùng mã, chưa có thì tạo mới; để trống Mã NCC thì khớp theo tên.",
        columns: &[
            col(
                h::SUP_CODE,
                14.0,
                false,
                "Mã nhà cung cấp. Để trống để hệ thống tự sinh (NCC000001, ...).",
            ),
            col(h::SUP_NAME, 30.0, true, "Tên nhà cung cấp."),
            col(h::SUP_PHONE, 16.0, false, "Số điện thoại."),
            col(h::SUP_ADDRESS, 32.0, false, "Địa chỉ."),
            col(h::SUP_TAX, 16.0, false, "Mã số thuế."),
            col(h::SUP_NOTE, 28.0, false, "Ghi chú."),
            col(
                h::SUP_DEBT,
                14.0,
                false,
                "Số tiền (VND) mình còn nợ nhà cung cấp tại thời điểm bắt đầu dùng phần mềm. Chỉ nhập được khi nhà cung cấp chưa có phát sinh công nợ; cần quyền Quản lý công nợ.",
            ),
        ],
    },
    SheetDef {
        name: S_KHACH,
        help: "Khách hàng. Có Mã KH thì cập nhật khách cùng mã, chưa có thì tạo mới với mã đó; để trống Mã KH thì luôn tạo khách mới với mã tự sinh.",
        columns: &[
            col(
                h::CUS_CODE,
                14.0,
                false,
                "Mã khách hàng. Để trống để hệ thống tự sinh (KH000001, ...).",
            ),
            col(h::CUS_NAME, 28.0, true, "Tên khách hàng."),
            col(
                h::CUS_PHONE,
                16.0,
                false,
                "Số điện thoại; màn bán hàng tìm khách theo đầu số.",
            ),
            col(h::CUS_ADDRESS, 32.0, false, "Địa chỉ."),
            col(h::CUS_NOTE, 28.0, false, "Ghi chú."),
            col(
                h::CUS_DEBT,
                14.0,
                false,
                "Số tiền (VND) khách còn nợ cửa hàng tại thời điểm bắt đầu dùng phần mềm. Chỉ nhập được khi khách chưa có phát sinh công nợ; cần quyền Quản lý công nợ.",
            ),
        ],
    },
    SheetDef {
        name: S_HANG_HOA,
        help: "Hàng hoá, mỗi dòng một mặt hàng với đơn vị cơ bản. Có Mã hàng trùng hàng đã có thì cập nhật, chưa có thì tạo mới.",
        columns: &[
            col(
                h::SKU,
                14.0,
                true,
                "Mã hàng, duy nhất. Dùng để khớp với các sheet DonVi và TonDauKy.",
            ),
            col(h::NAME, 34.0, true, "Tên hàng."),
            col(
                h::INDUSTRY,
                18.0,
                false,
                "Ngành hàng của danh mục (phải có trong sheet DanhMuc hoặc đã có trong hệ thống).",
            ),
            col(
                h::CATEGORY,
                20.0,
                false,
                "Tên danh mục, hoặc đường dẫn từ danh mục gốc viết bằng \" > \", ví dụ Đồ uống > Nước ngọt > Khác. Bắt buộc dùng đường dẫn khi cùng một tên xuất hiện ở nhiều danh mục cha trong ngành. File xuất ra luôn ghi đường dẫn đầy đủ cho danh mục có cha.",
            ),
            col(h::BRAND, 16.0, false, "Thương hiệu."),
            col(
                h::BASE_UNIT,
                14.0,
                true,
                "Đơn vị cơ bản (nhỏ nhất), ví dụ chai, gói, kg.",
            ),
            col(
                h::BARCODE,
                24.0,
                false,
                "Mã vạch của đơn vị cơ bản; nhiều mã cách nhau bằng dấu chấm phẩy (;).",
            ),
            col(
                h::SALE_PRICE,
                12.0,
                false,
                "Giá bán của đơn vị cơ bản (VND, số nguyên). Để trống = 0.",
            ),
            col(
                h::COST,
                12.0,
                false,
                "Giá nhập gần nhất của đơn vị cơ bản (VND). Để trống = giữ nguyên giá đang có. Cần quyền Xem giá vốn.",
            ),
            col(
                h::TRACK_LOT,
                13.0,
                false,
                "C nếu quản lý theo lô và hạn dùng, K nếu không.",
            ),
            col(
                h::WEIGHED,
                13.0,
                false,
                "C nếu là hàng cân, K nếu không. Hàng cân bắt buộc có Mã PLU.",
            ),
            col(
                h::PLU,
                10.0,
                false,
                "Mã cân gồm 4 đến 6 chữ số, chỉ dành cho hàng cân.",
            ),
            col(
                h::MIN_STOCK,
                13.0,
                false,
                "Mức tồn tối thiểu theo đơn vị cơ bản, tối đa 3 chữ số thập phân.",
            ),
            col(h::DESCRIPTION, 30.0, false, "Mô tả."),
            col(
                h::ACTIVE,
                18.0,
                false,
                "C nếu đang kinh doanh, K nếu ngừng. Để trống = C.",
            ),
        ],
    },
    SheetDef {
        name: S_DON_VI,
        help: "Đơn vị quy đổi (lốc, thùng, ...) của hàng, không gồm đơn vị cơ bản. Khi cập nhật, đơn vị khớp theo tên và mã vạch được thay toàn bộ theo file.",
        columns: &[
            col(
                h::SKU,
                14.0,
                true,
                "Mã hàng, phải có trong sheet HangHoa của cùng file.",
            ),
            col(h::UNIT, 14.0, true, "Tên đơn vị, ví dụ thùng."),
            col(
                h::FACTOR,
                16.0,
                true,
                "1 đơn vị này bằng bao nhiêu đơn vị cơ bản, ví dụ 24; được có phần lẻ tối đa 3 chữ số.",
            ),
            col(
                h::SALE_PRICE,
                12.0,
                false,
                "Giá bán của đơn vị này (VND). Để trống = 0.",
            ),
            col(
                h::COST,
                12.0,
                false,
                "Giá nhập gần nhất của đơn vị này (VND). Để trống = giữ nguyên. Cần quyền Xem giá vốn.",
            ),
            col(h::FOR_SALE, 12.0, false, "C nếu dùng để bán. Để trống = K."),
            col(
                h::FOR_PURCHASE,
                12.0,
                false,
                "C nếu dùng để nhập hàng. Để trống = K.",
            ),
            col(
                h::DEFAULT_SALE,
                12.0,
                false,
                "C nếu là đơn vị bán mặc định (thay cho đơn vị cơ bản). Mỗi hàng chỉ một đơn vị mặc định.",
            ),
            col(
                h::DEFAULT_PURCHASE,
                12.0,
                false,
                "C nếu là đơn vị nhập mặc định (thay cho đơn vị cơ bản).",
            ),
            col(
                h::BARCODE,
                24.0,
                false,
                "Mã vạch của đơn vị này; nhiều mã cách nhau bằng dấu chấm phẩy (;).",
            ),
        ],
    },
    SheetDef {
        name: S_TON,
        help: "Tồn đầu kỳ. Chỉ nhập được cho hàng chưa có phát sinh kho; cần quyền Cân bằng kho.",
        columns: &[
            col(
                h::SKU,
                14.0,
                true,
                "Mã hàng (trong sheet HangHoa hoặc đã có trong hệ thống).",
            ),
            col(
                h::LOT,
                14.0,
                false,
                "Số lô, chỉ dành cho hàng theo lô; có thể để trống nếu chỉ phân biệt theo hạn dùng.",
            ),
            col(
                h::EXPIRY,
                14.0,
                false,
                "Hạn dùng (dd/mm/yyyy, yyyy-mm-dd hoặc ngày Excel); bắt buộc với hàng theo lô, bỏ trống với hàng không theo lô.",
            ),
            col(
                h::QTY,
                18.0,
                true,
                "Số lượng tồn theo đơn vị cơ bản, lớn hơn 0, tối đa 3 chữ số thập phân.",
            ),
            col(
                h::UNIT_COST,
                18.0,
                true,
                "Giá vốn của 1 đơn vị cơ bản (VND, số nguyên).",
            ),
        ],
    },
];

/// Giá trị một ô để ghi ra file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cv {
    Empty,
    Text(String),
    Int(i64),
    Num(f64),
}

impl Cv {
    pub(crate) fn text(s: impl Into<String>) -> Cv {
        let s = s.into();
        if s.is_empty() { Cv::Empty } else { Cv::Text(s) }
    }

    /// `C` / `K`.
    pub(crate) fn flag(b: bool) -> Cv {
        Cv::Text(if b { "C" } else { "K" }.to_string())
    }
}

/// Kiểu dòng tiêu đề cột của mọi file Excel (mẫu nhập M2, báo cáo M6).
pub(crate) fn header_format() -> Format {
    Format::new()
        .set_bold()
        .set_font_color(Color::White)
        .set_background_color(Color::RGB(0x2F6B4F))
        .set_border(FormatBorder::Thin)
        .set_align(FormatAlign::Center)
        .set_align(FormatAlign::VerticalCenter)
        .set_text_wrap()
}

fn write_cell(ws: &mut Worksheet, row: u32, col: u16, v: &Cv) {
    // Lỗi của rust_xlsxwriter chỉ khi vượt giới hạn dòng / cột của Excel hoặc chuỗi quá dài;
    // dữ liệu đã được giới hạn trước đó nên bỏ qua.
    let _ = match v {
        Cv::Empty => return,
        Cv::Text(s) => ws.write_string(row, col, s).map(|_| ()),
        Cv::Int(n) => ws.write_number(row, col, *n as f64).map(|_| ()),
        Cv::Num(n) => ws.write_number(row, col, *n).map(|_| ()),
    };
}

/// Ghi toàn bộ file: mỗi sheet trong [`SHEETS`] có dòng tiêu đề (đậm, cố định dòng đầu, độ rộng
/// cột hợp lý) và các dòng dữ liệu lấy từ `rows_by_sheet` (theo tên sheet; thiếu thì để trống),
/// cuối cùng là sheet `HuongDan` giải thích từng cột.
pub(crate) fn write_workbook(rows_by_sheet: &BTreeMap<&str, Vec<Vec<Cv>>>) -> Vec<u8> {
    let mut wb = Workbook::new();
    let head = header_format();
    for def in SHEETS {
        let ws = wb.add_worksheet();
        let _ = ws.set_name(def.name);
        for (c, column) in def.columns.iter().enumerate() {
            let c = c as u16;
            let _ = ws.write_string_with_format(0, c, column.header, &head);
            let _ = ws.set_column_width(c, column.width);
        }
        ws.set_freeze_panes(1, 0).ok();
        if let Some(rows) = rows_by_sheet.get(def.name) {
            for (r, row) in rows.iter().enumerate() {
                for (c, v) in row.iter().enumerate() {
                    write_cell(ws, r as u32 + 1, c as u16, v);
                }
            }
        }
        let last_row = rows_by_sheet
            .get(def.name)
            .map_or(0, |r| r.len() as u32)
            .max(1);
        ws.autofilter(0, 0, last_row, def.columns.len() as u16 - 1)
            .ok();
    }
    write_guide(&mut wb);
    wb.save_to_buffer().expect("ghi xlsx vào bộ nhớ")
}

fn write_guide(wb: &mut Workbook) {
    let ws = wb.add_worksheet();
    let _ = ws.set_name(S_HUONG_DAN);
    let head = header_format();
    let title = Format::new().set_bold().set_font_size(13.0);
    let sheet_row = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xE8F1EC));
    let wrap = Format::new().set_text_wrap().set_align(FormatAlign::Top);
    let _ = ws.set_column_width(0, 14.0);
    let _ = ws.set_column_width(1, 30.0);
    let _ = ws.set_column_width(2, 11.0);
    let _ = ws.set_column_width(3, 90.0);

    let mut r: u32 = 0;
    let _ = ws.write_string_with_format(r, 0, "Hướng dẫn nhập hàng hoá từ Excel", &title);
    r += 2;
    let notes = [
        "Thứ tự áp dụng: DanhMuc, NhaCungCap, KhachHang, HangHoa + DonVi, TonDauKy, nợ đầu kỳ (cột Nợ đầu kỳ của NhaCungCap và KhachHang). Có lỗi ở bất kỳ dòng nào thì không ghi gì cả; sửa file rồi nhập lại.",
        "Sheet nào không cần có thể xoá hoặc để trống. Tiêu đề cột không phân biệt hoa thường và khoảng trắng thừa; sheet lạ và dòng trống được bỏ qua.",
        "Số tiền là số nguyên (VND). Số lượng được phép có phần lẻ, tối đa 3 chữ số thập phân. Nhận số Excel hoặc chữ dạng 24000, 24.000 (chấm ngăn hàng nghìn), 24,5 (phẩy là thập phân), 1.234,5.",
        "Ngày nhận ngày Excel, dd/mm/yyyy (31/01/2027) hoặc yyyy-mm-dd (2027-01-31).",
        "Cột có (C/K) nhận C, K, Có, Không, x hoặc để trống. Để trống nghĩa là K, riêng Đang kinh doanh để trống nghĩa là C.",
        "Nhập lại file có hàng đã tồn tại thì cập nhật hàng đó (khớp theo Mã hàng). Tồn đầu kỳ và nợ đầu kỳ chỉ nhập được một lần; hàng, nhà cung cấp hoặc khách hàng đã có phát sinh thì phải xoá dòng tồn / nợ đầu kỳ trong file.",
        "File tối đa 10 MB và 20.000 dòng hàng hoá.",
    ];
    for n in notes {
        let _ = ws.merge_range(r, 0, r, 3, n, &wrap);
        let _ = ws.set_row_height(r, 32.0);
        r += 1;
    }
    r += 1;
    for (c, t) in ["Sheet", "Cột", "Bắt buộc", "Ý nghĩa"].iter().enumerate() {
        let _ = ws.write_string_with_format(r, c as u16, *t, &head);
    }
    ws.set_freeze_panes(r + 1, 0).ok();
    r += 1;
    for def in SHEETS {
        let _ = ws.write_string_with_format(r, 0, def.name, &sheet_row);
        let _ = ws.merge_range(r, 1, r, 3, def.help, &sheet_row);
        r += 1;
        for column in def.columns {
            let _ = ws.write_string(r, 0, def.name);
            let _ = ws.write_string(r, 1, column.header);
            let _ = ws.write_string(r, 2, if column.required { "Có" } else { "Không" });
            let _ = ws.write_string_with_format(r, 3, column.help, &wrap);
            r += 1;
        }
    }
}
