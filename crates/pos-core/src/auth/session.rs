//! Đăng nhập, xác thực phiên và đăng xuất.
//!
//! Token phiên là 32 byte ngẫu nhiên (base64url); DB chỉ lưu SHA-256. Phiên hết hạn sau
//! 12 giờ không dùng: mỗi lần `authenticate` thành công đẩy `expires_at` lên `now + 12h`.

use std::sync::OnceLock;

use chrono::{DateTime, SecondsFormat};
use rusqlite::{Connection, OptionalExtension, params};

use super::token::{new_token, sha256_hex};
use super::users::{UserInfo, get_user_info};
use super::{Actor, Permission, password, roles};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

/// Thời gian không dùng tối đa của một phiên: 12 giờ.
const SESSION_IDLE_MS: i64 = 12 * 60 * 60 * 1000;

pub enum Credential {
    Password(String),
    Pin(String),
}

#[derive(Debug, Clone)]
pub struct LoginOutput {
    /// Token thô, chỉ trả về một lần.
    pub session_token: String,
    pub user: UserInfo,
    pub permissions: Vec<Permission>,
}

/// Thời điểm (mili-giây Unix) dạng ISO-8601 UTC; cùng định dạng nên so sánh chuỗi = so sánh thời gian.
fn iso(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Tìm thiết bị theo token: không có → `UNAUTHENTICATED`, đã thu hồi → `DEVICE_REVOKED`.
fn find_device(conn: &Connection, device_token: &str) -> Result<String, CoreError> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT id, revoked_at FROM devices WHERE token_hash = ?1 AND deleted_at IS NULL",
            [sha256_hex(device_token)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => Err(CoreError::Unauthenticated),
        Some((_, Some(_))) => Err(CoreError::DeviceRevoked),
        Some((id, None)) => Ok(id),
    }
}

fn touch_device(conn: &Connection, device_id: &str, now_ms: i64) -> Result<(), CoreError> {
    conn.execute(
        "INSERT INTO device_presence(device_id, last_seen_at) VALUES (?1, ?2) \
         ON CONFLICT(device_id) DO UPDATE SET last_seen_at = excluded.last_seen_at",
        params![device_id, iso(now_ms)],
    )?;
    Ok(())
}

/// Băm giả để thời gian xử lý không tiết lộ username có tồn tại hay không.
fn burn_verify(secret: &str) {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let hash = DUMMY.get_or_init(|| password::hash("khong-ai-dung-mat-khau-nay"));
    let _ = password::verify(secret, hash);
}

pub fn login(
    db: &mut Db,
    device_token: &str,
    username: &str,
    cred: Credential,
    now_ms: i64,
) -> Result<LoginOutput, CoreError> {
    let conn = db.conn();
    let device_id = find_device(conn, device_token)?;

    let row: Option<(String, String, Option<String>, bool)> = conn
        .query_row(
            "SELECT id, password_hash, pin_hash, active FROM users \
             WHERE username = ?1 COLLATE NOCASE AND deleted_at IS NULL",
            [username.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let secret = match &cred {
        Credential::Password(s) | Credential::Pin(s) => s.as_str(),
    };
    // User không tồn tại, bị khoá hoặc chưa đặt PIN: vẫn băm giả để cùng thời gian xử lý.
    let stored = row.as_ref().filter(|u| u.3).and_then(|u| match &cred {
        Credential::Password(_) => Some(u.1.as_str()),
        Credential::Pin(_) => u.2.as_deref(),
    });
    let verified = match stored {
        Some(h) => password::verify(secret, h),
        None => {
            burn_verify(secret);
            false
        }
    };
    let user_id = match row {
        Some(u) if verified => u.0,
        _ => return Err(CoreError::InvalidCredentials),
    };

    let token = new_token();
    conn.execute("DELETE FROM sessions WHERE expires_at <= ?1", [iso(now_ms)])?;
    conn.execute(
        "INSERT INTO sessions(id, user_id, device_id, token_hash, created_at, expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            new_id(),
            user_id,
            device_id,
            sha256_hex(&token),
            iso(now_ms),
            iso(now_ms + SESSION_IDLE_MS)
        ],
    )?;
    touch_device(conn, &device_id, now_ms)?;

    let user = get_user_info(conn, &user_id)?;
    let actor = roles::build_actor(conn, &user_id, &user.role_id, &device_id)?;
    let mut permissions: Vec<Permission> = actor.permissions.into_iter().collect();
    permissions.sort();
    Ok(LoginOutput {
        session_token: token,
        user,
        permissions,
    })
}

/// Xác thực phiên và dựng `Actor`. Phiên hết hạn, bị huỷ hoặc user bị khoá → `UNAUTHENTICATED`.
/// Thành công thì gia hạn phiên thêm 12 giờ và cập nhật `device_presence`.
pub fn authenticate(
    db: &mut Db,
    device_token: &str,
    session_token: &str,
    now_ms: i64,
) -> Result<Actor, CoreError> {
    let conn = db.conn();
    let device_id = find_device(conn, device_token)?;
    let row: Option<(String, String, String, String, bool)> = conn
        .query_row(
            "SELECT s.id, s.user_id, s.expires_at, u.role_id, u.active \
             FROM sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = ?1 AND s.device_id = ?2 AND u.deleted_at IS NULL",
            params![sha256_hex(session_token), device_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let (session_id, user_id, expires_at, role_id, active) =
        row.ok_or(CoreError::Unauthenticated)?;
    if !active || expires_at <= iso(now_ms) {
        conn.execute("DELETE FROM sessions WHERE id = ?1", [&session_id])?;
        return Err(CoreError::Unauthenticated);
    }
    conn.execute(
        "UPDATE sessions SET expires_at = ?1 WHERE id = ?2",
        params![iso(now_ms + SESSION_IDLE_MS), session_id],
    )?;
    touch_device(conn, &device_id, now_ms)?;
    roles::build_actor(conn, &user_id, &role_id, &device_id)
}

pub fn logout(db: &mut Db, session_token: &str) -> Result<(), CoreError> {
    db.conn().execute(
        "DELETE FROM sessions WHERE token_hash = ?1",
        [sha256_hex(session_token)],
    )?;
    Ok(())
}

/// Huỷ mọi phiên của một user. Gọi khi khoá user, đổi mật khẩu hoặc đổi vai trò
/// (trong cùng transaction với thay đổi đó; `Transaction` tự deref thành `Connection`).
pub fn revoke_user_sessions(conn: &Connection, user_id: &str) -> Result<(), CoreError> {
    conn.execute("DELETE FROM sessions WHERE user_id = ?1", [user_id])?;
    Ok(())
}

/// Huỷ mọi phiên của các user đang giữ vai trò `role_id` (khi đổi quyền của vai trò).
pub(crate) fn revoke_role_sessions(conn: &Connection, role_id: &str) -> Result<(), CoreError> {
    conn.execute(
        "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE role_id = ?1)",
        [role_id],
    )?;
    Ok(())
}
