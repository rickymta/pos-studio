use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use pos_core::auth::devices::{device_info, record_presence};
use pos_core::auth::session::{Credential, login_begin, login_finish, logout as core_logout};
use pos_core::auth::users::get_user;
use pos_core::error::CoreError;

use crate::dto::{LoginRequest, LoginResponse, MeResponse, permission_keys};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth, DeviceAuth, PeerIp, app_version_header, bearer_token};
use crate::{AppState, auth_flow, now_ms};

/// Đăng nhập bằng mật khẩu hoặc PIN (đúng một trong hai). Argon2 chạy ngoài khoá DB:
/// đọc hash (giữ khoá) → kiểm tra (không giữ khoá) → ghi kết quả (giữ khoá).
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    security(("api_version" = [], "device" = [])),
    request_body = LoginRequest,
    responses(
        (status = 200, body = LoginResponse),
        (status = 400, body = ErrorBody),
        (status = 401, description = "INVALID_CREDENTIALS, DEVICE_REVOKED, DEVICE_UNKNOWN (token thiết bị không khớp thiết bị nào)", body = ErrorBody),
        (status = 429, description = "LOGIN_LOCKED; có header Retry-After", body = ErrorBody),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    DeviceAuth(device_token): DeviceAuth,
    PeerIp(ip): PeerIp,
    headers: HeaderMap,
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
    let begin_cred = cred.clone();
    // `UNAUTHENTICATED` ở đây chỉ đến từ việc tìm thiết bị theo token: báo `DEVICE_UNKNOWN`
    // để quầy bỏ token và ghép nối lại, thay vì kẹt ở màn đăng nhập.
    let ch = state
        .db(move |db| login_begin(db, &device_token, &username, &begin_cred, now_ms()))
        .await
        .map_err(ApiError::unknown_device_if_unauthenticated)?;
    let verified = auth_flow::verify(ch.clone(), cred).await?;
    let app_version = app_version_header(&headers);
    let out = state
        .db(move |db| {
            let device_id = ch.device_id().to_string();
            let now = now_ms();
            let out = login_finish(db, ch, verified, now)?;
            // Hiện diện: IP và bản ứng dụng (`X-Pos-App-Version`) lúc đăng nhập; WS `hello` ghi
            // lại mỗi lần nối. Không ghi ở mọi request để giữ `authenticate` nhẹ.
            record_presence(db, &device_id, ip.as_deref(), app_version.as_deref(), now)?;
            Ok(out)
        })
        .await
        // Thiết bị biến mất giữa hai pha.
        .map_err(ApiError::unknown_device_if_unauthenticated)?;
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
    // Bảng `sessions` là bảng cục bộ (không có sự kiện): kết nối WS của phiên này tự đóng 4401.
    state.hub.revalidate_soon();
    Ok(StatusCode::NO_CONTENT)
}

/// Thông tin người dùng hiện tại, quyền của họ và thiết bị của phiên.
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
            let user = get_user(db, &user_id)?.into();
            let mut perms: Vec<_> = actor.permissions.iter().copied().collect();
            perms.sort();
            let device = device_info(db, &actor.device_id)?.into();
            Ok(MeResponse {
                user,
                permissions: permission_keys(perms),
                discount_max_pct: actor.discount_max_pct,
                device,
            })
        })
        .await?;
    Ok(Json(out))
}
