//! `Replicator` của máy dự phòng: nối luồng `GET /api/v1/replica/stream` của máy chính, cài ảnh
//! chụp / áp lô vào [`ReplicaDb`] ở `dir`, xin file ảnh hàng còn thiếu (ghi nguyên tử vào
//! `dir/images/`).
//!
//! - lô chỉ được `ack` **sau** khi giao dịch áp đã commit (mất điện giữa chừng thì máy chính gửi
//!   lại lô, áp lại idempotent);
//! - lỗi field `seq` khi áp (hở / lùi / khác thế hệ) → `hello` lại không vị trí (chụp lại);
//! - 4403 `NOT_STANDBY` → [`ReplicaRunState::NotStandby`], chờ [`ReplicatorHandle::refresh`]
//!   hoặc 30 phút; 4404 / 4409 / 4410 (`MAIN_SUPERSEDED`: máy theo đã bị thay) /
//!   `SCHEMA_MISMATCH` → [`ReplicaRunState::Paused`] (cũng chờ);
//! - lỗi mạng, 1012 (máy chính khôi phục), 1001 (máy chính tắt) → nối lại, chờ 1 s nhân đôi tới
//!   `backoff_max`.
//!
//! Việc SQLite chạy trên luồng chặn; bản sao giữ trong `Arc<Mutex<Option<ReplicaDb>>>`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use pos_core::catalog::images::{ImageSize, image_path};
use pos_core::db::supported_schema_version;
use pos_core::error::CoreError;
use pos_core::replica::{Batch, ClientPos, ReplicaDb, is_safe_image_id};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, watch};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use super::{
    CLOSE_DEVICE_UNKNOWN, CLOSE_MAIN_SUPERSEDED, CLOSE_NORMAL, CLOSE_NOT_STANDBY,
    CLOSE_VERSION_MISMATCH, ClientMsg, ImageSizeWire, MAX_IMAGES_PER_REQ, SCHEMA_MISMATCH,
    ServerMsg,
};
use crate::error::{API_VERSION_MISMATCH, MAIN_SUPERSEDED};

/// File ảnh chụp đang nhận (trong thư mục bản sao).
pub const INCOMING_FILE: &str = "pos.db.incoming";
/// Mã của [`ReplicaRunState::Paused`] khi token thiết bị không khớp thiết bị nào (4404).
pub const DEVICE_UNKNOWN: &str = "DEVICE_UNKNOWN";
/// Mã của [`ReplicaRunState::Paused`] khi thư mục bản sao chứa CSDL không phải bản sao.
pub const REPLICA_INVALID: &str = "REPLICA_INVALID";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Máy chính gửi `idle` mỗi 10 s: im quá lâu thì coi như mất kết nối.
const READ_TIMEOUT: Duration = Duration::from_secs(45);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// `NotStandby` / `Paused`: tự thử lại sau chừng này (hoặc ngay khi `refresh()`).
const PARKED_WAIT: Duration = Duration::from_secs(30 * 60);
const BACKOFF_MIN: Duration = Duration::from_secs(1);

/// Cấu hình `Replicator`.
#[derive(Clone)]
pub struct ReplicatorConfig {
    /// `http://host:port` của máy chính.
    pub server_url: String,
    pub device_id: String,
    pub device_token: String,
    /// Thư mục bản sao (`pos.db`, `images/`).
    pub dir: PathBuf,
    pub app_version: String,
    /// Chờ tối đa giữa hai lần nối lại (30 s).
    pub backoff_max: Duration,
}

impl std::fmt::Debug for ReplicatorConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplicatorConfig")
            .field("server_url", &self.server_url)
            .field("device_id", &self.device_id)
            .field("device_token", &"***")
            .field("dir", &self.dir)
            .field("app_version", &self.app_version)
            .field("backoff_max", &self.backoff_max)
            .finish()
    }
}

/// Trạng thái chạy của `Replicator`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplicaRunState {
    /// Chưa chạy / đã dừng.
    #[default]
    Idle,
    /// Máy chính từ chối: máy này không phải máy dự phòng được chỉ định.
    NotStandby,
    /// Đang nối (hoặc chờ nối lại sau lỗi).
    Connecting,
    /// Đang nhận ảnh chụp toàn bộ.
    Snapshot { received: u64, total: u64 },
    /// Đã nối, theo `change_log`.
    Streaming,
    /// Dừng chờ người dùng (`DEVICE_UNKNOWN`, `API_VERSION_MISMATCH`, `SCHEMA_MISMATCH`, ...).
    Paused { code: String },
}

/// Trạng thái gửi cho vỏ / giao diện.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ReplicaStatus {
    pub state: ReplicaRunState,
    /// `seq` `change_log` bản sao đã có.
    pub last_seq: Option<i64>,
    /// `seq` mới nhất của máy chính (theo `ready` / `idle` / lô).
    pub head_seq: Option<i64>,
    /// Lần áp lô / cài ảnh chụp gần nhất.
    pub applied_at: Option<String>,
    pub store_id: Option<String>,
    /// Lỗi gần nhất (mạng, áp lô, ...); xoá khi nối lại được.
    pub error: Option<String>,
    /// Số ảnh chụp toàn bộ đã cài kể từ khi chạy.
    pub snapshots: u64,
}

/// Tay cầm của `Replicator` đang chạy.
pub struct ReplicatorHandle {
    pub status: watch::Receiver<ReplicaStatus>,
    refresh: Arc<Notify>,
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl ReplicatorHandle {
    /// Thử nối lại ngay (sau khi được chỉ định làm máy dự phòng, đổi địa chỉ, ...).
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }

    /// Dừng và đóng bản sao (nhả file, để nâng / cài lại).
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

/// Chạy `Replicator` trong nền.
pub fn spawn(cfg: ReplicatorConfig) -> ReplicatorHandle {
    let (status_tx, status_rx) = watch::channel(ReplicaStatus::default());
    let (stop_tx, stop_rx) = watch::channel(false);
    let refresh = Arc::new(Notify::new());
    let runner = Runner {
        cfg,
        status: status_tx,
        db: Arc::new(Mutex::new(None)),
        refresh: Arc::clone(&refresh),
        stop: stop_rx,
        force_snapshot: false,
        backoff: BACKOFF_MIN,
    };
    let task = tokio::spawn(runner.run());
    ReplicatorHandle {
        status: status_rx,
        refresh,
        stop: stop_tx,
        task,
    }
}

/// Cách một phiên kết thúc.
enum Outcome {
    Stopped,
    NotStandby,
    Paused(String),
    /// Nối lại sau `backoff`, kèm lỗi để hiện.
    Retry(String),
    /// Nối lại sau `backoff`, không lỗi (máy chính khôi phục / tắt / đóng thường).
    Reconnect,
}

/// Ảnh chụp đang nhận.
struct Incoming {
    file: tokio::fs::File,
    path: PathBuf,
    received: u64,
    total: u64,
    seq: i64,
    sha256: String,
}

type Slot = Arc<Mutex<Option<ReplicaDb>>>;

fn lock(slot: &Slot) -> std::sync::MutexGuard<'_, Option<ReplicaDb>> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// `http://host:port[/]` → `ws://host:port/api/v1/replica/stream?api_version=1`.
pub fn stream_url(server_url: &str) -> Option<String> {
    let (authority, _) = crate::http_lite::split_url(server_url)?;
    Some(format!(
        "ws://{authority}/api/v1/replica/stream?api_version={}",
        crate::API_VERSION
    ))
}

struct Runner {
    cfg: ReplicatorConfig,
    status: watch::Sender<ReplicaStatus>,
    db: Slot,
    refresh: Arc<Notify>,
    stop: watch::Receiver<bool>,
    /// Lần `hello` kế không gửi vị trí (máy chính gửi ảnh chụp).
    force_snapshot: bool,
    backoff: Duration,
}

impl Runner {
    fn update(&self, f: impl FnOnce(&mut ReplicaStatus)) {
        self.status.send_if_modified(|s| {
            let before = s.clone();
            f(s);
            *s != before
        });
    }

    fn set_state(&self, state: ReplicaRunState) {
        self.update(|s| s.state = state);
    }

    async fn run(mut self) {
        if let Err(e) = self.open_db().await {
            self.update(|s| {
                s.state = ReplicaRunState::Paused {
                    code: REPLICA_INVALID.into(),
                };
                s.error = Some(e);
            });
            if self.park().await {
                self.finish().await;
                return;
            }
        }
        loop {
            if *self.stop.borrow() {
                break;
            }
            self.set_state(ReplicaRunState::Connecting);
            let outcome = self.session().await;
            let stopped = match outcome {
                Outcome::Stopped => true,
                Outcome::NotStandby => {
                    self.set_state(ReplicaRunState::NotStandby);
                    self.park().await
                }
                Outcome::Paused(code) => {
                    self.set_state(ReplicaRunState::Paused { code });
                    self.park().await
                }
                Outcome::Retry(err) => {
                    self.update(|s| {
                        s.state = ReplicaRunState::Connecting;
                        s.error = Some(err);
                    });
                    self.backoff_wait().await
                }
                Outcome::Reconnect => {
                    self.set_state(ReplicaRunState::Connecting);
                    self.backoff_wait().await
                }
            };
            if stopped {
                break;
            }
        }
        self.finish().await;
    }

    /// Đóng bản sao, trạng thái `Idle`.
    async fn finish(&self) {
        let slot = Arc::clone(&self.db);
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(db) = lock(&slot).take()
                && let Err(e) = db.close()
            {
                eprintln!("[replica] không đóng được bản sao: {e}");
            }
        })
        .await;
        self.set_state(ReplicaRunState::Idle);
    }

    /// Chờ `refresh()` / `PARKED_WAIT` / dừng; `true` khi bị dừng.
    async fn park(&mut self) -> bool {
        self.wait(PARKED_WAIT).await
    }

    async fn backoff_wait(&mut self) -> bool {
        let d = self.backoff;
        self.backoff = (self.backoff * 2).min(self.cfg.backoff_max.max(BACKOFF_MIN));
        self.wait(d).await
    }

    async fn wait(&mut self, d: Duration) -> bool {
        if *self.stop.borrow() {
            return true;
        }
        let refresh = Arc::clone(&self.refresh);
        tokio::select! {
            _ = self.stop.changed() => true,
            _ = refresh.notified() => {
                self.backoff = BACKOFF_MIN;
                *self.stop.borrow()
            }
            _ = tokio::time::sleep(d) => *self.stop.borrow(),
        }
    }

    /// Mở bản sao có sẵn (nếu có), cập nhật trạng thái.
    async fn open_db(&self) -> Result<(), String> {
        let (slot, dir) = (Arc::clone(&self.db), self.cfg.dir.clone());
        let opened = tokio::task::spawn_blocking(move || -> Result<_, CoreError> {
            let mut guard = lock(&slot);
            if guard.is_none() {
                *guard = ReplicaDb::open(&dir)?;
            }
            guard.as_ref().map(|db| db.state()).transpose()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if let Some(st) = opened {
            self.update(|s| {
                s.last_seq = Some(st.last_seq);
                s.applied_at = Some(st.applied_at);
                s.store_id = st.store_id;
            });
        }
        Ok(())
    }

    async fn position(&self) -> Result<Option<ClientPos>, String> {
        if self.force_snapshot {
            return Ok(None);
        }
        let slot = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || lock(&slot).as_ref().map(|db| db.position()))
            .await
            .map_err(|e| e.to_string())?
            .transpose()
            .map_err(|e| e.to_string())
    }

    async fn session(&mut self) -> Outcome {
        if let Err(e) = self.open_db().await {
            self.update(|s| s.error = Some(e));
            return Outcome::Paused(REPLICA_INVALID.into());
        }
        let position = match self.position().await {
            Ok(p) => p,
            Err(e) => {
                // Bản sao đọc không được: chụp lại.
                self.force_snapshot = true;
                return Outcome::Retry(e);
            }
        };
        let Some(url) = stream_url(&self.cfg.server_url) else {
            return Outcome::Paused("BAD_URL".into());
        };
        let mut ws = match timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url)).await {
            Ok(Ok((ws, _))) => ws,
            Ok(Err(e)) => return Outcome::Retry(format!("không nối được máy chính: {e}")),
            Err(_) => return Outcome::Retry("nối máy chính quá thời hạn".into()),
        };
        let hello = ClientMsg::Hello {
            device_token: self.cfg.device_token.clone(),
            app_version: Some(self.cfg.app_version.clone()),
            schema_version: Some(supported_schema_version()),
            position,
        };
        if !send(&mut ws, &hello).await {
            return Outcome::Retry("không gửi được hello".into());
        }
        let outcome = self.stream(&mut ws).await;
        // Mình đóng trước (dừng / lỗi) hoặc đáp khung Close của máy chính; lỗi bỏ qua.
        let _ = timeout(
            Duration::from_secs(2),
            ws.close(Some(CloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            })),
        )
        .await;
        outcome
    }

    async fn stream(&mut self, ws: &mut Ws) -> Outcome {
        let mut incoming: Option<Incoming> = None;
        let mut pending_image: Option<(String, ImageSizeWire, u64)> = None;
        let mut last_error: Option<String> = None;
        let result = loop {
            let next = tokio::select! {
                _ = self.stop.changed() => break Outcome::Stopped,
                m = timeout(READ_TIMEOUT, ws.next()) => m,
            };
            let msg = match next {
                Err(_) => break Outcome::Retry("máy chính không trả lời".into()),
                Ok(None) => break Outcome::Reconnect,
                Ok(Some(Err(e))) => break Outcome::Retry(format!("mất kết nối máy chính: {e}")),
                Ok(Some(Ok(m))) => m,
            };
            match msg {
                Message::Text(t) => {
                    let Ok(m) = serde_json::from_str::<ServerMsg>(t.as_str()) else {
                        break Outcome::Retry("tin lạ từ máy chính".into());
                    };
                    match m {
                        ServerMsg::Ready {
                            store_id, head_seq, ..
                        } => {
                            self.backoff = BACKOFF_MIN;
                            self.update(|s| {
                                s.store_id = Some(store_id);
                                s.head_seq = Some(head_seq);
                                s.state = ReplicaRunState::Streaming;
                                s.error = None;
                            });
                        }
                        ServerMsg::SnapshotBegin {
                            seq, size, sha256, ..
                        } => {
                            if incoming.is_some() {
                                break Outcome::Retry("ảnh chụp lồng nhau".into());
                            }
                            match self.begin_snapshot(seq, size, sha256).await {
                                Ok(inc) => incoming = Some(inc),
                                Err(e) => break Outcome::Retry(e),
                            }
                        }
                        ServerMsg::SnapshotEnd => {
                            let Some(inc) = incoming.take() else {
                                break Outcome::Retry("snapshot_end không có ảnh chụp".into());
                            };
                            match self.finish_snapshot(inc).await {
                                Ok((seq, missing)) => {
                                    if !send(ws, &ClientMsg::Ack { seq }).await
                                        || !request_images(ws, missing).await
                                    {
                                        break Outcome::Retry("không gửi được ack".into());
                                    }
                                }
                                Err(e) => break Outcome::Retry(e),
                            }
                        }
                        ServerMsg::Batch(b) => {
                            if incoming.is_some() {
                                break Outcome::Retry("lô giữa ảnh chụp".into());
                            }
                            match self.apply(b).await {
                                Ok((seq, missing)) => {
                                    if !send(ws, &ClientMsg::Ack { seq }).await
                                        || !request_images(ws, missing).await
                                    {
                                        break Outcome::Retry("không gửi được ack".into());
                                    }
                                }
                                Err(Applied::Resnapshot) => {
                                    self.force_snapshot = true;
                                    break Outcome::Reconnect;
                                }
                                Err(Applied::Failed(e)) => break Outcome::Retry(e),
                            }
                        }
                        ServerMsg::Image { id, size, len } => pending_image = Some((id, size, len)),
                        ServerMsg::ImageMissing { .. } => {}
                        ServerMsg::Idle { head_seq } => {
                            self.update(|s| s.head_seq = Some(head_seq));
                        }
                        ServerMsg::Error { code, message, .. } => {
                            self.update(|s| s.error = Some(message));
                            last_error = Some(code);
                        }
                    }
                }
                Message::Binary(bytes) => {
                    if let Some(inc) = incoming.as_mut() {
                        inc.received += bytes.len() as u64;
                        if inc.received > inc.total {
                            break Outcome::Retry("ảnh chụp dài hơn khai báo".into());
                        }
                        if let Err(e) = inc.file.write_all(&bytes).await {
                            break Outcome::Retry(format!("không ghi được ảnh chụp: {e}"));
                        }
                        let (received, total) = (inc.received, inc.total);
                        self.set_state(ReplicaRunState::Snapshot { received, total });
                    } else if let Some((id, size, len)) = pending_image.take() {
                        if bytes.len() as u64 == len {
                            self.save_image(id, size, bytes.to_vec()).await;
                        }
                    } else {
                        break Outcome::Retry("khung nhị phân lạ".into());
                    }
                }
                Message::Close(frame) => {
                    let code = frame.map(|f| u16::from(f.code));
                    break match code {
                        Some(CLOSE_NOT_STANDBY) => Outcome::NotStandby,
                        Some(CLOSE_DEVICE_UNKNOWN) => Outcome::Paused(DEVICE_UNKNOWN.into()),
                        Some(CLOSE_MAIN_SUPERSEDED) => Outcome::Paused(MAIN_SUPERSEDED.into()),
                        Some(CLOSE_VERSION_MISMATCH) => {
                            Outcome::Paused(API_VERSION_MISMATCH.into())
                        }
                        Some(CLOSE_NORMAL) if last_error.as_deref() == Some(SCHEMA_MISMATCH) => {
                            Outcome::Paused(SCHEMA_MISMATCH.into())
                        }
                        _ => Outcome::Reconnect,
                    };
                }
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
            }
        };
        if let Some(inc) = incoming {
            drop(inc.file);
            let _ = tokio::fs::remove_file(&inc.path).await;
        }
        result
    }

    async fn begin_snapshot(
        &self,
        seq: i64,
        size: u64,
        sha256: String,
    ) -> Result<Incoming, String> {
        tokio::fs::create_dir_all(&self.cfg.dir)
            .await
            .map_err(|e| format!("không tạo được thư mục bản sao: {e}"))?;
        let path = self.cfg.dir.join(INCOMING_FILE);
        let file = tokio::fs::File::create(&path)
            .await
            .map_err(|e| format!("không tạo được file ảnh chụp: {e}"))?;
        self.set_state(ReplicaRunState::Snapshot {
            received: 0,
            total: size,
        });
        Ok(Incoming {
            file,
            path,
            received: 0,
            total: size,
            seq,
            sha256,
        })
    }

    /// Cài ảnh chụp đã nhận đủ; trả `(seq, id ảnh còn thiếu)`.
    async fn finish_snapshot(&mut self, inc: Incoming) -> Result<(i64, Vec<String>), String> {
        let Incoming {
            mut file,
            path,
            received,
            total,
            seq,
            sha256,
        } = inc;
        let flushed = async {
            file.flush().await?;
            file.sync_all().await
        }
        .await;
        drop(file);
        if let Err(e) = flushed {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(format!("không ghi được ảnh chụp: {e}"));
        }
        if received != total {
            let _ = tokio::fs::remove_file(&path).await;
            return Err("ảnh chụp thiếu dữ liệu".into());
        }
        let (slot, dir, url) = (
            Arc::clone(&self.db),
            self.cfg.dir.clone(),
            self.cfg.server_url.clone(),
        );
        let installed = tokio::task::spawn_blocking(move || -> Result<_, CoreError> {
            let mut guard = lock(&slot);
            if let Some(old) = guard.take() {
                old.close()?;
            }
            let res = ReplicaDb::install_snapshot(&dir, &path, &sha256, &url);
            match res {
                Ok(db) => {
                    let st = db.state()?;
                    let images = dir.join("images");
                    let ids = db.live_image_ids()?;
                    let missing = db.missing_images(&images, &ids);
                    *guard = Some(db);
                    Ok((st, missing))
                }
                Err(e) => {
                    // Bản cũ vẫn nguyên: mở lại.
                    *guard = ReplicaDb::open(&dir).ok().flatten();
                    Err(e)
                }
            }
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("không cài được ảnh chụp: {e}"))?;
        let (st, missing) = installed;
        self.force_snapshot = false;
        self.update(|s| {
            s.state = ReplicaRunState::Streaming;
            s.last_seq = Some(st.last_seq);
            s.applied_at = Some(st.applied_at);
            s.store_id = st.store_id.or(s.store_id.take());
            s.head_seq = Some(s.head_seq.unwrap_or(0).max(seq));
            s.snapshots += 1;
            s.error = None;
        });
        Ok((seq, missing))
    }

    /// Áp một lô (commit) rồi trả `(seq để ack, id ảnh còn thiếu)`.
    async fn apply(&self, b: Batch) -> Result<(i64, Vec<String>), Applied> {
        let (slot, dir) = (Arc::clone(&self.db), self.cfg.dir.clone());
        let seq = b.last_seq;
        let applied = tokio::task::spawn_blocking(move || -> Result<_, CoreError> {
            let mut guard = lock(&slot);
            let Some(db) = guard.as_mut() else {
                return Err(CoreError::validation("seq", "chưa có bản sao"));
            };
            db.apply(&b)?;
            let missing = db.missing_images(&dir.join("images"), &b.image_ids);
            Ok((db.state()?.applied_at, missing))
        })
        .await
        .map_err(|e| Applied::Failed(e.to_string()))?;
        match applied {
            Ok((applied_at, missing)) => {
                self.update(|s| {
                    s.state = ReplicaRunState::Streaming;
                    s.last_seq = Some(seq);
                    s.head_seq = Some(s.head_seq.unwrap_or(0).max(seq));
                    s.applied_at = Some(applied_at);
                    s.error = None;
                });
                Ok((seq, missing))
            }
            Err(CoreError::ValidationFailed { field, .. }) if field == "seq" => {
                Err(Applied::Resnapshot)
            }
            Err(e) => Err(Applied::Failed(format!("không áp được lô: {e}"))),
        }
    }

    /// Ghi ảnh nguyên tử (`.tmp` rồi đổi tên). Lỗi chỉ ghi log (lần sau xin lại).
    async fn save_image(&self, id: String, size: ImageSizeWire, bytes: Vec<u8>) {
        if !is_safe_image_id(&id) {
            return;
        }
        let dir = self.cfg.dir.join("images");
        let _ = tokio::task::spawn_blocking(move || {
            let size = match size {
                ImageSizeWire::Full => ImageSize::Full,
                ImageSizeWire::Thumb => ImageSize::Thumb,
            };
            if let Err(e) = write_atomic(&dir, &image_path(&dir, &id, size), &bytes) {
                eprintln!("[replica] không ghi được ảnh {id}: {e}");
            }
        })
        .await;
    }
}

enum Applied {
    /// Lô không nối tiếp vị trí: chụp lại.
    Resnapshot,
    Failed(String),
}

fn write_atomic(dir: &Path, dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dest)
}

async fn send(ws: &mut Ws, msg: &ClientMsg) -> bool {
    let Ok(json) = serde_json::to_string(msg) else {
        return false;
    };
    matches!(
        timeout(SEND_TIMEOUT, ws.send(Message::Text(json.into()))).await,
        Ok(Ok(()))
    )
}

/// `images_req` theo từng nhóm ≤ 200 id.
async fn request_images(ws: &mut Ws, ids: Vec<String>) -> bool {
    for chunk in ids.chunks(MAX_IMAGES_PER_REQ) {
        let req = ClientMsg::ImagesReq {
            ids: chunk.to_vec(),
        };
        if !send(ws, &req).await {
            return false;
        }
    }
    true
}
