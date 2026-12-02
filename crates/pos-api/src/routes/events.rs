//! WebSocket `/api/v1/events`: bắt tay bằng tin `hello`, đẩy sự kiện, heartbeat, kiểm lại phiên.
//!
//! Server **luôn** nhận nâng cấp; lỗi được báo bằng tin nhắn rồi đóng với mã riêng, vì WebSocket
//! của trình duyệt không đọc được mã HTTP khi nâng cấp thất bại (N7):
//! - `4400`: không gửi `hello` trong 5 giây hoặc `hello` hỏng;
//! - `4401`: phiên sai / hết hạn / khác thiết bị (kèm `session.revoked`);
//! - `4403`: thiết bị bị thu hồi (kèm `device.revoked`);
//! - `4404`: token thiết bị không khớp thiết bị nào (ghép lại sang máy khác / DB máy chính đã thay);
//! - `4409`: `api_version` khác (kèm `error` `API_VERSION_MISMATCH`);
//! - `1001`: máy chính tắt (kèm `server.shutdown`);
//! - `1012`: đang khôi phục / dữ liệu vừa được thay (kèm `server.restarted`): nối lại sau, phiên
//!   cũ không còn;
//! - `4410`: máy này không còn là máy chính (kèm `error` `MAIN_SUPERSEDED`): tìm máy chính mới.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use pos_core::auth::devices::record_presence;
use pos_core::auth::session::{authenticate, device_for_token, session_status};
use pos_core::auth::token::sha256_hex;
use pos_core::error::CoreError;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, interval_at, timeout};
use utoipa::IntoParams;

use crate::dto::{EventKindDto, WsErrorDto, WsHelloDto, WsReadyDto};
use crate::error::{API_VERSION_MISMATCH, ErrorBody};
use crate::extract::{ApiQuery, PeerIp, app_version_header};
use crate::hub::{Control, EventHub};
use crate::{API_VERSION, AppState, now_ms};

/// Mã đóng: `hello` quá hạn / hỏng.
pub const CLOSE_BAD_HELLO: u16 = 4400;
/// Mã đóng: phiên sai / hết hạn / bị huỷ.
pub const CLOSE_UNAUTHENTICATED: u16 = 4401;
/// Mã đóng: thiết bị bị thu hồi.
pub const CLOSE_DEVICE_REVOKED: u16 = 4403;
/// Mã đóng: token thiết bị không khớp thiết bị nào (client bỏ token, ghép nối lại).
pub const CLOSE_DEVICE_UNKNOWN: u16 = 4404;
/// Mã đóng: phiên bản API không khớp.
pub const CLOSE_VERSION_MISMATCH: u16 = 4409;
/// Mã đóng: máy chính tắt.
pub const CLOSE_GOING_AWAY: u16 = 1001;
/// Mã đóng: đang khôi phục / dữ liệu máy chính vừa được thay.
pub const CLOSE_SERVICE_RESTART: u16 = 1012;
/// Mã đóng: máy này đã bị máy chính mới thay (V12).
pub const CLOSE_MAIN_SUPERSEDED: u16 = 4410;

/// Một lần gửi kẹt quá lâu (client không đọc) thì bỏ kết nối.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// Sau khi gửi khung Close, chờ client đáp lại tối đa từng này.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EventsQuery {
    /// Phiên bản API của client, hiện là "1" (khác thì đóng 4409).
    pub api_version: Option<String>,
}

/// Kênh sự kiện WebSocket. Nâng cấp luôn được nhận; client gửi `WsHelloDto` trong 5 giây đầu,
/// server trả `WsReadyDto` rồi đẩy `EventDto` (kể cả `heartbeat` mỗi 10 giây; WS Ping mỗi 15
/// giây, 2 Ping không có Pong thì đóng). Lỗi bắt tay: tin `WsErrorDto` / `EventDto`
/// (`session.revoked`, `device.revoked`) rồi đóng với mã 4400 (hello quá hạn / hỏng), 4401
/// (phiên sai / hết hạn), 4403 (thiết bị bị thu hồi), 4404 (token thiết bị không khớp thiết bị
/// nào, không có tin kèm), 4409 (`api_version` khác),
/// 1001 (máy chính tắt, kèm `server.shutdown`), 1012 (đang khôi phục / dữ liệu vừa được thay,
/// kèm `server.restarted`), 4410 (máy này không còn là máy chính, kèm `error`
/// `MAIN_SUPERSEDED`: tìm máy chính mới). Client chậm nhận `resync` (làm mới toàn bộ).
/// Phiên bị huỷ / user bị khoá / thiết bị bị thu hồi trong lúc nối: `session.revoked` + 4401
/// hoặc `device.revoked` + 4403.
#[utoipa::path(
    get,
    path = "/api/v1/events",
    tag = "events",
    params(EventsQuery),
    responses(
        (status = 101, description = "Nâng cấp WebSocket"),
        (status = 400, description = "Không phải request nâng cấp WebSocket", body = ErrorBody),
    )
)]
pub async fn events(
    State(state): State<AppState>,
    PeerIp(ip): PeerIp,
    headers: HeaderMap,
    ApiQuery(q): ApiQuery<EventsQuery>,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let ws = match ws {
        Ok(ws) => ws,
        Err(_) => {
            return crate::error::ApiError::from(CoreError::validation(
                "upgrade",
                "cần kết nối WebSocket",
            ))
            .into_response();
        }
    };
    let header_app_version = app_version_header(&headers);
    ws.on_upgrade(move |socket| async move {
        let conn = Connection {
            socket,
            hub: Arc::clone(&state.hub),
        };
        conn.run(state, q.api_version, ip, header_app_version).await;
    })
}

/// Kết quả bắt tay.
enum Handshake {
    Ok { device_id: String, seq: i64 },
    UnknownDevice,
    DeviceRevoked,
    SessionRevoked,
}

struct Connection {
    socket: WebSocket,
    hub: Arc<EventHub>,
}

/// Gỡ kết nối khỏi hub khi tác vụ kết thúc (kể cả khi panic / bị huỷ).
struct Unregister(Arc<EventHub>, u64);

impl Drop for Unregister {
    fn drop(&mut self) {
        self.0.unregister(self.1);
    }
}

impl Connection {
    async fn send_text(&mut self, json: String) -> bool {
        matches!(
            timeout(SEND_TIMEOUT, self.socket.send(Message::Text(json.into()))).await,
            Ok(Ok(()))
        )
    }

    async fn send_control(&mut self, kind: EventKindDto, ids: Vec<String>) -> bool {
        let json = self.hub.control_json(kind, ids);
        self.send_text(json).await
    }

    /// Gửi khung Close rồi chờ client đáp (để khung không bị mất khi TCP đóng sớm).
    async fn close(mut self, code: u16) {
        let frame = CloseFrame {
            code,
            reason: Utf8Bytes::from_static(""),
        };
        let sent = timeout(SEND_TIMEOUT, self.socket.send(Message::Close(Some(frame)))).await;
        if matches!(sent, Ok(Ok(()))) {
            let _ = timeout(CLOSE_WAIT, async {
                while let Some(Ok(_)) = self.socket.recv().await {}
            })
            .await;
        }
    }

    async fn restart(mut self) {
        if self
            .send_control(EventKindDto::ServerRestarted, Vec::new())
            .await
        {
            self.close(CLOSE_SERVICE_RESTART).await;
        }
    }

    /// `error MAIN_SUPERSEDED` rồi đóng 4410.
    async fn superseded(mut self) {
        let err = WsErrorDto {
            kind: EventKindDto::Error,
            code: crate::error::MAIN_SUPERSEDED.to_string(),
            message: "Máy này không còn là máy chính của cửa hàng.".to_string(),
            details: None,
        };
        if self
            .send_text(serde_json::to_string(&err).unwrap_or_default())
            .await
        {
            self.close(CLOSE_MAIN_SUPERSEDED).await;
        }
    }

    async fn shutdown(mut self) {
        if self
            .send_control(EventKindDto::ServerShutdown, Vec::new())
            .await
        {
            self.close(CLOSE_GOING_AWAY).await;
        }
    }

    /// Thực hiện lệnh của hub (luôn kết thúc kết nối).
    async fn obey(mut self, control: Control, device_id: &str) {
        match control {
            Control::Shutdown => self.shutdown().await,
            Control::Restart => self.restart().await,
            Control::Superseded => self.superseded().await,
            Control::SessionRevoked => {
                if self
                    .send_control(EventKindDto::SessionRevoked, Vec::new())
                    .await
                {
                    self.close(CLOSE_UNAUTHENTICATED).await;
                }
            }
            Control::DeviceRevoked => {
                let ids = vec![device_id.to_string()];
                if self.send_control(EventKindDto::DeviceRevoked, ids).await {
                    self.close(CLOSE_DEVICE_REVOKED).await;
                }
            }
        }
    }

    /// Đọc tin `hello`: `Ok(None)` khi client đóng kết nối, `Err(())` khi tin hỏng.
    async fn read_hello(&mut self) -> Result<Option<WsHelloDto>, ()> {
        loop {
            match self.socket.recv().await {
                Some(Ok(Message::Text(t))) => {
                    return serde_json::from_str::<WsHelloDto>(t.as_str())
                        .map(Some)
                        .map_err(|_| ());
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Binary(_))) => return Err(()),
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Ok(None),
            }
        }
    }

    async fn run(
        mut self,
        state: AppState,
        api_version: Option<String>,
        ip: Option<String>,
        header_app_version: Option<String>,
    ) {
        let hub = Arc::clone(&self.hub);
        let Some(mut reg) = hub.register() else {
            self.shutdown().await;
            return;
        };
        let _unregister = Unregister(Arc::clone(&hub), reg.id);

        if api_version.as_deref().map(str::trim) != Some(API_VERSION) {
            let err = WsErrorDto {
                kind: EventKindDto::Error,
                code: API_VERSION_MISMATCH.to_string(),
                message: "Phiên bản ứng dụng không khớp với máy chính.".to_string(),
                details: Some(json!({
                    "server": API_VERSION,
                    "server_app_version": env!("CARGO_PKG_VERSION"),
                })),
            };
            if self
                .send_text(serde_json::to_string(&err).unwrap_or_default())
                .await
            {
                self.close(CLOSE_VERSION_MISMATCH).await;
            }
            return;
        }

        // Chờ `hello` (hoặc lệnh tắt của hub).
        let hello_timeout = hub.config().hello_timeout;
        let hello = tokio::select! {
            c = reg.control.recv() => {
                self.obey(c.unwrap_or(Control::Shutdown), "").await;
                return;
            }
            h = timeout(hello_timeout, self.read_hello()) => h,
        };
        let hello = match hello {
            Ok(Ok(Some(h))) => h,
            Ok(Ok(None)) => return,
            Ok(Err(())) | Err(_) => {
                self.close(CLOSE_BAD_HELLO).await;
                return;
            }
        };

        let session_hash = sha256_hex(&hello.session_token);
        let app_version = hello.app_version.clone().or(header_app_version);
        let handshake = state
            .db(move |db| {
                let device_id = match device_for_token(db, &hello.device_token) {
                    Ok(id) => id,
                    Err(CoreError::DeviceRevoked) => return Ok(Handshake::DeviceRevoked),
                    Err(CoreError::Unauthenticated) => return Ok(Handshake::UnknownDevice),
                    Err(e) => return Err(e),
                };
                let now = now_ms();
                match authenticate(db, &hello.device_token, &hello.session_token, now) {
                    Ok(_) => {}
                    Err(CoreError::DeviceRevoked) => return Ok(Handshake::DeviceRevoked),
                    Err(CoreError::Unauthenticated) => return Ok(Handshake::SessionRevoked),
                    Err(e) => return Err(e),
                }
                record_presence(db, &device_id, ip.as_deref(), app_version.as_deref(), now)?;
                Ok(Handshake::Ok {
                    device_id,
                    seq: db.last_event_seq(),
                })
            })
            .await;
        let (device_id, seq) = match handshake {
            Ok(Handshake::Ok { device_id, seq }) => (device_id, seq),
            Ok(Handshake::UnknownDevice) => {
                self.close(CLOSE_DEVICE_UNKNOWN).await;
                return;
            }
            Ok(Handshake::SessionRevoked) => {
                self.obey(Control::SessionRevoked, "").await;
                return;
            }
            Ok(Handshake::DeviceRevoked) => {
                // Token đúng của thiết bị đã thu hồi: chỉ báo cho chính nó.
                if self
                    .send_control(EventKindDto::DeviceRevoked, Vec::new())
                    .await
                {
                    self.close(CLOSE_DEVICE_REVOKED).await;
                }
                return;
            }
            // Server đang tắt (503) hoặc lỗi DB.
            Err(e) if e.code() == crate::error::SERVER_MAINTENANCE => {
                // Đang khôi phục: nối lại sau.
                self.restart().await;
                return;
            }
            Err(e) if e.code() == crate::error::MAIN_SUPERSEDED => {
                self.superseded().await;
                return;
            }
            Err(_) => {
                self.shutdown().await;
                return;
            }
        };

        hub.observe_seq(seq);
        if hub.authenticated(reg.id, device_id.clone(), session_hash) {
            tokio::spawn(revalidate_worker(state.clone()));
        }
        let ready = WsReadyDto {
            kind: EventKindDto::Ready,
            device_id: device_id.clone(),
            server_app_version: env!("CARGO_PKG_VERSION").to_string(),
            seq,
        };
        if !self
            .send_text(serde_json::to_string(&ready).unwrap_or_default())
            .await
        {
            return;
        }

        let cfg = hub.config().clone();
        let mut heartbeat = interval_at(Instant::now() + cfg.heartbeat, cfg.heartbeat);
        let mut ping = interval_at(Instant::now() + cfg.ping, cfg.ping);
        let mut awaiting_pong = false;
        let mut missed_pongs = 0u32;
        loop {
            tokio::select! {
                c = reg.control.recv() => {
                    self.obey(c.unwrap_or(Control::Shutdown), &device_id).await;
                    return;
                }
                m = reg.events.recv() => match m {
                    Ok(wire) => {
                        if wire.except == Some(reg.id) {
                            continue;
                        }
                        if let Some(revoked) = &wire.revoked {
                            // `device.revoked` chỉ cho đúng thiết bị bị thu hồi.
                            if revoked.iter().any(|d| d == &device_id) {
                                if self.send_text(wire.json.clone()).await {
                                    self.close(CLOSE_DEVICE_REVOKED).await;
                                }
                                return;
                            }
                            continue;
                        }
                        if !self.send_text(wire.json.clone()).await {
                            return;
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        if !self.send_control(EventKindDto::Resync, Vec::new()).await {
                            return;
                        }
                    }
                    Err(RecvError::Closed) => {
                        self.shutdown().await;
                        return;
                    }
                },
                _ = heartbeat.tick() => {
                    if !self.send_control(EventKindDto::Heartbeat, Vec::new()).await {
                        return;
                    }
                }
                _ = ping.tick() => {
                    if awaiting_pong {
                        missed_pongs += 1;
                        if missed_pongs >= 2 {
                            // Client không còn trả lời: bỏ kết nối (khỏi danh sách online).
                            return;
                        }
                    }
                    awaiting_pong = true;
                    let sent = timeout(SEND_TIMEOUT, self.socket.send(Message::Ping(Default::default()))).await;
                    if !matches!(sent, Ok(Ok(()))) {
                        return;
                    }
                }
                msg = self.socket.recv() => match msg {
                    Some(Ok(Message::Pong(_))) => {
                        awaiting_pong = false;
                        missed_pongs = 0;
                    }
                    // Client chỉ gửi `hello`; tin khác bị bỏ qua.
                    Some(Ok(Message::Text(_) | Message::Binary(_) | Message::Ping(_))) => {}
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                },
            }
        }
    }
}

/// Kiểm lại phiên / thiết bị của mọi kết nối đã xác thực: khi được đánh thức (gộp trong
/// `revalidate_debounce`) và định kỳ mỗi `revalidate_every`. Thoát khi hub tắt hoặc không còn
/// kết nối đã xác thực (kết nối kế tiếp dựng lại).
pub(crate) async fn revalidate_worker(state: AppState) {
    let hub = Arc::clone(&state.hub);
    let cfg = hub.config().clone();
    loop {
        tokio::select! {
            _ = hub.woken() => tokio::time::sleep(cfg.revalidate_debounce).await,
            _ = tokio::time::sleep(cfg.revalidate_every) => {}
        }
        if hub.worker_should_exit() {
            return;
        }
        let snapshot = hub.snapshot();
        let now = now_ms();
        let checked = state
            .db(move |db| {
                Ok(snapshot
                    .into_iter()
                    .map(|(id, device_id, hash)| (id, session_status(db, &device_id, &hash, now)))
                    .collect::<Vec<_>>())
            })
            .await;
        let Ok(checked) = checked else {
            // Server đang tắt: hub.shutdown() lo đóng kết nối.
            continue;
        };
        for (id, status) in checked {
            match status {
                Err(CoreError::DeviceRevoked) => hub.send_control(id, Control::DeviceRevoked),
                Err(CoreError::Unauthenticated) => hub.send_control(id, Control::SessionRevoked),
                _ => {}
            }
        }
    }
}
