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
