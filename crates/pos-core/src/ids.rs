//! Sinh ID (UUID v7) và thời gian UTC.

use chrono::{SecondsFormat, Utc};
use uuid::Uuid;

/// UUID v7 dạng chuỗi; sắp xếp theo từ điển ra đúng thứ tự tạo.
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// `s` là UUID v7 ở đúng dạng chuẩn [`new_id`] sinh ra (chữ thường, có gạch); dùng để kiểm tra
/// `id` do client sinh cho chứng từ idempotent.
pub fn is_uuid_v7(s: &str) -> bool {
    Uuid::try_parse(s).is_ok_and(|u| u.get_version_num() == 7 && u.to_string() == s)
}

/// Thời điểm hiện tại, UTC ISO-8601 có mili-giây: `2026-11-26T08:15:30.123Z`.
pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
