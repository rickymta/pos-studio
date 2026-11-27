//! Cấu hình máy in theo thiết bị, lưu ở `settings` khoá `printer.<device_id>` (S11): được sao
//! lưu cùng dữ liệu và chủ chỉnh từ xa được. Lệnh in chạy ở từng thiết bị (Tauri), thiết bị đọc
//! cấu hình của mình qua API rồi truyền vào lệnh in.

use std::net::{IpAddr, SocketAddr};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audit;
use crate::auth::{Actor, Permission};
use crate::db::Db;
use crate::error::CoreError;
use crate::ids::new_id;

/// Cổng in thô mặc định của máy in mạng.
pub const DEFAULT_PORT: u16 = 9100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrinterKind {
    /// Chưa cấu hình (không in).
    None,
    /// Máy in mạng, gửi lệnh qua TCP (cổng 9100).
    Network,
    /// Máy in của hệ điều hành (USB / chia sẻ), gửi job RAW.
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    Mm58,
    Mm80,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterConfig {
    pub kind: PrinterKind,
    /// `host:port` khi `kind = Network`; lưu đã chuẩn hoá (luôn có cổng, mặc định 9100).
    pub address: String,
    /// Tên máy in của hệ điều hành khi `kind = System`.
    pub system_name: String,
    pub paper: Paper,
    /// Tự in sau khi thanh toán.
    pub auto_print: bool,
    /// Mở ngăn kéo đựng tiền khi in hoá đơn có tiền mặt.
    pub open_drawer: bool,
    /// Số bản in, `1..=3`.
    pub copies: u8,
}

impl Default for PrinterConfig {
    fn default() -> Self {
        PrinterConfig {
            kind: PrinterKind::None,
            address: String::new(),
            system_name: String::new(),
            paper: Paper::Mm80,
            auto_print: true,
            open_drawer: false,
            copies: 1,
        }
    }
}

fn key(device_id: &str) -> String {
    format!("printer.{device_id}")
}

/// Tên máy hợp lệ: các nhãn `[A-Za-z0-9-]` (không bắt đầu / kết thúc bằng `-`) nối bằng dấu
/// chấm, ít nhất hai nhãn (ví dụ `may-in.local`). Tên một nhãn như `abc` bị từ chối vì dễ là gõ
/// nhầm và phụ thuộc DNS nội bộ.
fn valid_hostname(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    h.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|l| !l.bytes().all(|b| b.is_ascii_digit()))
}

/// Chuẩn hoá địa chỉ máy in mạng về `host:port`. Nhận IPv4, `[IPv6]`, IPv6 trần (không cổng)
/// hoặc tên máy có dấu chấm; thiếu cổng thì dùng 9100.
pub fn normalize_address(addr: &str) -> Option<String> {
    let addr = addr.trim();
    if let Ok(sa) = addr.parse::<SocketAddr>() {
        return (sa.port() != 0).then(|| sa.to_string());
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, DEFAULT_PORT).to_string());
    }
    let (host, port) = match addr.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p != 0)?),
        None => (addr, DEFAULT_PORT),
    };
    if host.parse::<IpAddr>().is_ok() || !valid_hostname(host) {
        return None;
    }
    Some(format!("{}:{port}", host.to_ascii_lowercase()))
}

fn normalize(mut c: PrinterConfig) -> Result<PrinterConfig, CoreError> {
    c.address = c.address.trim().to_string();
    c.system_name = c.system_name.trim().to_string();
    if !(1..=3).contains(&c.copies) {
        return Err(CoreError::validation("copies", "số bản in từ 1 đến 3"));
    }
    if c.address.chars().count() > 255 {
        return Err(CoreError::validation("address", "tối đa 255 ký tự"));
    }
    if c.system_name.chars().count() > 200 {
        return Err(CoreError::validation("system_name", "tối đa 200 ký tự"));
    }
    match c.kind {
        PrinterKind::Network => {
            c.address = normalize_address(&c.address).ok_or_else(|| {
                CoreError::validation(
                    "address",
                    "địa chỉ máy in dạng IP hoặc tên máy, có thể kèm cổng (192.168.1.50:9100)",
                )
            })?;
        }
        PrinterKind::System if c.system_name.is_empty() => {
            return Err(CoreError::validation("system_name", "chọn máy in"));
        }
        _ => {}
    }
    Ok(c)
}

/// Cấu hình của thiết bị đang dùng (`actor.device_id`); ai đã đăng nhập cũng đọc được. Chưa lưu
/// hoặc dữ liệu hỏng thì trả mặc định.
pub fn get_for_device(db: &Db, actor: &Actor) -> PrinterConfig {
    let json: Option<String> = db
        .conn()
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1 AND deleted_at IS NULL",
            [key(&actor.device_id)],
            |r| r.get(0),
        )
        .ok();
    json.and_then(|j| serde_json::from_str::<PrinterConfig>(&j).ok())
        .and_then(|c| normalize(c).ok())
        .unwrap_or_default()
}

/// Lưu cấu hình máy in của thiết bị đang dùng; cần `system.settings`, ghi audit
/// `settings.printer`. Field lỗi: `address`, `system_name`, `copies`.
pub fn set_for_device(
    db: &mut Db,
    actor: &Actor,
    c: PrinterConfig,
) -> Result<PrinterConfig, CoreError> {
    actor.require(Permission::SystemSettings)?;
    let new = normalize(c)?;
    let before = get_for_device(db, actor);
    let k = key(&actor.device_id);
    let to_json = |c: &PrinterConfig| serde_json::to_value(c).unwrap_or(Value::Null);
    db.write(actor, |ctx| {
        let st = ctx.stamp();
        let value = to_json(&new).to_string();
        let updated = ctx.tx.execute(
            "UPDATE settings SET value_json = ?1, updated_at = ?2, row_version = ?3, \
             updated_by_device = ?4 WHERE key = ?5 AND deleted_at IS NULL",
            rusqlite::params![value, st.now, st.row_version, st.device_id, k],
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
                    k,
                    value
                ],
            )?;
        }
        audit::record(
            ctx,
            "settings.printer",
            "settings",
            &k,
            Some(to_json(&before)),
            Some(to_json(&new)),
        )
    })?;
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::normalize_address;

    #[test]
    fn address_normalization() {
        let ok = |a: &str| normalize_address(a).unwrap();
        assert_eq!(ok("192.168.1.50"), "192.168.1.50:9100");
        assert_eq!(ok(" 192.168.1.50:9101 "), "192.168.1.50:9101");
        assert_eq!(ok("[fe80::1]:9100"), "[fe80::1]:9100");
        assert_eq!(ok("fe80::1"), "[fe80::1]:9100");
        assert_eq!(ok("May-In.local"), "may-in.local:9100");
        assert_eq!(ok("printer.lan:9100"), "printer.lan:9100");
        for bad in [
            "",
            "abc",
            "abc:9100",
            "192.168.1.50:0",
            "192.168.1.50:70000",
            "192.168.1",
            "1.2.3.4.5",
            "may in.local",
            "-x.local",
            "a..b",
            "http://1.2.3.4",
        ] {
            assert_eq!(normalize_address(bad), None, "{bad}");
        }
    }
}
