//! Đăng nhập, xác thực phiên và đăng xuất.
//!
//! Token phiên là 32 byte ngẫu nhiên (base64url); DB chỉ lưu SHA-256. Phiên hết hạn sau
//! 12 giờ không dùng: mỗi lần `authenticate` thành công đẩy `expires_at` lên `now + 12h`.

use std::sync::OnceLock;

use chrono::{DateTime, SecondsFormat};
use rusqlite::{Connection, OptionalExtension, params};

use super::token::{new_token, sha256_hex};
use super::users::{UserInfo, get_user_info};
use super::{Actor, DeviceKind, Permission, password, roles};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

/// Thời gian không dùng tối đa của một phiên: 12 giờ.
const SESSION_IDLE_MS: i64 = 12 * 60 * 60 * 1000;

/// `authenticate` chỉ gia hạn phiên và ghi `device_presence` khi giá trị đã lưu cũ hơn 60 giây.
const TOUCH_INTERVAL_MS: i64 = 60 * 1000;

/// Sai liên tiếp từng này lần thì khoá cặp (thiết bị, tên đăng nhập).
const MAX_FAILURES: i64 = 5;
/// Thời gian khoá: 5 phút tính từ lần sai thứ `MAX_FAILURES`.
const LOCK_MS: i64 = 5 * 60 * 1000;
/// Giới hạn độ dài đầu vào, vượt thì từ chối ngay không chạy argon2.
pub(crate) const MAX_PASSWORD_LEN: usize = 128;
const MAX_PIN_LEN: usize = 6;

#[derive(Clone)]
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
pub(crate) fn iso(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Tìm thiết bị theo token: không có → `UNAUTHENTICATED`, đã thu hồi → `DEVICE_REVOKED`.
pub(crate) fn find_device(conn: &Connection, device_token: &str) -> Result<String, CoreError> {
    find_device_kind(conn, device_token).map(|(id, _)| id)
}

/// Như [`find_device`], kèm loại thiết bị (cùng một truy vấn).
fn find_device_kind(
    conn: &Connection,
    device_token: &str,
) -> Result<(String, DeviceKind), CoreError> {
    let row: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT id, revoked_at, kind FROM devices WHERE token_hash = ?1 AND deleted_at IS NULL",
            [sha256_hex(device_token)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    match row {
        None => Err(CoreError::Unauthenticated),
        Some((_, Some(_), _)) => Err(CoreError::DeviceRevoked),
        // CHECK của bảng chỉ cho 3 giá trị.
        Some((id, None, kind)) => Ok((id, DeviceKind::parse(&kind).unwrap_or(DeviceKind::Counter))),
    }
}

/// Id thiết bị của `device_token` (chỉ đọc): không có → `UNAUTHENTICATED`, đã thu hồi →
/// `DEVICE_REVOKED`. Dùng cho bắt tay WebSocket để phân biệt token thiết bị sai với phiên sai.
pub fn device_for_token(db: &Db, device_token: &str) -> Result<String, CoreError> {
    find_device(db.conn(), device_token)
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

/// Khoá đếm lần sai: tên đăng nhập người dùng nhập (không phân biệt hoa thường, cắt ngắn).
fn attempt_key(username: &str) -> String {
    username.trim().to_lowercase().chars().take(64).collect()
}

/// Đang bị khoá thì trả `LOGIN_LOCKED` (chưa hề kiểm tra mật khẩu).
fn check_lock(conn: &Connection, device_id: &str, key: &str, now_ms: i64) -> Result<(), CoreError> {
    let until: Option<String> = conn
        .query_row(
            "SELECT locked_until FROM login_attempts WHERE device_id = ?1 AND username = ?2",
            params![device_id, key],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    if let Some(until) = until
        && until > iso(now_ms)
    {
        let until_ms = DateTime::parse_from_rfc3339(&until)
            .map(|d| d.timestamp_millis())
            .unwrap_or(now_ms + 1000);
        return Err(CoreError::LoginLocked {
            retry_after_secs: ((until_ms - now_ms) + 999) / 1000,
        });
    }
    Ok(())
}

/// Tăng số lần sai; đủ `MAX_FAILURES` thì khoá cặp (thiết bị, tên) trong 5 phút.
fn record_failure(
    conn: &Connection,
    device_id: &str,
    key: &str,
    now_ms: i64,
) -> Result<(), CoreError> {
    let row: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT failures, locked_until FROM login_attempts \
             WHERE device_id = ?1 AND username = ?2",
            params![device_id, key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // Khoá đã hết hạn thì đếm lại từ đầu.
    let previous = match row {
        Some((_, Some(_))) | None => 0,
        Some((f, None)) => f,
    };
    let failures = previous + 1;
    let locked_until = (failures >= MAX_FAILURES).then(|| iso(now_ms + LOCK_MS));
    conn.execute(
        "INSERT INTO login_attempts(device_id, username, failures, locked_until) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(device_id, username) DO UPDATE SET \
         failures = excluded.failures, locked_until = excluded.locked_until",
        params![device_id, key, failures, locked_until],
    )?;
    Ok(())
}

/// Kết quả pha 1 của đăng nhập ([`login_begin`]): đủ thông tin để kiểm tra mật khẩu / PIN mà
/// không cần DB ([`login_verify`]), rồi ghi kết quả ([`login_finish`]). Nhờ vậy argon2 chạy
/// ngoài khoá DB.
#[derive(Debug, Clone)]
pub struct LoginChallenge {
    device_id: String,
    /// Khoá đếm lần sai (tên đăng nhập đã chuẩn hoá).
    key: String,
    /// User có tên đăng nhập này, đang hoạt động và có hash tương ứng; `None` nếu không.
    user_id: Option<String>,
    /// Hash đang lưu lúc `login_begin` (mật khẩu hoặc PIN tuỳ `pin`).
    stored_hash: Option<String>,
    /// `true` khi đăng nhập bằng PIN.
    pin: bool,
    /// Đầu vào quá dài: từ chối luôn, không chạy argon2.
    too_long: bool,
}

impl LoginChallenge {
    /// Thiết bị đang đăng nhập.
    pub fn device_id(&self) -> &str {
        &self.device_id
    }
}

/// Pha 1 (giữ khoá DB, rẻ): tìm thiết bị, kiểm tra khoá đăng nhập, đọc hash của user.
/// Không băm gì.
pub fn login_begin(
    db: &Db,
    device_token: &str,
    username: &str,
    cred: &Credential,
    now_ms: i64,
) -> Result<LoginChallenge, CoreError> {
    let conn = db.conn();
    let device_id = find_device(conn, device_token)?;
    let key = attempt_key(username);
    check_lock(conn, &device_id, &key, now_ms)?;

    let (too_long, pin) = match cred {
        Credential::Password(s) => (s.chars().count() > MAX_PASSWORD_LEN, false),
        Credential::Pin(s) => (s.chars().count() > MAX_PIN_LEN, true),
    };
    let row: Option<(String, String, Option<String>, bool)> = if too_long {
        None
    } else {
        conn.query_row(
            "SELECT id, password_hash, pin_hash, active FROM users \
             WHERE username = ?1 COLLATE NOCASE AND deleted_at IS NULL",
            [username.trim()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
    };
    // User bị khoá hoặc chưa đặt PIN coi như không có hash (vẫn băm giả ở `login_verify`).
    let (user_id, stored_hash) = match row {
        Some((id, password_hash, pin_hash, true)) => {
            let hash = if pin { pin_hash } else { Some(password_hash) };
            match hash {
                Some(h) => (Some(id), Some(h)),
                None => (None, None),
            }
        }
        _ => (None, None),
    };
    Ok(LoginChallenge {
        device_id,
        key,
        user_id,
        stored_hash,
        pin,
        too_long,
    })
}

/// Pha 2 (thuần, không đụng DB, chạy ngoài khoá): kiểm tra mật khẩu / PIN bằng argon2.
/// Không có hash (user không tồn tại, bị khoá, chưa đặt PIN) thì vẫn băm giả để cùng thời gian
/// xử lý; đầu vào quá dài thì trả `false` ngay, không chạy argon2.
pub fn login_verify(ch: &LoginChallenge, cred: &Credential) -> bool {
    if ch.too_long {
        return false;
    }
    let secret = match cred {
        Credential::Password(s) | Credential::Pin(s) => s.as_str(),
    };
    match &ch.stored_hash {
        Some(h) => password::verify(secret, h),
        None => {
            burn_verify(secret);
            false
        }
    }
}

/// Pha 3 (giữ khoá DB): kiểm tra lại khoá đăng nhập; sai thì đếm lần sai; đúng thì chỉ tạo
/// phiên nếu hash đang lưu vẫn là hash đã kiểm tra và user vẫn hoạt động (đổi mật khẩu / khoá
/// user giữa hai pha → `INVALID_CREDENTIALS`, không đếm là sai).
pub fn login_finish(
    db: &mut Db,
    ch: LoginChallenge,
    verified: bool,
    now_ms: i64,
) -> Result<LoginOutput, CoreError> {
    let conn = db.conn();
    check_lock(conn, &ch.device_id, &ch.key, now_ms)?;
    let user_id = match (&ch.user_id, verified) {
        (Some(id), true) => id.clone(),
        _ => {
            record_failure(conn, &ch.device_id, &ch.key, now_ms)?;
            return Err(CoreError::InvalidCredentials);
        }
    };
    let device: Option<(Option<String>, String)> = conn
        .query_row(
            "SELECT revoked_at, kind FROM devices WHERE id = ?1 AND deleted_at IS NULL",
            [&ch.device_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let kind = match device {
        None => return Err(CoreError::Unauthenticated),
        Some((Some(_), _)) => return Err(CoreError::DeviceRevoked),
        Some((None, kind)) => DeviceKind::parse(&kind).unwrap_or(DeviceKind::Counter),
    };
    let current: Option<(String, Option<String>, bool)> = conn
        .query_row(
            "SELECT password_hash, pin_hash, active FROM users \
             WHERE id = ?1 AND deleted_at IS NULL",
            [&user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let still_valid = current.is_some_and(|(password_hash, pin_hash, active)| {
        let now_hash = if ch.pin {
            pin_hash
        } else {
            Some(password_hash)
        };
        active && now_hash.is_some() && now_hash == ch.stored_hash
    });
    if !still_valid {
        return Err(CoreError::InvalidCredentials);
    }
    conn.execute(
        "DELETE FROM login_attempts WHERE device_id = ?1 AND username = ?2",
        params![ch.device_id, ch.key],
    )?;

    let token = new_token();
    conn.execute("DELETE FROM sessions WHERE expires_at <= ?1", [iso(now_ms)])?;
    conn.execute(
        "INSERT INTO sessions(id, user_id, device_id, token_hash, created_at, expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            new_id(),
            user_id,
            ch.device_id,
            sha256_hex(&token),
            iso(now_ms),
            iso(now_ms + SESSION_IDLE_MS)
        ],
    )?;
    touch_device(conn, &ch.device_id, now_ms)?;

    let user = get_user_info(conn, &user_id)?;
    let actor = roles::build_actor(conn, &user_id, &user.role_id, &ch.device_id, Some(kind))?;
    let mut permissions: Vec<Permission> = actor.permissions.into_iter().collect();
    permissions.sort();
    Ok(LoginOutput {
        session_token: token,
        user,
        permissions,
    })
}

/// Đăng nhập trọn gói (`login_begin` → `login_verify` → `login_finish`) trong một luồng, dùng
/// khi không cần nhả khoá DB giữa các pha (test, công cụ).
pub fn login(
    db: &mut Db,
    device_token: &str,
    username: &str,
    cred: Credential,
    now_ms: i64,
) -> Result<LoginOutput, CoreError> {
    let ch = login_begin(db, device_token, username, &cred, now_ms)?;
    let verified = login_verify(&ch, &cred);
    login_finish(db, ch, verified, now_ms)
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
    let (device_id, device_kind) = find_device_kind(conn, device_token)?;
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
    // Đường nóng: chỉ ghi khi dữ liệu đã cũ hơn `TOUCH_INTERVAL_MS`, gộp trong một transaction.
    let new_expires = now_ms + SESSION_IDLE_MS;
    let expires_stale = DateTime::parse_from_rfc3339(&expires_at).map_or(true, |e| {
        new_expires - e.timestamp_millis() > TOUCH_INTERVAL_MS
    });
    let last_seen: Option<String> = conn
        .query_row(
            "SELECT last_seen_at FROM device_presence WHERE device_id = ?1",
            [&device_id],
            |r| r.get(0),
        )
        .optional()?;
    let seen_stale = last_seen.is_none_or(|s| {
        DateTime::parse_from_rfc3339(&s)
            .map_or(true, |t| now_ms - t.timestamp_millis() > TOUCH_INTERVAL_MS)
    });
    if expires_stale || seen_stale {
        let tx = conn.unchecked_transaction()?;
        if expires_stale {
            tx.execute(
                "UPDATE sessions SET expires_at = ?1 WHERE id = ?2",
                params![iso(new_expires), session_id],
            )?;
        }
        if seen_stale {
            touch_device(&tx, &device_id, now_ms)?;
        }
        tx.commit()?;
    }
    roles::build_actor(conn, &user_id, &role_id, &device_id, Some(device_kind))
}

/// Kiểm lại (chỉ đọc) một phiên đã xác thực trước đó trên thiết bị `device_id`: thiết bị bị
/// thu hồi → `DEVICE_REVOKED`; thiết bị không còn, phiên không còn / hết hạn / khác thiết bị
/// hoặc user bị khoá → `UNAUTHENTICATED`. Không gia hạn phiên, không ghi `device_presence`
/// (dùng cho kiểm lại định kỳ kết nối WebSocket).
pub fn session_status(
    db: &Db,
    device_id: &str,
    session_token_hash: &str,
    now_ms: i64,
) -> Result<(), CoreError> {
    let conn = db.conn();
    let revoked: Option<Option<String>> = conn
        .query_row(
            "SELECT revoked_at FROM devices WHERE id = ?1 AND deleted_at IS NULL",
            [device_id],
            |r| r.get(0),
        )
        .optional()?;
    match revoked {
        None => return Err(CoreError::Unauthenticated),
        Some(Some(_)) => return Err(CoreError::DeviceRevoked),
        Some(None) => {}
    }
    let row: Option<(String, bool)> = conn
        .query_row(
            "SELECT s.expires_at, u.active FROM sessions s JOIN users u ON u.id = s.user_id \
             WHERE s.token_hash = ?1 AND s.device_id = ?2 AND u.deleted_at IS NULL",
            params![session_token_hash, device_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        Some((expires_at, true)) if expires_at > iso(now_ms) => Ok(()),
        _ => Err(CoreError::Unauthenticated),
    }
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
