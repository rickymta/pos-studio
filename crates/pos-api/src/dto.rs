//! DTO của API (JSON) và chuyển đổi từ kiểu của `pos-core`.

use pos_core::auth::Permission;
use pos_core::auth::roles::{PermissionGrant, RoleInfo};
use pos_core::auth::session::LoginOutput;
use pos_core::auth::setup::SetupOutput;
use pos_core::auth::users::UserInfo;
use pos_core::catalog::Page;
use pos_core::catalog::categories::Category;
use pos_core::catalog::industries::Industry;
use pos_core::catalog::suppliers::Supplier;
use pos_core::error::CoreError;
use pos_core::store::StoreInfo;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub api_version: String,
    pub app_version: String,
    /// `true` khi cửa hàng chưa được thiết lập.
    pub setup_required: bool,
    /// Tên cửa hàng; chỉ có khi đã thiết lập.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_name: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetupRequest {
    pub store_name: String,
    pub owner_username: String,
    pub owner_display_name: String,
    pub owner_password: String,
    pub device_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SetupResponse {
    pub store_id: String,
    pub owner_user_id: String,
    pub device_id: String,
    /// Token thiết bị, chỉ trả về một lần.
    pub device_token: String,
}

impl From<SetupOutput> for SetupResponse {
    fn from(o: SetupOutput) -> Self {
        SetupResponse {
            store_id: o.store_id,
            owner_user_id: o.owner_user_id,
            device_id: o.device_id,
            device_token: o.device_token,
        }
    }
}

/// Đăng nhập bằng đúng một trong `password` hoặc `pin`.
#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    pub username: String,
    pub password: Option<String>,
    pub pin: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role_id: String,
    pub role_name: String,
    pub active: bool,
    pub has_pin: bool,
}

impl From<UserInfo> for UserDto {
    fn from(u: UserInfo) -> Self {
        UserDto {
            id: u.id,
            username: u.username,
            display_name: u.display_name,
            role_id: u.role_id,
            role_name: u.role_name,
            active: u.active,
            has_pin: u.has_pin,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LoginResponse {
    /// Token phiên, chỉ trả về một lần.
    pub session_token: String,
    pub user: UserDto,
    /// Khoá các quyền đang có (ví dụ `product.view`).
    pub permissions: Vec<String>,
}

pub fn permission_keys(perms: impl IntoIterator<Item = Permission>) -> Vec<String> {
    perms.into_iter().map(|p| p.as_str().to_string()).collect()
}

impl From<LoginOutput> for LoginResponse {
    fn from(o: LoginOutput) -> Self {
        LoginResponse {
            session_token: o.session_token,
            user: o.user.into(),
            permissions: permission_keys(o.permissions),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeResponse {
    pub user: UserDto,
    pub permissions: Vec<String>,
    /// Mức giảm giá tối đa (%); không có = không giới hạn.
    pub discount_max_pct: Option<u8>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateUserRequest {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub role_id: String,
    pub pin: Option<String>,
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateUserRequest {
    pub display_name: Option<String>,
    pub role_id: Option<String>,
    pub active: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPasswordRequest {
    pub password: String,
}

/// `pin: null` xoá PIN.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPinRequest {
    pub pin: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PermissionGrantDto {
    /// Khoá quyền, ví dụ `sale.discount`.
    pub permission: String,
    /// Chỉ dùng cho `sale.discount`: mức giảm tối đa (%).
    #[serde(default)]
    pub value: Option<i64>,
}

impl From<PermissionGrant> for PermissionGrantDto {
    fn from(g: PermissionGrant) -> Self {
        PermissionGrantDto {
            permission: g.permission.as_str().to_string(),
            value: g.value,
        }
    }
}

impl PermissionGrantDto {
    pub fn into_core(self) -> Result<PermissionGrant, CoreError> {
        Ok(PermissionGrant {
            permission: self.permission.parse()?,
            value: self.value,
        })
    }
}

pub fn grants_into_core(dtos: Vec<PermissionGrantDto>) -> Result<Vec<PermissionGrant>, CoreError> {
    dtos.into_iter()
        .map(PermissionGrantDto::into_core)
        .collect()
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoleDto {
    pub id: String,
    pub name: String,
    pub is_builtin: bool,
    pub permissions: Vec<PermissionGrantDto>,
}

impl From<RoleInfo> for RoleDto {
    fn from(r: RoleInfo) -> Self {
        RoleDto {
            id: r.id,
            name: r.name,
            is_builtin: r.is_builtin,
            permissions: r.permissions.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRoleRequest {
    pub name: String,
    pub permissions: Vec<PermissionGrantDto>,
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateRoleRequest {
    pub name: Option<String>,
    pub permissions: Option<Vec<PermissionGrantDto>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PermissionInfoDto {
    pub key: String,
    /// Nhãn tiếng Việt.
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StoreInfoDto {
    pub store_id: String,
    pub name: String,
    pub address: String,
    pub phone: String,
}

impl From<StoreInfo> for StoreInfoDto {
    fn from(s: StoreInfo) -> Self {
        StoreInfoDto {
            store_id: s.store_id,
            name: s.name,
            address: s.address,
            phone: s.phone,
        }
    }
}

/// Các trường vắng mặt giữ nguyên giá trị cũ.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStoreRequest {
    pub name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
}

/// Phân biệt trường vắng mặt (`None`: giữ nguyên) với `null` (`Some(None)`: xoá giá trị).
fn double_option<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

// ===== Ngành hàng, danh mục, nhà cung cấp =====

#[derive(Debug, Serialize, ToSchema)]
pub struct IndustryDto {
    pub id: String,
    pub name: String,
    pub sort: i64,
}

impl From<Industry> for IndustryDto {
    fn from(i: Industry) -> Self {
        IndustryDto {
            id: i.id,
            name: i.name,
            sort: i.sort,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateIndustryRequest {
    pub name: String,
    pub sort: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateIndustryRequest {
    pub name: Option<String>,
    pub sort: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CategoryDto {
    pub id: String,
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i64,
}

impl From<Category> for CategoryDto {
    fn from(c: Category) -> Self {
        CategoryDto {
            id: c.id,
            industry_id: c.industry_id,
            parent_id: c.parent_id,
            name: c.name,
            sort: c.sort,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCategoryRequest {
    pub industry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: Option<i64>,
}

/// Vắng `parent_id` thì giữ nguyên; `parent_id: null` đưa danh mục về gốc.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCategoryRequest {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub parent_id: Option<Option<String>>,
    pub sort: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierDto {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub address: String,
    pub tax_code: Option<String>,
    pub note: String,
    /// Chỉ đọc; ở M1 luôn bằng 0.
    pub debt_balance: i64,
}

impl From<Supplier> for SupplierDto {
    fn from(s: Supplier) -> Self {
        SupplierDto {
            id: s.id,
            code: s.code,
            name: s.name,
            phone: s.phone,
            address: s.address,
            tax_code: s.tax_code,
            note: s.note,
            debt_balance: s.debt_balance,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SupplierPage {
    pub items: Vec<SupplierDto>,
    /// Chuỗi mờ để lấy trang kế tiếp; `null` khi hết dữ liệu.
    pub next_cursor: Option<String>,
}

impl From<Page<Supplier>> for SupplierPage {
    fn from(p: Page<Supplier>) -> Self {
        SupplierPage {
            items: p.items.into_iter().map(Into::into).collect(),
            next_cursor: p.next_cursor,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSupplierRequest {
    /// Để trống thì tự sinh `NCC000001`, ...
    pub code: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub tax_code: Option<String>,
    pub note: Option<String>,
}

/// Vắng trường thì giữ nguyên; `tax_code: null` xoá mã số thuế.
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateSupplierRequest {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<String>, nullable)]
    pub tax_code: Option<Option<String>>,
    pub note: Option<String>,
}
