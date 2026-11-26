//! Ảnh sản phẩm. Task 6 chỉ đọc danh sách; thêm/xoá/sắp xếp ở Task 7.

use rusqlite::Connection;

use crate::error::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductImage {
    pub id: String,
    pub product_id: String,
    pub sort: i64,
    /// Dẫn xuất: ảnh đầu tiên theo `(sort, id)` là ảnh chính (không có cột `is_primary`).
    pub is_primary: bool,
}

/// Ảnh chưa xoá của một sản phẩm, theo `(sort, id)`.
pub fn list_for_product(
    conn: &Connection,
    product_id: &str,
) -> Result<Vec<ProductImage>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, product_id, sort FROM product_images \
         WHERE product_id = ?1 AND deleted_at IS NULL ORDER BY sort, id",
    )?;
    let rows = stmt.query_map([product_id], |r| {
        Ok(ProductImage {
            id: r.get(0)?,
            product_id: r.get(1)?,
            sort: r.get(2)?,
            is_primary: false,
        })
    })?;
    let mut images: Vec<ProductImage> = rows.collect::<Result<_, _>>()?;
    if let Some(first) = images.first_mut() {
        first.is_primary = true;
    }
    Ok(images)
}
