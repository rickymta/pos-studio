//! Cài đặt bán hàng, lưu ở `settings` khoá `sales`: bán vượt tồn, mã cân, tiền tố mã nội bộ,
//! VietQR, hoá đơn in.
//!
//! `block_expired_sale` vẫn nằm ở cài đặt kho (`inventory::settings`).

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

const KEY: &str = "sales";

/// Tiền tố mặc định của mã vạch nội bộ (T15); mã cân mặc định dùng 20–28.
pub const DEFAULT_INTERNAL_PREFIX: &str = "29";

fn default_internal_prefix() -> String {
    DEFAULT_INTERNAL_PREFIX.to_string()
}

/// Phần giá trị trên tem cân là khối lượng hay thành tiền.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScaleValueKind {
    Weight,
    Price,
}

/// Mã cân EAN-13: `tiền tố (2) + PLU (plu_len) + giá trị + số kiểm tra (1)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScaleSettings {
    pub enabled: bool,
    /// Mỗi tiền tố đúng 2 chữ số và bắt đầu bằng `2`.
    pub prefixes: Vec<String>,
    /// Số chữ số của PLU, `4..=6`.
    pub plu_len: u8,
    pub value_kind: ScaleValueKind,
    /// Số chữ số thập phân của phần giá trị (kg hoặc nghìn đồng), `0..=3`.
    pub value_decimals: u8,
}

impl Default for ScaleSettings {
    fn default() -> Self {
        ScaleSettings {
            enabled: true,
            // `29` dành cho mã nội bộ ([`DEFAULT_INTERNAL_PREFIX`]).
            prefixes: (20..=28).map(|n| n.to_string()).collect(),
            plu_len: 5,
            value_kind: ScaleValueKind::Weight,
            value_decimals: 3,
        }
    }
}

/// Tài khoản nhận chuyển khoản để dựng mã VietQR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VietQrSettings {
    /// Mã BIN ngân hàng (NAPAS), đúng 6 chữ số.
    pub bank_bin: String,
    /// Số tài khoản, 1–19 ký tự `[0-9A-Z]`.
    pub account_no: String,
    /// Tên chủ tài khoản, ASCII in hoa không dấu, tối đa 50 ký tự.
    pub account_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReceiptSettings {
    /// Dòng chữ cuối hoá đơn, tối đa 200 ký tự.
    pub footer: String,
    pub show_barcode: bool,
    pub show_transfer_qr: bool,
    /// In logo cửa hàng (nếu đã tải lên) ở đầu hoá đơn; mặc định bật.
    pub show_logo: bool,
}

impl Default for ReceiptSettings {
    fn default() -> Self {
        ReceiptSettings {
            footer: String::new(),
            show_barcode: true,
            show_transfer_qr: false,
            show_logo: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesSettings {
    /// Cho phép bán vượt tồn (còn cần quyền `sale.sell_out_of_stock`), mặc định bật.
    pub allow_sell_beyond_stock: bool,
    pub scale: ScaleSettings,
    /// Tiền tố (2 chữ số, bắt đầu bằng `2`) của mã vạch nội bộ EAN-13; không được nằm trong
    /// `scale.prefixes` (kể cả khi mã cân đang tắt).
    #[serde(default = "default_internal_prefix")]
    pub internal_prefix: String,
    /// `None` = chưa cấu hình VietQR.
    pub vietqr: Option<VietQrSettings>,
    pub receipt: ReceiptSettings,
}

impl Default for SalesSettings {
    fn default() -> Self {
        SalesSettings {
            allow_sell_beyond_stock: true,
            scale: ScaleSettings::default(),
            internal_prefix: default_internal_prefix(),
            vietqr: None,
            receipt: ReceiptSettings::default(),
        }
    }
}

fn validate_scale(s: &ScaleSettings) -> Result<(), CoreError> {
    let bad_prefix =
        |p: &String| p.len() != 2 || !p.starts_with('2') || !p.bytes().all(|b| b.is_ascii_digit());
    if s.prefixes.iter().any(bad_prefix) {
        return Err(CoreError::validation(
            "scale.prefixes",
            "mỗi tiền tố gồm đúng 2 chữ số và bắt đầu bằng 2",
        ));
    }
    let mut seen = s.prefixes.clone();
    seen.sort();
    seen.dedup();
    if seen.len() != s.prefixes.len() {
        return Err(CoreError::validation("scale.prefixes", "tiền tố bị lặp"));
    }
    if s.enabled && s.prefixes.is_empty() {
        return Err(CoreError::validation(
            "scale.prefixes",
            "bật mã cân thì cần ít nhất một tiền tố",
        ));
    }
    if !(4..=6).contains(&s.plu_len) {
        return Err(CoreError::validation(
            "scale.plu_len",
            "mã PLU dài từ 4 đến 6 chữ số",
        ));
    }
    if s.value_decimals > 3 {
        return Err(CoreError::validation(
            "scale.value_decimals",
            "số chữ số thập phân từ 0 đến 3",
        ));
    }
    Ok(())
}

fn valid_internal_prefix(p: &str) -> bool {
    p.len() == 2 && p.starts_with('2') && p.bytes().all(|b| b.is_ascii_digit())
}

/// Tiền tố mã nội bộ đúng dạng (field `internal_prefix`) và không trùng tiền tố mã cân (field
/// `scale.prefixes`), kể cả khi mã cân đang tắt (bật lại sẽ trùng). Kiểm khi lưu cài đặt và khi
/// cấp mã nội bộ; cài đặt đã lưu từ trước (có `29` trong mã cân) không bị sửa tự động.
pub(crate) fn check_internal_prefix(s: &SalesSettings) -> Result<(), CoreError> {
    if !valid_internal_prefix(&s.internal_prefix) {
        return Err(CoreError::validation(
            "internal_prefix",
            "tiền tố mã nội bộ gồm đúng 2 chữ số và bắt đầu bằng 2",
        ));
    }
    if s.scale.prefixes.contains(&s.internal_prefix) {
        return Err(CoreError::validation(
            "scale.prefixes",
            &format!("tiền tố {} đang dành cho mã nội bộ", s.internal_prefix),
        ));
    }
    Ok(())
}

fn validate_vietqr(q: &VietQrSettings) -> Result<(), CoreError> {
    if q.bank_bin.len() != 6 || !q.bank_bin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CoreError::validation(
            "vietqr.bank_bin",
            "mã BIN ngân hàng gồm đúng 6 chữ số",
        ));
    }
    let n = q.account_no.len();
    if !(1..=19).contains(&n)
        || !q
            .account_no
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
    {
        return Err(CoreError::validation(
            "vietqr.account_no",
            "số tài khoản gồm 1–19 ký tự chữ số hoặc chữ in hoa",
        ));
    }
    let name = &q.account_name;
    if name.trim().is_empty()
        || name.len() > 50
        || !name
            .bytes()
            .all(|b| b == b' ' || b.is_ascii_digit() || b.is_ascii_uppercase())
    {
        return Err(CoreError::validation(
            "vietqr.account_name",
            "tên chủ tài khoản viết in hoa không dấu, tối đa 50 ký tự",
        ));
    }
    Ok(())
}

fn validate_receipt(r: &ReceiptSettings) -> Result<(), CoreError> {
    if r.footer.chars().count() > 200 {
        return Err(CoreError::validation("receipt.footer", "tối đa 200 ký tự"));
    }
    Ok(())
}

/// Chuẩn hoá chuỗi (bỏ khoảng trắng thừa, in hoa mã tài khoản) rồi kiểm tra; field lỗi dạng
/// `scale.plu_len`, `vietqr.bank_bin`, ….
fn normalize(mut s: SalesSettings) -> Result<SalesSettings, CoreError> {
    s.scale.prefixes = s
        .scale
        .prefixes
        .iter()
        .map(|p| p.trim().to_string())
        .collect();
    validate_scale(&s.scale)?;
    s.internal_prefix = s.internal_prefix.trim().to_string();
    check_internal_prefix(&s)?;
    if let Some(q) = &mut s.vietqr {
        q.bank_bin = q.bank_bin.trim().to_string();
        q.account_no = q.account_no.trim().to_ascii_uppercase();
        q.account_name = q
            .account_name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_uppercase();
        validate_vietqr(q)?;
    }
    s.receipt.footer = s.receipt.footer.trim().to_string();
    validate_receipt(&s.receipt)?;
    Ok(s)
}

/// Phần `key` của `v` theo kiểu `T` nếu đọc được và hợp lệ, ngược lại `None`.
fn section<T: for<'de> Deserialize<'de>>(
    v: &Value,
    key: &str,
    valid: impl Fn(&T) -> Result<(), CoreError>,
) -> Option<T> {
    let t: T = serde_json::from_value(v.get(key)?.clone()).ok()?;
    valid(&t).is_ok().then_some(t)
}

fn from_json(v: &Value) -> SalesSettings {
    let d = SalesSettings::default();
    SalesSettings {
        allow_sell_beyond_stock: v
            .get("allow_sell_beyond_stock")
            .and_then(Value::as_bool)
            .unwrap_or(d.allow_sell_beyond_stock),
        scale: section(v, "scale", validate_scale).unwrap_or(d.scale),
        internal_prefix: v
            .get("internal_prefix")
            .and_then(Value::as_str)
            .filter(|p| valid_internal_prefix(p))
            .map_or(d.internal_prefix, str::to_string),
        vietqr: section(v, "vietqr", validate_vietqr),
        receipt: section(v, "receipt", validate_receipt).unwrap_or(d.receipt),
    }
}

fn to_json(s: &SalesSettings) -> Value {
    serde_json::to_value(s).unwrap_or(Value::Null)
}

/// Cài đặt hiện tại đọc trong một kết nối / transaction có sẵn; phần thiếu hoặc không hợp lệ
/// lấy giá trị mặc định (VietQR không hợp lệ coi như chưa cấu hình).
pub(crate) fn get_conn(conn: &Connection) -> SalesSettings {
    let json: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [KEY],
            |r| r.get(0),
        )
        .ok();
    let v: Value = json
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or(Value::Null);
    from_json(&v)
}

/// Cài đặt bán hàng hiện tại.
pub fn get(db: &Db) -> SalesSettings {
    get_conn(db.conn())
}

/// Cập nhật cài đặt bán hàng; cần `system.settings`, ghi audit `settings.sales`.
pub fn update(db: &mut Db, actor: &Actor, s: SalesSettings) -> Result<SalesSettings, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let new = normalize(s)?;
    let before = get(db);
    db.write(actor, |ctx| {
        let st = ctx.stamp();
        let value = to_json(&new).to_string();
        let updated = ctx.tx.execute(
            "UPDATE settings SET value_json = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE key = ?5 AND deleted_at IS NULL",
            rusqlite::params![value, st.now, st.row_version, st.device_id, KEY],
        )?;
        if updated == 0 {
            ctx.tx.execute(
                "INSERT INTO settings(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, key, value_json) VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    new_id(),
                    ctx.store_id,
                    st.now,
                    st.row_version,
                    st.device_id,
                    KEY,
                    value
                ],
            )?;
        }
        audit::record(
            ctx,
            "settings.sales",
            "settings",
            KEY,
            Some(to_json(&before)),
            Some(to_json(&new)),
        )
    })?;
    Ok(new)
}
