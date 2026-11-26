//! Nhập hàng: phiếu nhập (và các task sau: trả NCC, công nợ NCC).

pub mod orders;
pub mod returns;
pub mod supplier_debt;

use rusqlite::params;

use crate::db::WriteCtx;
use crate::error::CoreError;
use crate::ids::new_id;

/// Ghi một dòng `supplier_debt_ledger` và cộng `delta` vào `suppliers.debt_balance`
/// trong cùng transaction. `delta > 0` là mình nợ thêm NCC. `kind` theo CHECK của bảng:
/// `opening`, `purchase`, `purchase_return`, `payment`, `purchase_cancel`, `purchase_return_cancel`.
pub(crate) fn add_supplier_debt(
    ctx: &WriteCtx,
    supplier_id: &str,
    delta: i64,
    kind: &str,
    ref_type: Option<&str>,
    ref_id: Option<&str>,
    note: &str,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    let updated = ctx.tx.execute(
        "UPDATE suppliers SET debt_balance = debt_balance + ?1, updated_at = ?2, \
         row_version = ?3, updated_by_device = ?4 WHERE id = ?5 AND deleted_at IS NULL",
        params![delta, s.now, s.row_version, s.device_id, supplier_id],
    )?;
    if updated == 0 {
        return Err(CoreError::NotFound);
    }
    ctx.tx.execute(
        "INSERT INTO supplier_debt_ledger(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, supplier_id, delta, kind, ref_type, ref_id, note) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            supplier_id,
            delta,
            kind,
            ref_type,
            ref_id,
            note
        ],
    )?;
    Ok(())
}
