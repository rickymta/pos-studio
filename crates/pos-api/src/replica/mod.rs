//! Máy dự phòng (spec 11.2, V7–V10): giao thức luồng bản sao `GET /api/v1/replica/stream`,
//! theo dõi máy dự phòng trên máy chính ([`server`]), `Replicator` chạy trên quầy dự phòng
//! (`client`, feature `replica`), ghép nối từ dòng lệnh ([`pair_device`]).
//!
//! Giao thức (JSON, trường `type`; ảnh chụp và ảnh hàng đi bằng khung nhị phân):
//! - client → server: `hello {device_token, app_version, schema_version, position}`,
//!   `ack {seq}`, `images_req {ids}` (≤ 200 id);
//! - server → client: `ready {store_id, generation, schema_version, head_seq, main_epoch}`;
//!   `snapshot_begin {generation, seq, schema_version, size, sha256}`, các khung nhị phân 1 MiB,
//!   `snapshot_end`; `batch {…Batch}` (lô kế chỉ gửi **sau** `ack` của lô trước);
//!   `image {id, size, len}` + một khung nhị phân / `image_missing {id}`; `idle {head_seq}` mỗi
//!   10 s; `error {code, message, details}`;
//! - mã đóng: 4400 `hello` hỏng / quá hạn, 4403 `NOT_STANDBY`, 4404 token lạ, 4409 `api_version`
//!   khác, 4410 `MAIN_SUPERSEDED` (máy này không còn là máy chính), 1012 máy chính đang khôi
//!   phục (nối lại sau), 1001 máy chính tắt, 1000 sau `error SCHEMA_MISMATCH` (cập nhật máy
//!   chính trước rồi máy dự phòng).

#[cfg(feature = "replica")]
pub mod client;
pub mod server;

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use pos_core::replica::{Batch, ClientPos};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use server::{ReplicaConfig, ReplicaHub};

/// Mã đóng: `hello` hỏng / quá hạn, hoặc client vi phạm giao thức.
pub const CLOSE_BAD_HELLO: u16 = 4400;
/// Mã đóng: không phải máy dự phòng được chỉ định (hoặc thiết bị đã thu hồi).
pub const CLOSE_NOT_STANDBY: u16 = 4403;
/// Mã đóng: token thiết bị không khớp thiết bị nào.
pub const CLOSE_DEVICE_UNKNOWN: u16 = 4404;
/// Mã đóng: `api_version` khác.
pub const CLOSE_VERSION_MISMATCH: u16 = 4409;
/// Mã đóng: máy chính đang khôi phục / dữ liệu vừa được thay.
pub const CLOSE_SERVICE_RESTART: u16 = 1012;
/// Mã đóng: máy chính tắt.
pub const CLOSE_GOING_AWAY: u16 = 1001;
/// Mã đóng: máy này đã bị máy chính mới thay (kèm `error MAIN_SUPERSEDED`, V12).
pub const CLOSE_MAIN_SUPERSEDED: u16 = 4410;
/// Mã đóng thường (sau `error SCHEMA_MISMATCH`).
pub const CLOSE_NORMAL: u16 = 1000;

/// Mã lỗi: thiết bị không phải máy dự phòng được chỉ định.
pub const NOT_STANDBY: &str = "NOT_STANDBY";
/// Mã lỗi: phiên bản CSDL của ứng dụng hai bên khác nhau.
pub const SCHEMA_MISMATCH: &str = "SCHEMA_MISMATCH";

/// Cỡ một khung nhị phân của ảnh chụp.
pub const SNAPSHOT_CHUNK: usize = 1024 * 1024;
/// Số id tối đa mỗi `images_req`.
pub const MAX_IMAGES_PER_REQ: usize = 200;

/// Kích thước ảnh trong tin `image`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSizeWire {
    Full,
    Thumb,
}

/// Tin client → server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        device_token: String,
        #[serde(default)]
        app_version: Option<String>,
        /// Phiên bản CSDL ứng dụng của client hiểu (`supported_schema_version`).
        #[serde(default)]
        schema_version: Option<i64>,
        /// Vị trí của bản sao; `None` = chưa có bản sao (chụp toàn bộ).
        #[serde(default)]
        position: Option<ClientPos>,
    },
    Ack {
        seq: i64,
    },
    ImagesReq {
        ids: Vec<String>,
    },
}

/// Tin server → client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Ready {
        store_id: String,
        generation: String,
        schema_version: i64,
        head_seq: i64,
        main_epoch: i64,
    },
    SnapshotBegin {
        generation: String,
        seq: i64,
        schema_version: i64,
        size: u64,
        sha256: String,
    },
    SnapshotEnd,
    Batch(Batch),
    Image {
        id: String,
        size: ImageSizeWire,
        len: u64,
    },
    ImageMissing {
        id: String,
    },
    Idle {
        head_seq: i64,
    },
    Error {
        code: String,
        message: String,
        #[serde(default)]
        details: Option<Value>,
    },
}

impl ServerMsg {
    pub fn error(code: &str, message: &str, details: Option<Value>) -> ServerMsg {
        ServerMsg::Error {
            code: code.to_string(),
            message: message.to_string(),
            details,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| json!({"type": "error"}).to_string())
    }
}

// ===== Trạng thái máy dự phòng trên máy chính (V10) =====

/// Trạng thái hiển thị của máy dự phòng.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StandbyState {
    /// Đang nối và theo kịp.
    Streaming,
    /// Đang nhận ảnh chụp toàn bộ.
    Snapshotting,
    /// Dòng chưa xác nhận đầu tiên đã cũ hơn ngưỡng (60 s).
    Lagging,
    /// Mất kết nối quá ngưỡng (10 phút).
    Disconnected,
    /// Chưa từng nối.
    Never,
}

/// Ngưỡng của trạng thái (V10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// Chậm khi dòng chưa xác nhận đầu tiên cũ hơn chừng này.
    pub lag: Duration,
    /// Mất kết nối khi đã ngắt lâu hơn chừng này.
    pub disconnected: Duration,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            lag: Duration::from_secs(60),
            disconnected: Duration::from_secs(10 * 60),
        }
    }
}

/// Những gì máy chính biết về máy dự phòng lúc hỏi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerView {
    /// Đang có luồng mở.
    pub connected: bool,
    /// Luồng đang gửi ảnh chụp.
    pub snapshotting: bool,
    /// Đã từng nối (có `replica_peers.connected_at`).
    pub ever_connected: bool,
    pub disconnected_at: Option<DateTime<Utc>>,
}

/// Trạng thái máy dự phòng (hàm thuần). `first_unacked_at` = `changed_at` của dòng
/// `change_log` chưa xác nhận đầu tiên (`None` khi đã kịp).
pub fn standby_state(
    now: DateTime<Utc>,
    peer: &PeerView,
    head_seq: i64,
    first_unacked_at: Option<DateTime<Utc>>,
    t: &Thresholds,
) -> StandbyState {
    let _ = head_seq;
    if !peer.connected && !peer.ever_connected {
        return StandbyState::Never;
    }
    if peer.connected && peer.snapshotting {
        return StandbyState::Snapshotting;
    }
    if !peer.connected {
        let gone = peer
            .disconnected_at
            .map(|at| (now - at).to_std().unwrap_or_default())
            .unwrap_or(Duration::MAX);
        if gone > t.disconnected {
            return StandbyState::Disconnected;
        }
    }
    let lag = first_unacked_at
        .map(|at| (now - at).to_std().unwrap_or_default())
        .unwrap_or_default();
    if lag > t.lag {
        StandbyState::Lagging
    } else {
        StandbyState::Streaming
    }
}

// ===== Ghép nối từ dòng lệnh (`pos-server --pair`) =====

/// Token thiết bị lưu ở `<thư mục>/device.json`, **cùng định dạng** file vỏ ứng dụng đọc
/// (`src-tauri/src/credentials.rs`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCredentials {
    pub device_token: String,
    pub device_id: String,
    pub store_id: String,
}

impl std::fmt::Debug for DeviceCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCredentials")
            .field("device_token", &"***")
            .field("device_id", &self.device_id)
            .field("store_id", &self.store_id)
            .finish()
    }
}

/// Tên file token thiết bị.
pub const DEVICE_FILE: &str = "device.json";

/// Ghi `<dir>/device.json` qua file tạm rồi đổi tên.
pub fn save_credentials(dir: &Path, creds: &DeviceCredentials) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(creds).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!("{DEVICE_FILE}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, dir.join(DEVICE_FILE))
}

/// Đọc `<dir>/device.json`; thiếu / hỏng → lỗi.
pub fn load_credentials(dir: &Path) -> std::io::Result<DeviceCredentials> {
    let bytes = std::fs::read(dir.join(DEVICE_FILE))?;
    let c: DeviceCredentials = serde_json::from_slice(&bytes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    if c.device_token.is_empty() || c.device_id.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "device.json thiếu token hoặc id thiết bị",
        ));
    }
    Ok(c)
}

/// Ghép nối máy này làm quầy phụ (`counter`) của máy chính `url` bằng mã 6 số, ghi
/// `<data_dir>/device.json`. Lỗi của máy chính (mã sai, hết hạn…) trả về kèm mã lỗi.
pub async fn pair_device(
    url: &str,
    code: &str,
    name: &str,
    data_dir: &Path,
) -> Result<DeviceCredentials, String> {
    let body = json!({"code": code.trim(), "name": name.trim(), "kind": "counter"});
    let resp = crate::http_lite::post_json(
        &crate::http_lite::join(url, "/api/v1/devices/pair"),
        &body,
        Duration::from_secs(10),
    )
    .await
    .map_err(|e| format!("không nối được máy chính {url}: {e}"))?;
    if resp.status != 200 {
        let code = resp.body["code"].as_str().unwrap_or("?");
        let msg = resp.body["message"].as_str().unwrap_or("");
        return Err(format!(
            "máy chính từ chối ghép nối ({}): {code} {msg}",
            resp.status
        ));
    }
    let field = |k: &str| -> Result<String, String> {
        resp.body[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("phản hồi ghép nối thiếu {k}"))
    };
    let creds = DeviceCredentials {
        device_token: field("device_token")?,
        device_id: field("device_id")?,
        store_id: field("store_id")?,
    };
    save_credentials(data_dir, &creds).map_err(|e| format!("không ghi được device.json: {e}"))?;
    Ok(creds)
}
