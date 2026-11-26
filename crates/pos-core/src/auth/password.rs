//! Băm và kiểm tra mật khẩu bằng Argon2id (chuỗi PHC, salt ngẫu nhiên mỗi lần).

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

/// Băm `secret` thành chuỗi PHC `$argon2id$...`.
pub fn hash(secret: &str) -> String {
    Argon2::default()
        .hash_password(secret.as_bytes())
        .expect("băm Argon2 với tham số mặc định và RNG hệ điều hành không thể thất bại")
        .to_string()
}

/// `true` nếu `secret` khớp `hash`; hash sai định dạng coi như không khớp.
pub fn verify(secret: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(secret.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}
