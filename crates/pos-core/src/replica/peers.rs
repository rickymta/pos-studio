//! Vị trí của máy dự phòng trên máy chính: bảng **cục bộ** `replica_peers` (không trigger, không
//! đồng bộ). Ghi trên kết nối ghi của máy chính, ngoài giao dịch (mỗi lệnh một dòng).

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::CoreError;
use crate::ids::now_utc;

/// Một dòng `replica_peers`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Peer {
    pub device_id: String,
    pub acked_seq: i64,
    pub acked_at: Option<String>,
    pub connected_at: Option<String>,
    pub disconnected_at: Option<String>,
    pub snapshot_at: Option<String>,
}

fn ensure(conn: &Connection, device_id: &str) -> Result<(), CoreError> {
    conn.execute(
        "INSERT OR IGNORE INTO replica_peers(device_id) VALUES (?1)",
        [device_id],
    )?;
    Ok(())
}

/// Luồng vừa mở.
pub fn connected(conn: &Connection, device_id: &str) -> Result<(), CoreError> {
    ensure(conn, device_id)?;
    conn.execute(
        "UPDATE replica_peers SET connected_at = ?1, disconnected_at = NULL WHERE device_id = ?2",
        params![now_utc(), device_id],
    )?;
    Ok(())
}

/// Luồng vừa đóng.
pub fn disconnected(conn: &Connection, device_id: &str) -> Result<(), CoreError> {
    ensure(conn, device_id)?;
    conn.execute(
        "UPDATE replica_peers SET disconnected_at = ?1 WHERE device_id = ?2",
        params![now_utc(), device_id],
    )?;
    Ok(())
}

/// Bản sao đã xác nhận tới `seq`.
pub fn acked(conn: &Connection, device_id: &str, seq: i64) -> Result<(), CoreError> {
    ensure(conn, device_id)?;
    conn.execute(
        "UPDATE replica_peers SET acked_seq = ?1, acked_at = ?2 WHERE device_id = ?3",
        params![seq, now_utc(), device_id],
    )?;
    Ok(())
}

/// Vừa gửi xong một ảnh chụp toàn bộ.
pub fn snapshotted(conn: &Connection, device_id: &str) -> Result<(), CoreError> {
    ensure(conn, device_id)?;
    conn.execute(
        "UPDATE replica_peers SET snapshot_at = ?1 WHERE device_id = ?2",
        params![now_utc(), device_id],
    )?;
    Ok(())
}

/// Dòng của thiết bị (`None` khi chưa từng nối).
pub fn get(conn: &Connection, device_id: &str) -> Result<Option<Peer>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT device_id, acked_seq, acked_at, connected_at, disconnected_at, snapshot_at \
             FROM replica_peers WHERE device_id = ?1",
            [device_id],
            |r| {
                Ok(Peer {
                    device_id: r.get(0)?,
                    acked_seq: r.get(1)?,
                    acked_at: r.get(2)?,
                    connected_at: r.get(3)?,
                    disconnected_at: r.get(4)?,
                    snapshot_at: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// Tên thiết bị (`None` khi không có).
pub fn device_name(conn: &Connection, device_id: &str) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row("SELECT name FROM devices WHERE id = ?1", [device_id], |r| {
            r.get(0)
        })
        .optional()?)
}

/// `changed_at` của dòng `change_log` đầu tiên sau `acked_seq` (`None` khi đã kịp).
pub fn first_unacked_at(conn: &Connection, acked_seq: i64) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT changed_at FROM change_log WHERE seq > ?1 ORDER BY seq LIMIT 1",
            [acked_seq],
            |r| r.get(0),
        )
        .optional()?)
}
