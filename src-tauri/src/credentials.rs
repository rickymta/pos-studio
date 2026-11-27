//! Token thiết bị do vỏ ứng dụng giữ (N3), lưu ở `<app_data_dir>/device.json`, tách khỏi
//! `device-config.json` và không phụ thuộc dữ liệu WebView2. Không bao giờ ghi token ra log.

use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "device.json";
const TMP_NAME: &str = "device.json.tmp";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub device_token: String,
    pub device_id: String,
    pub store_id: String,
}

// Không in token khi debug.
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("device_token", &"***")
            .field("device_id", &self.device_id)
            .field("store_id", &self.store_id)
            .finish()
    }
}

/// Đọc token đã lưu; file thiếu thì `None`, file hỏng thì `None` kèm log.
pub fn load(dir: &Path) -> Option<Credentials> {
    let bytes = match std::fs::read(dir.join(FILE_NAME)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("[pos-studio] không đọc được {FILE_NAME}: {e}");
            return None;
        }
    };
    match serde_json::from_slice::<Credentials>(&bytes) {
        Ok(c) if !c.device_token.is_empty() && !c.device_id.is_empty() => Some(c),
        Ok(_) => {
            eprintln!("[pos-studio] {FILE_NAME} thiếu token hoặc id thiết bị, bỏ qua");
            None
        }
        Err(e) => {
            eprintln!("[pos-studio] {FILE_NAME} hỏng, bỏ qua: {e}");
            None
        }
    }
}

/// Ghi qua file tạm rồi đổi tên, để mất điện giữa chừng không để lại file dở.
pub fn save(dir: &Path, creds: &Credentials) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(creds).map_err(std::io::Error::other)?;
    let tmp = dir.join(TMP_NAME);
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, dir.join(FILE_NAME))
}

/// Xoá token đã lưu (bị thu hồi, quên máy chính); không có file thì thôi.
pub fn clear(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(dir.join(FILE_NAME)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Credentials {
        Credentials {
            device_token: "tok-123".into(),
            device_id: "dev-1".into(),
            store_id: "store-1".into(),
        }
    }

    #[test]
    fn save_load_clear_roundtrip_and_corrupt_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), None);

        save(dir.path(), &sample()).unwrap();
        assert_eq!(load(dir.path()), Some(sample()));
        assert!(!dir.path().join(TMP_NAME).exists(), "không còn file tạm");

        // Ghi đè được (đổi tên đè lên file cũ).
        let mut other = sample();
        other.device_token = "tok-456".into();
        save(dir.path(), &other).unwrap();
        assert_eq!(load(dir.path()), Some(other));

        std::fs::write(dir.path().join(FILE_NAME), "{rác").unwrap();
        assert_eq!(load(dir.path()), None);
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"{"device_token":"","device_id":"d","store_id":"s"}"#,
        )
        .unwrap();
        assert_eq!(load(dir.path()), None);

        save(dir.path(), &sample()).unwrap();
        clear(dir.path()).unwrap();
        assert_eq!(load(dir.path()), None);
        clear(dir.path()).unwrap();
    }

    #[test]
    fn save_creates_missing_dir_and_debug_hides_token() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a").join("b");
        save(&nested, &sample()).unwrap();
        assert_eq!(load(&nested), Some(sample()));
        assert!(!format!("{:?}", sample()).contains("tok-123"));
    }
}
