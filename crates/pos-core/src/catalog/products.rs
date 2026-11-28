//! Sản phẩm, đơn vị tính và mã vạch. Đọc cần `product.view`, ghi cần `product.edit`
//! (đổi giá bán của đơn vị đã có cần thêm `product.edit_price`), xoá cần `product.delete`.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::images::{self, ProductImage};
use super::soft_delete;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::new_id;
use crate::text::{normalize_barcode, normalize_search};

const SKU_PREFIX: &str = "SP";
const MAX_PRICE: i64 = 1_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductUnitInput {
    /// `Some` = khớp một đơn vị có sẵn của sản phẩm (khi sửa); `None` = đơn vị mới.
    pub id: Option<String>,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    /// `None` giữ giá trị đang lưu (đơn vị mới: 0). `Some(v)` khác giá trị đang lưu cần
    /// quyền `product.view_cost`.
    pub last_purchase_price: Option<i64>,
    pub for_purchase: bool,
    pub for_sale: bool,
    pub is_default_purchase: bool,
    pub is_default_sale: bool,
    pub barcodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductInput {
    /// Để trống thì tự sinh `SP000001`, ... (khi sửa: giữ nguyên mã cũ).
    pub sku: Option<String>,
    pub name: String,
    pub category_id: Option<String>,
    pub brand: Option<String>,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    pub scale_plu: Option<String>,
    pub min_stock_milli: i64,
    pub description: Option<String>,
    pub active: bool,
    pub units: Vec<ProductUnitInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductUnit {
    pub id: String,
    pub name: String,
    pub factor_milli: i64,
    pub sale_price: i64,
    pub last_purchase_price: i64,
    pub for_purchase: bool,
    pub for_sale: bool,
    pub is_default_purchase: bool,
    pub is_default_sale: bool,
    pub sort: i64,
    /// Đã chuẩn hoá bằng `normalize_barcode`.
    pub barcodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: String,
    pub sku: String,
    pub name: String,
    pub category_id: Option<String>,
    pub brand: Option<String>,
    pub base_unit: String,
    pub track_lot: bool,
    pub is_weighed: bool,
    pub scale_plu: Option<String>,
    pub min_stock_milli: i64,
    pub description: String,
    pub active: bool,
    pub units: Vec<ProductUnit>,
    pub images: Vec<ProductImage>,
    pub primary_image_id: Option<String>,
    pub updated_at: String,
}

fn bad(field: &str, reason: &str) -> CoreError {
    CoreError::validation(field, reason)
}

// ===== Đọc =====

fn load(conn: &Connection, id: &str) -> Result<Product, CoreError> {
    let mut product = conn
        .query_row(
            "SELECT id, sku, name, category_id, brand, base_unit, track_lot, is_weighed, \
             scale_plu, min_stock_milli, description, active, updated_at \
             FROM products WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| {
                Ok(Product {
                    id: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    category_id: r.get(3)?,
                    brand: r.get(4)?,
                    base_unit: r.get(5)?,
                    track_lot: r.get(6)?,
                    is_weighed: r.get(7)?,
                    scale_plu: r.get(8)?,
                    min_stock_milli: r.get(9)?,
                    description: r.get(10)?,
                    active: r.get(11)?,
                    units: Vec::new(),
                    images: Vec::new(),
                    primary_image_id: None,
                    updated_at: r.get(12)?,
                })
            },
        )
        .optional()?
        .ok_or(CoreError::NotFound)?;

    let mut stmt = conn.prepare(
        "SELECT id, name, factor_milli, sale_price, last_purchase_price, for_purchase, for_sale, \
         is_default_purchase, is_default_sale, sort FROM product_units \
         WHERE product_id = ?1 AND deleted_at IS NULL ORDER BY sort, id",
    )?;
    product.units = stmt
        .query_map([id], |r| {
            Ok(ProductUnit {
                id: r.get(0)?,
                name: r.get(1)?,
                factor_milli: r.get(2)?,
                sale_price: r.get(3)?,
                last_purchase_price: r.get(4)?,
                for_purchase: r.get(5)?,
                for_sale: r.get(6)?,
                is_default_purchase: r.get(7)?,
                is_default_sale: r.get(8)?,
                sort: r.get(9)?,
                barcodes: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    for (unit_id, barcode, _) in barcode_rows(conn, id)? {
        if let Some(u) = product.units.iter_mut().find(|u| u.id == unit_id) {
            u.barcodes.push(barcode);
        }
    }
    product.images = images::list_for_product(conn, id)?;
    product.primary_image_id = product.images.first().map(|i| i.id.clone());
    Ok(product)
}

/// `(unit_id, barcode, row_id)` của các mã vạch chưa xoá của sản phẩm, theo thứ tự tạo.
fn barcode_rows(
    conn: &Connection,
    product_id: &str,
) -> Result<Vec<(String, String, String)>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT unit_id, barcode, id FROM product_barcodes \
         WHERE product_id = ?1 AND deleted_at IS NULL ORDER BY created_at, rowid",
    )?;
    let rows = stmt.query_map([product_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get(db: &Db, actor: &Actor, id: &str) -> Result<Product, CoreError> {
    actor.require(Permission::ProductView)?;
    load(db.conn(), id)
}

// ===== Kiểm tra đầu vào =====

struct CleanUnit {
    id: Option<String>,
    name: String,
    factor_milli: i64,
    sale_price: i64,
    last_purchase_price: Option<i64>,
    for_purchase: bool,
    for_sale: bool,
    is_default_purchase: bool,
    is_default_sale: bool,
    barcodes: Vec<String>,
}

struct Clean {
    sku: Option<String>,
    name: String,
    category_id: Option<String>,
    brand: Option<String>,
    base_unit: String,
    track_lot: bool,
    is_weighed: bool,
    scale_plu: Option<String>,
    min_stock_milli: i64,
    description: String,
    active: bool,
    units: Vec<CleanUnit>,
}

fn non_blank(v: Option<&str>) -> Option<String> {
    v.map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

fn validate(input: &ProductInput) -> Result<Clean, CoreError> {
    let name = input.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(bad("name", "độ dài 1–200 ký tự"));
    }
    let base_unit = input.base_unit.trim().to_string();
    if base_unit.is_empty() || base_unit.chars().count() > 20 {
        return Err(bad("base_unit", "độ dài 1–20 ký tự"));
    }
    let sku = match non_blank(input.sku.as_deref()) {
        Some(s) if s.chars().count() > 40 || s.chars().any(char::is_control) => {
            return Err(bad("sku", "mã hàng tối đa 40 ký tự"));
        }
        other => other,
    };
    let brand = non_blank(input.brand.as_deref());
    if brand.as_ref().is_some_and(|b| b.chars().count() > 100) {
        return Err(bad("brand", "thương hiệu tối đa 100 ký tự"));
    }
    let description = input
        .description
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_string();
    if description.chars().count() > 2000 {
        return Err(bad("description", "mô tả tối đa 2000 ký tự"));
    }
    if input.min_stock_milli < 0 {
        return Err(bad("min_stock_milli", "không được âm"));
    }
    let scale_plu = non_blank(input.scale_plu.as_deref());
    if input.is_weighed {
        match &scale_plu {
            Some(p) if (4..=6).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) => {}
            _ => return Err(bad("scale_plu", "hàng cân cần mã cân gồm 4–6 chữ số")),
        }
    } else if scale_plu.is_some() {
        return Err(bad("scale_plu", "chỉ hàng cân mới có mã cân"));
    }

    let units = validate_units(input, &base_unit)?;
    Ok(Clean {
        sku,
        name,
        category_id: non_blank(input.category_id.as_deref()),
        brand,
        base_unit,
        track_lot: input.track_lot,
        is_weighed: input.is_weighed,
        scale_plu,
        min_stock_milli: input.min_stock_milli,
        description,
        active: input.active,
        units,
    })
}

fn validate_units(input: &ProductInput, base_unit: &str) -> Result<Vec<CleanUnit>, CoreError> {
    let bad_units = |reason: &str| bad("units", reason);
    if input.units.is_empty() {
        return Err(bad_units("cần ít nhất một đơn vị tính"));
    }
    let mut units = Vec::with_capacity(input.units.len());
    let (mut names, mut factors, mut ids) = (HashSet::new(), HashSet::new(), HashSet::new());
    for u in &input.units {
        let name = u.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 20 {
            return Err(bad_units("tên đơn vị dài 1–20 ký tự"));
        }
        if u.factor_milli <= 0 {
            return Err(bad_units("hệ số quy đổi phải lớn hơn 0"));
        }
        if !names.insert(name.to_lowercase()) {
            return Err(bad_units("hai đơn vị trùng tên"));
        }
        if !factors.insert(u.factor_milli) {
            return Err(bad_units("hai đơn vị trùng hệ số quy đổi"));
        }
        if let Some(id) = &u.id
            && !ids.insert(id.clone())
        {
            return Err(bad_units("trùng id đơn vị"));
        }
        for price in [Some(u.sale_price), u.last_purchase_price]
            .into_iter()
            .flatten()
        {
            if !(0..=MAX_PRICE).contains(&price) {
                return Err(bad_units("giá phải trong khoảng 0 đến 1.000.000.000.000"));
            }
        }
        let mut barcodes = Vec::with_capacity(u.barcodes.len());
        for raw in &u.barcodes {
            let code = normalize_barcode(raw);
            if code.is_empty() || code.chars().count() > 48 || code.chars().any(char::is_control) {
                return Err(bad("barcodes", "mã vạch gồm 1–48 ký tự in được"));
            }
            barcodes.push(code);
        }
        units.push(CleanUnit {
            id: u.id.clone(),
            name,
            factor_milli: u.factor_milli,
            sale_price: u.sale_price,
            last_purchase_price: u.last_purchase_price,
            for_purchase: u.for_purchase,
            for_sale: u.for_sale,
            is_default_purchase: u.is_default_purchase,
            is_default_sale: u.is_default_sale,
            barcodes,
        });
    }
    let mut base = units.iter().filter(|u| u.factor_milli == 1000);
    match (base.next(), base.next()) {
        (Some(b), None) if b.name == base_unit => {}
        (Some(_), None) => return Err(bad_units("tên đơn vị cơ bản phải trùng base_unit")),
        _ => return Err(bad_units("phải có đúng một đơn vị cơ bản (hệ số 1000)")),
    }
    if !units.iter().any(|u| u.for_sale) || !units.iter().any(|u| u.for_purchase) {
        return Err(bad_units("cần ít nhất một đơn vị bán và một đơn vị nhập"));
    }
    if units.iter().filter(|u| u.is_default_sale).count() != 1
        || units.iter().any(|u| u.is_default_sale && !u.for_sale)
    {
        return Err(bad_units(
            "cần đúng một đơn vị bán mặc định, và phải là đơn vị bán",
        ));
    }
    if units.iter().filter(|u| u.is_default_purchase).count() != 1
        || units
            .iter()
            .any(|u| u.is_default_purchase && !u.for_purchase)
    {
        return Err(bad_units(
            "cần đúng một đơn vị nhập mặc định, và phải là đơn vị nhập",
        ));
    }
    Ok(units)
}

/// Cùng một mã vạch xuất hiện hai lần trong chính đầu vào.
fn check_barcodes_unique_in_input(
    units: &[CleanUnit],
    product_id: &str,
    product_name: &str,
) -> Result<(), CoreError> {
    let mut seen = HashSet::new();
    for code in units.iter().flat_map(|u| &u.barcodes) {
        if !seen.insert(code) {
            return Err(CoreError::DuplicateBarcode {
                barcode: code.clone(),
                product_id: product_id.to_string(),
                product_name: product_name.to_string(),
            });
        }
    }
    Ok(())
}

// ===== Kiểm tra trùng trong DB =====

fn sku_taken(conn: &Connection, sku: &str, except: Option<&str>) -> Result<bool, CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM products WHERE sku = ?1 COLLATE NOCASE AND deleted_at IS NULL \
         AND (?2 IS NULL OR id != ?2)",
        params![sku, except],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

fn plu_taken(conn: &Connection, plu: &str, except: Option<&str>) -> Result<bool, CoreError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM products WHERE scale_plu = ?1 AND deleted_at IS NULL \
         AND (?2 IS NULL OR id != ?2)",
        params![plu, except],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Mã vạch đang thuộc một sản phẩm chưa xoá khác `own_product_id` thì báo chủ sở hữu.
fn check_barcode_free(
    conn: &Connection,
    barcode: &str,
    own_product_id: &str,
) -> Result<(), CoreError> {
    let owner: Option<(String, String)> = conn
        .query_row(
            "SELECT p.id, p.name FROM product_barcodes b JOIN products p ON p.id = b.product_id \
             WHERE b.barcode = ?1 AND b.deleted_at IS NULL AND p.deleted_at IS NULL \
             AND p.id != ?2 LIMIT 1",
            params![barcode, own_product_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match owner {
        Some((product_id, product_name)) => Err(CoreError::DuplicateBarcode {
            barcode: barcode.to_string(),
            product_id,
            product_name,
        }),
        None => Ok(()),
    }
}

fn check_category(conn: &Connection, category_id: Option<&str>) -> Result<(), CoreError> {
    if let Some(id) = category_id {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM categories WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if n == 0 {
            return Err(bad("category_id", "danh mục không tồn tại"));
        }
    }
    Ok(())
}

// ===== Ghi =====

fn search_text(name: &str, sku: &str, brand: Option<&str>) -> String {
    normalize_search(&format!("{name} {sku} {}", brand.unwrap_or("")))
}

fn sync_fts(conn: &Connection, product_id: &str, text: Option<&str>) -> Result<(), CoreError> {
    conn.execute(
        "DELETE FROM product_search WHERE product_id = ?1",
        [product_id],
    )?;
    if let Some(text) = text {
        conn.execute(
            "INSERT INTO product_search(product_id, search_text) VALUES (?1, ?2)",
            params![product_id, text],
        )?;
    }
    Ok(())
}

fn insert_unit(
    ctx: &WriteCtx,
    product_id: &str,
    unit_id: &str,
    sort: usize,
    u: &CleanUnit,
) -> Result<(), CoreError> {
    let cost = u.last_purchase_price.unwrap_or(0);
    if cost != 0 {
        ctx.actor.require(Permission::ProductViewCost)?;
    }
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO product_units(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, product_id, name, factor_milli, sale_price, last_purchase_price, \
         for_purchase, for_sale, is_default_purchase, is_default_sale, sort) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            unit_id,
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            product_id,
            u.name,
            u.factor_milli,
            u.sale_price,
            cost,
            u.for_purchase,
            u.for_sale,
            u.is_default_purchase,
            u.is_default_sale,
            sort as i64
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_barcode(
    ctx: &WriteCtx,
    product_id: &str,
    unit_id: &str,
    barcode: &str,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    ctx.tx.execute(
        "INSERT INTO product_barcodes(id, store_id, created_at, updated_at, row_version, \
         updated_by_device, barcode, product_id, unit_id) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            new_id(),
            ctx.store_id,
            s.now,
            s.row_version,
            s.device_id,
            barcode,
            product_id,
            unit_id
        ],
    )?;
    Ok(())
}

fn audit_json(p: &Product) -> Value {
    json!({
        "sku": p.sku,
        "name": p.name,
        "category_id": p.category_id,
        "brand": p.brand,
        "base_unit": p.base_unit,
        "track_lot": p.track_lot,
        "is_weighed": p.is_weighed,
        "scale_plu": p.scale_plu,
        "min_stock_milli": p.min_stock_milli,
        "description": p.description,
        "active": p.active,
        "units": p.units.iter().map(|u| json!({
            "id": u.id,
            "name": u.name,
            "factor_milli": u.factor_milli,
            "sale_price": u.sale_price,
            "last_purchase_price": u.last_purchase_price,
            "for_purchase": u.for_purchase,
            "for_sale": u.for_sale,
            "is_default_purchase": u.is_default_purchase,
            "is_default_sale": u.is_default_sale,
            "barcodes": u.barcodes,
        })).collect::<Vec<_>>(),
    })
}

pub fn create(db: &mut Db, actor: &Actor, input: ProductInput) -> Result<Product, CoreError> {
    actor.require(Permission::ProductEdit)?;
    let id = db.write(actor, |ctx| create_tx(ctx, &input))?;
    load(db.conn(), &id)
}

/// Phần ghi của [`create`], dùng chung với nhập Excel. Không kiểm quyền `product.edit`
/// (caller kiểm); quyền xem giá nhập vẫn được kiểm ở đây. Trả id mới.
pub(crate) fn create_tx(ctx: &WriteCtx, input: &ProductInput) -> Result<String, CoreError> {
    let clean = validate(input)?;
    let id = new_id();
    check_barcodes_unique_in_input(&clean.units, &id, &clean.name)?;
    check_category(ctx.tx, clean.category_id.as_deref())?;
    let sku = match &clean.sku {
        Some(s) => {
            if sku_taken(ctx.tx, s, None)? {
                return Err(CoreError::DuplicateSku);
            }
            s.clone()
        }
        None => loop {
            // Bỏ qua mã đã được nhập tay trùng với dãy tự sinh.
            let c = next_code(ctx, SKU_PREFIX)?;
            if !sku_taken(ctx.tx, &c, None)? {
                break c;
            }
        },
    };
    if let Some(plu) = &clean.scale_plu
        && plu_taken(ctx.tx, plu, None)?
    {
        return Err(CoreError::DuplicateScalePlu);
    }
    let text = search_text(&clean.name, &sku, clean.brand.as_deref());
    let s = ctx.stamp();
    ctx.tx.execute(
            "INSERT INTO products(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, sku, name, search_text, category_id, brand, base_unit, track_lot, \
             is_weighed, scale_plu, min_stock_milli, description, active) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                sku,
                clean.name,
                text,
                clean.category_id,
                clean.brand,
                clean.base_unit,
                clean.track_lot,
                clean.is_weighed,
                clean.scale_plu,
                clean.min_stock_milli,
                clean.description,
                clean.active
            ],
        )?;
    for (i, u) in clean.units.iter().enumerate() {
        let unit_id = new_id();
        insert_unit(ctx, &id, &unit_id, i, u)?;
        for code in &u.barcodes {
            check_barcode_free(ctx.tx, code, &id)?;
            insert_barcode(ctx, &id, &unit_id, code)?;
        }
    }
    sync_fts(ctx.tx, &id, Some(&text))?;
    let after = load(ctx.tx, &id)?;
    audit::record(
        ctx,
        "product.create",
        "product",
        &id,
        None,
        Some(audit_json(&after)),
    )?;
    Ok(id)
}

/// Thay toàn bộ sản phẩm: đơn vị khớp theo `id`, đơn vị không còn trong đầu vào bị xoá mềm,
/// đơn vị không có `id` là đơn vị mới; mã vạch của mỗi đơn vị được thay đúng theo đầu vào.
pub fn update(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    input: ProductInput,
) -> Result<Product, CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| update_tx(ctx, id, &input))?;
    load(db.conn(), id)
}

/// Kết quả phân tích thay đổi giá bán khi sửa sản phẩm, để ghi vào audit `product.price`.
struct PriceAudit {
    before: serde_json::Map<String, Value>,
    after: serde_json::Map<String, Value>,
}

/// Các quy tắc quyền khi sửa (R21/R22/F2): đổi giá bán / đơn vị bán / mã vạch giữa các đơn vị
/// cần `product.edit_price`, đổi giá nhập cần `product.view_cost`. Chỉ đọc, dùng chung với
/// bước kiểm tra trước khi nhập Excel.
fn update_rules(
    conn: &Connection,
    actor: &Actor,
    id: &str,
    before: &Product,
    clean: &Clean,
) -> Result<PriceAudit, CoreError> {
    // Khớp đơn vị theo id; mọi thay đổi ảnh hưởng giá bán (đổi giá, xoá/thêm/bật đơn vị
    // bán, đổi đơn vị bán mặc định) cần `product.edit_price` và được ghi vào `product.price`.
    let existing: HashMap<&str, &ProductUnit> =
        before.units.iter().map(|u| (u.id.as_str(), u)).collect();
    let snap = |name: &str, factor: i64, price: i64, for_sale: bool, default: bool| {
        json!({"name": name, "factor_milli": factor, "sale_price": price, "for_sale": for_sale,
                   "is_default_sale": default})
    };
    let mut price_before = serde_json::Map::new();
    let mut price_after = serde_json::Map::new();
    let mut cost_changed = false;
    let mut needs_edit_price = false;
    for u in &clean.units {
        match &u.id {
            Some(uid) => {
                let old = existing
                    .get(uid.as_str())
                    .ok_or_else(|| bad("units", "đơn vị không thuộc sản phẩm này"))?;
                if u.last_purchase_price
                    .is_some_and(|c| c != old.last_purchase_price)
                {
                    cost_changed = true;
                }
                let factor_changed =
                    old.factor_milli != u.factor_milli && (old.for_sale || u.for_sale);
                let needs = old.sale_price != u.sale_price
                    || (!old.for_sale && u.for_sale)
                    || old.is_default_sale != u.is_default_sale
                    || factor_changed;
                needs_edit_price |= needs;
                // Tắt for_sale chỉ được ghi vào audit, không cần quyền.
                if needs || (old.for_sale && !u.for_sale) {
                    price_before.insert(
                        uid.clone(),
                        snap(
                            &old.name,
                            old.factor_milli,
                            old.sale_price,
                            old.for_sale,
                            old.is_default_sale,
                        ),
                    );
                    price_after.insert(
                        uid.clone(),
                        snap(
                            &u.name,
                            u.factor_milli,
                            u.sale_price,
                            u.for_sale,
                            u.is_default_sale,
                        ),
                    );
                }
            }
            None => {
                if u.for_sale {
                    needs_edit_price = true;
                    price_after.insert(
                        format!("new:{}", u.name),
                        snap(
                            &u.name,
                            u.factor_milli,
                            u.sale_price,
                            true,
                            u.is_default_sale,
                        ),
                    );
                }
            }
        }
    }
    let kept_ids: HashSet<&str> = clean.units.iter().filter_map(|u| u.id.as_deref()).collect();
    for old in &before.units {
        if !kept_ids.contains(old.id.as_str()) && old.for_sale {
            needs_edit_price = true;
            price_before.insert(
                old.id.clone(),
                snap(
                    &old.name,
                    old.factor_milli,
                    old.sale_price,
                    true,
                    old.is_default_sale,
                ),
            );
            price_after.insert(old.id.clone(), Value::Null);
        }
    }
    // Mã vạch chuyển giữa các đơn vị (đơn vị cũ hoặc mới đang bán) đổi giá bán khi quét.
    let unit_name = |uid: &str| existing.get(uid).map(|u| u.name.clone());
    let for_sale_of = |uid: &str| existing.get(uid).is_some_and(|u| u.for_sale);
    let current_codes: HashMap<String, String> = barcode_rows(conn, id)?
        .into_iter()
        .map(|(unit_id, code, _)| (code, unit_id))
        .collect();
    for u in &clean.units {
        for code in &u.barcodes {
            let Some(old_unit) = current_codes.get(code) else {
                continue;
            };
            if u.id.as_deref() == Some(old_unit.as_str()) {
                continue;
            }
            if for_sale_of(old_unit) || u.for_sale {
                needs_edit_price = true;
            }
            price_before.insert(
                format!("barcode:{code}"),
                json!({"unit": unit_name(old_unit)}),
            );
            price_after.insert(format!("barcode:{code}"), json!({"unit": u.name}));
        }
    }
    if needs_edit_price {
        actor.require(Permission::ProductEditPrice)?;
    }
    if cost_changed {
        actor.require(Permission::ProductViewCost)?;
    }
    Ok(PriceAudit {
        before: price_before,
        after: price_after,
    })
}

/// Kiểm tra trước (chỉ đọc) một lần tạo (`existing_id = None`) hoặc sửa sản phẩm: đầu vào hợp
/// lệ, mã hàng / mã cân / mã vạch không trùng, và đủ quyền theo quy tắc của `create`/`update`.
/// Không kiểm `category_id` (danh mục có thể còn đang được lên kế hoạch tạo) và không kiểm
/// `product.edit`. Dùng cho bước xem trước của nhập Excel.
pub(crate) fn precheck(
    conn: &Connection,
    actor: &Actor,
    existing_id: Option<&str>,
    input: &ProductInput,
) -> Result<(), CoreError> {
    let clean = validate(input)?;
    let own = existing_id.unwrap_or("");
    check_barcodes_unique_in_input(&clean.units, own, &clean.name)?;
    if let Some(s) = &clean.sku
        && sku_taken(conn, s, existing_id)?
    {
        return Err(CoreError::DuplicateSku);
    }
    if let Some(plu) = &clean.scale_plu
        && plu_taken(conn, plu, existing_id)?
    {
        return Err(CoreError::DuplicateScalePlu);
    }
    for code in clean.units.iter().flat_map(|u| &u.barcodes) {
        check_barcode_free(conn, code, own)?;
    }
    match existing_id {
        None => {
            if clean
                .units
                .iter()
                .any(|u| u.last_purchase_price.unwrap_or(0) != 0)
            {
                actor.require(Permission::ProductViewCost)?;
            }
        }
        Some(id) => {
            let before = load(conn, id)?;
            update_rules(conn, actor, id, &before, &clean)?;
        }
    }
    Ok(())
}

/// Phần ghi của [`update`], dùng chung với nhập Excel. Không kiểm quyền `product.edit`;
/// các quy tắc R21/R22/F2 vẫn áp dụng theo `ctx.actor`.
pub(crate) fn update_tx(ctx: &WriteCtx, id: &str, input: &ProductInput) -> Result<(), CoreError> {
    let actor = ctx.actor;
    let clean = validate(input)?;
    let before = load(ctx.tx, id)?;
    check_barcodes_unique_in_input(&clean.units, id, &clean.name)?;
    check_category(ctx.tx, clean.category_id.as_deref())?;
    let sku = match &clean.sku {
        Some(s) => {
            if sku_taken(ctx.tx, s, Some(id))? {
                return Err(CoreError::DuplicateSku);
            }
            s.clone()
        }
        None => before.sku.clone(),
    };
    if let Some(plu) = &clean.scale_plu
        && plu_taken(ctx.tx, plu, Some(id))?
    {
        return Err(CoreError::DuplicateScalePlu);
    }
    let PriceAudit {
        before: price_before,
        after: price_after,
    } = update_rules(ctx.tx, actor, id, &before, &clean)?;
    let existing: HashMap<&str, &ProductUnit> =
        before.units.iter().map(|u| (u.id.as_str(), u)).collect();

    let text = search_text(&clean.name, &sku, clean.brand.as_deref());
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE products SET sku = ?1, name = ?2, search_text = ?3, category_id = ?4, \
             brand = ?5, base_unit = ?6, track_lot = ?7, is_weighed = ?8, scale_plu = ?9, \
             min_stock_milli = ?10, description = ?11, active = ?12, updated_at = ?13, \
             row_version = ?14, updated_by_device = ?15 WHERE id = ?16",
        params![
            sku,
            clean.name,
            text,
            clean.category_id,
            clean.brand,
            clean.base_unit,
            clean.track_lot,
            clean.is_weighed,
            clean.scale_plu,
            clean.min_stock_milli,
            clean.description,
            clean.active,
            s.now,
            s.row_version,
            s.device_id,
            id
        ],
    )?;

    // Đơn vị: xoá những đơn vị không còn, sửa đơn vị khớp, thêm đơn vị mới.
    let kept: HashSet<&str> = clean.units.iter().filter_map(|u| u.id.as_deref()).collect();
    for old in &before.units {
        if !kept.contains(old.id.as_str()) {
            soft_delete(ctx, "product_units", &old.id)?;
        }
    }
    let mut unit_ids = Vec::with_capacity(clean.units.len());
    for (i, u) in clean.units.iter().enumerate() {
        match &u.id {
            Some(uid) => {
                let s = ctx.stamp();
                ctx.tx.execute(
                    "UPDATE product_units SET name = ?1, factor_milli = ?2, sale_price = ?3, \
                         last_purchase_price = ?4, for_purchase = ?5, for_sale = ?6, \
                         is_default_purchase = ?7, is_default_sale = ?8, sort = ?9, \
                         updated_at = ?10, row_version = ?11, updated_by_device = ?12 \
                         WHERE id = ?13",
                    params![
                        u.name,
                        u.factor_milli,
                        u.sale_price,
                        u.last_purchase_price
                            .unwrap_or_else(|| existing[uid.as_str()].last_purchase_price),
                        u.for_purchase,
                        u.for_sale,
                        u.is_default_purchase,
                        u.is_default_sale,
                        i as i64,
                        s.now,
                        s.row_version,
                        s.device_id,
                        uid
                    ],
                )?;
                unit_ids.push(uid.clone());
            }
            None => {
                let uid = new_id();
                insert_unit(ctx, id, &uid, i, u)?;
                unit_ids.push(uid);
            }
        }
    }

    // Mã vạch: giữ cặp (đơn vị, mã) không đổi, xoá mềm cặp thừa, rồi thêm cặp mới.
    let current = barcode_rows(ctx.tx, id)?;
    let wanted: HashSet<(&str, &str)> = clean
        .units
        .iter()
        .zip(&unit_ids)
        .flat_map(|(u, uid)| u.barcodes.iter().map(move |c| (uid.as_str(), c.as_str())))
        .collect();
    let mut have: HashSet<(String, String)> = HashSet::new();
    for (unit_id, code, row_id) in current {
        if wanted.contains(&(unit_id.as_str(), code.as_str())) {
            have.insert((unit_id, code));
        } else {
            soft_delete(ctx, "product_barcodes", &row_id)?;
        }
    }
    for (u, uid) in clean.units.iter().zip(&unit_ids) {
        for code in &u.barcodes {
            if have.contains(&(uid.clone(), code.clone())) {
                continue;
            }
            check_barcode_free(ctx.tx, code, id)?;
            insert_barcode(ctx, id, uid, code)?;
        }
    }

    sync_fts(ctx.tx, id, Some(&text))?;
    let after = load(ctx.tx, id)?;
    if !price_after.is_empty() {
        audit::record(
            ctx,
            "product.price",
            "product",
            id,
            Some(Value::Object(price_before)),
            Some(Value::Object(price_after)),
        )?;
    }
    audit::record(
        ctx,
        "product.update",
        "product",
        id,
        Some(audit_json(&before)),
        Some(audit_json(&after)),
    )
}

/// Xoá mềm sản phẩm cùng đơn vị và mã vạch của nó (mã vạch dùng lại được cho hàng khác).
pub fn delete(db: &mut Db, actor: &Actor, id: &str) -> Result<(), CoreError> {
    actor.require(Permission::ProductDelete)?;
    db.write(actor, |ctx| {
        let before = load(ctx.tx, id)?;
        for (_, _, row_id) in barcode_rows(ctx.tx, id)? {
            soft_delete(ctx, "product_barcodes", &row_id)?;
        }
        for u in &before.units {
            soft_delete(ctx, "product_units", &u.id)?;
        }
        soft_delete(ctx, "products", id)?;
        sync_fts(ctx.tx, id, None)?;
        audit::record(
            ctx,
            "product.delete",
            "product",
            id,
            Some(audit_json(&before)),
            None,
        )
    })
}

/// Ghi giá nhập gần nhất của một đơn vị (dùng khi hoàn thành phiếu nhập). Không kiểm quyền:
/// caller (phiếu nhập) đã kiểm.
pub(crate) fn set_last_purchase_price(
    ctx: &WriteCtx,
    unit_id: &str,
    price: i64,
) -> Result<(), CoreError> {
    if !(0..=MAX_PRICE).contains(&price) {
        return Err(bad(
            "unit_price",
            "giá phải trong khoảng 0 đến 1.000.000.000.000",
        ));
    }
    let s = ctx.stamp();
    ctx.tx.execute(
        "UPDATE product_units SET last_purchase_price = ?1, updated_at = ?2, row_version = ?3, \
         updated_by_device = ?4 WHERE id = ?5 AND deleted_at IS NULL \
         AND last_purchase_price != ?1",
        params![price, s.now, s.row_version, s.device_id, unit_id],
    )?;
    Ok(())
}
