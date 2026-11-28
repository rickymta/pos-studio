//! Mã vạch nội bộ cho hàng chưa có mã (spec 10, T15).
//!
//! Định dạng EAN-13: `{tiền tố 2}{nơi sinh 2 = "00"}{số thứ tự 8}{số kiểm tra}`; tiền tố là
//! `internal_prefix` của cài đặt bán hàng (mặc định `29`), luôn rời các tiền tố mã cân nên mã nội
//! bộ không bao giờ bị đọc thành mã cân (tra mã vạch thật đứng trước mã cân). "Nơi sinh" chừa
//! chỗ cho Phase 2 (nhiều máy chính, spec 14). Số thứ tự nằm ở `doc_sequences` khoá
//! [`INTERNAL_SEQ`] (bảng cục bộ, như mã chứng từ); số nào đã có trong `product_barcodes` —
//! **kể cả dòng đã xoá mềm** (mã có thể còn trên tem cũ) — bị bỏ qua, không cấp lại.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::catalog::products::insert_barcode;
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::sales::scale::ean13_check_digit;
use crate::sales::settings::{self, check_internal_prefix};

/// Khoá `doc_sequences` của số thứ tự mã nội bộ.
pub const INTERNAL_SEQ: &str = "barcode.internal";
/// Mã "nơi sinh" (máy chính) của mã nội bộ; Phase 2 mới dùng giá trị khác.
pub const ORIGIN: &str = "00";
/// Số đơn vị tối đa một lần gán mã.
pub const MAX_ASSIGN: usize = 500;
/// Số thứ tự lớn nhất (8 chữ số).
const MAX_SERIAL: i64 = 99_999_999;

/// Mã đã gán cho một đơn vị.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assigned {
    pub product_id: String,
    pub unit_id: String,
    pub barcode: String,
}

/// Đơn vị bị bỏ qua kèm lý do (hiện nguyên văn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub unit_id: String,
    pub reason: String,
}

/// Tiền tố của cài đặt hiện tại, lỗi nếu trùng mã cân (cài đặt cũ đã lưu có `29`).
fn prefix(conn: &Connection) -> Result<String, CoreError> {
    let s = settings::get_conn(conn);
    check_internal_prefix(&s)?;
    Ok(s.internal_prefix)
}

/// Số kế tiếp chưa từng có trong `product_barcodes` (kể cả đã xoá mềm).
fn next_code(ctx: &WriteCtx, prefix: &str) -> Result<String, CoreError> {
    let mut used = ctx
        .tx
        .prepare_cached("SELECT 1 FROM product_barcodes WHERE barcode = ?1 LIMIT 1")?;
    loop {
        let next: i64 = ctx.tx.query_row(
            "INSERT INTO doc_sequences(prefix, next_value) VALUES (?1, 2) \
             ON CONFLICT(prefix) DO UPDATE SET next_value = next_value + 1 \
             RETURNING next_value",
            [INTERNAL_SEQ],
            |r| r.get(0),
        )?;
        let serial = next - 1;
        if serial > MAX_SERIAL {
            return Err(CoreError::validation(
                "internal_prefix",
                "đã hết số mã nội bộ, hãy đổi tiền tố mã nội bộ",
            ));
        }
        let first12 = format!("{prefix}{ORIGIN}{serial:08}");
        let check = ean13_check_digit(&first12).expect("12 chữ số");
        let code = format!("{first12}{check}");
        if used.query_row([&code], |_| Ok(())).optional()?.is_none() {
            return Ok(code);
        }
    }
}

/// Cấp một mã nội bộ mới, **chỉ giữ chỗ** (không gắn vào hàng): dùng cho form hàng đang sửa, mã
/// được lưu khi lưu hàng. Cần `product.edit`.
pub fn next_internal(db: &mut Db, actor: &Actor) -> Result<String, CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| {
        let p = prefix(ctx.tx)?;
        next_code(ctx, &p)
    })
}

/// Gán mã nội bộ cho các đơn vị chưa có mã, trong một giao dịch. Cần `product.edit` (R21: thêm
/// mã vạch không cần `product.edit_price`). Bỏ qua (kèm lý do) đơn vị không tồn tại, đã xoá, của
/// hàng cân, hoặc đã có mã vạch; id lặp chỉ xét một lần. Tối đa [`MAX_ASSIGN`] đơn vị (field
/// `unit_ids`); cài đặt có tiền tố trùng mã cân thì lỗi và không ghi gì.
pub fn assign_internal(
    db: &mut Db,
    actor: &Actor,
    unit_ids: &[String],
) -> Result<(Vec<Assigned>, Vec<Skipped>), CoreError> {
    actor.require(Permission::ProductEdit)?;
    if unit_ids.len() > MAX_ASSIGN {
        return Err(CoreError::validation(
            "unit_ids",
            &format!("tối đa {MAX_ASSIGN} đơn vị một lần"),
        ));
    }
    let p = prefix(db.conn())?;
    db.write(actor, |ctx| {
        let mut seen = HashSet::new();
        let mut assigned = Vec::new();
        let mut skipped = Vec::new();
        let mut unit = ctx.tx.prepare_cached(
            "SELECT u.product_id, u.deleted_at IS NOT NULL OR p.deleted_at IS NOT NULL, \
                    p.is_weighed, \
                    EXISTS (SELECT 1 FROM product_barcodes b \
                            WHERE b.unit_id = u.id AND b.deleted_at IS NULL) \
             FROM product_units u JOIN products p ON p.id = u.product_id WHERE u.id = ?1",
        )?;
        for id in unit_ids {
            let id = id.trim();
            if !seen.insert(id.to_string()) {
                continue;
            }
            let row: Option<(String, bool, bool, bool)> = unit
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            let reason = match &row {
                None => Some("không tìm thấy đơn vị"),
                Some((_, true, _, _)) => Some("hàng hoặc đơn vị đã xoá"),
                Some((_, _, true, _)) => Some("hàng cân dùng tem của cân"),
                Some((_, _, _, true)) => Some("đã có mã vạch"),
                Some(_) => None,
            };
            if let Some(reason) = reason {
                skipped.push(Skipped {
                    unit_id: id.to_string(),
                    reason: reason.to_string(),
                });
                continue;
            }
            let product_id = row.map(|r| r.0).unwrap_or_default();
            let code = next_code(ctx, &p)?;
            insert_barcode(ctx, &product_id, id, &code)?;
            audit::record(
                ctx,
                "product.barcode_internal",
                "product",
                &product_id,
                None,
                Some(json!({"unit_id": id, "barcode": code})),
            )?;
            assigned.push(Assigned {
                product_id,
                unit_id: id.to_string(),
                barcode: code,
            });
        }
        Ok((assigned, skipped))
    })
}

/// Dữ liệu in tem của một đơn vị.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelItem {
    pub product_id: String,
    pub unit_id: String,
    pub sku: String,
    pub product_name: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    /// Mã vạch đầu tiên (theo thứ tự tạo) của đơn vị; `None` khi chưa có.
    pub barcode: Option<String>,
    pub is_weighed: bool,
    /// Hàng đang kinh doanh.
    pub active: bool,
    pub for_sale: bool,
}

/// Dữ liệu tem của các đơn vị theo **đúng thứ tự gửi**; id lạ hoặc đã xoá bị bỏ qua. Cần
/// `product.view`; tối đa [`MAX_ASSIGN`] id (field `unit_ids`).
pub fn label_items(
    db: &Db,
    actor: &Actor,
    unit_ids: &[String],
) -> Result<Vec<LabelItem>, CoreError> {
    actor.require(Permission::ProductView)?;
    if unit_ids.len() > MAX_ASSIGN {
        return Err(CoreError::validation(
            "unit_ids",
            &format!("tối đa {MAX_ASSIGN} đơn vị một lần"),
        ));
    }
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "SELECT p.id, u.id, p.sku, p.name, u.name, u.factor_milli, u.sale_price, \
                (SELECT b.barcode FROM product_barcodes b \
                 WHERE b.unit_id = u.id AND b.deleted_at IS NULL \
                 ORDER BY b.created_at, b.rowid LIMIT 1), \
                p.is_weighed, p.active, u.for_sale \
         FROM product_units u JOIN products p ON p.id = u.product_id \
         WHERE u.id = ?1 AND u.deleted_at IS NULL AND p.deleted_at IS NULL",
    )?;
    let mut out = Vec::with_capacity(unit_ids.len());
    for id in unit_ids {
        let item = stmt
            .query_row(params![id.trim()], |r| {
                Ok(LabelItem {
                    product_id: r.get(0)?,
                    unit_id: r.get(1)?,
                    sku: r.get(2)?,
                    product_name: r.get(3)?,
                    unit_name: r.get(4)?,
                    factor_milli: r.get(5)?,
                    sale_price: r.get(6)?,
                    barcode: r.get(7)?,
                    is_weighed: r.get(8)?,
                    active: r.get(9)?,
                    for_sale: r.get(10)?,
                })
            })
            .optional()?;
        out.extend(item);
    }
    Ok(out)
}
