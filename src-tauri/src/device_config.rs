//! Cấu hình của riêng thiết bị này (chế độ máy chính/quầy/di động), lưu ở `device-config.json`.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Cổng mặc định của máy chính.
pub const DEFAULT_PORT: u16 = 47615;
const FILE_NAME: &str = "device-config.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceMode {
    Main,
    Counter,
    Mobile,
}

impl DeviceMode {
    /// Quầy phụ và điện thoại đều là thiết bị khách: gọi API của máy chính ở `server_url`.
    pub fn is_client(self) -> bool {
        matches!(self, Self::Counter | Self::Mobile)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub mode: Option<DeviceMode>,
    pub port: u16,
    pub server_url: Option<String>,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            mode: None,
            port: DEFAULT_PORT,
            server_url: None,
        }
    }
}

impl DeviceConfig {
    /// Đọc cấu hình; file thiếu hoặc hỏng thì trả mặc định.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(dir.join(FILE_NAME), json)
    }

    /// Địa chỉ API mà giao diện gọi tới: máy chính là server nhúng cục bộ, còn lại lấy từ `server_url`.
    pub fn base_url(&self) -> Option<String> {
        match self.mode? {
            DeviceMode::Main => Some(format!("http://127.0.0.1:{}", self.port)),
            DeviceMode::Counter | DeviceMode::Mobile => self.server_url.clone(),
        }
    }
}

/// Mã lỗi khi địa chỉ máy chính không hợp lệ.
pub const INVALID_SERVER_URL: &str = "INVALID_SERVER_URL";

/// Chuẩn hoá địa chỉ máy chính: `http(s)://host[:port]`, bỏ khoảng trắng và dấu `/` cuối.
pub fn validate_server_url(raw: Option<&str>) -> Result<String, &'static str> {
    let url = raw.unwrap_or("").trim().trim_end_matches('/');
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or(INVALID_SERVER_URL)?;
    // Phần còn lại chỉ được là host[:port]: không đường dẫn, query, userinfo hay khoảng trắng.
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@'))
    {
        return Err(INVALID_SERVER_URL);
    }
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (host, after) = v6.split_once(']').ok_or(INVALID_SERVER_URL)?;
        // Sau `]` chỉ được rỗng hoặc `:port` (chặn `http://[::1]junk`).
        let port = match after {
            "" => None,
            _ => Some(after.strip_prefix(':').ok_or(INVALID_SERVER_URL)?),
        };
        (host, port)
    } else {
        match rest.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        }
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0));
    if host_ok && port_ok {
        Ok(url.to_string())
    } else {
        Err(INVALID_SERVER_URL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_server_url_accepts_http_and_https() {
        assert_eq!(
            validate_server_url(Some("http://192.168.1.10:47615")).as_deref(),
            Ok("http://192.168.1.10:47615")
        );
        assert_eq!(
            validate_server_url(Some("  https://may-chinh.local/ ")).as_deref(),
            Ok("https://may-chinh.local")
        );
        assert_eq!(
            validate_server_url(Some("http://[::1]:47615/")).as_deref(),
            Ok("http://[::1]:47615")
        );
    }

    #[test]
    fn validate_server_url_rejects_bad_input() {
        for bad in [
            None,
            Some(""),
            Some("   "),
            Some("abc"),
            Some("ftp://x"),
            Some("http://"),
            Some("http:///"),
            Some("http://host:abc"),
            Some("http://host:0"),
            Some("http://host:99999"),
            Some("http://host/path"),
            Some("http://a b"),
        ] {
            assert_eq!(validate_server_url(bad), Err(INVALID_SERVER_URL), "{bad:?}");
        }
    }

    #[test]
    fn validate_server_url_rejects_junk_after_ipv6() {
        for bad in [
            "http://[::1]junk",
            "http://[::1]:",
            "http://[]",
            "http://[]:47615",
            "http://[::1]:0",
            "http://[::1",
        ] {
            assert_eq!(
                validate_server_url(Some(bad)),
                Err(INVALID_SERVER_URL),
                "{bad}"
            );
        }
        assert_eq!(
            validate_server_url(Some("http://[::1]")).as_deref(),
            Ok("http://[::1]")
        );
        assert_eq!(
            validate_server_url(Some("http://[fe80::1]:47615")).as_deref(),
            Ok("http://[fe80::1]:47615")
        );
    }

    #[test]
    fn load_missing_or_corrupt_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DeviceConfig::load(dir.path());
        assert_eq!(cfg.mode, None);
        assert_eq!(cfg.port, 47615);
        assert_eq!(cfg.server_url, None);

        std::fs::write(dir.path().join(FILE_NAME), "{rác").unwrap();
        assert_eq!(DeviceConfig::load(dir.path()), DeviceConfig::default());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = DeviceConfig {
            mode: Some(DeviceMode::Main),
            port: 50000,
            server_url: None,
        };
        cfg.save(dir.path()).unwrap();
        assert_eq!(DeviceConfig::load(dir.path()), cfg);
    }

    #[test]
    fn base_url_per_mode() {
        let mut cfg = DeviceConfig {
            mode: Some(DeviceMode::Main),
            ..DeviceConfig::default()
        };
        assert_eq!(cfg.base_url().as_deref(), Some("http://127.0.0.1:47615"));

        cfg.mode = Some(DeviceMode::Counter);
        cfg.server_url = Some("http://192.168.1.10:47615".into());
        assert_eq!(cfg.base_url().as_deref(), Some("http://192.168.1.10:47615"));

        cfg.mode = None;
        assert_eq!(cfg.base_url(), None);
    }

    #[test]
    fn is_client_for_counter_and_mobile() {
        assert!(!DeviceMode::Main.is_client());
        assert!(DeviceMode::Counter.is_client());
        assert!(DeviceMode::Mobile.is_client());
        let cfg = DeviceConfig {
            mode: Some(DeviceMode::Mobile),
            server_url: Some("http://192.168.1.10:47615".into()),
            ..DeviceConfig::default()
        };
        assert_eq!(cfg.base_url().as_deref(), Some("http://192.168.1.10:47615"));
    }
}
