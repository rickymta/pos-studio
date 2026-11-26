-- 0002: tìm kiếm không dấu cho hàng hoá và nhà cung cấp.

-- Bảng FTS5 cục bộ (không có cột đồng bộ nên không có trigger change_log); được
-- products::create/update/delete giữ đồng bộ. `search_text` đã được chuẩn hoá bằng
-- text::normalize_search nên tokenizer chỉ cần tách từ.
CREATE VIRTUAL TABLE product_search USING fts5(
    product_id UNINDEXED,
    search_text,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO product_search(product_id, search_text)
    SELECT id, search_text FROM products WHERE deleted_at IS NULL;

CREATE INDEX products_search_text_idx ON products(search_text, id) WHERE deleted_at IS NULL;

-- Nhà cung cấp tìm theo search_text (tên + mã + điện thoại, đã bỏ dấu). Việc điền cho các dòng
-- có sẵn do db.rs làm ngay sau script này (cần normalize_search); gỡ trigger cập nhật để việc
-- điền không sinh change_log, trigger được sinh lại sau migration.
ALTER TABLE suppliers ADD COLUMN search_text TEXT NOT NULL DEFAULT '';
DROP TRIGGER IF EXISTS suppliers_cl_upd;
