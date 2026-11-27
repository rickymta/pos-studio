-- M5: chống ghi trùng khi điện thoại gửi lại request bị đứt giữa chừng (A10).

-- Cục bộ, không đồng bộ (R4): mỗi `request_id` (UUID do client sinh) đã áp dụng cho thao tác
-- `kind` trên chứng từ `doc_id`. Gửi lại cùng id thì trả chứng từ hiện tại, không ghi thêm.
-- Giữ 7 ngày (`prune_applied_requests` khi khởi động server); không có ý nghĩa khi khôi phục
-- bản sao lưu.
CREATE TABLE applied_requests (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL,
    doc_id     TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX applied_requests_created_at ON applied_requests(created_at);
