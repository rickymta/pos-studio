//! Máy dự phòng (spec 11.2, M7): bản sao đầy đủ của CSDL máy chính, kéo theo `change_log`.
//!
//! - [`batch`] (máy chính, chỉ đọc): kế hoạch đồng bộ cho một vị trí của bản sao — ảnh chụp toàn
//!   bộ, đã kịp, hoặc một lô **tới đầu** `change_log` (V7) đọc trong **một** giao dịch đọc;
//! - [`apply`] (máy dự phòng): [`ReplicaDb`] — cài ảnh chụp (bỏ trigger `change_log` và chỉ mục
//!   UNIQUE phụ, V8), áp lô idempotent;
//! - [`promote`]: nâng bản sao thành CSDL máy chính (dựng lại chỉ mục / trigger / FTS, kỷ nguyên
//!   mới, số chứng từ nhảy, kiểm toàn vẹn), xác thực chủ trên bản sao.
//!
//! Không biết mạng: tầng API truyền lô / ảnh chụp qua WebSocket.

pub mod apply;
pub mod batch;
pub mod peers;
pub mod promote;
pub mod standby;

pub use apply::{ReplicaDb, ReplicaState, is_safe_image_id};
pub use batch::{
    Batch, ChangeRow, ClientPos, MAX_BATCH_ROWS, Plan, SnapshotInfo, SqlValue, TableRows, head_seq,
    open_source, plan, plan_with_limit, write_snapshot,
};
pub use promote::{
    PromoteInput, PromoteReport, is_promoted_by, promote, resume_promote, verify_owner,
};

/// Tên file CSDL của bản sao trong thư mục máy dự phòng.
pub const REPLICA_DB_FILE: &str = "pos.db";
