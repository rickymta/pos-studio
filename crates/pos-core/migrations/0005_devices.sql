-- M4: ghép nối thiết bị và hiện diện.

-- Cục bộ, không đồng bộ (R4): mã ghép nối 6 số đang hiệu lực (mỗi lúc tối đa một mã, sống 5 phút).
CREATE TABLE pairing_codes (
    code              TEXT PRIMARY KEY,
    created_by        TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    expires_at        TEXT NOT NULL,
    failures          INTEGER NOT NULL DEFAULT 0,
    replace_device_id TEXT
);

-- Cục bộ: địa chỉ IP và bản ứng dụng ghi lúc thiết bị mở kết nối sự kiện.
ALTER TABLE device_presence ADD COLUMN last_ip TEXT;
ALTER TABLE device_presence ADD COLUMN app_version TEXT;

-- Bảng đồng bộ: thời điểm ghép nối (hoặc ghép lại) gần nhất; NULL nghĩa là `created_at`
-- (thiết bị chính do setup tạo không ghi cột này). Trigger `change_log` được sinh
-- lại sau migration; bỏ trigger cũ trước khi điền dòng cũ để không ghi `change_log` thừa
-- (cột mới suy ra được từ `created_at` trên mọi máy).
DROP TRIGGER IF EXISTS devices_cl_upd;
ALTER TABLE devices ADD COLUMN paired_at TEXT;
UPDATE devices SET paired_at = created_at WHERE paired_at IS NULL;
