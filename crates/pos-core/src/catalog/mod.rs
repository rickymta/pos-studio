//! Danh mục: ngành hàng, danh mục, hàng hoá, nhà cung cấp, khách hàng.

pub mod barcodes;
pub mod categories;
pub mod customers;
pub mod images;
pub mod industries;
pub mod products;
pub mod search;
pub mod suppliers;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::params;

use crate::db::WriteCtx;
use crate::error::CoreError;

/// Một trang kết quả; `next_cursor` là chuỗi mờ (opaque), `None` khi hết dữ liệu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

/// Số dòng mặc định và tối đa của một trang.
pub const DEFAULT_PAGE_LIMIT: i64 = 50;
pub const MAX_PAGE_LIMIT: i64 = 200;

/// Mã hoá `(sort_key, id)` thành cursor base64url của JSON `[sort_key, id]`.
pub fn encode_cursor(sort_key: &str, id: &str) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::json!([sort_key, id]).to_string())
}

/// Giải mã cursor; sai định dạng thì `VALIDATION_FAILED` ở trường `cursor`.
pub fn decode_cursor(cursor: &str) -> Result<(String, String), CoreError> {
    let bad = || CoreError::validation("cursor", "cursor không hợp lệ");
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| bad())?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| bad())?;
    match value.as_array().map(Vec::as_slice) {
        Some([serde_json::Value::String(k), serde_json::Value::String(id)]) => {
            Ok((k.clone(), id.clone()))
        }
        _ => Err(bad()),
    }
}

/// Kẹp `limit` vào `1..=MAX_PAGE_LIMIT`.
pub fn clamp_limit(limit: i64) -> i64 {
    limit.clamp(1, MAX_PAGE_LIMIT)
}

/// Cắt tên, bắt buộc không rỗng và tối đa 120 ký tự.
pub(crate) fn clean_name(field: &str, name: &str) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::validation(field, "không được để trống"));
    }
    if name.chars().count() > 120 {
        return Err(CoreError::validation(field, "tối đa 120 ký tự"));
    }
    Ok(name.to_string())
}

/// Xoá mềm một dòng: đặt `deleted_at` cùng các cột đồng bộ.
pub(crate) fn soft_delete(ctx: &WriteCtx, table: &str, id: &str) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        &format!(
            "UPDATE {table} SET deleted_at = ?1, updated_at = ?1, row_version = ?2, \
             updated_by_device = ?3 WHERE id = ?4"
        ),
        params![s.now, s.row_version, s.device_id, id],
    )?;
    Ok(())
}
