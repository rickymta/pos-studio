//! Extractor: đọc header phiên bản / thiết bị / phiên và xác thực.

use std::convert::Infallible;
use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, Request};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use pos_core::auth::Actor;
use pos_core::auth::session::{authenticate, device_for_token};
use pos_core::auth::setup::is_setup_done;
use pos_core::error::CoreError;
use serde::de::DeserializeOwned;

use crate::error::ApiError;
use crate::{API_VERSION, AppState, now_ms};

pub const VERSION_HEADER: &str = "x-pos-api-version";
pub const DEVICE_HEADER: &str = "x-device-token";
/// Bản ứng dụng của client (tuỳ chọn, vd. `0.1.0`); chỉ để ghi hiện diện / chẩn đoán (N13).
pub const APP_VERSION_HEADER: &str = "x-pos-app-version";

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Giá trị `X-Pos-App-Version` (đã cắt khoảng trắng), nếu có.
pub fn app_version_header(headers: &HeaderMap) -> Option<String> {
    header_str(headers, APP_VERSION_HEADER).map(str::to_string)
}

/// IP của bên kết nối (từ `ConnectInfo`; IPv4 ánh xạ trong IPv6 được đổi về IPv4). `None`
/// khi router chạy không có thông tin kết nối.
pub struct PeerIp(pub Option<String>);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(PeerIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip().to_canonical().to_string()),
        ))
    }
}

fn check_version(headers: &HeaderMap) -> Result<(), ApiError> {
    match header_str(headers, VERSION_HEADER) {
        Some(v) if v == API_VERSION => Ok(()),
        _ => Err(ApiError::version_mismatch()),
    }
}

fn device_token(headers: &HeaderMap) -> Result<String, ApiError> {
    header_str(headers, DEVICE_HEADER)
        .map(str::to_string)
        .ok_or_else(|| CoreError::Unauthenticated.into())
}

/// Token phiên từ `Authorization: Bearer ...`.
pub fn bearer_token(headers: &HeaderMap) -> Result<String, ApiError> {
    header_str(headers, AUTHORIZATION.as_str())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .ok_or_else(|| CoreError::Unauthenticated.into())
}

/// Chỉ cần header phiên bản (dùng cho `POST /setup`, `POST /devices/pair`).
pub struct VersionOnly;

impl FromRequestParts<AppState> for VersionOnly {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        check_version(&parts.headers)?;
        Ok(VersionOnly)
    }
}

/// Header phiên bản và `X-Device-Token` (dùng cho `POST /auth/login`); giá trị là device token.
pub struct DeviceAuth(pub String);

impl FromRequestParts<AppState> for DeviceAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        check_version(&parts.headers)?;
        Ok(DeviceAuth(device_token(&parts.headers)?))
    }
}

/// Đủ 3 header; trả `Actor` của phiên đã xác thực. Token thiết bị không khớp thiết bị nào thì
/// `DEVICE_UNKNOWN` (401), phân biệt với phiên sai (`UNAUTHENTICATED`); chỉ kiểm thêm trên
/// đường lỗi nên đường nóng không thêm truy vấn.
pub struct Auth(pub Actor);

impl FromRequestParts<AppState> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        check_version(&parts.headers)?;
        let device = device_token(&parts.headers);
        let session = bearer_token(&parts.headers);
        let actor = state
            .db(move |db| {
                if !is_setup_done(db) {
                    return Err(CoreError::SetupRequired);
                }
                let device = device.map_err(|_| CoreError::Unauthenticated)?;
                let result = match &session {
                    Ok(session) => authenticate(db, &device, session, now_ms()),
                    Err(_) => Err(CoreError::Unauthenticated),
                };
                match result {
                    Err(CoreError::Unauthenticated) => match device_for_token(db, &device) {
                        Err(CoreError::Unauthenticated) => Ok(None),
                        _ => Err(CoreError::Unauthenticated),
                    },
                    other => other.map(Some),
                }
            })
            .await?;
        actor.map(Auth).ok_or_else(ApiError::device_unknown)
    }
}

/// `Query` nhưng lỗi tham số trả `VALIDATION_FAILED` (400) dạng chuẩn của API.
pub struct ApiQuery<T>(pub T);

impl<T, S> FromRequestParts<S> for ApiQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(v)) => Ok(ApiQuery(v)),
            Err(_) => Err(CoreError::validation("query", "tham số truy vấn không hợp lệ").into()),
        }
    }
}

/// `Json` nhưng lỗi đọc thân request trả `VALIDATION_FAILED` (400) dạng chuẩn của API.
pub struct ApiJson<T>(pub T);

impl<T, S> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(v)) => Ok(ApiJson(v)),
            Err(_) => Err(ApiError::bad_body("nội dung yêu cầu không hợp lệ")),
        }
    }
}
