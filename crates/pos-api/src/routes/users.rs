use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use pos_core::auth::users::{self, NewUser, UserPatch};

use crate::AppState;
use crate::dto::{
    CreateUserRequest, SetPasswordRequest, SetPinRequest, UpdateUserRequest, UserDto,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth};

/// Danh sách người dùng; cần quyền `system.users`.
#[utoipa::path(
    get,
    path = "/api/v1/users",
    tag = "users",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Vec<UserDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Vec<UserDto>>, ApiError> {
    let list = state.db(move |db| users::list_users(db, &actor)).await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

/// Tạo người dùng; cần quyền `system.users`.
#[utoipa::path(
    post,
    path = "/api/v1/users",
    tag = "users",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = CreateUserRequest,
    responses(
        (status = 201, body = UserDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserDto>), ApiError> {
    let user = state
        .db(move |db| {
            users::create_user(
                db,
                &actor,
                NewUser {
                    username: req.username,
                    display_name: req.display_name,
                    password: req.password,
                    role_id: req.role_id,
                    pin: req.pin,
                },
            )
        })
        .await?;
    Ok((StatusCode::CREATED, Json(user.into())))
}

/// Sửa tên hiển thị, vai trò hoặc trạng thái hoạt động của người dùng.
#[utoipa::path(
    patch,
    path = "/api/v1/users/{id}",
    tag = "users",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID người dùng")),
    request_body = UpdateUserRequest,
    responses(
        (status = 200, body = UserDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, description = "LAST_OWNER", body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<UpdateUserRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let user = state
        .db(move |db| {
            users::update_user(
                db,
                &actor,
                &id,
                UserPatch {
                    display_name: req.display_name,
                    role_id: req.role_id,
                    active: req.active,
                },
            )
        })
        .await?;
    Ok(Json(user.into()))
}

/// Đặt lại mật khẩu; huỷ mọi phiên của người dùng đó.
#[utoipa::path(
    put,
    path = "/api/v1/users/{id}/password",
    tag = "users",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID người dùng")),
    request_body = SetPasswordRequest,
    responses(
        (status = 204, description = "Đã đổi mật khẩu"),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn set_password(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<SetPasswordRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .db(move |db| users::set_password(db, &actor, &id, &req.password))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Đặt hoặc xoá (`pin: null`) mã PIN.
#[utoipa::path(
    put,
    path = "/api/v1/users/{id}/pin",
    tag = "users",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID người dùng")),
    request_body = SetPinRequest,
    responses(
        (status = 200, body = UserDto),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn set_pin(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<SetPinRequest>,
) -> Result<Json<UserDto>, ApiError> {
    let user = state
        .db(move |db| users::set_pin(db, &actor, &id, req.pin))
        .await?;
    Ok(Json(user.into()))
}
