//! Chặn hai máy chính (spec 11.2, 13; V12).
//!
//! Mỗi CSDL có **kỷ nguyên máy chính** (`settings.main_epoch`, tăng 1 mỗi lần nâng máy dự phòng).
//! Máy chính hỏi các máy chính khác của cùng cửa hàng (`GET /health`: `store_id`, `main_epoch`,
//! `status`), tìm qua mDNS hoặc danh sách địa chỉ cho trước ([`GuardMode`]):
//! - lúc khởi động, **trước** khi lắng nghe: thấy kỷ nguyên cao hơn → ghi file đánh dấu
//!   `<data_dir>/main-superseded.json` rồi từ chối chạy ([`ServeError::MainSuperseded`]); bằng →
//!   từ chối ([`ServeError::AnotherMainRunning`], không ghi file); thấp hơn → vẫn chạy, cảnh báo;
//! - file đánh dấu còn hiệu lực (cùng cửa hàng, kỷ nguyên cao hơn của mình) → từ chối **không
//!   cần mạng** (mDNS bị chặn vẫn không chạy lại được máy chính cũ);
//! - đang chạy, dò mỗi `guard_every`: thấy kỷ nguyên cao hơn → ghi file đánh dấu, cổng
//!   `Superseded` (mọi route trừ `/health` trả 503 `MAIN_SUPERSEDED`), đóng mọi WebSocket 4410;
//!   bằng / thấp hơn → `ReplicaHub` giữ xung đột để giao diện máy chính cảnh báo.
//!
//! "Chính mình" nhận theo **địa chỉ** (IP của máy này + cổng đang lắng nghe), không theo
//! `main_device_id`: bản chép CSDL sang máy khác có cùng `main_device_id` mà vẫn là máy thứ hai.
//!
//! `/health` không xác thực: máy nào trong LAN cũng tự nhận được "cùng cửa hàng, kỷ nguyên cao
//! hơn". Trước khi tự chuyển "bị thay", máy này đòi máy kia **chứng minh có CSDL của cửa hàng**
//! ([`confirm_superseded`]): `POST /devices/prove` cho một thiết bị còn hiệu lực trong CSDL của
//! mình (quầy phụ trước, rồi chính máy này), so bằng chứng HMAC với `token_hash` mình có. Máy
//! chính mới thật (nâng từ máy dự phòng / khôi phục từ bản sao lưu) có các thiết bị đó; máy giả
//! mạo thì không → coi như xung đột (`Conflict`: cảnh báo, không tự tắt, không ghi file đánh dấu).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::dto::{ConflictDto, ConflictKindDto};
use crate::{AppState, GateState, http_lite};

/// File đánh dấu "máy này đã bị máy chính mới thay" trong thư mục dữ liệu.
pub const MARKER_FILE: &str = "main-superseded.json";

/// Nguồn dò máy chính khác.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GuardMode {
    /// Không dò (test, `pos-server` dev không có `--mdns` / `--guard-peer`). File đánh dấu vẫn
    /// được kiểm lúc khởi động.
    #[default]
    Off,
    /// Tìm `_posstudio._tcp` qua mDNS (vỏ ứng dụng, `pos-server --mdns`).
    Mdns,
    /// Hỏi thẳng các địa chỉ `http://ip:port` (`pos-server --guard-peer`, test).
    Peers(Vec<String>),
}

/// Danh tính của máy chính này.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnIdentity {
    pub store_id: String,
    pub epoch: i64,
    /// Thiết bị máy chính của kỷ nguyên hiện tại (theo CSDL).
    pub device_id: String,
    /// Cổng đang lắng nghe (0 khi chưa lắng nghe: lúc khởi động không máy nào là chính mình).
    pub port: u16,
}

/// Câu trả lời `/health` của một máy khác.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerHealth {
    pub url: String,
    pub store_id: Option<String>,
    /// Kỷ nguyên (bản trước M7 không có → 1).
    pub epoch: i64,
    pub main_device_id: Option<String>,
    /// Máy đó đã tự chuyển "bị thay".
    pub superseded: bool,
}

/// Kết luận của một lần dò.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardOutcome {
    Clear,
    /// Máy khác cùng cửa hàng, **cùng** kỷ nguyên, đang chạy.
    Conflict {
        url: String,
        epoch: i64,
    },
    /// Máy khác cùng cửa hàng có kỷ nguyên **cao hơn**: máy này là máy chính cũ.
    Superseded {
        url: String,
        epoch: i64,
    },
    /// Máy khác cùng cửa hàng có kỷ nguyên **thấp hơn** (máy chính cũ còn sống): mình vẫn chạy.
    OtherIsStale {
        url: String,
        epoch: i64,
    },
}

/// `(id thiết bị, token_hash)` dùng để đòi máy khác chứng minh có CSDL của cửa hàng.
pub type ProofKey = (String, String);

/// Tối đa số thiết bị đem ra hỏi trong một lần xác minh.
const MAX_PROOF_KEYS: usize = 6;

/// Thiết bị còn hiệu lực trong CSDL này (quầy / điện thoại trước — chúng giữ nguyên token qua
/// nâng máy dự phòng và khôi phục lúc thiết lập; máy chính sau cùng).
pub(crate) fn proof_keys(db: &pos_core::db::Db) -> Vec<ProofKey> {
    let rows = db.conn().prepare(
        "SELECT id, token_hash FROM devices WHERE revoked_at IS NULL AND deleted_at IS NULL \
         ORDER BY kind = 'main', paired_at DESC, id LIMIT ?1",
    );
    let Ok(mut stmt) = rows else {
        return Vec::new();
    };
    stmt.query_map([MAX_PROOF_KEYS as i64], |r| Ok((r.get(0)?, r.get(1)?)))
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// `Superseded` chỉ được giữ khi máy kia chứng minh được có CSDL của cửa hàng (đầu module):
/// một trong `keys` cho bằng chứng khớp. Không chứng minh được → `Conflict` (cảnh báo, không tự
/// tắt). Không có khoá nào để hỏi → giữ nguyên (không xác minh được, như trước).
pub async fn confirm_superseded(
    outcome: GuardOutcome,
    keys: &[ProofKey],
    timeout: Duration,
) -> GuardOutcome {
    let GuardOutcome::Superseded { url, epoch } = &outcome else {
        return outcome;
    };
    if keys.is_empty() {
        return outcome;
    }
    for (device_id, token_hash) in keys {
        if let Ok(true) =
            crate::proof::verify_server_hash(url, device_id, token_hash, timeout).await
        {
            return outcome;
        }
    }
    eprintln!(
        "[pos-api] máy ở {url} tự nhận kỷ nguyên {epoch} cao hơn nhưng không chứng minh được có \
         CSDL của cửa hàng: coi là xung đột, không tự tắt"
    );
    GuardOutcome::Conflict {
        url: url.clone(),
        epoch: *epoch,
    }
}

/// Máy chính không được chạy (lỗi của [`crate::serve`], vỏ đọc mã bằng `downcast_ref`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServeError {
    /// Một máy chính khác của cửa hàng (cùng kỷ nguyên) đang chạy ở `url`.
    AnotherMainRunning { url: String },
    /// Máy này đã bị máy chính kỷ nguyên `epoch` thay (`url` khi biết).
    MainSuperseded { url: Option<String>, epoch: i64 },
}

impl ServeError {
    /// Mã ổn định cho vỏ / giao diện.
    pub fn code(&self) -> &'static str {
        match self {
            ServeError::AnotherMainRunning { .. } => "ANOTHER_MAIN_RUNNING",
            ServeError::MainSuperseded { .. } => crate::error::MAIN_SUPERSEDED,
        }
    }
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServeError::AnotherMainRunning { url } => write!(
                f,
                "ANOTHER_MAIN_RUNNING: một máy chính khác của cửa hàng đang chạy ở {url}"
            ),
            ServeError::MainSuperseded { url, epoch } => write!(
                f,
                "MAIN_SUPERSEDED: máy này không còn là máy chính (máy chính mới kỷ nguyên {epoch}{})",
                url.as_deref()
                    .map(|u| format!(" ở {u}"))
                    .unwrap_or_default()
            ),
        }
    }
}

impl std::error::Error for ServeError {}

/// `url` có phải chính máy này (IP của máy + cổng `port`) không.
fn is_self(url: &str, port: u16) -> bool {
    if port == 0 {
        return false;
    }
    match http_lite::split_url(url) {
        Some((authority, _)) => crate::proof::is_own_host(&authority, Some(port)),
        None => false,
    }
}

/// Quyết định (hàm thuần, trừ việc so địa chỉ với các IP của máy): bỏ máy chưa thiết lập, khác
/// cửa hàng, chính mình, đã "bị thay"; còn lại kỷ nguyên cao nhất quyết định: cao hơn mình →
/// `Superseded`; có máy bằng → `Conflict`; chỉ có máy thấp hơn → `OtherIsStale`.
pub fn decide(own: &OwnIdentity, peers: &[PeerHealth]) -> GuardOutcome {
    let relevant: Vec<&PeerHealth> = peers
        .iter()
        .filter(|p| p.store_id.as_deref() == Some(own.store_id.as_str()))
        .filter(|p| !p.superseded)
        .filter(|p| !is_self(&p.url, own.port))
        .collect();
    if let Some(p) = relevant
        .iter()
        .filter(|p| p.epoch > own.epoch)
        .max_by_key(|p| p.epoch)
    {
        return GuardOutcome::Superseded {
            url: p.url.clone(),
            epoch: p.epoch,
        };
    }
    if let Some(p) = relevant.iter().find(|p| p.epoch == own.epoch) {
        return GuardOutcome::Conflict {
            url: p.url.clone(),
            epoch: p.epoch,
        };
    }
    if let Some(p) = relevant.iter().max_by_key(|p| p.epoch) {
        return GuardOutcome::OtherIsStale {
            url: p.url.clone(),
            epoch: p.epoch,
        };
    }
    GuardOutcome::Clear
}

/// Đọc `/health` của `url` (`None` khi không trả lời / không phải máy chủ POS Studio).
pub async fn health_of(url: &str, timeout: Duration) -> Option<PeerHealth> {
    let resp = http_lite::get_json(&http_lite::join(url, "/api/v1/health"), timeout)
        .await
        .ok()?;
    if resp.status != 200 || resp.body.get("api_version").is_none() {
        return None;
    }
    let b = &resp.body;
    let text = |k: &str| b.get(k).and_then(|v| v.as_str()).map(str::to_string);
    Some(PeerHealth {
        url: url.trim_end_matches('/').to_string(),
        store_id: text("store_id"),
        epoch: b.get("main_epoch").and_then(|v| v.as_i64()).unwrap_or(1),
        main_device_id: text("main_device_id"),
        superseded: b.get("status").and_then(|v| v.as_str()) == Some("superseded"),
    })
}

/// Hỏi `/health` của các máy chính khác: `Peers` hỏi thẳng; `Mdns` tìm `timeout` rồi hỏi máy đã
/// thiết lập (mỗi máy thử lần lượt các địa chỉ, IPv4 trước). Lỗi mạng / mDNS chỉ làm danh sách
/// ngắn đi (dò không được thì không chặn được, nhưng file đánh dấu vẫn còn).
pub async fn probe(mode: &GuardMode, timeout: Duration) -> Vec<PeerHealth> {
    match mode {
        GuardMode::Off => Vec::new(),
        GuardMode::Peers(urls) => {
            let mut out = Vec::new();
            for url in urls {
                if let Some(h) = health_of(url, timeout).await {
                    out.push(h);
                }
            }
            out
        }
        GuardMode::Mdns => probe_mdns(timeout).await,
    }
}

#[cfg(feature = "discovery")]
async fn probe_mdns(timeout: Duration) -> Vec<PeerHealth> {
    let found = match crate::discovery::browse(timeout).await {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[pos-api] không dò được máy chính khác qua mDNS: {e}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for server in found.into_iter().filter(|s| s.store_id.is_some()) {
        for url in &server.urls {
            if let Some(h) = health_of(url, timeout).await {
                out.push(h);
                break;
            }
        }
    }
    out
}

#[cfg(not(feature = "discovery"))]
async fn probe_mdns(_timeout: Duration) -> Vec<PeerHealth> {
    Vec::new()
}

// ===== File đánh dấu =====

/// Nội dung `main-superseded.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupersededMarker {
    pub store_id: String,
    /// Kỷ nguyên của máy chính mới.
    pub epoch: i64,
    pub by_device_id: Option<String>,
    pub url: String,
    /// UTC ISO 8601.
    pub at: String,
}

impl SupersededMarker {
    /// Còn hiệu lực với CSDL hiện tại: cùng cửa hàng và kỷ nguyên cao hơn của mình (khôi phục /
    /// nâng sau đó làm kỷ nguyên của mình bắt kịp thì file hết hiệu lực).
    pub fn applies_to(&self, own: &OwnIdentity) -> bool {
        self.store_id == own.store_id && self.epoch > own.epoch
    }
}

/// Đọc file đánh dấu (thiếu / hỏng → `None`).
pub fn read_marker(data_dir: &Path) -> Option<SupersededMarker> {
    let bytes = std::fs::read(data_dir.join(MARKER_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Ghi file đánh dấu (file tạm rồi đổi tên).
pub fn write_marker(data_dir: &Path, m: &SupersededMarker) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(m).map_err(std::io::Error::other)?;
    let tmp = data_dir.join(format!("{MARKER_FILE}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, data_dir.join(MARKER_FILE))
}

/// Xoá file đánh dấu (máy này thành máy chính mới / chuyển thành quầy phụ).
pub fn clear_marker(data_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(data_dir.join(MARKER_FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn marker_for(own: &OwnIdentity, peers: &[PeerHealth], url: &str, epoch: i64) -> SupersededMarker {
    SupersededMarker {
        store_id: own.store_id.clone(),
        epoch,
        by_device_id: peers
            .iter()
            .find(|p| p.url == url)
            .and_then(|p| p.main_device_id.clone()),
        url: url.to_string(),
        at: now_iso(),
    }
}

/// Kiểm lúc khởi động (trước khi lắng nghe). `Ok(Some(..))` = vẫn chạy nhưng có máy chính cũ
/// (`OtherIsStale`) để cảnh báo.
pub(crate) async fn check_at_start(
    data_dir: &Path,
    own: &OwnIdentity,
    keys: &[ProofKey],
    mode: &GuardMode,
    timeout: Duration,
) -> Result<Option<GuardOutcome>, ServeError> {
    if let Some(m) = read_marker(data_dir)
        && m.applies_to(own)
    {
        return Err(ServeError::MainSuperseded {
            url: Some(m.url),
            epoch: m.epoch,
        });
    }
    let peers = probe(mode, timeout).await;
    match confirm_superseded(decide(own, &peers), keys, timeout).await {
        GuardOutcome::Clear => Ok(None),
        stale @ GuardOutcome::OtherIsStale { .. } => Ok(Some(stale)),
        GuardOutcome::Conflict { url, .. } => Err(ServeError::AnotherMainRunning { url }),
        GuardOutcome::Superseded { url, epoch } => {
            if let Err(e) = write_marker(data_dir, &marker_for(own, &peers, &url, epoch)) {
                eprintln!("[pos-api] không ghi được file đánh dấu máy chính bị thay: {e}");
            }
            Err(ServeError::MainSuperseded {
                url: Some(url),
                epoch,
            })
        }
    }
}

/// Xung đột (để `GET /replica/status` trả cho banner) từ kết luận của một lần dò.
pub(crate) fn conflict_of(outcome: &GuardOutcome) -> Option<ConflictDto> {
    let (kind, url, epoch) = match outcome {
        GuardOutcome::Conflict { url, epoch } => (ConflictKindDto::AnotherMain, url, *epoch),
        GuardOutcome::OtherIsStale { url, epoch } => (ConflictKindDto::OtherIsStale, url, *epoch),
        GuardOutcome::Clear | GuardOutcome::Superseded { .. } => return None,
    };
    Some(ConflictDto {
        kind,
        url: url.clone(),
        epoch,
        detected_at: now_iso(),
    })
}

/// Danh tính của CSDL đang phục vụ và khoá để xác minh máy khác (`None` khi chưa thiết lập / DB
/// đã đóng).
fn own_identity(state: &AppState, port: u16) -> Option<(OwnIdentity, Vec<ProofKey>)> {
    let guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_closed() {
        return None;
    }
    identity_of(&guard, port).map(|own| (own, proof_keys(&guard)))
}

/// Danh tính của một CSDL đã mở (`None` khi chưa thiết lập).
pub(crate) fn identity_of(db: &pos_core::db::Db, port: u16) -> Option<OwnIdentity> {
    let store_id = db.store_id()?;
    let e = pos_core::store::main_epoch(db.conn());
    Some(OwnIdentity {
        store_id,
        epoch: e.epoch,
        device_id: e.device_id.unwrap_or_default(),
        port,
    })
}

/// Chuyển máy này sang "bị thay": ghi file đánh dấu, cổng `Superseded`, đóng mọi WebSocket
/// (sự kiện và luồng bản sao) với 4410.
pub(crate) fn supersede(state: &AppState, marker: &SupersededMarker) {
    if let Err(e) = write_marker(&state.data_dir, marker) {
        eprintln!("[pos-api] không ghi được file đánh dấu máy chính bị thay: {e}");
    }
    state.gate.set(GateState::Superseded);
    state.replica.set_conflict(None);
    state.hub.supersede_all();
    state.replica.supersede_all();
    eprintln!(
        "[pos-api] MAIN_SUPERSEDED: máy chính mới (kỷ nguyên {}) ở {}; máy này ngừng phục vụ",
        marker.epoch, marker.url
    );
}

/// Dò định kỳ khi đang chạy (dừng khi hub tắt hoặc khi máy đã bị thay).
pub(crate) fn start_periodic(
    state: &AppState,
    mode: GuardMode,
    every: Duration,
    timeout: Duration,
) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    let hub = Arc::clone(&state.hub);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = hub.closed() => break,
                _ = tokio::time::sleep(every) => {}
            }
            match state.gate.state() {
                GateState::Superseded => break,
                GateState::Maintenance => continue,
                GateState::Open => {}
            }
            let port = state.port.unwrap_or(0);
            let st = state.clone();
            let Ok(Some((own, keys))) =
                tokio::task::spawn_blocking(move || own_identity(&st, port)).await
            else {
                continue;
            };
            let outcome = tokio::select! {
                _ = hub.closed() => break,
                o = async {
                    let peers = probe(&mode, timeout).await;
                    let outcome = confirm_superseded(decide(&own, &peers), &keys, timeout).await;
                    (outcome, peers)
                } => o,
            };
            let (outcome, peers) = outcome;
            if let GuardOutcome::Superseded { url, epoch } = &outcome {
                if state.gate.state() == GateState::Maintenance {
                    // Đang khôi phục: kỷ nguyên có thể đổi, kiểm lại lần sau.
                    continue;
                }
                supersede(&state, &marker_for(&own, &peers, url, *epoch));
                break;
            }
            state.replica.set_conflict(conflict_of(&outcome));
        }
    })
}
