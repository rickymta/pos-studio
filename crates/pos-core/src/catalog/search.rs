//! Tìm kiếm sản phẩm (không dấu, tiền tố, mã vạch chính xác) và tra mã vạch.
//!
//! Không có `q`: phân trang keyset theo `(search_text, id)`. Có `q`: sản phẩm khớp chính xác
//! mã vạch (nếu có) đứng đầu, sau đó xếp theo `bm25` của FTS5; cursor là offset mã hoá
//! base64url (mờ với client).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{OptionalExtension, params};

use super::{DEFAULT_PAGE_LIMIT, Page, clamp_limit, decode_cursor, encode_cursor};
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::text::{normalize_barcode, normalize_search};

#[derive(Debug, Clone, Default)]
pub struct ProductQuery {
    pub q: Option<String>,
    pub industry_id: Option<String>,
    /// Gồm cả các danh mục con.
    pub category_id: Option<String>,
    pub active: Option<bool>,
    pub cursor: Option<String>,
    /// `<= 0` nghĩa là mặc định (50); tối đa 200.
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductListItem {
    pub id: String,
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub default_sale_unit_name: String,
    pub default_sale_price: i64,
    pub primary_image_id: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarcodeHit {
    pub product_id: String,
    pub unit_id: String,
    pub unit_name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub product_name: String,
    pub primary_image_id: Option<String>,
}

const SELECT: &str = "SELECT p.id, p.sku, p.name, p.base_unit, u.name, u.sale_price, \
     (SELECT i.id FROM product_images i WHERE i.product_id = p.id AND i.deleted_at IS NULL \
      ORDER BY i.sort, i.id LIMIT 1), p.active";

const JOIN_UNIT: &str = "JOIN product_units u ON u.product_id = p.id \
     AND u.is_default_sale = 1 AND u.deleted_at IS NULL";

/// Điều kiện lọc dùng chung: ?1 active, ?2 category_id (gồm con), ?3 industry_id.
const FILTER: &str = "p.deleted_at IS NULL \
     AND (?1 IS NULL OR p.active = ?1) \
     AND (?2 IS NULL OR p.category_id IN ( \
        WITH RECURSIVE sub(id) AS (SELECT ?2 UNION ALL SELECT c.id FROM categories c \
            JOIN sub ON c.parent_id = sub.id WHERE c.deleted_at IS NULL) \
        SELECT id FROM sub)) \
     AND (?3 IS NULL OR p.category_id IN ( \
        SELECT id FROM categories WHERE industry_id = ?3 AND deleted_at IS NULL))";

fn item(r: &rusqlite::Row) -> rusqlite::Result<ProductListItem> {
    Ok(ProductListItem {
        id: r.get(0)?,
        sku: r.get(1)?,
        name: r.get(2)?,
        base_unit: r.get(3)?,
        default_sale_unit_name: r.get(4)?,
        default_sale_price: r.get(5)?,
        primary_image_id: r.get(6)?,
        active: r.get(7)?,
    })
}

fn decode_offset(cursor: &str) -> Result<i64, CoreError> {
    let bad = || CoreError::validation("cursor", "cursor không hợp lệ");
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| bad())?;
    let text = String::from_utf8(bytes).map_err(|_| bad())?;
    match text.parse::<i64>() {
        Ok(n) if n >= 0 => Ok(n),
        _ => Err(bad()),
    }
}

fn encode_offset(offset: i64) -> String {
    URL_SAFE_NO_PAD.encode(offset.to_string())
}

/// Mỗi từ thành truy vấn tiền tố FTS (`"tu"*`), nối bằng AND; `None` nếu không có từ hợp lệ.
pub(crate) fn fts_query(q: &str) -> Option<String> {
    let parts: Vec<String> = normalize_search(q)
        .split(' ')
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" AND "))
}

pub fn search_products(
    db: &Db,
    actor: &Actor,
    query: ProductQuery,
) -> Result<Page<ProductListItem>, CoreError> {
    actor.require(Permission::ProductView)?;
    let limit = if query.limit <= 0 {
        DEFAULT_PAGE_LIMIT
    } else {
        clamp_limit(query.limit)
    };
    let conn = db.conn();
    let industry = query.industry_id.as_deref();
    let category = query.category_id.as_deref();
    let active = query.active;
    let q = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let Some(q) = q else {
        let after = query.cursor.as_deref().map(decode_cursor).transpose()?;
        let (after_text, after_id) = match &after {
            Some((t, i)) => (Some(t.as_str()), Some(i.as_str())),
            None => (None, None),
        };
        // Cột thứ 9 (`search_text`) chỉ dùng để dựng cursor.
        let mut stmt = conn.prepare(&format!(
            "{SELECT}, p.search_text FROM products p {JOIN_UNIT} WHERE {FILTER} \
             AND (?4 IS NULL OR (p.search_text, p.id) > (?4, ?5)) \
             ORDER BY p.search_text, p.id LIMIT ?6"
        ))?;
        let mut rows: Vec<(ProductListItem, String)> = stmt
            .query_map(
                params![active, category, industry, after_text, after_id, limit + 1],
                |r| Ok((item(r)?, r.get(8)?)),
            )?
            .collect::<Result<_, _>>()?;
        let next_cursor = if rows.len() as i64 > limit {
            rows.truncate(limit as usize);
            rows.last().map(|(i, text)| encode_cursor(text, &i.id))
        } else {
            None
        };
        return Ok(Page {
            items: rows.into_iter().map(|(i, _)| i).collect(),
            next_cursor,
        });
    };

    let offset = query
        .cursor
        .as_deref()
        .map(decode_offset)
        .transpose()?
        .unwrap_or(0);

    // Sản phẩm khớp chính xác mã vạch (nếu có, và qua được bộ lọc) đứng đầu.
    let code = normalize_barcode(q);
    let hit: Option<ProductListItem> = conn
        .query_row(
            &format!(
                "{SELECT} FROM product_barcodes b JOIN products p ON p.id = b.product_id \
                 {JOIN_UNIT} WHERE b.barcode = ?4 AND b.deleted_at IS NULL AND {FILTER} LIMIT 1"
            ),
            params![active, category, industry, code],
            item,
        )
        .optional()?;

    let want = limit + 1;
    let take_hit = hit.is_some() && offset == 0;
    let hit_len = i64::from(hit.is_some());
    let fts_offset = (offset - hit_len).max(0);
    let fts_limit = want - i64::from(take_hit);

    let mut items: Vec<ProductListItem> = Vec::new();
    if take_hit {
        items.extend(hit.clone());
    }
    if let Some(m) = fts_query(q) {
        let hit_id = hit.as_ref().map(|h| h.id.as_str());
        let mut stmt = conn.prepare(&format!(
            "{SELECT} FROM product_search JOIN products p ON p.id = product_search.product_id \
             {JOIN_UNIT} WHERE product_search MATCH ?4 AND {FILTER} \
             AND (?5 IS NULL OR p.id != ?5) \
             ORDER BY bm25(product_search), p.id LIMIT ?6 OFFSET ?7"
        ))?;
        let rows = stmt.query_map(
            params![active, category, industry, m, hit_id, fts_limit, fts_offset],
            item,
        )?;
        for r in rows {
            items.push(r?);
        }
    }
    let next_cursor = if items.len() as i64 > limit {
        items.truncate(limit as usize);
        Some(encode_offset(offset + limit))
    } else {
        None
    };
    Ok(Page { items, next_cursor })
}

/// Tra mã vạch (đã chuẩn hoá, nên UPC-A và EAN-13 cùng tìm ra một hàng).
pub fn lookup_barcode(db: &Db, actor: &Actor, code: &str) -> Result<Option<BarcodeHit>, CoreError> {
    actor.require(Permission::ProductView)?;
    let code = normalize_barcode(code);
    let hit = db
        .conn()
        .query_row(
            "SELECT p.id, u.id, u.name, u.factor_milli, u.sale_price, p.name, \
             (SELECT i.id FROM product_images i WHERE i.product_id = p.id \
              AND i.deleted_at IS NULL ORDER BY i.sort, i.id LIMIT 1) \
             FROM product_barcodes b \
             JOIN product_units u ON u.id = b.unit_id AND u.deleted_at IS NULL \
             JOIN products p ON p.id = b.product_id AND p.deleted_at IS NULL \
             WHERE b.barcode = ?1 AND b.deleted_at IS NULL",
            [code],
            |r| {
                Ok(BarcodeHit {
                    product_id: r.get(0)?,
                    unit_id: r.get(1)?,
                    unit_name: r.get(2)?,
                    factor_milli: r.get(3)?,
                    sale_price: r.get(4)?,
                    product_name: r.get(5)?,
                    primary_image_id: r.get(6)?,
                })
            },
        )
        .optional()?;
    Ok(hit)
}
