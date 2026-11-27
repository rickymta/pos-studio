//! Thiết bị: mã ghép nối 6 số, ghép nối / ghép lại, danh sách, đổi tên, thu hồi, cấp lại
//! token máy chính và hiện diện.
//!
//! Device token là 32 byte ngẫu nhiên (`new_token`), DB chỉ lưu SHA-256; token thô chỉ trả
//! một lần (ghép nối / cấp lại). Mã ghép nối nằm trong bảng cục bộ `pairing_codes`: mỗi lúc
//! một mã, hết hạn sau 5 phút, sai 5 lần thì huỷ (N1).

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use super::session::iso;
use super::token::{device_proof, new_token, sha256_hex};
use super::{Actor, Permission};
use crate::audit;
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;
use crate::store::get_store_info;

/// Mã ghép nối sống 5 phút.
pub const PAIRING_CODE_TTL_MS: i64 = 5 * 60 * 1000;
/// Sai từng này lần thì mã bị huỷ.
pub const PAIRING_MAX_FAILURES: i64 = 5;
const NAME_MAX: usize = 50;
const APP_VERSION_MAX: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Main,
    Counter,
    Mobile,
}

impl DeviceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Main => "main",
            DeviceKind::Counter => "counter",
            DeviceKind::Mobile => "mobile",
        }
    }

    pub fn parse(s: &str) -> Option<DeviceKind> {
        match s {
            "main" => Some(DeviceKind::Main),
            "counter" => Some(DeviceKind::Counter),
            "mobile" => Some(DeviceKind::Mobile),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub created_at: String,
    pub paired_at: String,
    pub revoked_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_ip: Option<String>,
    pub app_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub code: String,
    pub expires_at: String,
    pub replace_device_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PairInput {
    pub code: String,
    pub name: String,
    pub kind: DeviceKind,
}

#[derive(Debug, Clone)]
pub struct Paired {
    pub device_id: String,
    /// Token thô, chỉ trả về một lần.
    pub device_token: String,
    pub store_id: String,
    pub store_name: String,
    pub name: String,
    pub kind: DeviceKind,
    /// `true` khi ghép lại vào thiết bị cũ (giữ `device_id`).
    pub replaced: bool,
}

const SELECT_INFO: &str = "SELECT d.id, d.name, d.kind, d.created_at, \
     COALESCE(d.paired_at, d.created_at), d.revoked_at, p.last_seen_at, p.last_ip, p.app_version \
     FROM devices d LEFT JOIN device_presence p ON p.device_id = d.id \
     WHERE d.deleted_at IS NULL";

fn info_from_row(r: &rusqlite::Row) -> rusqlite::Result<DeviceInfo> {
    let kind: String = r.get(2)?;
    Ok(DeviceInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        // CHECK của bảng chỉ cho 3 giá trị này.
        kind: DeviceKind::parse(&kind).unwrap_or(DeviceKind::Counter),
        created_at: r.get(3)?,
        paired_at: r.get(4)?,
        revoked_at: r.get(5)?,
        last_seen_at: r.get(6)?,
        last_ip: r.get(7)?,
        app_version: r.get(8)?,
    })
}

fn find_info(conn: &Connection, id: &str) -> Result<Option<DeviceInfo>, CoreError> {
    Ok(conn
        .query_row(&format!("{SELECT_INFO} AND d.id = ?1"), [id], info_from_row)
        .optional()?)
}

fn audit_json(d: &DeviceInfo) -> serde_json::Value {
    json!({
        "name": d.name,
        "kind": d.kind.as_str(),
        "paired_at": d.paired_at,
        "revoked_at": d.revoked_at,
    })
}

fn validate_name(name: &str) -> Result<String, CoreError> {
    let n = name.trim();
    let len = n.chars().count();
    if len == 0 || len > NAME_MAX {
        return Err(CoreError::validation("name", "tên thiết bị gồm 1–50 ký tự"));
    }
    Ok(n.to_string())
}

/// Số ngẫu nhiên đều trên `000000..=999999` (lấy mẫu loại bỏ để không lệch), đủ 6 chữ số.
fn random_code() -> String {
    const RANGE: u32 = 1_000_000;
    let zone = u32::MAX - (u32::MAX % RANGE);
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("RNG hệ điều hành không khả dụng");
        let n = u32::from_le_bytes(bytes);
        if n < zone {
            return format!("{:06}", n % RANGE);
        }
    }
}

/// Tạo mã ghép nối mới (huỷ mọi mã cũ: mỗi lúc chỉ một mã). Cần `system.devices`.
/// `replace_device_id` (ghép lại) phải là thiết bị quầy / di động có thật. Audit
/// `device.pairing_code` không ghi mã.
pub fn issue_pairing_code(
    db: &mut Db,
    actor: &Actor,
    replace_device_id: Option<&str>,
    now_ms: i64,
) -> Result<PairingCode, CoreError> {
    actor.require(Permission::SystemDevices)?;
    if let Some(id) = replace_device_id {
        let target = find_info(db.conn(), id)?;
        if !target.is_some_and(|d| d.kind != DeviceKind::Main) {
            return Err(CoreError::validation(
                "replace_device_id",
                "chỉ ghép lại được quầy phụ hoặc thiết bị di động đã có",
            ));
        }
    }
    let code = PairingCode {
        code: random_code(),
        expires_at: iso(now_ms + PAIRING_CODE_TTL_MS),
        replace_device_id: replace_device_id.map(str::to_string),
    };
    let created_by = actor.user_id.clone().unwrap_or_default();
    db.write(actor, |ctx| {
        ctx.tx.execute("DELETE FROM pairing_codes", [])?;
        ctx.tx.execute(
            "INSERT INTO pairing_codes(code, created_by, created_at, expires_at, failures, \
             replace_device_id) VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![
                code.code,
                created_by,
                iso(now_ms),
                code.expires_at,
                code.replace_device_id
            ],
        )?;
        audit::record(
            ctx,
            "device.pairing_code",
            "device",
            code.replace_device_id.as_deref().unwrap_or(""),
            None,
            Some(json!({
                "expires_at": code.expires_at,
                "replace_device_id": code.replace_device_id,
            })),
        )
    })?;
    Ok(code)
}

/// Huỷ mã ghép nối đang hiệu lực (nếu có). Cần `system.devices`.
pub fn cancel_pairing_code(db: &mut Db, actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::SystemDevices)?;
    db.conn().execute("DELETE FROM pairing_codes", [])?;
    Ok(())
}

/// Mã đang hiệu lực đọc được ở bước đếm của [`pair`].
struct ActiveCode {
    created_by: String,
    replace_device_id: Option<String>,
}

/// Bước đếm của [`pair`]: chạy ngoài transaction ghi và commit ngay (autocommit), để lần sai
/// được đếm dù request trả lỗi.
fn check_code(conn: &Connection, code: &str, now_ms: i64) -> Result<ActiveCode, CoreError> {
    let row: Option<(String, String, String, i64, Option<String>)> = conn
        .query_row(
            "SELECT code, created_by, expires_at, failures, replace_device_id \
             FROM pairing_codes ORDER BY created_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((stored, created_by, expires_at, failures, replace_device_id)) = row else {
        return Err(CoreError::validation(
            "code",
            "chưa có mã ghép nối, hãy tạo mã trên máy chính",
        ));
    };
    if expires_at <= iso(now_ms) {
        conn.execute("DELETE FROM pairing_codes", [])?;
        return Err(CoreError::validation("code", "mã đã hết hạn"));
    }
    if stored != code {
        let failures = failures + 1;
        if failures >= PAIRING_MAX_FAILURES {
            conn.execute("DELETE FROM pairing_codes", [])?;
            return Err(CoreError::validation(
                "code",
                "nhập sai quá 5 lần, hãy tạo mã mới trên máy chính",
            ));
        }
        conn.execute(
            "UPDATE pairing_codes SET failures = ?1 WHERE code = ?2",
            params![failures, stored],
        )?;
        return Err(CoreError::validation("code", "mã ghép nối không đúng"));
    }
    Ok(ActiveCode {
        created_by,
        replace_device_id,
    })
}

/// Ghép nối thiết bị bằng mã 6 số; không cần đăng nhập. Mã có `replace_device_id` thì ghép
/// lại vào thiết bị đó (giữ `device_id`, đổi token, bỏ thu hồi, xoá phiên cũ, N2).
pub fn pair(db: &mut Db, input: PairInput, now_ms: i64) -> Result<Paired, CoreError> {
    let store_id = db.store_id().ok_or(CoreError::SetupRequired)?;
    let code = input.code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CoreError::validation("code", "mã gồm 6 chữ số"));
    }
    let name = validate_name(&input.name)?;
    if input.kind == DeviceKind::Main {
        return Err(CoreError::validation(
            "kind",
            "chỉ ghép được quầy phụ hoặc thiết bị di động",
        ));
    }
    let active = check_code(db.conn(), code, now_ms)?;

    let replaced = active.replace_device_id.is_some();
    let device_id = active.replace_device_id.clone().unwrap_or_else(new_id);
    let device_token = new_token();
    let token_hash = sha256_hex(&device_token);
    let paired_at = iso(now_ms);
    let actor = Actor {
        user_id: (!active.created_by.is_empty()).then(|| active.created_by.clone()),
        ..Actor::system(device_id.clone())
    };
    let kind = input.kind;
    db.write(&actor, |ctx| {
        ctx.tx.execute("DELETE FROM pairing_codes", [])?;
        let s = ctx.stamp();
        if replaced {
            let old_kind: Option<String> = ctx
                .tx
                .query_row(
                    "SELECT kind FROM devices WHERE id = ?1 AND deleted_at IS NULL",
                    [&device_id],
                    |r| r.get(0),
                )
                .optional()?;
            match old_kind.as_deref().and_then(DeviceKind::parse) {
                None => return Err(CoreError::NotFound),
                Some(k) if k != kind => {
                    return Err(CoreError::validation(
                        "kind",
                        "loại thiết bị không khớp với thiết bị được ghép lại",
                    ));
                }
                Some(_) => {}
            }
            ctx.tx.execute(
                "UPDATE devices SET token_hash = ?1, revoked_at = NULL, name = ?2, \
                 paired_at = ?3, updated_at = ?4, row_version = ?5, updated_by_device = ?6 \
                 WHERE id = ?7",
                params![
                    token_hash,
                    name,
                    paired_at,
                    s.now,
                    s.row_version,
                    s.device_id,
                    device_id
                ],
            )?;
            ctx.tx
                .execute("DELETE FROM sessions WHERE device_id = ?1", [&device_id])?;
        } else {
            ctx.tx.execute(
                "INSERT INTO devices(id, store_id, created_at, updated_at, row_version, \
                 updated_by_device, name, kind, token_hash, paired_at) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    device_id,
                    ctx.store_id,
                    s.now,
                    s.row_version,
                    s.device_id,
                    name,
                    kind.as_str(),
                    token_hash,
                    paired_at
                ],
            )?;
        }
        audit::record(
            ctx,
            "device.pair",
            "device",
            &device_id,
            None,
            Some(json!({"name": name, "kind": kind.as_str(), "replaced": replaced})),
        )
    })?;
    Ok(Paired {
        device_id,
        device_token,
        store_id,
        store_name: get_store_info(db).name,
        name,
        kind,
        replaced,
    })
}

/// Mọi thiết bị (kể cả đã thu hồi): máy chính đầu tiên, rồi theo `paired_at`. Cần `system.devices`.
pub fn list_devices(db: &Db, actor: &Actor) -> Result<Vec<DeviceInfo>, CoreError> {
    actor.require(Permission::SystemDevices)?;
    let mut stmt = db.conn().prepare(&format!(
        "{SELECT_INFO} ORDER BY d.kind = 'main' DESC, COALESCE(d.paired_at, d.created_at), d.id"
    ))?;
    let rows = stmt
        .query_map([], info_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Thông tin một thiết bị (không kiểm quyền; dùng cho `/auth/me`).
pub fn device_info(db: &Db, device_id: &str) -> Result<DeviceInfo, CoreError> {
    find_info(db.conn(), device_id)?.ok_or(CoreError::NotFound)
}

/// Bằng chứng [`device_proof`] mà máy chính trả cho thiết bị `device_id` (chỉ đọc, không kiểm
/// quyền: dùng trước khi thiết bị gửi token). Thiết bị không có / đã thu hồi, hoặc `host` không
/// phải địa chỉ của máy này (`host_ok` sai) thì khoá được thay bằng khoá giả suy từ `secret` (bí
/// mật ngẫu nhiên của tiến trình), nên câu trả lời không cho biết `device_id` có tồn tại không.
pub fn device_proof_for(
    db: &Db,
    device_id: &str,
    nonce: &str,
    host: &str,
    host_ok: bool,
    secret: &str,
) -> Result<String, CoreError> {
    let real: Option<String> = if host_ok {
        db.conn()
            .query_row(
                "SELECT token_hash FROM devices \
                 WHERE id = ?1 AND revoked_at IS NULL AND deleted_at IS NULL",
                [device_id],
                |r| r.get(0),
            )
            .optional()?
    } else {
        None
    };
    let key = real.unwrap_or_else(|| sha256_hex(&format!("{secret}\n{device_id}")));
    Ok(device_proof(&key, device_id, nonce, host))
}

/// Đổi tên thiết bị. Cần `system.devices`; audit `device.rename`.
pub fn rename_device(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    name: &str,
) -> Result<DeviceInfo, CoreError> {
    actor.require(Permission::SystemDevices)?;
    let name = validate_name(name)?;
    let before = find_info(db.conn(), id)?.ok_or(CoreError::NotFound)?;
    if before.name == name {
        return Ok(before);
    }
    db.write(actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE devices SET name = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE id = ?5",
            params![name, s.now, s.row_version, s.device_id, id],
        )?;
        let after = find_info(ctx.tx, id)?.ok_or(CoreError::NotFound)?;
        audit::record(
            ctx,
            "device.rename",
            "device",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )?;
        Ok(after)
    })
}

/// Thu hồi thiết bị: xoá mọi phiên của nó và mã ghép lại đang trỏ tới nó; ca đang mở giữ
/// nguyên (N4). Không thu hồi được máy chính hay thiết bị đang gọi. Đã thu hồi thì trả nguyên
/// (không ghi). Cần `system.devices`; audit `device.revoke`.
pub fn revoke_device(
    db: &mut Db,
    actor: &Actor,
    id: &str,
    now_ms: i64,
) -> Result<DeviceInfo, CoreError> {
    actor.require(Permission::SystemDevices)?;
    let before = find_info(db.conn(), id)?.ok_or(CoreError::NotFound)?;
    if before.kind == DeviceKind::Main {
        return Err(CoreError::validation("id", "không thu hồi được máy chính"));
    }
    if id == actor.device_id {
        return Err(CoreError::validation(
            "id",
            "không thu hồi thiết bị đang dùng",
        ));
    }
    if before.revoked_at.is_some() {
        return Ok(before);
    }
    db.write(actor, |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE devices SET revoked_at = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE id = ?5",
            params![iso(now_ms), s.now, s.row_version, s.device_id, id],
        )?;
        ctx.tx
            .execute("DELETE FROM sessions WHERE device_id = ?1", [id])?;
        ctx.tx.execute(
            "DELETE FROM pairing_codes WHERE replace_device_id = ?1",
            [id],
        )?;
        let after = find_info(ctx.tx, id)?.ok_or(CoreError::NotFound)?;
        audit::record(
            ctx,
            "device.revoke",
            "device",
            id,
            Some(audit_json(&before)),
            Some(audit_json(&after)),
        )?;
        Ok(after)
    })
}

/// Cấp token mới cho thiết bị máy chính (cùng `device_id`), gọi **trong tiến trình** khi vỏ
/// ứng dụng mất token (N3); không có route HTTP nào gọi hàm này. Audit `device.reissue_token`.
pub fn reissue_main_token(db: &mut Db, now_ms: i64) -> Result<(String, String), CoreError> {
    if db.store_id().is_none() {
        return Err(CoreError::SetupRequired);
    }
    let main_id: String = db
        .conn()
        .query_row(
            "SELECT id FROM devices WHERE kind = 'main' AND deleted_at IS NULL \
             ORDER BY created_at LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(CoreError::SetupRequired)?;
    let token = new_token();
    let token_hash = sha256_hex(&token);
    db.write(&Actor::system(main_id.clone()), |ctx| {
        let s = ctx.stamp();
        ctx.tx.execute(
            "UPDATE devices SET token_hash = ?1, paired_at = ?2, updated_at = ?3, \
             row_version = ?4, updated_by_device = ?5 WHERE id = ?6",
            params![
                token_hash,
                iso(now_ms),
                s.now,
                s.row_version,
                s.device_id,
                main_id
            ],
        )?;
        audit::record(ctx, "device.reissue_token", "device", &main_id, None, None)
    })?;
    Ok((main_id, token))
}

/// `true` khi `token` là token của thiết bị máy chính chưa thu hồi.
pub fn check_main_token(db: &Db, token: &str) -> bool {
    main_device_for_token(db, token).is_some()
}

/// Id thiết bị máy chính (chưa thu hồi) có token `token`; `None` khi token không phải của
/// máy chính.
pub fn main_device_for_token(db: &Db, token: &str) -> Option<String> {
    db.conn()
        .query_row(
            "SELECT id FROM devices WHERE token_hash = ?1 AND kind = 'main' \
             AND revoked_at IS NULL AND deleted_at IS NULL",
            [sha256_hex(token)],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
}

/// Ghi hiện diện (bảng cục bộ `device_presence`): lần cuối thấy, IP, bản ứng dụng (cắt còn
/// 32 ký tự). `None` thì giữ giá trị đã lưu.
pub fn record_presence(
    db: &mut Db,
    device_id: &str,
    ip: Option<&str>,
    app_version: Option<&str>,
    now_ms: i64,
) -> Result<(), CoreError> {
    let app_version: Option<String> =
        app_version.map(|v| v.trim().chars().take(APP_VERSION_MAX).collect());
    db.conn().execute(
        "INSERT INTO device_presence(device_id, last_seen_at, last_ip, app_version) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(device_id) DO UPDATE SET last_seen_at = excluded.last_seen_at, \
         last_ip = COALESCE(excluded.last_ip, last_ip), \
         app_version = COALESCE(excluded.app_version, app_version)",
        params![device_id, iso(now_ms), ip, app_version],
    )?;
    Ok(())
}
