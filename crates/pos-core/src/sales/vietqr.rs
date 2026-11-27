//! Mã VietQR chuyển khoản (chuẩn EMVCo QR của NAPAS) và việc giữ trước mã hoá đơn để làm nội
//! dung chuyển khoản (S4).
//!
//! Phần thuần ([`crc16_ccitt`], [`content_ascii`], [`payload`], [`qr_svg`]) không đụng DB.

use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};
use rusqlite::{OptionalExtension, params};
use unicode_normalization::UnicodeNormalization;

use super::settings;
use crate::auth::{Actor, Permission};
use crate::db::{Db, WriteCtx, next_code};
use crate::error::CoreError;
use crate::ids::{is_uuid_v7, now_utc};

/// Tiền tối đa (VND) theo ràng buộc chung.
const MAX_AMOUNT: i64 = 1_000_000_000_000;
/// Độ dài tối đa của nội dung chuyển khoản.
const CONTENT_MAX: usize = 25;

/// CRC-16/CCITT-FALSE: đa thức `0x1021`, giá trị đầu `0xFFFF`, không đảo bit, không XOR cuối.
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Nội dung chuyển khoản an toàn cho mọi ngân hàng: bỏ dấu (giữ hoa thường, `đ` thành `d`), chỉ
/// giữ `[A-Za-z0-9 ]`, gộp khoảng trắng, cắt còn 25 ký tự.
pub fn content_ascii(s: &str) -> String {
    let kept: String = s
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .map(|c| match c {
            'đ' => 'd',
            'Đ' => 'D',
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    joined
        .chars()
        .take(CONTENT_MAX)
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub struct VietQrInput<'a> {
    /// Mã BIN ngân hàng, đúng 6 chữ số.
    pub bank_bin: &'a str,
    /// Số tài khoản, 1–19 ký tự `[0-9A-Z]`.
    pub account_no: &'a str,
    /// `None` = mã tĩnh (người chuyển tự nhập số tiền).
    pub amount: Option<i64>,
    /// Qua [`content_ascii`]; rỗng thì bỏ hẳn tag 62.
    pub content: &'a str,
}

/// Một trường TLV: tag 2 chữ số, độ dài 2 chữ số, giá trị (ASCII, tối đa 99 byte).
fn tlv(tag: &str, value: &str) -> String {
    debug_assert!(value.len() <= 99, "giá trị TLV quá dài");
    format!("{tag}{:02}{value}", value.len())
}

/// Chuỗi VietQR (EMVCo) theo thứ tự tag 00, 01, 38, 53, 54, 58, 62, 63; CRC tính trên toàn chuỗi
/// tới hết `6304` và in hoa 4 chữ số hex.
pub fn payload(i: &VietQrInput) -> Result<String, CoreError> {
    if i.bank_bin.len() != 6 || !i.bank_bin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CoreError::validation(
            "bank_bin",
            "mã BIN ngân hàng gồm đúng 6 chữ số",
        ));
    }
    if !(1..=19).contains(&i.account_no.len())
        || !i
            .account_no
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
    {
        return Err(CoreError::validation(
            "account_no",
            "số tài khoản gồm 1–19 ký tự chữ số hoặc chữ in hoa",
        ));
    }
    if let Some(a) = i.amount
        && !(1..=MAX_AMOUNT).contains(&a)
    {
        return Err(CoreError::validation(
            "amount",
            "số tiền từ 1 đến 1.000.000.000.000",
        ));
    }
    let beneficiary = format!("{}{}", tlv("00", i.bank_bin), tlv("01", i.account_no));
    let merchant = format!(
        "{}{}{}",
        tlv("00", "A000000727"),
        tlv("01", &beneficiary),
        tlv("02", "QRIBFTTA")
    );
    let mut s = String::with_capacity(160);
    s.push_str(&tlv("00", "01"));
    s.push_str(&tlv("01", if i.amount.is_some() { "12" } else { "11" }));
    s.push_str(&tlv("38", &merchant));
    s.push_str(&tlv("53", "704"));
    if let Some(a) = i.amount {
        s.push_str(&tlv("54", &a.to_string()));
    }
    s.push_str(&tlv("58", "VN"));
    let content = content_ascii(i.content);
    if !content.is_empty() {
        s.push_str(&tlv("62", &tlv("08", &content)));
    }
    s.push_str("6304");
    let crc = crc16_ccitt(s.as_bytes());
    s.push_str(&format!("{crc:04X}"));
    Ok(s)
}

/// Ảnh SVG của mã QR (mức sửa lỗi M, tối thiểu 240 × 240), bắt đầu bằng `<svg` (bỏ khai báo
/// XML) để nhúng thẳng vào HTML.
pub fn qr_svg(payload: &str) -> String {
    match QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M) {
        Ok(code) => {
            let svg = code.render::<svg::Color>().min_dimensions(240, 240).build();
            match svg.find("<svg") {
                Some(start) => svg[start..].to_string(),
                None => svg,
            }
        }
        // Chỉ khi dữ liệu vượt dung lượng QR; chuỗi VietQR luôn ngắn hơn nhiều.
        Err(_) => String::new(),
    }
}

/// Mã QR chuyển khoản cho một hoá đơn (đã có, hoặc sắp tạo với `id` do client sinh).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceQr {
    pub invoice_id: String,
    /// Mã hoá đơn thật, hoặc mã `HD` đã giữ trước; cũng là nội dung chuyển khoản.
    pub code: String,
    pub amount: i64,
    pub payload: String,
    pub svg: String,
    pub bank_bin: String,
    pub account_no: String,
    pub account_name: String,
}

/// QR chuyển khoản `amount` cho hoá đơn `invoice_id`; cần `sale.sell`.
///
/// - chưa cài VietQR → field `vietqr`; `invoice_id` không phải UUID v7 → field `invoice_id`;
///   `amount` ngoài `1..=1.000.000.000.000` → field `amount`;
/// - hoá đơn đã có thì dùng mã thật của nó;
/// - chưa có thì giữ trước một mã `HD` trong `doc_code_reservations` (gọi lại cùng id ra cùng
///   mã, không tốn thêm số); checkout lấy lại mã này bằng [`take_reserved_code`].
pub fn invoice_qr(
    db: &mut Db,
    actor: &Actor,
    invoice_id: &str,
    amount: i64,
) -> Result<InvoiceQr, CoreError> {
    actor.require(Permission::SaleSell)?;
    let Some(q) = settings::get(db).vietqr else {
        return Err(CoreError::validation(
            "vietqr",
            "chưa cài đặt tài khoản nhận chuyển khoản VietQR",
        ));
    };
    if !is_uuid_v7(invoice_id) {
        return Err(CoreError::validation(
            "invoice_id",
            "id hoá đơn phải là UUID v7",
        ));
    }
    if !(1..=MAX_AMOUNT).contains(&amount) {
        return Err(CoreError::validation(
            "amount",
            "số tiền từ 1 đến 1.000.000.000.000",
        ));
    }
    let existing: Option<String> = db.conn().query_row(
        "SELECT (SELECT code FROM invoices WHERE id = ?1), \
                (SELECT code FROM doc_code_reservations WHERE ref_id = ?1)",
        [invoice_id],
        |r| Ok(r.get::<_, Option<String>>(0)?.or(r.get(1)?)),
    )?;
    let code = match existing {
        Some(c) => c,
        None => db.write(actor, |ctx| {
            let code = next_code(ctx, "HD")?;
            ctx.tx.execute(
                "INSERT INTO doc_code_reservations(ref_id, code, created_at) VALUES (?1, ?2, ?3)",
                params![invoice_id, code, now_utc()],
            )?;
            Ok(code)
        })?,
    };
    let payload = payload(&VietQrInput {
        bank_bin: &q.bank_bin,
        account_no: &q.account_no,
        amount: Some(amount),
        content: &code,
    })?;
    Ok(InvoiceQr {
        invoice_id: invoice_id.to_string(),
        svg: qr_svg(&payload),
        code,
        amount,
        payload,
        bank_bin: q.bank_bin,
        account_no: q.account_no,
        account_name: q.account_name,
    })
}

/// Lấy và xoá mã `HD` đã giữ cho `invoice_id` (nếu có), trong transaction của checkout.
#[allow(dead_code)] // Task 7 (checkout) dùng.
pub(crate) fn take_reserved_code(
    ctx: &WriteCtx,
    invoice_id: &str,
) -> Result<Option<String>, CoreError> {
    let code = ctx
        .tx
        .query_row(
            "DELETE FROM doc_code_reservations WHERE ref_id = ?1 RETURNING code",
            [invoice_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(code)
}
