//! Nhập / xuất Excel: danh mục, nhà cung cấp, khách hàng, hàng hoá, tồn đầu kỳ và nợ đầu kỳ.
//!
//! `read` đọc file thành các dòng có kiểu; `apply::validate` kiểm tra trên một `&Connection`
//! (dùng chung cho `preview` và `commit`); `apply::apply` ghi tất cả trong một transaction;
//! `sample` sinh file dữ liệu mẫu từ CSV nhúng sẵn và nạp bằng chính `commit`.

mod apply;
pub(crate) mod backdate;
mod export;
mod read;
mod sample;
pub(crate) mod template;

use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;

pub use backdate::Doc;
pub use export::export_products_xlsx;
pub use read::{ParsedWorkbook, parse};
pub use sample::{
    DemoSalesReport, PerfSales, demo_sales, load_sample, perf_sales, perf_xlsx, sample_xlsx,
};

/// Kích thước tối đa của file nhập (10 MB).
pub const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;

/// Số lỗi tối đa trả về trong một báo cáo.
const MAX_ISSUES: usize = 500;

/// Một lỗi ở một ô (hoặc cả dòng khi `column` là `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportIssue {
    pub sheet: String,
    /// Số dòng theo Excel (bắt đầu từ 1; dòng 1 là tiêu đề).
    pub row: u32,
    pub column: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub industries_created: u32,
    pub categories_created: u32,
    pub suppliers_created: u32,
    pub suppliers_updated: u32,
    pub customers_created: u32,
    pub customers_updated: u32,
    pub products_created: u32,
    pub products_updated: u32,
    pub opening_stock_rows: u32,
    /// Dòng nợ đầu kỳ của nhà cung cấp.
    pub opening_debt_rows: u32,
    pub opening_customer_debt_rows: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// `true` khi không có lỗi (với `commit`: đã ghi xong).
    pub ok: bool,
    pub counts: ImportCounts,
    pub errors: Vec<ImportIssue>,
}

fn report(counts: ImportCounts, mut errors: Vec<ImportIssue>) -> ImportReport {
    let total = errors.len();
    if total > MAX_ISSUES {
        errors.truncate(MAX_ISSUES);
        errors.push(ImportIssue {
            sheet: String::new(),
            row: 0,
            column: None,
            message: format!(
                "Còn {} lỗi khác chưa hiển thị; sửa các lỗi trên rồi kiểm tra lại.",
                total - MAX_ISSUES
            ),
        });
    }
    ImportReport {
        ok: errors.is_empty(),
        counts,
        errors,
    }
}

/// File mẫu trống: tiêu đề, độ rộng cột và sheet `HuongDan`.
pub fn template_xlsx() -> Vec<u8> {
    template::write_workbook(&Default::default())
}

/// Chỉ đọc và kiểm tra (gồm cả quyền theo từng dòng); không ghi gì. Cần `product.import`.
/// `parsed` lấy từ [`parse`], việc nặng này nên chạy ngoài khoá DB.
pub fn preview(db: &Db, actor: &Actor, parsed: &ParsedWorkbook) -> Result<ImportReport, CoreError> {
    actor.require(Permission::ProductImport)?;
    let (plan, errors) = apply::validate(db.conn(), actor, parsed)?;
    Ok(report(plan.counts, errors))
}

/// Như [`preview`] nhưng nhận thẳng bytes của file (đọc file hỏng trả `VALIDATION_FAILED`
/// ở trường `file`).
pub fn preview_bytes(db: &Db, actor: &Actor, bytes: &[u8]) -> Result<ImportReport, CoreError> {
    actor.require(Permission::ProductImport)?;
    preview(db, actor, &parse(bytes)?)
}

/// Kiểm tra lại trong cùng transaction rồi áp dụng tất cả trong một `db.write`. Có lỗi ở bất kỳ
/// dòng nào thì trả `ok = false` và không ghi gì.
pub fn commit(
    db: &mut Db,
    actor: &Actor,
    parsed: &ParsedWorkbook,
) -> Result<ImportReport, CoreError> {
    actor.require(Permission::ProductImport)?;
    let mut rejected: Option<ImportReport> = None;
    let result = db.write(actor, |ctx| {
        let (plan, errors) = apply::validate(ctx.tx, ctx.actor, parsed)?;
        // Trả `Err` để transaction rollback; báo cáo nằm ở `rejected`.
        let abort = || CoreError::validation("file", "nhập bị từ chối");
        if !errors.is_empty() {
            rejected = Some(report(plan.counts, errors));
            return Err(abort());
        }
        if let Err(f) = apply::apply(ctx, &plan) {
            if matches!(f.error, CoreError::Database(_)) {
                return Err(f.error);
            }
            let (column, message) = apply::explain_error(&f.error);
            rejected = Some(report(
                plan.counts,
                vec![ImportIssue {
                    sheet: f.sheet.to_string(),
                    row: f.row,
                    column: column.map(String::from),
                    message,
                }],
            ));
            return Err(abort());
        }
        Ok(plan.counts)
    });
    match (result, rejected) {
        (Ok(counts), _) => Ok(ImportReport {
            ok: true,
            counts,
            errors: Vec::new(),
        }),
        (Err(_), Some(r)) => Ok(r),
        (Err(e), None) => Err(e),
    }
}

/// Như [`commit`] nhưng nhận thẳng bytes của file.
pub fn commit_bytes(db: &mut Db, actor: &Actor, bytes: &[u8]) -> Result<ImportReport, CoreError> {
    actor.require(Permission::ProductImport)?;
    commit(db, actor, &parse(bytes)?)
}
