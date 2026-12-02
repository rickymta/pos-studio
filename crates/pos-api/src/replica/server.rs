//! Phía máy chính: theo dõi luồng bản sao ([`ReplicaHub`]) và phục vụ một phiên luồng.
//!
//! Mỗi phiên đọc lô / ảnh chụp trên **kết nối chỉ đọc riêng** mở cho từng lần đọc (không dùng
//! `AppState::reader`, không giữ khoá ghi), nên quầy vẫn bán được trong lúc truyền ảnh chụp. Kết
//! nối chỉ mở trong lúc giữ khoá đọc [`ReplicaHub::files_read`]; khôi phục giữ khoá ghi
//! ([`ReplicaHub::hold_files`]) trong lúc thay `pos.db` (Windows không đổi tên được file đang
//! mở). Chờ thay đổi bằng broadcast của hub sự kiện + nhịp `poll_every`. Vị trí đã xác nhận ghi
//! vào bảng cục bộ `replica_peers` (khoá ghi ngắn).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use pos_core::auth::session::device_for_token;
use pos_core::catalog::images::{ImageSize, image_path};
use pos_core::db::supported_schema_version;
use pos_core::error::CoreError;
use pos_core::replica::{
    self, Batch, ClientPos, Plan, SnapshotInfo, is_safe_image_id, peers, standby,
};
use serde_json::json;
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard, mpsc};
use tokio::time::{Instant, interval_at, timeout};

use super::{
    CLOSE_BAD_HELLO, CLOSE_DEVICE_UNKNOWN, CLOSE_GOING_AWAY, CLOSE_MAIN_SUPERSEDED, CLOSE_NORMAL,
    CLOSE_NOT_STANDBY, CLOSE_SERVICE_RESTART, CLOSE_VERSION_MISMATCH, ClientMsg, ImageSizeWire,
    MAX_IMAGES_PER_REQ, NOT_STANDBY, SCHEMA_MISMATCH, SNAPSHOT_CHUNK, ServerMsg, Thresholds,
};
use crate::error::API_VERSION_MISMATCH;
use crate::{API_VERSION, AppState, blocking};

/// Thư mục tạm (trong thư mục dữ liệu) chứa ảnh chụp đang gửi.
pub const REPLICA_TMP: &str = "replica-tmp";

/// Một lần gửi kẹt quá lâu (client không đọc) thì bỏ phiên.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// Sau khi gửi khung Close, chờ client đáp lại tối đa từng này.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// Thông số luồng bản sao (test rút ngắn).
#[derive(Debug, Clone)]
pub struct ReplicaConfig {
    /// Chu kỳ tin `idle` khi không có gì gửi.
    pub idle_every: Duration,
    /// Chu kỳ kiểm `change_log` (ngoài broadcast của hub sự kiện).
    pub poll_every: Duration,
    /// Ngưỡng trạng thái chậm / mất kết nối (V10).
    pub thresholds: Thresholds,
    /// Chờ giữa hai khung ảnh chụp (chỉ test, để đo quầy trong lúc truyền).
    #[doc(hidden)]
    pub send_delay: Option<Duration>,
}

impl Default for ReplicaConfig {
    fn default() -> Self {
        ReplicaConfig {
            idle_every: Duration::from_secs(10),
            poll_every: Duration::from_secs(1),
            thresholds: Thresholds::default(),
            send_delay: None,
        }
    }
}

/// Lệnh gửi riêng cho một phiên luồng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamControl {
    /// Dữ liệu máy chính vừa được thay (khôi phục): đóng 1012, client nối lại.
    Restart,
    /// Thiết bị không còn là máy dự phòng: `error NOT_STANDBY`, đóng 4403.
    NotStandby,
    /// Máy này đã bị máy chính mới thay: `error MAIN_SUPERSEDED`, đóng 4410.
    Superseded,
}

struct Session {
    device_id: String,
    snapshotting: bool,
    control: mpsc::UnboundedSender<StreamControl>,
}

/// Các phiên luồng bản sao đang mở trên máy chính.
pub struct ReplicaHub {
    config: ReplicaConfig,
    files: RwLock<()>,
    sessions: Mutex<HashMap<u64, Session>>,
    next_id: AtomicU64,
    snapshots_sent: AtomicU64,
    /// Máy chính khác cùng cửa hàng mà lần dò gần nhất thấy (V12, banner trên máy chính).
    conflict: Mutex<Option<crate::dto::ConflictDto>>,
}

impl Default for ReplicaHub {
    fn default() -> Self {
        ReplicaHub::new(ReplicaConfig::default())
    }
}

impl ReplicaHub {
    pub fn new(config: ReplicaConfig) -> ReplicaHub {
        ReplicaHub {
            config,
            files: RwLock::new(()),
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            snapshots_sent: AtomicU64::new(0),
            conflict: Mutex::new(None),
        }
    }

    pub fn config(&self) -> &ReplicaConfig {
        &self.config
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn register(&self, device_id: &str) -> (u64, mpsc::UnboundedReceiver<StreamControl>) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::unbounded_channel();
        self.lock().insert(
            id,
            Session {
                device_id: device_id.to_string(),
                snapshotting: false,
                control: tx,
            },
        );
        (id, rx)
    }

    fn unregister(&self, id: u64) {
        self.lock().remove(&id);
    }

    fn set_snapshotting(&self, id: u64, on: bool) {
        if let Some(s) = self.lock().get_mut(&id) {
            s.snapshotting = on;
        }
    }

    /// Thiết bị đang có luồng mở.
    pub fn is_connected(&self, device_id: &str) -> bool {
        self.lock().values().any(|s| s.device_id == device_id)
    }

    /// Luồng của thiết bị đang gửi ảnh chụp.
    pub fn is_snapshotting(&self, device_id: &str) -> bool {
        self.lock()
            .values()
            .any(|s| s.device_id == device_id && s.snapshotting)
    }

    /// Số phiên đang mở.
    pub fn session_count(&self) -> usize {
        self.lock().len()
    }

    /// Số ảnh chụp đã gửi xong kể từ khi server chạy (test).
    pub fn snapshots_sent(&self) -> u64 {
        self.snapshots_sent.load(Ordering::SeqCst)
    }

    /// Đóng mọi luồng với 1012 (khôi phục: dữ liệu vừa được thay, client nối lại và chụp lại).
    pub fn restart_all(&self) {
        for s in self.lock().values() {
            let _ = s.control.send(StreamControl::Restart);
        }
    }

    /// Ghi kết quả lần dò máy chính khác gần nhất; cùng loại + địa chỉ thì giữ `detected_at` cũ.
    pub fn set_conflict(&self, conflict: Option<crate::dto::ConflictDto>) {
        let mut cur = self.conflict.lock().unwrap_or_else(|e| e.into_inner());
        *cur = match (cur.take(), conflict) {
            (Some(old), Some(new)) if old.kind == new.kind && old.url == new.url => {
                Some(crate::dto::ConflictDto {
                    detected_at: old.detected_at,
                    ..new
                })
            }
            (_, new) => new,
        };
    }

    /// Xung đột máy chính hiện tại (`GET /replica/status`).
    pub fn conflict(&self) -> Option<crate::dto::ConflictDto> {
        self.conflict
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Đóng mọi luồng với `error MAIN_SUPERSEDED` + 4410 (máy này vừa bị máy chính mới thay).
    pub fn supersede_all(&self) {
        for s in self.lock().values() {
            let _ = s.control.send(StreamControl::Superseded);
        }
    }

    /// Đóng (4403 `NOT_STANDBY`) mọi luồng của thiết bị khác `keep` (đổi / bỏ máy dự phòng).
    pub fn close_except(&self, keep: Option<&str>) {
        for s in self.lock().values() {
            if keep != Some(s.device_id.as_str()) {
                let _ = s.control.send(StreamControl::NotStandby);
            }
        }
    }

    /// Đóng (4403 `NOT_STANDBY`) luồng của một thiết bị (thiết bị bị thu hồi).
    pub fn close_device(&self, device_id: &str) {
        for s in self.lock().values() {
            if s.device_id == device_id {
                let _ = s.control.send(StreamControl::NotStandby);
            }
        }
    }

    /// Chặn mọi lần mở kết nối đọc mới tới `pos.db` và chờ các lần đang mở xong (khôi phục giữ
    /// trong lúc thay file, tắt server giữ trước khi đóng CSDL).
    pub async fn hold_files(&self) -> RwLockWriteGuard<'_, ()> {
        self.files.write().await
    }

    async fn files_read(&self) -> RwLockReadGuard<'_, ()> {
        self.files.read().await
    }
}

/// File ảnh chụp tạm: xoá khi phiên xong (kể cả khi lỗi / bị huỷ).
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

enum Planned {
    Snapshot {
        info: SnapshotInfo,
        file: TempFile,
    },
    Batch(Batch),
    UpToDate,
    /// Server đang tắt / bảo trì: đóng với mã.
    Stop(u16),
}

/// Kết quả bắt tay.
enum Handshake {
    Ok { device_id: String, ready: ServerMsg },
    UnknownDevice,
    NotStandby,
}

/// Gỡ phiên khỏi hub khi tác vụ kết thúc.
struct Unregister(Arc<ReplicaHub>, u64);

impl Drop for Unregister {
    fn drop(&mut self) {
        self.0.unregister(self.1);
    }
}

struct Stream {
    socket: WebSocket,
    state: AppState,
}

/// Phục vụ một kết nối `GET /api/v1/replica/stream` đã nâng cấp.
pub(crate) async fn run_session(socket: WebSocket, state: AppState, api_version: Option<String>) {
    let s = Stream { socket, state };
    s.run(api_version).await;
}

impl Stream {
    async fn send_text(&mut self, json: String) -> bool {
        matches!(
            timeout(SEND_TIMEOUT, self.socket.send(Message::Text(json.into()))).await,
            Ok(Ok(()))
        )
    }

    async fn send_msg(&mut self, msg: &ServerMsg) -> bool {
        self.send_text(msg.to_json()).await
    }

    async fn send_binary(&mut self, bytes: Vec<u8>) -> bool {
        matches!(
            timeout(
                SEND_TIMEOUT,
                self.socket.send(Message::Binary(bytes.into()))
            )
            .await,
            Ok(Ok(()))
        )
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

    async fn error_close(mut self, code: &str, message: &str, close: u16) {
        if self.send_msg(&ServerMsg::error(code, message, None)).await {
            self.close(close).await;
        }
    }

    /// Đọc tin `hello`: `Ok(None)` khi client đóng, `Err(())` khi tin hỏng.
    async fn read_hello(&mut self) -> Result<Option<ClientMsg>, ()> {
        loop {
            match self.socket.recv().await {
                Some(Ok(Message::Text(t))) => {
                    return match serde_json::from_str::<ClientMsg>(t.as_str()) {
                        Ok(m @ ClientMsg::Hello { .. }) => Ok(Some(m)),
                        _ => Err(()),
                    };
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Binary(_))) => return Err(()),
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Ok(None),
            }
        }
    }

    async fn run(mut self, api_version: Option<String>) {
        if api_version.as_deref().map(str::trim) != Some(API_VERSION) {
            let err = ServerMsg::error(
                API_VERSION_MISMATCH,
                "Phiên bản ứng dụng không khớp với máy chính.",
                Some(json!({
                    "server": API_VERSION,
                    "server_app_version": env!("CARGO_PKG_VERSION"),
                })),
            );
            if self.send_msg(&err).await {
                self.close(CLOSE_VERSION_MISMATCH).await;
            }
            return;
        }
        let hello_timeout = self.state.hub.config().hello_timeout;
        let hello = match timeout(hello_timeout, self.read_hello()).await {
            Ok(Ok(Some(h))) => h,
            Ok(Ok(None)) => return,
            Ok(Err(())) | Err(_) => {
                self.close(CLOSE_BAD_HELLO).await;
                return;
            }
        };
        let ClientMsg::Hello {
            device_token,
            app_version: _,
            schema_version,
            position,
        } = hello
        else {
            self.close(CLOSE_BAD_HELLO).await;
            return;
        };
        let supported = supported_schema_version();
        if let Some(client) = schema_version
            && client != supported
        {
            let err = ServerMsg::error(
                SCHEMA_MISMATCH,
                "Máy chính và máy dự phòng khác phiên bản dữ liệu: cập nhật máy chính trước rồi \
                 máy dự phòng.",
                Some(json!({"server": supported, "client": client})),
            );
            if self.send_msg(&err).await {
                self.close(CLOSE_NORMAL).await;
            }
            return;
        }
        let Some(db_path) = self.state.db_path.clone() else {
            self.error_close(
                "REPLICA_UNAVAILABLE",
                "Máy chính không chạy trên file CSDL.",
                1011,
            )
            .await;
            return;
        };

        let handshake = self
            .state
            .db(move |db| {
                let device_id = match device_for_token(db, &device_token) {
                    Ok(id) => id,
                    Err(CoreError::DeviceRevoked) => return Ok(Handshake::NotStandby),
                    Err(CoreError::Unauthenticated) => return Ok(Handshake::UnknownDevice),
                    Err(e) => return Err(e),
                };
                if !standby::is_standby(db.conn(), &device_id)? {
                    return Ok(Handshake::NotStandby);
                }
                let conn = db.conn();
                let ready = ServerMsg::Ready {
                    store_id: db.store_id().unwrap_or_default(),
                    generation: pos_core::db::generation(conn)?,
                    schema_version: db.schema_version(),
                    head_seq: replica::head_seq(conn)?,
                    main_epoch: pos_core::store::main_epoch(conn).epoch,
                };
                peers::connected(conn, &device_id)?;
                Ok(Handshake::Ok { device_id, ready })
            })
            .await;
        let (device_id, ready) = match handshake {
            Ok(Handshake::Ok { device_id, ready }) => (device_id, ready),
            Ok(Handshake::UnknownDevice) => {
                self.close(CLOSE_DEVICE_UNKNOWN).await;
                return;
            }
            Ok(Handshake::NotStandby) => {
                self.error_close(
                    NOT_STANDBY,
                    "Thiết bị này không phải máy dự phòng được chỉ định.",
                    CLOSE_NOT_STANDBY,
                )
                .await;
                return;
            }
            Err(e) if e.code() == crate::error::SERVER_MAINTENANCE => {
                self.close(CLOSE_SERVICE_RESTART).await;
                return;
            }
            Err(e) if e.code() == crate::error::MAIN_SUPERSEDED => {
                self.error_close(
                    crate::error::MAIN_SUPERSEDED,
                    "Máy này không còn là máy chính của cửa hàng.",
                    CLOSE_MAIN_SUPERSEDED,
                )
                .await;
                return;
            }
            Err(_) => {
                self.close(CLOSE_GOING_AWAY).await;
                return;
            }
        };

        let hub = Arc::clone(&self.state.replica);
        let (id, control) = hub.register(&device_id);
        let unregister = Unregister(Arc::clone(&hub), id);
        // Bỏ chỉ định / thu hồi commit giữa lần kiểm ở trên và lúc đăng ký thì lệnh đóng của nó
        // không tới phiên này: kiểm lại sau khi đã đăng ký.
        let dev = device_id.clone();
        let still = self
            .state
            .db(move |db| standby::is_standby(db.conn(), &dev))
            .await;
        let end = match still {
            Ok(true) => {
                self.stream(id, control, &db_path, &device_id, ready, position)
                    .await
            }
            Ok(false) => End::not_standby(),
            Err(_) => End::Close(CLOSE_SERVICE_RESTART),
        };
        drop(unregister);
        let state = self.state.clone();
        let dev = device_id.clone();
        let _ = state
            .db(move |db| peers::disconnected(db.conn(), &dev))
            .await;
        match end {
            End::Close(code) => self.close(code).await,
            End::Error(code, message, close) => self.error_close(code, &message, close).await,
            End::Gone => {}
        }
    }

    /// Vòng chính của một phiên đã bắt tay. Trả cách kết thúc.
    async fn stream(
        &mut self,
        id: u64,
        mut control: mpsc::UnboundedReceiver<StreamControl>,
        db_path: &Path,
        device_id: &str,
        ready: ServerMsg,
        position: Option<ClientPos>,
    ) -> End {
        let hub = Arc::clone(&self.state.replica);
        let events_hub = Arc::clone(&self.state.hub);
        let cfg = hub.config().clone();
        let mut head = match &ready {
            ServerMsg::Ready { head_seq, .. } => *head_seq,
            _ => 0,
        };
        if !self.send_msg(&ready).await {
            return End::Gone;
        }
        let mut events = events_hub.subscribe();
        let mut pos = position;
        // `seq` chờ xác nhận và vị trí của bản sao sau khi xác nhận.
        let mut awaiting: Option<(i64, ClientPos)> = None;
        let mut dirty = true;
        let mut idle = interval_at(Instant::now() + cfg.idle_every, cfg.idle_every);
        let mut poll = interval_at(Instant::now() + cfg.poll_every, cfg.poll_every);
        loop {
            if let Some(end) = self.check_control(&mut control) {
                return end;
            }
            if awaiting.is_none() && dirty {
                dirty = false;
                if let Some(end) = End::gate(&self.state) {
                    return end;
                }
                let planned = match plan_next(&self.state, db_path, pos.clone()).await {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("[pos-api] luồng bản sao: không đọc được lô: {e}");
                        return End::Close(1011);
                    }
                };
                match planned {
                    Planned::Stop(CLOSE_MAIN_SUPERSEDED) => return End::superseded(),
                    Planned::Stop(code) => return End::Close(code),
                    Planned::UpToDate => {}
                    Planned::Batch(b) => {
                        let next = ClientPos {
                            generation: b.generation.clone(),
                            schema_version: b.schema_version,
                            last_seq: b.last_seq,
                        };
                        head = head.max(b.last_seq);
                        awaiting = Some((b.last_seq, next));
                        if !self.send_msg(&ServerMsg::Batch(b)).await {
                            return End::Gone;
                        }
                    }
                    Planned::Snapshot { info, file } => {
                        hub.set_snapshotting(id, true);
                        let sent = self.send_snapshot(&info, &file.0, &mut control).await;
                        hub.set_snapshotting(id, false);
                        drop(file);
                        match sent {
                            Ok(()) => {}
                            Err(end) => return end,
                        }
                        hub.snapshots_sent.fetch_add(1, Ordering::SeqCst);
                        let dev = device_id.to_string();
                        let _ = self
                            .state
                            .db(move |db| peers::snapshotted(db.conn(), &dev))
                            .await;
                        head = head.max(info.seq);
                        awaiting = Some((
                            info.seq,
                            ClientPos {
                                generation: info.generation.clone(),
                                schema_version: info.schema_version,
                                last_seq: info.seq,
                            },
                        ));
                    }
                }
            }
            tokio::select! {
                c = control.recv() => {
                    return match c {
                        Some(StreamControl::NotStandby) => End::not_standby(),
                        Some(StreamControl::Superseded) => End::superseded(),
                        _ => End::Close(CLOSE_SERVICE_RESTART),
                    };
                }
                _ = events_hub.closed() => return End::Close(CLOSE_GOING_AWAY),
                m = events.recv() => match m {
                    Ok(_) | Err(RecvError::Lagged(_)) => dirty = true,
                    Err(RecvError::Closed) => return End::Close(CLOSE_GOING_AWAY),
                },
                _ = poll.tick() => dirty = true,
                _ = idle.tick() => {
                    if awaiting.is_none() && !self.send_msg(&ServerMsg::Idle { head_seq: head }).await {
                        return End::Gone;
                    }
                }
                msg = self.socket.recv() => match msg {
                    Some(Ok(Message::Text(t))) => match serde_json::from_str::<ClientMsg>(t.as_str()) {
                        Ok(ClientMsg::Ack { seq }) => {
                            let Some((want, next)) = awaiting.take() else {
                                return End::Close(CLOSE_BAD_HELLO);
                            };
                            if seq != want {
                                return End::Close(CLOSE_BAD_HELLO);
                            }
                            pos = Some(next);
                            dirty = true;
                            let dev = device_id.to_string();
                            let _ = self
                                .state
                                .db(move |db| peers::acked(db.conn(), &dev, seq))
                                .await;
                        }
                        Ok(ClientMsg::ImagesReq { ids }) => {
                            if ids.len() > MAX_IMAGES_PER_REQ {
                                return End::Close(CLOSE_BAD_HELLO);
                            }
                            if !self.send_images(&ids).await {
                                return End::Gone;
                            }
                        }
                        Ok(ClientMsg::Hello { .. }) => {}
                        Err(_) => return End::Close(CLOSE_BAD_HELLO),
                    },
                    Some(Ok(Message::Binary(_))) => return End::Close(CLOSE_BAD_HELLO),
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return End::Gone,
                },
            }
        }
    }

    fn check_control(&self, control: &mut mpsc::UnboundedReceiver<StreamControl>) -> Option<End> {
        match control.try_recv() {
            Ok(StreamControl::NotStandby) => Some(End::not_standby()),
            Ok(StreamControl::Restart) => Some(End::Close(CLOSE_SERVICE_RESTART)),
            Ok(StreamControl::Superseded) => Some(End::superseded()),
            Err(_) => None,
        }
    }

    /// `snapshot_begin` + khung nhị phân 1 MiB + `snapshot_end`; lệnh của hub giữa hai khung
    /// cắt ngang.
    async fn send_snapshot(
        &mut self,
        info: &SnapshotInfo,
        path: &Path,
        control: &mut mpsc::UnboundedReceiver<StreamControl>,
    ) -> Result<(), End> {
        let begin = ServerMsg::SnapshotBegin {
            generation: info.generation.clone(),
            seq: info.seq,
            schema_version: info.schema_version,
            size: info.size,
            sha256: info.sha256.clone(),
        };
        if !self.send_msg(&begin).await {
            return Err(End::Gone);
        }
        let mut file = tokio::fs::File::open(path).await.map_err(|e| {
            eprintln!("[pos-api] luồng bản sao: không mở được ảnh chụp: {e}");
            End::Close(1011)
        })?;
        let delay = self.state.replica.config().send_delay;
        let mut sent = 0u64;
        loop {
            let mut buf = vec![0u8; SNAPSHOT_CHUNK];
            let mut n = 0;
            while n < buf.len() {
                let r = file.read(&mut buf[n..]).await.map_err(|e| {
                    eprintln!("[pos-api] luồng bản sao: lỗi đọc ảnh chụp: {e}");
                    End::Close(1011)
                })?;
                if r == 0 {
                    break;
                }
                n += r;
            }
            if n == 0 {
                break;
            }
            buf.truncate(n);
            if !self.send_binary(buf).await {
                return Err(End::Gone);
            }
            sent += n as u64;
            if let Some(end) = self.check_control(control) {
                return Err(end);
            }
            if let Some(d) = delay {
                tokio::time::sleep(d).await;
            }
        }
        if sent != info.size {
            return Err(End::Close(1011));
        }
        if !self.send_msg(&ServerMsg::SnapshotEnd).await {
            return Err(End::Gone);
        }
        Ok(())
    }

    /// Gửi ảnh `<id>.jpg` / `<id>_thumb.jpg` (tin `image` + một khung nhị phân); thiếu file hoặc
    /// id không an toàn → `image_missing`.
    async fn send_images(&mut self, ids: &[String]) -> bool {
        let dir = self.state.data_dir.join("images");
        for id in ids {
            let mut missing = !is_safe_image_id(id);
            if !missing {
                for (size, wire) in [
                    (ImageSize::Full, ImageSizeWire::Full),
                    (ImageSize::Thumb, ImageSizeWire::Thumb),
                ] {
                    match tokio::fs::read(image_path(&dir, id, size)).await {
                        Ok(bytes) => {
                            let head = ServerMsg::Image {
                                id: id.clone(),
                                size: wire,
                                len: bytes.len() as u64,
                            };
                            if !self.send_msg(&head).await || !self.send_binary(bytes).await {
                                return false;
                            }
                        }
                        Err(_) => missing = true,
                    }
                }
            }
            if missing
                && !self
                    .send_msg(&ServerMsg::ImageMissing { id: id.clone() })
                    .await
            {
                return false;
            }
        }
        true
    }
}

/// Cách một phiên kết thúc.
enum End {
    /// Đóng với mã.
    Close(u16),
    /// Gửi `error` rồi đóng với mã.
    Error(&'static str, String, u16),
    /// Client đã đi (không gửi gì nữa).
    Gone,
}

impl End {
    fn not_standby() -> End {
        End::Error(
            NOT_STANDBY,
            "Thiết bị này không còn là máy dự phòng.".into(),
            CLOSE_NOT_STANDBY,
        )
    }

    fn superseded() -> End {
        End::Error(
            crate::error::MAIN_SUPERSEDED,
            "Máy này không còn là máy chính của cửa hàng.".into(),
            CLOSE_MAIN_SUPERSEDED,
        )
    }

    /// Cổng đóng: bị thay → 4410, bảo trì → 1012.
    fn gate(state: &AppState) -> Option<End> {
        match state.gate.state() {
            crate::GateState::Open => None,
            crate::GateState::Superseded => Some(End::superseded()),
            crate::GateState::Maintenance => Some(End::Close(CLOSE_SERVICE_RESTART)),
        }
    }
}

/// Kế hoạch cho vị trí `pos` trên một kết nối chỉ đọc mới (giữ khoá đọc file); cần chụp thì ghi
/// ảnh chụp vào `<data_dir>/replica-tmp/`.
async fn plan_next(
    state: &AppState,
    db_path: &Path,
    pos: Option<ClientPos>,
) -> Result<Planned, crate::error::ApiError> {
    let _files = state.replica.files_read().await;
    // Khôi phục / tắt server có thể vừa thay / đóng file trong lúc chờ khoá.
    if state.closing.load(std::sync::atomic::Ordering::SeqCst) || state.hub.is_closed() {
        return Ok(Planned::Stop(CLOSE_GOING_AWAY));
    }
    match state.gate.state() {
        crate::GateState::Open => {}
        crate::GateState::Superseded => return Ok(Planned::Stop(CLOSE_MAIN_SUPERSEDED)),
        crate::GateState::Maintenance => return Ok(Planned::Stop(CLOSE_SERVICE_RESTART)),
    }
    let path = db_path.to_path_buf();
    let tmp_dir = state.data_dir.join(REPLICA_TMP);
    let planned = blocking(move || -> Result<Planned, CoreError> {
        let conn = replica::open_source(&path)?;
        match replica::plan(&conn, pos.as_ref())? {
            Plan::UpToDate { .. } => Ok(Planned::UpToDate),
            Plan::Batch(b) => Ok(Planned::Batch(b)),
            Plan::Snapshot { .. } => {
                drop(conn);
                std::fs::create_dir_all(&tmp_dir).map_err(|e| {
                    CoreError::Database(format!("không tạo được thư mục tạm của bản sao: {e}"))
                })?;
                let dest = tmp_dir.join(format!("{}.db", pos_core::ids::new_id()));
                let file = TempFile(dest.clone());
                let info = replica::write_snapshot(&path, &dest)?;
                Ok(Planned::Snapshot { info, file })
            }
        }
    })
    .await?;
    Ok(planned?)
}
