use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::auth::Permission;
use pos_core::auth::roles;

use crate::AppState;
use crate::dto::{
    CreateRoleRequest, PermissionInfoDto, RoleDto, UpdateRoleRequest, grants_into_core,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

/// Danh sách vai trò (dựng sẵn trước); cần quyền `system.users`.
#[utoipa::path(
    get,
    path = "/api/v1/roles",
    tag = "roles",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Vec<RoleDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Vec<RoleDto>>, ApiError> {
    let list = state.db(move |db| roles::list_roles(db, &actor)).await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

/// Tạo vai trò tự đặt.
#[utoipa::path(
    post,
    path = "/api/v1/roles",
    tag = "roles",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateRoleRequest,
    responses(
        (status = 201, body = RoleDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateRoleRequest>,
) -> Result<(StatusCode, Json<RoleDto>), ApiError> {
    let grants = grants_into_core(req.permissions)?;
    let role = state
        .db(move |db| roles::create_role(db, &actor, &req.name, grants))
        .await?;
    Ok((StatusCode::CREATED, Json(role.into())))
}

/// Sửa tên và/hoặc quyền của vai trò.
#[utoipa::path(
    patch,
    path = "/api/v1/roles/{id}",
    tag = "roles",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID vai trò")),
    request_body = UpdateRoleRequest,
    responses(
        (status = 200, body = RoleDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, description = "BUILTIN_ROLE_LOCKED", body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateRoleRequest>,
) -> Result<Json<RoleDto>, ApiError> {
    let grants = req.permissions.map(grants_into_core).transpose()?;
    let role = state
        .db(move |db| roles::update_role(db, &actor, &id, req.name, grants))
        .await?;
    Ok(Json(role.into()))
}

/// Xoá vai trò tự đặt (không xoá được vai trò dựng sẵn hoặc đang có người dùng).
#[utoipa::path(
    delete,
    path = "/api/v1/roles/{id}",
    tag = "roles",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID vai trò")),
    responses(
        (status = 204, description = "Đã xoá"),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, description = "BUILTIN_ROLE_LOCKED", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .db(move |db| roles::delete_role(db, &actor, &id))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Danh sách khoá quyền kèm nhãn tiếng Việt.
#[utoipa::path(
    get,
    path = "/api/v1/permissions",
    tag = "roles",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses((status = 200, body = Vec<PermissionInfoDto>), (status = 401, body = ErrorBody))
)]
pub async fn permissions(_auth: Auth) -> Json<Vec<PermissionInfoDto>> {
    Json(
        Permission::ALL
            .iter()
            .map(|p| PermissionInfoDto {
                key: p.as_str().to_string(),
                label: p.label_vi().to_string(),
            })
            .collect(),
    )
}
