//! Chống ghi trùng khi client gửi lại một request ghi (A10). Điện thoại trên Wi-Fi có thể mất
//! phản hồi của một lần quét đã ghi xong rồi gửi lại; quét kiểm kho cộng dồn nên gửi lại là lệch
//! tồn (spec 2.3). Client gửi kèm `request_id` (UUID) và dùng lại đúng id đó khi gửi lại.
//!
//! [`claim`] chạy trong transaction ghi, sau kiểm quyền và kiểm chứng từ còn sửa được: lần đầu
//! ghi id vào bảng cục bộ `applied_requests` (cùng transaction, nên lần ghi lỗi không giữ id);
//! lần sau thấy id cùng `(kind, doc_id)` thì báo [`Claim::Replayed`] để tầng gọi bỏ qua mọi
//! `UPDATE` và trả chứng từ hiện tại. Bảng cục bộ không có trigger nên không sinh `change_log`.

use chrono::{DateTime, SecondsFormat};
use rusqlite::{OptionalExtension, Transaction, params};
use uuid::Uuid;

use crate::db::Db;
use crate::error::CoreError;

/// Quét mã vào phiếu kiểm kho.
pub(crate) const STOCKTAKE_SCAN: &str = "stocktake.scan";
/// Quét mã vào phiếu nhập.
pub(crate) const PURCHASE_SCAN: &str = "purchase.scan";
/// Thêm dòng vào phiếu nhập.
pub(crate) const PURCHASE_LINE: &str = "purchase.line";

/// Thời gian giữ một `request_id`.
const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Claim {
    /// Lần đầu (hoặc không có `request_id`): ghi như thường.
    Fresh,
    /// Đã áp dụng: không ghi gì, trả chứng từ hiện tại.
    Replayed,
}

fn invalid(reason: &str) -> CoreError {
    CoreError::validation("request_id", reason)
}

/// Dạng chuẩn (chữ thường, có gạch) của một UUID bất kỳ phiên bản; `None` nếu không phải UUID
/// dạng có gạch 36 ký tự.
fn normalize(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() != 36 {
        return None;
    }
    let id = Uuid::try_parse(raw).ok()?.hyphenated().to_string();
    (id == raw.to_ascii_lowercase()).then_some(id)
}

/// Giữ `request_id` cho thao tác `kind` trên chứng từ `doc_id`. `None` (client cũ, desktop) luôn
/// là [`Claim::Fresh`] và không ghi gì.
pub(crate) fn claim(
    tx: &Transaction<'_>,
    request_id: Option<&str>,
    kind: &str,
    doc_id: &str,
    now: &str,
) -> Result<Claim, CoreError> {
    let Some(raw) = request_id else {
        return Ok(Claim::Fresh);
    };
    let id = normalize(raw).ok_or_else(|| invalid("mã yêu cầu không hợp lệ"))?;
    let inserted = tx.execute(
        "INSERT INTO applied_requests(id, kind, doc_id, created_at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(id) DO NOTHING",
        params![id, kind, doc_id, now],
    )?;
    if inserted == 1 {
        return Ok(Claim::Fresh);
    }
    let seen: Option<(String, String)> = tx
        .query_row(
            "SELECT kind, doc_id FROM applied_requests WHERE id = ?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match seen {
        Some((k, d)) if k == kind && d == doc_id => Ok(Claim::Replayed),
        _ => Err(invalid("mã yêu cầu đã dùng cho thao tác khác")),
    }
}

/// Xoá các `request_id` cũ hơn 7 ngày so với `now_ms` (mili-giây Unix); trả số dòng đã xoá.
/// `pos_api::serve` gọi khi khởi động và định kỳ (mặc định mỗi ngày) trong lúc chạy.
pub fn prune_applied_requests(db: &mut Db, now_ms: i64) -> Result<usize, CoreError> {
    let cutoff = DateTime::from_timestamp_millis(now_ms.saturating_sub(RETENTION_MS))
        .ok_or_else(|| CoreError::Database(format!("thời điểm không hợp lệ: {now_ms}")))?
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    Ok(db.conn().execute(
        "DELETE FROM applied_requests WHERE created_at < ?1",
        [cutoff],
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_any_uuid_version_in_hyphenated_form() {
        let v4 = "0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c";
        assert_eq!(normalize(v4).as_deref(), Some(v4));
        assert_eq!(normalize(&v4.to_uppercase()).as_deref(), Some(v4));
        let v7 = crate::ids::new_id();
        assert_eq!(normalize(&v7), Some(v7.clone()));
        for bad in [
            "",
            "abc",
            "0b6f5f3e8c3a4f7e9d2a1c4e5f6a7b8c",
            "{0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8c}",
            "0b6f5f3e-8c3a-4f7e-9d2a-1c4e5f6a7b8z",
        ] {
            assert_eq!(normalize(bad), None, "{bad}");
        }
    }
}
