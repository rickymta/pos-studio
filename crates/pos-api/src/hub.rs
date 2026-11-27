//! Hub sự kiện của WebSocket `/api/v1/events`: phát sự kiện miền (lấy từ hộp thư của `Db` sau
//! mỗi closure, N5) cho mọi kết nối, giữ danh sách kết nối đang mở (thiết bị online, N19), kiểm
//! lại phiên / thiết bị của từng kết nối và đóng mọi kết nối khi server tắt (N18).
//!
//! Tác vụ kiểm lại chỉ chạy khi có kết nối đã xác thực (dựng lúc kết nối đầu tiên, tự thoát khi
//! không còn kết nối), để `AppState` không bị giữ lại sau khi server dừng.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use pos_core::events::{DomainEvent, EventKind};
use tokio::sync::{Notify, broadcast, mpsc};

use crate::dto::{EventDto, EventKindDto};

/// Thông số của hub; mặc định theo N8 (heartbeat 10 s, Ping 15 s), test rút ngắn.
#[derive(Debug, Clone)]
pub struct HubConfig {
    /// Sức chứa kênh broadcast; client chậm hơn từng này tin thì nhận `resync`.
    pub capacity: usize,
    /// Chu kỳ tin `heartbeat`.
    pub heartbeat: Duration,
    /// Chu kỳ WS Ping; 2 Ping liền không có Pong thì đóng kết nối.
    pub ping: Duration,
    /// Thời gian chờ tin `hello` đầu tiên (quá thì đóng 4400).
    pub hello_timeout: Duration,
    /// Chu kỳ kiểm lại phiên định kỳ (bắt phiên hết hạn).
    pub revalidate_every: Duration,
    /// Gộp các lần yêu cầu kiểm lại trong khoảng này.
    pub revalidate_debounce: Duration,
}

impl Default for HubConfig {
    fn default() -> Self {
        HubConfig {
            capacity: 256,
            heartbeat: Duration::from_secs(10),
            ping: Duration::from_secs(15),
            hello_timeout: Duration::from_secs(5),
            revalidate_every: Duration::from_secs(60),
            revalidate_debounce: Duration::from_millis(200),
        }
    }
}

/// Một tin phát cho mọi kết nối, JSON đã dựng sẵn.
#[derive(Debug)]
pub(crate) struct Wire {
    /// Chỉ có với `device.revoked`: tin chỉ gửi cho các thiết bị này (rồi đóng 4403).
    pub revoked: Option<Vec<String>>,
    pub json: String,
}

/// Lệnh hub gửi riêng cho một kết nối.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    /// Gửi `server.shutdown`, đóng 1001.
    Shutdown,
    /// Gửi `session.revoked`, đóng 4401.
    SessionRevoked,
    /// Gửi `device.revoked`, đóng 4403.
    DeviceRevoked,
}

struct Conn {
    /// `Some` sau khi `hello` hợp lệ.
    device_id: Option<String>,
    session_hash: Option<String>,
    control: mpsc::UnboundedSender<Control>,
}

#[derive(Default)]
struct Registry {
    closed: bool,
    worker_running: bool,
    conns: HashMap<u64, Conn>,
}

/// Một kết nối vừa đăng ký với hub.
pub(crate) struct Registration {
    pub id: u64,
    pub control: mpsc::UnboundedReceiver<Control>,
    pub events: broadcast::Receiver<Arc<Wire>>,
}

pub struct EventHub {
    config: HubConfig,
    tx: broadcast::Sender<Arc<Wire>>,
    registry: Mutex<Registry>,
    next_id: AtomicU64,
    last_seq: AtomicI64,
    /// Đánh thức tác vụ kiểm lại.
    wake: Notify,
    /// Báo khi danh sách kết nối trống.
    emptied: Notify,
    /// Báo khi thông tin cửa hàng đổi (quảng bá mDNS lại) hoặc hub tắt.
    store_changed: Notify,
}

impl Default for EventHub {
    fn default() -> Self {
        EventHub::new()
    }
}

/// Thời điểm hiện tại dạng ISO-8601 UTC (mili-giây).
pub(crate) fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

impl EventHub {
    pub fn new() -> EventHub {
        EventHub::with_config(HubConfig::default())
    }

    pub fn with_config(config: HubConfig) -> EventHub {
        let (tx, _) = broadcast::channel(config.capacity.max(1));
        EventHub {
            config,
            tx,
            registry: Mutex::new(Registry::default()),
            next_id: AtomicU64::new(1),
            last_seq: AtomicI64::new(0),
            wake: Notify::new(),
            emptied: Notify::new(),
            store_changed: Notify::new(),
        }
    }

    pub fn config(&self) -> &HubConfig {
        &self.config
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `seq` mới nhất hub biết (gắn vào tin điều khiển).
    pub fn last_seq(&self) -> i64 {
        self.last_seq.load(Ordering::SeqCst)
    }

    pub(crate) fn observe_seq(&self, seq: i64) {
        self.last_seq.fetch_max(seq, Ordering::SeqCst);
    }

    /// Phát các sự kiện của một closure DB (bỏ qua khi rỗng); `overflowed` (đã mất sự kiện)
    /// thành một tin `resync`. Sự kiện `user.changed` / `device.changed` / `device.revoked`
    /// kích hoạt kiểm lại phiên của mọi kết nối.
    pub fn publish(&self, events: Vec<DomainEvent>, overflowed: bool) {
        if events.is_empty() && !overflowed {
            return;
        }
        let at = now_iso();
        let mut revalidate = false;
        let mut store = false;
        if overflowed {
            let json = self.control_json(EventKindDto::Resync, Vec::new());
            let _ = self.tx.send(Arc::new(Wire {
                revoked: None,
                json,
            }));
        }
        for e in events {
            self.observe_seq(e.seq);
            revalidate |= matches!(
                e.kind,
                EventKind::UserChanged | EventKind::DeviceChanged | EventKind::DeviceRevoked
            );
            store |= e.kind == EventKind::SettingsChanged
                && (e.truncated
                    || e.ids
                        .iter()
                        .any(|k| crate::discovery::STORE_SETTING_KEYS.contains(&k.as_str())));
            let revoked = (e.kind == EventKind::DeviceRevoked).then(|| e.ids.clone());
            let dto = EventDto {
                kind: e.kind.into(),
                ids: e.ids,
                truncated: e.truncated,
                seq: e.seq,
                origin_device_id: Some(e.origin_device_id),
                at: at.clone(),
            };
            let json = serde_json::to_string(&dto).unwrap_or_default();
            // Không có ai nghe thì `send` lỗi: bỏ qua.
            let _ = self.tx.send(Arc::new(Wire { revoked, json }));
        }
        if revalidate {
            self.revalidate_soon();
        }
        if store {
            self.store_changed.notify_one();
        }
    }

    /// Chờ tới khi thông tin cửa hàng đổi (`settings.changed` khoá `store_id` / `store`) hoặc
    /// hub tắt.
    pub async fn store_changed(&self) {
        self.store_changed.notified().await;
    }

    /// JSON của một tin điều khiển (`heartbeat`, `resync`, `server.shutdown`, ...).
    pub(crate) fn control_json(&self, kind: EventKindDto, ids: Vec<String>) -> String {
        serde_json::to_string(&EventDto {
            kind,
            ids,
            truncated: false,
            seq: self.last_seq(),
            origin_device_id: None,
            at: now_iso(),
        })
        .unwrap_or_default()
    }

    /// Các thiết bị đang có ít nhất một kết nối WS đã xác thực.
    pub fn online_device_ids(&self) -> HashSet<String> {
        self.lock()
            .conns
            .values()
            .filter_map(|c| c.device_id.clone())
            .collect()
    }

    /// Yêu cầu kiểm lại phiên / thiết bị của mọi kết nối (gộp các lần gọi gần nhau).
    pub fn revalidate_soon(&self) {
        self.wake.notify_one();
    }

    /// Gửi `server.shutdown` cho mọi kết nối (chúng tự đóng với mã 1001) và chặn đăng ký mới.
    pub fn shutdown(&self) {
        let mut reg = self.lock();
        reg.closed = true;
        for c in reg.conns.values() {
            let _ = c.control.send(Control::Shutdown);
        }
        drop(reg);
        self.wake.notify_one();
        self.store_changed.notify_one();
    }

    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Chờ tới khi mọi kết nối đã đóng (tối đa `timeout`); `true` nếu đã trống.
    pub async fn wait_idle(&self, timeout: Duration) -> bool {
        tokio::time::timeout(timeout, async {
            loop {
                let notified = self.emptied.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if self.lock().conns.is_empty() {
                    return;
                }
                notified.await;
            }
        })
        .await
        .is_ok()
    }

    /// Số kết nối đang mở (kể cả chưa gửi `hello`).
    pub fn connection_count(&self) -> usize {
        self.lock().conns.len()
    }

    /// Đăng ký một kết nối mới (chưa xác thực). `None` khi hub đã tắt.
    pub(crate) fn register(&self) -> Option<Registration> {
        let mut reg = self.lock();
        if reg.closed {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (control_tx, control) = mpsc::unbounded_channel();
        // Đăng ký nhận broadcast ngay, để không lỡ sự kiện trong lúc bắt tay.
        let events = self.tx.subscribe();
        reg.conns.insert(
            id,
            Conn {
                device_id: None,
                session_hash: None,
                control: control_tx,
            },
        );
        Some(Registration {
            id,
            control,
            events,
        })
    }

    /// Đánh dấu kết nối `id` đã xác thực. Trả `true` khi người gọi phải dựng tác vụ kiểm lại
    /// (chưa có tác vụ nào chạy).
    pub(crate) fn authenticated(&self, id: u64, device_id: String, session_hash: String) -> bool {
        let mut reg = self.lock();
        if let Some(c) = reg.conns.get_mut(&id) {
            c.device_id = Some(device_id);
            c.session_hash = Some(session_hash);
        }
        if reg.closed || reg.worker_running {
            return false;
        }
        reg.worker_running = true;
        true
    }

    pub(crate) fn unregister(&self, id: u64) {
        let mut reg = self.lock();
        reg.conns.remove(&id);
        let empty = reg.conns.is_empty();
        drop(reg);
        if empty {
            self.emptied.notify_waiters();
            // Tác vụ kiểm lại thức dậy để tự thoát.
            self.wake.notify_one();
        }
    }

    /// `(id kết nối, device_id, hash phiên)` của các kết nối đã xác thực.
    pub(crate) fn snapshot(&self) -> Vec<(u64, String, String)> {
        self.lock()
            .conns
            .iter()
            .filter_map(|(id, c)| Some((*id, c.device_id.clone()?, c.session_hash.clone()?)))
            .collect()
    }

    pub(crate) fn send_control(&self, id: u64, control: Control) {
        if let Some(c) = self.lock().conns.get(&id) {
            let _ = c.control.send(control);
        }
    }

    /// Tác vụ kiểm lại gọi trước mỗi vòng: `true` (và đánh dấu đã dừng) khi hub đã tắt hoặc
    /// không còn kết nối đã xác thực.
    pub(crate) fn worker_should_exit(&self) -> bool {
        let mut reg = self.lock();
        let idle = reg.closed || reg.conns.values().all(|c| c.device_id.is_none());
        if idle {
            reg.worker_running = false;
        }
        idle
    }

    pub(crate) async fn woken(&self) {
        self.wake.notified().await;
    }
}
