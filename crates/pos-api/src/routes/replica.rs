//! Máy dự phòng (spec 11.2, V7–V10): chỉ định / bỏ chỉ định, trạng thái độ trễ, luồng bản sao
//! WebSocket. REST cần `system.backup`.

use axum::Json;
use axum::extract::State;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use pos_core::auth::Permission;
use pos_core::error::CoreError;
use pos_core::replica::{head_seq, peers, standby};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::AppState;
use crate::dto::{DesignateStandbyRequest, ReplicaStatusDto, StandbyStatusDto};
use crate::error::{ApiError, ErrorBody};
use crate::extract::{ApiJson, ApiQuery, Auth};
use crate::replica::{PeerView, server, standby_state};

/// Những gì đọc từ CSDL cho trạng thái.
struct Loaded {
    setting: standby::StandbySetting,
    name: String,
    peer: Option<peers::Peer>,
    head: i64,
    first_unacked_at: Option<String>,
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Trạng thái máy dự phòng hiện tại.
pub(crate) async fn load_status(state: &AppState) -> Result<ReplicaStatusDto, ApiError> {
    let loaded = state
        .read(|conn| {
            let Some(setting) = standby::get(conn) else {
                return Ok(None);
            };
            let name = peers::device_name(conn, &setting.device_id)?;
            let peer = peers::get(conn, &setting.device_id)?;
            let head = head_seq(conn)?;
            let first_unacked_at = match &peer {
                Some(p) => peers::first_unacked_at(conn, p.acked_seq)?,
                None => None,
            };
            Ok(Some(Loaded {
                name: name.unwrap_or_default(),
                setting,
                peer,
                head,
                first_unacked_at,
            }))
        })
        .await?;
    let Some(l) = loaded else {
        return Ok(ReplicaStatusDto {
            standby: None,
            conflict: state.replica.conflict(),
        });
    };
    let id = l.setting.device_id.clone();
    let now = Utc::now();
    let peer = l.peer.clone().unwrap_or_default();
    let view = PeerView {
        connected: state.replica.is_connected(&id),
        snapshotting: state.replica.is_snapshotting(&id),
        ever_connected: l.peer.as_ref().is_some_and(|p| p.connected_at.is_some()),
        disconnected_at: peer.disconnected_at.as_deref().and_then(parse_ts),
    };
    let first = l.first_unacked_at.as_deref().and_then(parse_ts);
    let st = standby_state(
        now,
        &view,
        l.head,
        first,
        &state.replica.config().thresholds,
    );
    let lag_seconds = view
        .ever_connected
        .then(|| first.map(|at| (now - at).num_seconds().max(0)))
        .flatten();
    Ok(ReplicaStatusDto {
        standby: Some(StandbyStatusDto {
            device_id: id,
            name: l.name,
            since: l.setting.since,
            connected: view.connected,
            state: st.into(),
            acked_seq: peer.acked_seq,
            head_seq: l.head,
            lag_rows: (l.head - peer.acked_seq).max(0),
            lag_seconds,
            last_ack_at: peer.acked_at,
            connected_at: peer.connected_at,
            disconnected_at: peer.disconnected_at,
            snapshot_at: peer.snapshot_at,
        }),
        conflict: state.replica.conflict(),
    })
}

/// Trạng thái máy dự phòng: đang nối / chụp / chậm / mất kết nối, độ trễ (dòng, giây); kèm
/// `conflict` khi máy này dò thấy máy chính khác của cùng cửa hàng. Cần quyền `system.backup`.
#[utoipa::path(
    get,
    path = "/api/v1/replica/status",
    tag = "replica",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 200, body = ReplicaStatusDto),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn status(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<Json<ReplicaStatusDto>, ApiError> {
    actor.require(Permission::SystemBackup)?;
    Ok(Json(load_status(&state).await?))
}

/// Chỉ định máy dự phòng (một máy): quầy phụ desktop đã ghép nối, chưa thu hồi; khác thì 400
/// field `device_id`. Đổi sang máy khác thì luồng của máy cũ đóng (4403). Mọi client nhận
/// `settings.changed` id `standby`. Cần quyền `system.backup`.
#[utoipa::path(
    put,
    path = "/api/v1/replica/standby",
    tag = "replica",
    security(("api_version" = [], "device" = [], "session" = [])),
    request_body = DesignateStandbyRequest,
    responses(
        (status = 200, body = ReplicaStatusDto),
        (status = 400, description = "VALIDATION_FAILED (field device_id)", body = ErrorBody),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn designate(
    State(state): State<AppState>,
    Auth(actor): Auth,
    ApiJson(req): ApiJson<DesignateStandbyRequest>,
) -> Result<Json<ReplicaStatusDto>, ApiError> {
    let chosen = state
        .db(move |db| standby::designate(db, &actor, &req.device_id))
        .await?;
    state.replica.close_except(Some(&chosen.device_id));
    Ok(Json(load_status(&state).await?))
}

/// Bỏ chỉ định máy dự phòng; luồng đang mở đóng (4403). Cần quyền `system.backup`.
#[utoipa::path(
    delete,
    path = "/api/v1/replica/standby",
    tag = "replica",
    security(("api_version" = [], "device" = [], "session" = [])),
    responses(
        (status = 204, description = "Đã bỏ chỉ định (hoặc chưa có máy dự phòng)"),
        (status = 401, body = ErrorBody),
        (status = 403, body = ErrorBody),
    )
)]
pub async fn undesignate(
    State(state): State<AppState>,
    Auth(actor): Auth,
) -> Result<StatusCode, ApiError> {
    state.db(move |db| standby::clear(db, &actor)).await?;
    state.replica.close_except(None);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReplicaStreamQuery {
    /// Phiên bản API của client, hiện là "1" (khác thì đóng 4409).
    pub api_version: Option<String>,
}

/// Luồng bản sao tới máy dự phòng (WebSocket, chỉ máy dự phòng được chỉ định). Client gửi
/// `hello {device_token, app_version, schema_version, position}` trong 5 giây đầu; server trả
/// `ready`, rồi ảnh chụp toàn bộ (`snapshot_begin` + khung nhị phân 1 MiB + `snapshot_end`) hoặc
/// các lô `batch` (lô kế chỉ gửi sau `ack {seq}` của lô trước), `idle` mỗi 10 giây; ảnh hàng theo
/// `images_req {ids}` (`image` + một khung nhị phân / `image_missing`). Mã đóng: 4400 (hello hỏng
/// / quá hạn), 4403 (`error NOT_STANDBY`: không phải máy dự phòng được chỉ định hoặc đã thu hồi),
/// 4404 (token thiết bị lạ), 4409 (`api_version` khác), 1012 (máy chính đang khôi phục: nối lại
/// sau), 1001 (máy chính tắt); khác phiên bản CSDL: `error SCHEMA_MISMATCH {server, client}` rồi
/// đóng 1000.
#[utoipa::path(
    get,
    path = "/api/v1/replica/stream",
    tag = "replica",
    params(ReplicaStreamQuery),
    responses(
        (status = 101, description = "Nâng cấp WebSocket"),
        (status = 400, description = "Không phải request nâng cấp WebSocket", body = ErrorBody),
    )
)]
pub async fn stream(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<ReplicaStreamQuery>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let ws = match ws {
        Ok(ws) => ws,
        Err(_) => {
            return ApiError::from(CoreError::validation("upgrade", "cần kết nối WebSocket"))
                .into_response();
        }
    };
    ws.max_message_size(4 * 1024 * 1024)
        .on_upgrade(move |socket| async move {
            server::run_session(socket, state, q.api_version).await;
        })
}
