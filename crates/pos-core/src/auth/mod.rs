//! Xác thực và phân quyền.

pub mod devices;
pub mod password;
pub mod permission;
pub mod roles;
pub mod session;
pub mod setup;
pub mod token;
pub mod users;

use std::collections::HashSet;

use crate::error::CoreError;

pub use devices::DeviceKind;
pub use permission::Permission;

/// Tiền tố quyền bị gỡ khỏi actor trên thiết bị di động (V18, A4): điện thoại không bán, không
/// giữ ca / tiền, không xem báo cáo, không quản trị hệ thống. Thêm [`MOBILE_DENIED_EXACT`].
pub const MOBILE_DENIED: &[&str] = &["sale.", "cash.", "report.", "system."];
/// Quyền (khoá đầy đủ) bị gỡ thêm trên thiết bị di động: trả / thu công nợ (dòng tiền).
pub const MOBILE_DENIED_EXACT: &[&str] = &["partner.debt"];

/// `true` khi quyền `p` bị gỡ trên thiết bị di động.
pub fn mobile_denied(p: Permission) -> bool {
    let key = p.as_str();
    MOBILE_DENIED.iter().any(|prefix| key.starts_with(prefix)) || MOBILE_DENIED_EXACT.contains(&key)
}

/// Người / thiết bị thực hiện một thao tác ghi.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user_id: Option<String>,
    pub device_id: String,
    pub permissions: HashSet<Permission>,
    /// Loại thiết bị của phiên (`None` = actor hệ thống / công cụ). Thiết bị `mobile` đã bị gỡ
    /// các quyền [`mobile_denied`] lúc dựng actor.
    pub device_kind: Option<DeviceKind>,
    /// Mức giảm giá tối đa (%). Actor của user luôn là `Some(_)` (0 khi không có
    /// `sale.discount`); `None` chỉ dùng cho `Actor::system` = 100%.
    pub discount_max_pct: Option<u8>,
}

impl Actor {
    /// Actor có mọi quyền, dùng cho setup và test.
    pub fn system(device_id: String) -> Actor {
        Actor {
            user_id: None,
            device_id,
            permissions: Permission::ALL.iter().copied().collect(),
            device_kind: None,
            discount_max_pct: None,
        }
    }
}

impl Actor {
    /// Trả `PERMISSION_DENIED` nếu actor không có quyền `p`.
    pub fn require(&self, p: Permission) -> Result<(), CoreError> {
        if self.permissions.contains(&p) {
            Ok(())
        } else {
            Err(CoreError::PermissionDenied {
                permission: p.as_str().to_string(),
            })
        }
    }
}
