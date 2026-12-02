//! Ảnh sản phẩm: tải lên (thu nhỏ + thumbnail JPEG), xoá, sắp xếp.
//!
//! Không có cột `is_primary`: ảnh chính là ảnh chưa xoá đứng đầu theo `(sort, id)`, nên "ảnh đầu
//! tiên tự thành ảnh chính" và "xoá ảnh chính thì ảnh kế tiếp lên thay" đều suy ra từ thứ tự.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage,
    codecs::jpeg::JpegEncoder,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::soft_delete;
use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

/// Dung lượng tối đa của ảnh tải lên.
pub const MAX_UPLOAD_BYTES: usize = 10 * 1024 * 1024;
/// Cạnh dài tối đa của bản `full` và `thumb`.
pub const FULL_MAX_EDGE: u32 = 1024;
pub const THUMB_MAX_EDGE: u32 = 256;
const JPEG_QUALITY: u8 = 85;
/// Chặn "bom giải nén": ảnh nhỏ về dung lượng nhưng khai kích thước khổng lồ.
const MAX_DIMENSION: u32 = 10_000;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_DECODE_ALLOC: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductImage {
    pub id: String,
    pub product_id: String,
    pub sort: i64,
    /// Dẫn xuất: ảnh đầu tiên theo `(sort, id)` là ảnh chính (không có cột `is_primary`).
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSize {
    Full,
    Thumb,
}

/// Đường dẫn file ảnh: `<id>.jpg` hoặc `<id>_thumb.jpg`.
pub fn image_path(images_dir: &Path, image_id: &str, size: ImageSize) -> PathBuf {
    match size {
        ImageSize::Full => images_dir.join(format!("{image_id}.jpg")),
        ImageSize::Thumb => images_dir.join(format!("{image_id}_thumb.jpg")),
    }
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

/// Ảnh có tồn tại (chưa xoá) không. Dùng cho endpoint đọc ảnh công khai.
pub fn exists(db: &Db, image_id: &str) -> Result<bool, CoreError> {
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM product_images WHERE id = ?1 AND deleted_at IS NULL",
            [image_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Hai bản JPEG đã dựng sẵn trong bộ nhớ, chờ ghi file + DB bởi [`add_image`].
#[derive(Debug)]
pub struct PreparedImage {
    full: Vec<u8>,
    thumb: Vec<u8>,
}

/// Kiểm tra, giải mã JPEG/PNG/WebP (áp dụng xoay theo EXIF) rồi dựng hai bản JPEG: full và thumb.
/// Thuần tuý, không đụng DB: gọi ngoài khoá DB vì giải mã/thu nhỏ có thể mất vài giây.
pub fn prepare(bytes: &[u8]) -> Result<PreparedImage, CoreError> {
    let img = decode_upload(bytes)?;
    let full = shrink(img, FULL_MAX_EDGE);
    let thumb = shrink(full.clone(), THUMB_MAX_EDGE);
    Ok(PreparedImage {
        full: encode_jpeg(&full)?,
        thumb: encode_jpeg(&thumb)?,
    })
}

/// Giải mã ảnh tải lên (JPEG / PNG / WebP) với các giới hạn R23 (≤ 10 MB, ≤ 10.000 px mỗi cạnh,
/// ≤ 40 MP), đã xoay theo EXIF. Dùng chung cho ảnh sản phẩm và logo cửa hàng.
pub(crate) fn decode_upload(bytes: &[u8]) -> Result<DynamicImage, CoreError> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(CoreError::ImageTooLarge);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| CoreError::ImageInvalid)?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    ) {
        return Err(CoreError::ImageInvalid);
    }
    // Bộ giải mã JPEG rất dễ dãi: file bị cắt cụt vẫn "giải mã được" (phần thiếu là xám).
    if reader.format() == Some(ImageFormat::Jpeg) && !jpeg_is_complete(bytes) {
        return Err(CoreError::ImageInvalid);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| CoreError::ImageInvalid)?;
    // Kích thước đọc từ tiêu đề, trước khi cấp phát bộ nhớ cho ảnh.
    let (w, h) = decoder.dimensions();
    if w > MAX_DIMENSION || h > MAX_DIMENSION || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(CoreError::ImageInvalid);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| CoreError::ImageInvalid)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// JPEG có đủ dữ liệu ảnh không: sau tiêu đề quét đầu tiên (SOS) phải gặp marker EOI (`FF D9`).
/// Dữ liệu entropy luôn chèn `00` sau mỗi `FF` nên `FF D9` ở đó chỉ có thể là EOI thật; EOI của
/// ảnh thu nhỏ nhúng trong EXIF nằm trước SOS nên không bị tính nhầm. Cho phép rác sau EOI.
fn jpeg_is_complete(b: &[u8]) -> bool {
    let be16 = |i: usize| -> Option<usize> {
        Some(usize::from(*b.get(i)?) << 8 | usize::from(*b.get(i + 1)?))
    };
    let mut pos = 2; // sau SOI
    loop {
        if b.get(pos) != Some(&0xFF) {
            return false;
        }
        let Some(&marker) = b.get(pos + 1) else {
            return false;
        };
        match marker {
            0xFF => pos += 1, // byte đệm
            0x01 | 0xD0..=0xD8 => pos += 2,
            0xD9 => return false, // EOI trước khi có dữ liệu ảnh
            0xDA => {
                let Some(len) = be16(pos + 2) else {
                    return false;
                };
                return b
                    .get(pos + 2 + len..)
                    .is_some_and(|rest| rest.windows(2).any(|w| w == [0xFF, 0xD9]));
            }
            _ => match be16(pos + 2) {
                Some(len) => pos += 2 + len,
                None => return false,
            },
        }
    }
}

/// Chỉ thu nhỏ khi cạnh dài vượt `max_edge`; giữ nguyên tỉ lệ, không phóng to.
fn shrink(img: DynamicImage, max_edge: u32) -> DynamicImage {
    if img.width().max(img.height()) <= max_edge {
        img
    } else {
        img.resize(max_edge, max_edge, FilterType::Lanczos3)
    }
}

/// JPEG không có kênh alpha: ghép ảnh trong suốt lên nền trắng.
pub(crate) fn flatten_on_white(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = u32::from(p[3]);
        let blend = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        out.put_pixel(x, y, image::Rgb([blend(p[0]), blend(p[1]), blend(p[2])]));
    }
    out
}

fn encode_jpeg(img: &DynamicImage) -> Result<Vec<u8>, CoreError> {
    let rgb = flatten_on_white(img);
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY)
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|e| CoreError::Database(format!("không mã hoá được JPEG: {e}")))?;
    Ok(buf)
}

fn io_err(e: std::io::Error) -> CoreError {
    CoreError::Database(format!("lỗi ghi file ảnh: {e}"))
}

/// Xoá mọi file (kể cả file tạm) của một ảnh; bỏ qua lỗi.
fn remove_files(images_dir: &Path, image_id: &str) {
    for size in [ImageSize::Full, ImageSize::Thumb] {
        let path = image_path(images_dir, image_id, size);
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(PathBuf::from(tmp));
    }
}

/// Ghi `bytes` ra `<path>.tmp`, fsync, rồi đổi tên thành `path`.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut tmp = path.to_path_buf().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(io_err)?;
        f.write_all(bytes).map_err(io_err)?;
        f.sync_all().map_err(io_err)?;
    }
    std::fs::rename(&tmp, path).map_err(io_err)
}

fn product_exists(conn: &Connection, product_id: &str) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM products WHERE id = ?1 AND deleted_at IS NULL",
            [product_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Ghi ảnh đã [`prepare`] và thêm vào cuối danh sách ảnh của sản phẩm; cần `product.edit`.
pub fn add_image(
    db: &mut Db,
    actor: &Actor,
    images_dir: &Path,
    product_id: &str,
    prepared: PreparedImage,
) -> Result<ProductImage, CoreError> {
    actor.require(Permission::ProductEdit)?;
    if !product_exists(db.conn(), product_id)? {
        return Err(CoreError::NotFound);
    }
    let PreparedImage { full, thumb } = prepared;

    let id = new_id();
    let written = (|| {
        write_atomic(&image_path(images_dir, &id, ImageSize::Full), &full)?;
        write_atomic(&image_path(images_dir, &id, ImageSize::Thumb), &thumb)
    })();
    if let Err(e) = written {
        remove_files(images_dir, &id);
        return Err(e);
    }

    let inserted = db.write(actor, |ctx| {
        // Sản phẩm có thể bị xoá giữa lúc giải mã và lúc ghi.
        if !product_exists(ctx.tx, product_id)? {
            return Err(CoreError::NotFound);
        }
        let sort: i64 = ctx.tx.query_row(
            "SELECT COALESCE(MAX(sort) + 1, 0) FROM product_images \
             WHERE product_id = ?1 AND deleted_at IS NULL",
            [product_id],
            |r| r.get(0),
        )?;
        let s = ctx.stamp();
        ctx.tx.execute(
            "INSERT INTO product_images(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, product_id, file_name, sort) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                product_id,
                format!("{id}.jpg"),
                sort
            ],
        )?;
        audit::record(
            ctx,
            "product.image_add",
            "product",
            product_id,
            None,
            Some(json!({"image_id": id, "sort": sort})),
        )
    });
    if let Err(e) = inserted {
        remove_files(images_dir, &id);
        return Err(e);
    }
    list_for_product(db.conn(), product_id)?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or(CoreError::NotFound)
}

/// Xoá mềm ảnh và xoá file; ảnh kế tiếp theo `sort` tự thành ảnh chính. Cần `product.edit`.
pub fn delete_image(
    db: &mut Db,
    actor: &Actor,
    images_dir: &Path,
    product_id: &str,
    image_id: &str,
) -> Result<(), CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| {
        let found = ctx
            .tx
            .query_row(
                "SELECT 1 FROM product_images \
                 WHERE id = ?1 AND product_id = ?2 AND deleted_at IS NULL",
                params![image_id, product_id],
                |_| Ok(()),
            )
            .optional()?;
        if found.is_none() {
            return Err(CoreError::NotFound);
        }
        soft_delete(ctx, "product_images", image_id)?;
        audit::record(
            ctx,
            "product.image_delete",
            "product",
            product_id,
            Some(json!({"image_id": image_id})),
            None,
        )
    })?;
    // DB đã commit; file mồ côi (nếu xoá lỗi) không ảnh hưởng tính đúng đắn.
    remove_files(images_dir, image_id);
    Ok(())
}

/// Đặt lại thứ tự ảnh: `ordered_ids` phải đúng bằng tập ảnh hiện có của sản phẩm.
/// Ảnh đứng đầu là ảnh chính. Cần `product.edit`.
pub fn reorder(
    db: &mut Db,
    actor: &Actor,
    product_id: &str,
    ordered_ids: Vec<String>,
) -> Result<Vec<ProductImage>, CoreError> {
    actor.require(Permission::ProductEdit)?;
    db.write(actor, |ctx| {
        if !product_exists(ctx.tx, product_id)? {
            return Err(CoreError::NotFound);
        }
        let current: HashSet<String> = list_for_product(ctx.tx, product_id)?
            .into_iter()
            .map(|i| i.id)
            .collect();
        let given: HashSet<&String> = ordered_ids.iter().collect();
        if given.len() != ordered_ids.len() {
            return Err(CoreError::validation("ids", "có ảnh bị lặp"));
        }
        if let Some(bad) = ordered_ids.iter().find(|id| !current.contains(*id)) {
            return Err(CoreError::validation(
                "ids",
                &format!("ảnh {bad} không thuộc sản phẩm này"),
            ));
        }
        if ordered_ids.len() != current.len() {
            return Err(CoreError::validation(
                "ids",
                "phải liệt kê đủ mọi ảnh của sản phẩm",
            ));
        }
        for (i, id) in ordered_ids.iter().enumerate() {
            let s = ctx.stamp();
            ctx.tx.execute(
                "UPDATE product_images SET sort = ?1, updated_at = ?2, row_version = ?3, \
                 updated_by_device = ?4 WHERE id = ?5",
                params![i as i64, s.now, s.row_version, s.device_id, id],
            )?;
        }
        audit::record(
            ctx,
            "product.image_reorder",
            "product",
            product_id,
            None,
            Some(json!({"ids": ordered_ids})),
        )
    })?;
    list_for_product(db.conn(), product_id)
}
