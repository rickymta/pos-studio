//! Token ngẫu nhiên và băm SHA-256, dùng cho token thiết bị và token phiên.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// SHA-256 dạng hex thường (64 ký tự); dùng cho token thiết bị và phiên.
pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 32 byte ngẫu nhiên, mã hoá base64url không đệm.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("RNG hệ điều hành không khả dụng");
    URL_SAFE_NO_PAD.encode(bytes)
}

const HMAC_BLOCK: usize = 64;

/// HMAC-SHA256 (RFC 2104) dạng hex thường.
pub fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    let mut k = [0u8; HMAC_BLOCK];
    if key.len() > HMAC_BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let inner = Sha256::new()
        .chain_update(&ipad)
        .chain_update(msg)
        .finalize();
    Sha256::new()
        .chain_update(&opad)
        .chain_update(inner)
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// So sánh hai chuỗi byte trong thời gian không phụ thuộc vị trí byte khác đầu tiên.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Bằng chứng máy chính biết token của thiết bị mà không cần thiết bị gửi token: HMAC-SHA256
/// với khoá là `token_hash` (máy chính lưu; thiết bị tự tính bằng [`sha256_hex`] của token) trên
/// `device_id`, `nonce` do thiết bị chọn và `host` (địa chỉ `ip:cổng` thiết bị đang gọi, để một
/// máy khác không chuyển tiếp được câu hỏi tới máy chính thật).
pub fn device_proof(token_hash: &str, device_id: &str, nonce: &str, host: &str) -> String {
    let msg = format!("pos-studio/device-proof/v1\n{device_id}\n{nonce}\n{host}");
    hmac_sha256_hex(token_hash.as_bytes(), msg.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 4231: test case 1, 2 (khoá ngắn) và 6 (khoá dài hơn một khối).
    #[test]
    fn hmac_sha256_matches_rfc_4231() {
        assert_eq!(
            hmac_sha256_hex(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hmac_sha256_hex(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }

    #[test]
    fn device_proof_binds_every_input() {
        let key = sha256_hex("token");
        let p = device_proof(&key, "d1", "n1", "192.168.1.10:47615");
        assert_eq!(p.len(), 64);
        assert_eq!(p, device_proof(&key, "d1", "n1", "192.168.1.10:47615"));
        let host = "192.168.1.10:47615";
        assert_ne!(p, device_proof(&sha256_hex("khac"), "d1", "n1", host));
        assert_ne!(p, device_proof(&key, "d2", "n1", host));
        assert_ne!(p, device_proof(&key, "d1", "n2", host));
        assert_ne!(p, device_proof(&key, "d1", "n1", "192.168.1.66:47615"));
    }
}
