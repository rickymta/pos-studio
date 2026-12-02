//! Máy chính chứng minh nó biết token của một thiết bị mà thiết bị không phải gửi token
//! (`POST /api/v1/devices/prove`). Quầy phụ dùng trước khi tự chuyển sang địa chỉ mới tìm được
//! qua mDNS (N12): `store_id` là công khai (TXT mDNS, `/health`), nên máy nào trong LAN cũng
//! quảng bá được "cùng cửa hàng"; chỉ máy chính thật mới có `token_hash` của thiết bị.
//!
//! Bằng chứng gắn với `Host` mà quầy đang gọi, và máy chính chỉ trả bằng chứng thật khi `Host`
//! là địa chỉ của chính nó: máy giả mạo chuyển tiếp câu hỏi tới máy chính thật thì phải đặt
//! `Host` là địa chỉ của máy thật, và bằng chứng đó không khớp địa chỉ quầy đang gọi.

use std::net::IpAddr;
use std::time::Duration;

use pos_core::auth::token::{constant_time_eq, device_proof, new_token, sha256_hex};
use pos_core::error::CoreError;

use crate::error::ApiError;
use crate::http_lite;

pub const NONCE_MIN: usize = 16;
pub const NONCE_MAX: usize = 128;
const DEVICE_ID_MAX: usize = 64;

/// Kiểm đầu vào của `POST /devices/prove` (rẻ, trước khi đụng DB).
pub fn validate_request(device_id: &str, nonce: &str) -> Result<(), ApiError> {
    let safe = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    };
    if device_id.is_empty() || device_id.len() > DEVICE_ID_MAX || !safe(device_id) {
        return Err(CoreError::validation("device_id", "mã thiết bị không hợp lệ").into());
    }
    if nonce.len() < NONCE_MIN || nonce.len() > NONCE_MAX || !safe(nonce) {
        return Err(CoreError::validation("nonce", "nonce không hợp lệ").into());
    }
    Ok(())
}

/// Tách `host[:port]` (IPv6 trong ngoặc vuông). `None` khi không đọc được.
fn split_host(host: &str) -> Option<(&str, Option<u16>)> {
    let (h, port) = if let Some(v6) = host.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':')?),
        };
        (h, port)
    } else {
        match host.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host, None),
        }
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok()?),
        None => None,
    };
    Some((h, port))
}

/// Các IP của máy này (mọi giao diện mạng). Không có feature `discovery` thì rỗng.
fn own_ips() -> Vec<IpAddr> {
    #[cfg(feature = "discovery")]
    {
        if_addrs::get_if_addrs()
            .map(|ifs| ifs.into_iter().map(|i| i.ip()).collect())
            .unwrap_or_default()
    }
    #[cfg(not(feature = "discovery"))]
    {
        Vec::new()
    }
}

/// `Host` có phải địa chỉ của máy này không: IP loopback hoặc IP của một giao diện mạng, và
/// cổng (thiếu thì 80) đúng cổng server khi biết (`port`). Tên miền không được nhận.
pub fn is_own_host(host: &str, port: Option<u16>) -> bool {
    let Some((h, p)) = split_host(host) else {
        return false;
    };
    if let Some(port) = port
        && p.unwrap_or(80) != port
    {
        return false;
    }
    let Ok(ip) = h.parse::<IpAddr>() else {
        return false;
    };
    let ip = ip.to_canonical();
    ip.is_loopback() || own_ips().iter().any(|o| o.to_canonical() == ip)
}

/// Quầy phụ hỏi máy chính ở `base_url` (`http://ip:port`) chứng minh nó biết token
/// `device_token` của `device_id`, không gửi token. `Ok(true)` khi bằng chứng khớp. Chỉ hỗ trợ
/// `http://` (địa chỉ tìm qua mDNS luôn là `http://ip:port`); lỗi mạng / quá hạn → `Err`.
pub async fn verify_server(
    base_url: &str,
    device_id: &str,
    device_token: &str,
    timeout: Duration,
) -> std::io::Result<bool> {
    verify_server_hash(base_url, device_id, &sha256_hex(device_token), timeout).await
}

/// Như [`verify_server`] khi chỉ biết `token_hash` của thiết bị (máy chính hỏi một máy chính
/// khác tự nhận kỷ nguyên cao hơn: máy đó phải có CSDL thật của cửa hàng, V12).
pub async fn verify_server_hash(
    base_url: &str,
    device_id: &str,
    token_hash: &str,
    timeout: Duration,
) -> std::io::Result<bool> {
    let Some(authority) = base_url.trim_end_matches('/').strip_prefix("http://") else {
        return Ok(false);
    };
    if authority.is_empty() || authority.contains(['/', '?', '#', '@', ' ']) {
        return Ok(false);
    }
    if split_host(authority).is_none() {
        return Ok(false);
    }
    let nonce = new_token();
    let body = serde_json::json!({"device_id": device_id, "nonce": nonce});
    let url = format!("http://{authority}/api/v1/devices/prove");
    let resp = match http_lite::post_json(&url, &body, timeout).await {
        Ok(r) => r,
        // Phản hồi hỏng / quá lớn: không phải máy chính của mình.
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Ok(false),
        Err(e) => return Err(e),
    };
    let Some(proof) = proof_of(&resp) else {
        return Ok(false);
    };
    let expected = device_proof(token_hash, device_id, &nonce, authority);
    Ok(constant_time_eq(proof.as_bytes(), expected.as_bytes()))
}

/// `proof` của một phản hồi 200.
fn proof_of(resp: &http_lite::Response) -> Option<String> {
    if resp.status != 200 {
        return None;
    }
    resp.body.get("proof")?.as_str().map(str::to_string)
}

/// Đọc `proof` từ phản hồi HTTP/1.1 200 (thân JSON, độ dài cố định).
#[cfg(test)]
fn parse_proof_response(raw: &[u8]) -> Option<String> {
    proof_of(&http_lite::parse_response(raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_host_handles_ipv4_ipv6_and_ports() {
        assert_eq!(
            split_host("192.168.1.10:47615"),
            Some(("192.168.1.10", Some(47615)))
        );
        assert_eq!(split_host("[::1]:47615"), Some(("::1", Some(47615))));
        assert_eq!(split_host("[::1]"), Some(("::1", None)));
        assert_eq!(split_host("10.0.0.5"), Some(("10.0.0.5", None)));
        assert_eq!(split_host("[::1]junk"), None);
        assert_eq!(split_host("10.0.0.5:abc"), None);
    }

    #[test]
    fn own_host_needs_own_ip_and_port() {
        assert!(is_own_host("127.0.0.1:47615", Some(47615)));
        assert!(is_own_host("[::1]:47615", Some(47615)));
        assert!(is_own_host("127.0.0.1:47615", None));
        assert!(!is_own_host("127.0.0.1:47616", Some(47615)));
        assert!(!is_own_host("127.0.0.1", Some(47615)));
        // Địa chỉ tài liệu (TEST-NET-3), không thuộc máy nào.
        assert!(!is_own_host("203.0.113.9:47615", Some(47615)));
        assert!(!is_own_host("may-chinh.local:47615", Some(47615)));
        assert!(!is_own_host("", None));
    }

    #[test]
    fn validate_request_bounds() {
        assert!(validate_request("0190a5e0-7b3c-7000-8000-000000000000", &"a".repeat(16)).is_ok());
        assert!(validate_request("d", &"a".repeat(15)).is_err());
        assert!(validate_request("d", &"a".repeat(129)).is_err());
        assert!(validate_request("d", "aaaaaaaaaaaaaaaa\n").is_err());
        assert!(validate_request("", &"a".repeat(16)).is_err());
        assert!(validate_request(&"d".repeat(65), &"a".repeat(16)).is_err());
    }

    /// Công thức bằng chứng khớp với giao diện (`src/features/connect/verifyServer.ts`, V20):
    /// cả hai cùng đọc `tests/fixtures/device_proof.json`.
    #[test]
    fn device_proof_matches_shared_fixture() {
        let raw = include_str!("../tests/fixtures/device_proof.json");
        let f: serde_json::Value = serde_json::from_str(raw).unwrap();
        let s = |k: &str| f[k].as_str().unwrap().to_string();
        let (token, device_id, nonce, host) = (s("token"), s("device_id"), s("nonce"), s("host"));
        assert!(validate_request(&device_id, &nonce).is_ok());
        let proof = device_proof(&sha256_hex(&token), &device_id, &nonce, &host);
        assert_eq!(proof, s("proof"));
        // Host khác → bằng chứng khác.
        assert_ne!(
            device_proof(
                &sha256_hex(&token),
                &device_id,
                &nonce,
                "192.168.1.11:47615"
            ),
            s("proof")
        );
    }

    #[test]
    fn parse_proof_response_reads_only_200_json() {
        let ok = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 13\r\n\r\n{\"proof\":\"ab\"}";
        assert_eq!(parse_proof_response(ok).as_deref(), Some("ab"));
        let err = b"HTTP/1.1 404 Not Found\r\n\r\n{\"proof\":\"ab\"}";
        assert_eq!(parse_proof_response(err), None);
        assert_eq!(parse_proof_response(b"rac"), None);
    }
}
