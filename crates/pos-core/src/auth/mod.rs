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

pub use permission::Permission;

/// Người / thiết bị thực hiện một thao tác ghi.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user_id: Option<String>,
    pub device_id: String,
    pub permissions: HashSet<Permission>,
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
