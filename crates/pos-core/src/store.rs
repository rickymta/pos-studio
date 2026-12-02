//! Thông tin cửa hàng, lưu trong `settings` khoá `store` (`{name, address, phone}`), và logo in
//! trên hoá đơn ở khoá `store.logo` (`{png, w, h}`: PNG xám base64, T21) — nằm trong `settings`
//! nên tự có trong sao lưu và bản sao.

use std::io::Cursor;

use base64::Engine;
use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageFormat};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::catalog::images::{decode_upload, flatten_on_white};
use crate::db::{Db, WriteCtx};
use crate::error::CoreError;
use crate::ids::new_id;

const STORE_KEY: &str = "store";
const LOGO_KEY: &str = "store.logo";
const MAIN_EPOCH_KEY: &str = "main_epoch";

/// Khung tối đa của logo (chấm): rộng bằng khổ 80 mm, cao 200 chấm (~25 mm); giữ tỉ lệ, chỉ thu
/// nhỏ. Lúc in, `pos-print` thu tiếp theo khổ giấy rồi hoà sắc.
pub const LOGO_MAX_WIDTH: u32 = 576;
pub const LOGO_MAX_HEIGHT: u32 = 200;
/// PNG base64 tối đa (logo đi kèm mỗi lần in hoá đơn, và nằm trong `settings` / `change_log`).
pub const LOGO_MAX_BASE64: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreInfo {
    pub store_id: String,
    pub name: String,
    pub address: String,
    pub phone: String,
    /// Logo đã chuẩn hoá (PNG xám, base64); `None` khi chưa có.
    pub logo_png: Option<String>,
}

/// Các trường `None` giữ nguyên giá trị cũ.
#[derive(Debug, Clone, Default)]
pub struct StoreInfoPatch {
    pub name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
}

/// Logo đã chuẩn hoá, sẵn để lưu ([`prepare_logo`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLogo {
    /// PNG xám 8 bit, base64 chuẩn (có padding).
    pub png_base64: String,
    pub width: u32,
    pub height: u32,
}

fn read_setting(db: &Db, key: &str) -> Option<serde_json::Value> {
    let json: String = db
        .conn()
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [key],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&json).ok()
}

/// Thông tin cửa hàng hiện tại (kèm logo); chuỗi rỗng nếu chưa có.
pub fn get_store_info(db: &Db) -> StoreInfo {
    let v = read_setting(db, STORE_KEY).unwrap_or(serde_json::Value::Null);
    let field = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let logo_png = read_setting(db, LOGO_KEY)
        .and_then(|l| l.get("png").and_then(|p| p.as_str()).map(str::to_string))
        .filter(|p| !p.is_empty());
    StoreInfo {
        store_id: db.store_id().unwrap_or_default(),
        name: field("name"),
        address: field("address"),
        phone: field("phone"),
        logo_png,
    }
}

fn to_json(info: &StoreInfo) -> serde_json::Value {
    serde_json::json!({"name": info.name, "address": info.address, "phone": info.phone})
}

/// Giá trị JSON của một khoá `settings` (chưa xoá); `None` khi thiếu hoặc JSON hỏng.
pub(crate) fn read_setting_conn(conn: &Connection, key: &str) -> Option<serde_json::Value> {
    let json: String = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [key],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&json).ok()
}

/// Kỷ nguyên máy chính (V12), khoá `settings.main_epoch`: tăng 1 mỗi lần nâng máy dự phòng
/// (hoặc khôi phục lên máy mới), để máy chính cũ biết mình đã bị thay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainEpoch {
    pub epoch: i64,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub since: Option<String>,
}

/// Kỷ nguyên máy chính hiện tại. Thiếu khoá (CSDL trước M7) hoặc giá trị hỏng → kỷ nguyên 1,
/// `device_id` = thiết bị `kind = 'main'` cũ nhất; kỷ nguyên nhỏ hơn 1 được coi là 1.
pub fn main_epoch(conn: &Connection) -> MainEpoch {
    let stored = read_setting_conn(conn, MAIN_EPOCH_KEY)
        .and_then(|v| serde_json::from_value::<MainEpoch>(v).ok());
    match stored {
        Some(mut e) => {
            e.epoch = e.epoch.max(1);
            e
        }
        None => MainEpoch {
            epoch: 1,
            device_id: conn
                .query_row(
                    "SELECT id FROM devices WHERE kind = 'main' AND deleted_at IS NULL \
                     ORDER BY created_at, id LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten(),
            since: None,
        },
    }
}

/// Ghi kỷ nguyên máy chính trong giao dịch hiện tại (setup, khôi phục, nâng).
pub(crate) fn set_main_epoch(ctx: &WriteCtx, e: &MainEpoch) -> Result<(), CoreError> {
    let value = serde_json::to_value(e)
        .map_err(|err| CoreError::Database(format!("không ghi được main_epoch: {err}")))?;
    write_setting(ctx, MAIN_EPOCH_KEY, &value)
}

/// Ghi (thêm hoặc cập nhật) một dòng `settings`.
pub(crate) fn write_setting(
    ctx: &WriteCtx,
    key: &str,
    value: &serde_json::Value,
) -> Result<(), CoreError> {
    let s = ctx.stamp();
    let value = value.to_string();
    let updated = ctx.tx.execute(
        "UPDATE settings SET value_json = ?1, updated_at = ?2, row_version = ?3, \
         updated_by_device = ?4 WHERE key = ?5 AND deleted_at IS NULL",
        rusqlite::params![value, s.now, s.row_version, s.device_id, key],
    )?;
    if updated == 0 {
        ctx.tx.execute(
            "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
             updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                new_id(),
                ctx.store_id,
                s.now,
                s.row_version,
                s.device_id,
                key,
                value
            ],
        )?;
    }
    Ok(())
}

/// Ghi (thêm hoặc cập nhật) dòng `settings` khoá `store`. Dùng chung với setup.
pub(crate) fn write_store_info(ctx: &WriteCtx, info: &StoreInfo) -> Result<(), CoreError> {
    write_setting(ctx, STORE_KEY, &to_json(info))
}

/// Cập nhật thông tin cửa hàng; cần quyền `system.settings`, ghi audit `store.update`.
pub fn update_store_info(
    db: &mut Db,
    actor: &Actor,
    patch: StoreInfoPatch,
) -> Result<StoreInfo, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let before = get_store_info(db);
    let mut after = before.clone();
    if let Some(name) = patch.name {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::validation(
                "name",
                "tên cửa hàng không được để trống",
            ));
        }
        after.name = name;
    }
    if let Some(address) = patch.address {
        after.address = address.trim().to_string();
    }
    if let Some(phone) = patch.phone {
        after.phone = phone.trim().to_string();
    }
    db.write(actor, |ctx| {
        write_store_info(ctx, &after)?;
        audit::record(
            ctx,
            "store.update",
            "store",
            &ctx.store_id,
            Some(to_json(&before)),
            Some(to_json(&after)),
        )
    })?;
    Ok(after)
}

/// Chuẩn hoá ảnh logo (không cần DB, chạy ngoài khoá DB): giải mã với giới hạn của ảnh hàng hoá
/// (R23, ≤ 10 MB), phủ nền trắng lên phần trong suốt, đổi xám, thu vừa khung 576 × 200 (giữ tỉ lệ,
/// không phóng to), mã hoá PNG xám. Ảnh hỏng / quá lớn / PNG > 64 KB base64 → lỗi field `file`.
pub fn prepare_logo(bytes: &[u8]) -> Result<PreparedLogo, CoreError> {
    let img = decode_upload(bytes).map_err(|e| match e {
        CoreError::ImageTooLarge => CoreError::validation("file", "ảnh quá lớn (tối đa 10 MB)"),
        _ => CoreError::validation(
            "file",
            "không đọc được ảnh (chỉ nhận JPEG, PNG, WebP, tối đa 40 MP)",
        ),
    })?;
    let gray: GrayImage = DynamicImage::ImageRgb8(flatten_on_white(&img)).to_luma8();
    let (w, h) = gray.dimensions();
    let scale = (f64::from(LOGO_MAX_WIDTH) / f64::from(w))
        .min(f64::from(LOGO_MAX_HEIGHT) / f64::from(h))
        .min(1.0);
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    let fitted = if (nw, nh) == (w, h) {
        gray
    } else {
        image::imageops::resize(&gray, nw, nh, FilterType::Triangle)
    };
    let mut png = Cursor::new(Vec::new());
    fitted
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|e| CoreError::Database(format!("không mã hoá được PNG: {e}")))?;
    let png_base64 = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
    if png_base64.len() > LOGO_MAX_BASE64 {
        return Err(CoreError::validation(
            "file",
            "logo quá lớn (quá 64 KB sau khi nén) — hãy dùng ảnh ít chi tiết hơn",
        ));
    }
    Ok(PreparedLogo {
        png_base64,
        width: nw,
        height: nh,
    })
}

/// Lưu logo đã chuẩn hoá; cần `system.settings`, ghi audit `store.logo` (chỉ kích thước).
pub fn save_logo(db: &mut Db, actor: &Actor, logo: PreparedLogo) -> Result<StoreInfo, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let before = get_store_info(db).logo_png.is_some();
    db.write(actor, |ctx| {
        write_setting(
            ctx,
            LOGO_KEY,
            &serde_json::json!({"png": logo.png_base64, "w": logo.width, "h": logo.height}),
        )?;
        audit::record(
            ctx,
            "store.logo",
            "store",
            &ctx.store_id,
            Some(serde_json::json!({"has_logo": before})),
            Some(serde_json::json!({"w": logo.width, "h": logo.height})),
        )
    })?;
    Ok(get_store_info(db))
}

/// Chuẩn hoá rồi lưu logo ([`prepare_logo`] + [`save_logo`]). API giải mã ngoài khoá DB nên gọi
/// riêng hai bước; hàm này cho test và công cụ.
pub fn set_logo(db: &mut Db, actor: &Actor, bytes: &[u8]) -> Result<StoreInfo, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let logo = prepare_logo(bytes)?;
    save_logo(db, actor, logo)
}

/// Bỏ logo (giá trị `null`, dòng `settings` giữ nguyên để đồng bộ như mọi cài đặt); cần
/// `system.settings`, ghi audit `store.logo`.
pub fn clear_logo(db: &mut Db, actor: &Actor) -> Result<StoreInfo, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let before = get_store_info(db).logo_png.is_some();
    if before {
        db.write(actor, |ctx| {
            write_setting(ctx, LOGO_KEY, &serde_json::Value::Null)?;
            audit::record(
                ctx,
                "store.logo",
                "store",
                &ctx.store_id,
                Some(serde_json::json!({"has_logo": true})),
                Some(serde_json::json!({"has_logo": false})),
            )
        })?;
    }
    Ok(get_store_info(db))
}
