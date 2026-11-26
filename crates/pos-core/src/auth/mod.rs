//! Xác thực và phân quyền.

pub mod permission;

use std::collections::HashSet;

pub use permission::Permission;

/// Người / thiết bị thực hiện một thao tác ghi.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user_id: Option<String>,
    pub device_id: String,
    pub permissions: HashSet<Permission>,
    /// Mức giảm giá tối đa (%); `None` = không giới hạn.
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
