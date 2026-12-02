//! Thiết bị: mã ghép nối, ghép nối (không cần đăng nhập), danh sách, đổi tên, thu hồi.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use pos_core::auth::devices::{
    self, PairInput, cancel_pairing_code, issue_pairing_code, list_devices, rename_device,
    revoke_device,
};

use crate::dto::{
    DeviceDto, DeviceProofRequest, DeviceProofResponse, PairRequest, PairResponse, PairingCodeDto,
    PairingCodeRequest, RenameDeviceRequest,
};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, Auth, VersionOnly};
use crate::{AppState, now_ms};
use pos_core::replica::standby;

/// Tạo mã ghép nối 6 số (huỷ mã cũ; hết hạn sau 5 phút). Có `replace_device_id` thì thiết bị
/// ghép bằng mã này nhận lại đúng `device_id` cũ. Kèm mã QR (`qr_payload`, `qr_svg`) cho điện thoại
/// quét. Cần quyền `system.devices`.
#[utoipa::path(
    post,
    path = "/api/v1/devices/pairing-codes",
    tag = "devices",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = PairingCodeRequest,
    responses(
        (status = 200, body = PairingCodeDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn create_pairing_code(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<PairingCodeRequest>,
) -> Result<Json<PairingCodeDto>, ApiError> {
    let (code, store_id) = state
        .db(move |db| {
            let code = issue_pairing_code(db, &actor, req.replace_device_id.as_deref(), now_ms())?;
            Ok((code, db.store_id().unwrap_or_default()))
        })
        .await?;
    // Địa chỉ LAN (`ip:cổng`) của máy chính để nhập trên quầy phụ / quét QR trên điện thoại.
    let addresses = state
        .port
        .map(crate::discovery::lan_addresses)
        .unwrap_or_default();
    Ok(Json(PairingCodeDto::new(code, &store_id, addresses)))
}

/// Huỷ mã ghép nối đang hiệu lực (nếu có). Cần quyền `system.devices`.
#[utoipa::path(
    delete,
    path = "/api/v1/devices/pairing-codes/current",
    tag = "devices",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 204, description = "Đã huỷ mã"),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn cancel_pairing(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<StatusCode, ApiError> {
    state.db(move |db| cancel_pairing_code(db, &actor)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ghép nối thiết bị mới bằng mã 6 số; chỉ cần header phiên bản (thiết bị chưa có token).
/// Mỗi lần sai mã được đếm, sai 5 lần thì mã bị huỷ. Token thiết bị chỉ trả về một lần.
#[utoipa::path(
    post,
    path = "/api/v1/devices/pair",
    tag = "devices",
    security(("api_version" = [])),
    request_body = PairRequest,
    responses(
        (status = 200, body = PairResponse),
        (status = 400, description = "VALIDATION_FAILED (field code / name / kind)", body = ErrorBody),
        (status = 404, description = "Thiết bị được ghép lại không còn", body = ErrorBody),
        (status = 409, description = "SETUP_REQUIRED hoặc API_VERSION_MISMATCH", body = ErrorBody),
    )
)]
pub async fn pair(
    State(state): State<AppState>,
    _v: VersionOnly,
    ApiJson(req): ApiJson<PairRequest>,
) -> Result<Json<PairResponse>, ApiError> {
    // Bước đếm lần sai và bước ghi nằm trong cùng một lần giữ khoá DB, để hai request đoán mã
    // song song không đếm lẫn nhau.
    let paired = state
        .db(move |db| {
            devices::pair(
                db,
                PairInput {
                    code: req.code,
                    name: req.name,
                    kind: req.kind.into(),
                },
                now_ms(),
            )
        })
        .await?;
    Ok(Json(paired.into()))
}

/// Máy chính chứng minh nó biết token của thiết bị `device_id` mà thiết bị không phải gửi token
/// (quầy phụ hỏi trước khi tự chuyển sang địa chỉ tìm lại được qua mDNS, N12). Chỉ cần header
/// phiên bản. Một truy vấn theo khoá chính + một HMAC; luôn 200 với bằng chứng (sai khi thiết bị
/// không có / đã thu hồi hoặc `Host` không phải địa chỉ của máy này), nên không dò được id.
#[utoipa::path(
    post,
    path = "/api/v1/devices/prove",
    tag = "devices",
    security(("api_version" = [])),
    request_body = DeviceProofRequest,
    responses(
        (status = 200, body = DeviceProofResponse),
        (status = 400, description = "VALIDATION_FAILED (field nonce / device_id)", body = ErrorBody),
    )
)]
pub async fn prove(
    State(state): State<AppState>,
    _v: VersionOnly,
    headers: HeaderMap,
    ApiJson(req): ApiJson<DeviceProofRequest>,
) -> Result<Json<DeviceProofResponse>, ApiError> {
    crate::proof::validate_request(&req.device_id, &req.nonce)?;
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_string();
    let host_ok = crate::proof::is_own_host(&host, state.port);
    let secret = state.proof_secret.clone();
    let proof = state
        .db(move |db| {
            devices::device_proof_for(db, &req.device_id, &req.nonce, &host, host_ok, &secret)
        })
        .await?;
    Ok(Json(DeviceProofResponse { proof }))
}

/// Mọi thiết bị (kể cả đã thu hồi): máy chính đầu tiên. Cần quyền `system.devices`.
#[utoipa::path(
    get,
    path = "/api/v1/devices",
    tag = "devices",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = Vec<DeviceDto>),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<Vec<DeviceDto>>, ApiError> {
    let current = actor.device_id.clone();
    let (rows, standby_id) = state
        .db(move |db| {
            let rows = list_devices(db, &actor)?;
            Ok((rows, standby::get(db.conn()).map(|s| s.device_id)))
        })
        .await?;
    let online = state.hub.online_device_ids();
    Ok(Json(
        rows.into_iter()
            .map(|d| {
                let is_online = online.contains(&d.id);
                DeviceDto::new(d, &current, is_online, standby_id.as_deref())
            })
            .collect(),
    ))
}

/// Đổi tên thiết bị (1–50 ký tự). Cần quyền `system.devices`.
#[utoipa::path(
    patch,
    path = "/api/v1/devices/{id}",
    tag = "devices",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID thiết bị")),
    request_body = RenameDeviceRequest,
    responses(
        (status = 200, body = DeviceDto),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn rename(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
    ApiJson(req): ApiJson<RenameDeviceRequest>,
) -> Result<Json<DeviceDto>, ApiError> {
    let current = actor.device_id.clone();
    let (d, standby_id) = state
        .db(move |db| {
            let d = rename_device(db, &actor, &id, &req.name)?;
            Ok((d, standby::get(db.conn()).map(|s| s.device_id)))
        })
        .await?;
    let online = state.hub.online_device_ids().contains(&d.id);
    Ok(Json(DeviceDto::new(
        d,
        &current,
        online,
        standby_id.as_deref(),
    )))
}

/// Thu hồi thiết bị: xoá mọi phiên của nó, request kế tiếp của nó nhận 401 `DEVICE_REVOKED`.
/// Không thu hồi được máy chính hay thiết bị đang dùng. Cần quyền `system.devices`.
#[utoipa::path(
    post,
    path = "/api/v1/devices/{id}/revoke",
    tag = "devices",
    security(("api_version" = [], "device" = [], "session" = [])),
    params(("id" = String, Path, description = "ID thiết bị")),
    responses(
        (status = 200, body = DeviceDto),
        (status = 400, description = "VALIDATION_FAILED (field id)", body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
    )
)]
pub async fn revoke(
    State(state): State<AppState>,
    Auth(actor): Auth,
    Path(id): Path<String>,
) -> Result<Json<DeviceDto>, ApiError> {
    let current = actor.device_id.clone();
    let (d, standby_id) = state
        .db(move |db| {
            let d = revoke_device(db, &actor, &id, now_ms())?;
            Ok((d, standby::get(db.conn()).map(|s| s.device_id)))
        })
        .await?;
    // Kết nối WS của thiết bị bị thu hồi đóng ngay khi nhận `device.revoked`; luồng bản sao của
    // nó (nếu là máy dự phòng) đóng 4403.
    state.replica.close_device(&d.id);
    Ok(Json(DeviceDto::new(
        d,
        &current,
        false,
        standby_id.as_deref(),
    )))
}
