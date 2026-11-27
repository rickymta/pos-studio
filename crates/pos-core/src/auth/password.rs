//! Băm và kiểm tra mật khẩu bằng Argon2id (chuỗi PHC, salt ngẫu nhiên mỗi lần).

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

/// Số lần gọi [`hash`] trong tiến trình (chỉ để test kiểm tra "không băm").
#[cfg(feature = "testing")]
static HASH_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Số lần [`hash`] đã chạy trong tiến trình này. Bộ đếm dùng chung cho mọi luồng, nên test
/// dùng nó phải chạy một mình trong file test của mình.
#[cfg(feature = "testing")]
#[doc(hidden)]
pub fn hash_calls_for_test() -> usize {
    HASH_CALLS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Băm `secret` thành chuỗi PHC `$argon2id$...`.
pub fn hash(secret: &str) -> String {
    #[cfg(feature = "testing")]
    HASH_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
