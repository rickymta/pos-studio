use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use pos_core::auth::session::{Credential, login as core_login, logout as core_logout};
use pos_core::error::CoreError;
use rusqlite::OptionalExtension;

use crate::AppState;
use crate::dto::{LoginRequest, LoginResponse, MeResponse, UserDto, permission_keys};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth, DeviceAuth, bearer_token};
use crate::now_ms;

/// Đăng nhập bằng mật khẩu hoặc PIN (đúng một trong hai).
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    security(("api_version" = [], "device" = [])),
    request_body = LoginRequest,
    responses(
        (status = 200, body = LoginResponse),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 429, description = "LOGIN_LOCKED; có header Retry-After", body = ErrorBody),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    DeviceAuth(device_token): DeviceAuth,
    ApiJson(req): ApiJson<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let cred = match (req.password, req.pin) {
        (Some(p), None) => Credential::Password(p),
        (None, Some(p)) => Credential::Pin(p),
        _ => {
            return Err(
                CoreError::validation("password", "cần đúng một trong mật khẩu hoặc PIN").into(),
            );
        }
    };
    let username = req.username;
    let out = state
        .db(move |db| core_login(db, &device_token, &username, cred, now_ms()))
        .await?;
    Ok(Json(out.into()))
}

/// Đăng xuất: huỷ phiên hiện tại.
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses((status = 204, description = "Đã đăng xuất"), (status = 401, body = ErrorBody))
)]
pub async fn logout(
    State(state): State<AppState>,
    _auth: Auth,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let token = bearer_token(&headers)?;
    state.db(move |db| core_logout(db, &token)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Thông tin người dùng hiện tại và quyền của họ.
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "auth",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses((status = 200, body = MeResponse), (status = 401, body = ErrorBody))
)]
pub async fn me(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<MeResponse>, ApiError> {
    let out = state
        .db(move |db| {
            let user_id = actor.user_id.clone().ok_or(CoreError::Unauthenticated)?;
            // Đọc trực tiếp: `get_user_info` của pos-core không công khai.
            let user = db
                .conn()
                .query_row(
                    "SELECT u.id, u.username, u.display_name, u.role_id, r.name, u.active, \
                            u.pin_hash IS NOT NULL \
                     FROM users u JOIN roles r ON r.id = u.role_id \
                     WHERE u.id = ?1 AND u.deleted_at IS NULL",
                    [&user_id],
                    |r| {
                        Ok(UserDto {
                            id: r.get(0)?,
                            username: r.get(1)?,
                            display_name: r.get(2)?,
                            role_id: r.get(3)?,
                            role_name: r.get(4)?,
                            active: r.get(5)?,
                            has_pin: r.get(6)?,
                        })
                    },
                )
                .optional()?
                .ok_or(CoreError::Unauthenticated)?;
            let mut perms: Vec<_> = actor.permissions.iter().copied().collect();
            perms.sort();
            Ok(MeResponse {
                user,
                permissions: permission_keys(perms),
                discount_max_pct: actor.discount_max_pct,
            })
        })
        .await?;
    Ok(Json(out))
}
