//! Bán hàng: cài đặt bán hàng, công nợ khách, mã cân, tra hàng bán, VietQR, hoá đơn, trả
//! hàng và cấu hình máy in theo thiết bị.

pub mod customer_debt;
pub mod invoices;
pub mod lookup;
pub mod printer;
pub mod returns;
pub mod scale;
pub mod settings;
pub mod vietqr;

use rusqlite::params;

use crate::db::WriteCtx;
use crate::error::CoreError;
use crate::ids::new_id;

/// Ghi một dòng `customer_debt_ledger` và cộng `delta` vào `customers.debt_balance` trong cùng
/// transaction. `delta > 0` là khách nợ thêm cửa hàng. `kind` theo CHECK của bảng: `opening`,
/// `sale`, `sale_return`, `payment`, `sale_cancel`, `sale_return_cancel`.
///
/// Ghi được cả cho khách đã xoá mềm (huỷ hoá đơn / phiếu trả cũ của khách đã xoá vẫn phải đảo
/// công nợ); nơi tạo bút toán mới cho khách tự kiểm tra khách còn tồn tại.
pub(crate) fn add_customer_debt(
    ctx: &WriteCtx,
    customer_id: &str,
    delta: i64,
    kind: &str,
    ref_type: Option<&str>,
    ref_id: Option<&str>,
    note: &str,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    let updated = ctx.tx.execute(
        "UPDATE customers SET debt_balance = debt_balance + ?1, updated_at = ?2, \
         row_version = ?3, updated_by_device = ?4 WHERE id = ?5",
        params![delta, s.now, s.row_version, s.device_id, customer_id],
    )?;
    if updated == 0 {
        return Err(CoreError::NotFound);
    }
    ctx.tx.execute(
        "INSERT INTO customer_debt_ledger(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, customer_id, delta, kind, ref_type, ref_id, note) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            customer_id,
            delta,
            kind,
            ref_type,
            ref_id,
            note
        ],
    )?;
    Ok(())
}
