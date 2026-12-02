-- M7: an toàn dữ liệu (sao lưu, máy dự phòng). Chỉ bảng cục bộ, không đồng bộ (R4): không có
-- bộ ba `id` + `row_version` + `updated_by_device` nên không có trigger `change_log` / sự kiện.
-- Cài đặt mới (`backup`, `standby`, `main_epoch`) nằm trong `settings` (đồng bộ).

-- Thế hệ CSDL: chuỗi ngẫu nhiên, đổi khi khôi phục bản sao lưu hoặc nâng máy dự phòng. Máy dự
-- phòng so thế hệ của mình với máy chính để biết phải chụp lại toàn bộ.
CREATE TABLE db_identity (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    generation TEXT NOT NULL,
    created_at TEXT NOT NULL
);
INSERT INTO db_identity(id, generation, created_at)
    VALUES (1, lower(hex(randomblob(16))), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

-- Vị trí của bản sao (chỉ có dòng trên máy dự phòng): thế hệ CSDL nguồn, `seq` `change_log` đã
-- áp, và định nghĩa chỉ mục UNIQUE đã gỡ (tạo lại khi nâng).
CREATE TABLE replica_state (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    source_generation   TEXT NOT NULL,
    last_seq            INTEGER NOT NULL,
    consistent          INTEGER NOT NULL,
    applied_at          TEXT NOT NULL,
    source_url          TEXT,
    unique_indexes_json TEXT NOT NULL DEFAULT '[]'
);

-- Máy chính theo dõi máy dự phòng: `seq` đã xác nhận và các mốc kết nối.
CREATE TABLE replica_peers (
    device_id       TEXT PRIMARY KEY,
    acked_seq       INTEGER NOT NULL DEFAULT 0,
    acked_at        TEXT,
    connected_at    TEXT,
    disconnected_at TEXT,
    snapshot_at     TEXT
);

-- Nhật ký các lần sao lưu trên máy này (bản tự động gần nhất, lỗi gần nhất).
CREATE TABLE backup_runs (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    started_at  TEXT NOT NULL,
    finished_at TEXT,
    file_name   TEXT,
    size_bytes  INTEGER,
    ok          INTEGER NOT NULL DEFAULT 0,
    error       TEXT
);
CREATE INDEX backup_runs_kind_started_idx ON backup_runs(kind, started_at);
