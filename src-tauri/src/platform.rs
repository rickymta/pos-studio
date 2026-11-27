//! Nền tảng đang chạy vỏ ứng dụng: quyết định chế độ thiết bị nào được chọn (A3) và tên thiết
//! bị mặc định (A18). Giao diện đọc `ConnectionInfo.platform` để biết có in / mDNS / camera (A2).

use serde::Serialize;

use crate::device_config::DeviceMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Desktop,
    Android,
    Ios,
}

/// Nền tảng của bản đang biên dịch.
pub const CURRENT: Platform = if cfg!(target_os = "android") {
    Platform::Android
} else if cfg!(target_os = "ios") {
    Platform::Ios
} else {
    Platform::Desktop
};

/// Tên thiết bị mặc định trên desktop khi hệ điều hành không cho tên máy.
const DESKTOP_DEFAULT_NAME: &str = "Quầy";
/// Tên thiết bị mặc định trên điện thoại (không gọi JNI để lấy tên máy).
const MOBILE_DEFAULT_NAME: &str = "Điện thoại";

/// Desktop chỉ làm máy chính / quầy phụ; Android / iOS chỉ làm thiết bị di động.
pub fn mode_allowed(p: Platform, m: DeviceMode) -> bool {
    match p {
        Platform::Desktop => matches!(m, DeviceMode::Main | DeviceMode::Counter),
        Platform::Android | Platform::Ios => m == DeviceMode::Mobile,
    }
}

/// Tên mặc định khi ghép nối: desktop dùng tên máy của hệ điều hành (rỗng thì "Quầy"), điện
/// thoại luôn là "Điện thoại".
pub fn default_device_name(p: Platform, computer: Option<String>, host: Option<String>) -> String {
    match p {
        Platform::Desktop => [computer, host]
            .into_iter()
            .flatten()
            .map(|s| s.trim().to_string())
            .find(|s| !s.is_empty())
            .unwrap_or_else(|| DESKTOP_DEFAULT_NAME.to_string()),
        Platform::Android | Platform::Ios => MOBILE_DEFAULT_NAME.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_allowed_per_platform() {
        assert!(mode_allowed(Platform::Desktop, DeviceMode::Main));
        assert!(mode_allowed(Platform::Desktop, DeviceMode::Counter));
        assert!(!mode_allowed(Platform::Desktop, DeviceMode::Mobile));
        for p in [Platform::Android, Platform::Ios] {
            assert!(mode_allowed(p, DeviceMode::Mobile));
            assert!(!mode_allowed(p, DeviceMode::Main));
            assert!(!mode_allowed(p, DeviceMode::Counter));
        }
    }

    #[test]
    fn default_device_name_on_android_is_dien_thoai() {
        assert_eq!(
            default_device_name(Platform::Android, Some("X".into()), None),
            "Điện thoại"
        );
        assert_eq!(default_device_name(Platform::Ios, None, None), "Điện thoại");
        assert_eq!(
            default_device_name(Platform::Desktop, Some("QUAY-01".into()), None),
            "QUAY-01"
        );
        assert_eq!(
            default_device_name(Platform::Desktop, Some("  ".into()), Some("may-2".into())),
            "may-2"
        );
        assert_eq!(default_device_name(Platform::Desktop, None, None), "Quầy");
    }

    #[test]
    fn platform_serializes_snake_case() {
        assert_eq!(
            serde_json::to_string(&Platform::Android).unwrap(),
            "\"android\""
        );
        #[cfg(desktop)]
        assert_eq!(CURRENT, Platform::Desktop);
    }
}
