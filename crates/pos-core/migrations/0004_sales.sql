-- 0004: Bán hàng (ca, hoá đơn, trả hàng bán), khách hàng và công nợ khách.
-- Mọi bảng nghiệp vụ có 7 cột đồng bộ; trigger change_log được sinh trong db.rs.
-- Tiền là INTEGER VND trong 0..=1_000_000_000_000, trừ delta, shifts.expected_cash và
-- shifts.diff (có thể âm). Số lượng là phần nghìn đơn vị cơ bản (qty_milli của dòng hoá đơn
-- là phần nghìn của đơn vị bán).
-- Việc ép `sale.discount` có value NULL về 0 làm bằng Rust (db.rs) để có row_version HLC.

-- ===== Dựng lại stock_ledger để thêm các kind bán hàng =====
-- Giữ nguyên rowid (returns.rs sắp theo created_at DESC, rowid DESC). Không bảng nào có FK
-- trỏ vào stock_ledger nên DROP an toàn khi foreign_keys=ON. Bảng mới chưa có trigger nên
-- việc chép dữ liệu không sinh change_log; trigger được tạo lại sau migration.

CREATE TABLE stock_ledger_new (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    lot_id            TEXT REFERENCES lots(id),
    qty_delta_milli   INTEGER NOT NULL,
    value_delta       INTEGER NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN (
        'opening', 'purchase', 'purchase_return', 'purchase_cancel',
        'purchase_return_cancel', 'stocktake_adjust', 'cost_adjust',
        'sale', 'sale_return', 'sale_cancel', 'sale_return_cancel')),
    ref_type          TEXT,
    ref_id            TEXT,
    ref_line_id       TEXT,
    user_id           TEXT REFERENCES users(id),
    device_id         TEXT
);
INSERT INTO stock_ledger_new(rowid, id, store_id, created_at, updated_at, deleted_at,
    row_version, updated_by_device, product_id, lot_id, qty_delta_milli, value_delta, kind,
    ref_type, ref_id, ref_line_id, user_id, device_id)
SELECT rowid, id, store_id, created_at, updated_at, deleted_at,
    row_version, updated_by_device, product_id, lot_id, qty_delta_milli, value_delta, kind,
    ref_type, ref_id, ref_line_id, user_id, device_id
FROM stock_ledger;
DROP TABLE stock_ledger;
ALTER TABLE stock_ledger_new RENAME TO stock_ledger;
CREATE INDEX stock_ledger_product_idx ON stock_ledger(product_id);
CREATE INDEX stock_ledger_ref_idx ON stock_ledger(ref_type, ref_id);
CREATE INDEX stock_ledger_ref_line_idx ON stock_ledger(ref_line_id);

-- ===== Khách hàng và công nợ khách =====

CREATE TABLE customers (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    name              TEXT NOT NULL,
    phone             TEXT NOT NULL DEFAULT '',
    -- Chỉ chữ số của `phone`, để tra theo số điện thoại.
    phone_digits      TEXT NOT NULL DEFAULT '',
    address           TEXT NOT NULL DEFAULT '',
    note              TEXT NOT NULL DEFAULT '',
    debt_balance      INTEGER NOT NULL DEFAULT 0,
    search_text       TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX customers_code_uq ON customers(code) WHERE deleted_at IS NULL;
CREATE INDEX customers_phone_idx ON customers(phone_digits);
CREATE INDEX customers_search_idx ON customers(search_text, id);

CREATE TABLE customer_debt_ledger (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    customer_id       TEXT NOT NULL REFERENCES customers(id),
    delta             INTEGER NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN (
        'opening', 'sale', 'sale_return', 'payment', 'sale_cancel', 'sale_return_cancel')),
    ref_type          TEXT,
    ref_id            TEXT,
    note              TEXT NOT NULL DEFAULT ''
);
CREATE INDEX customer_debt_ledger_customer_idx ON customer_debt_ledger(customer_id);
CREATE INDEX customer_debt_ledger_ref_idx ON customer_debt_ledger(ref_type, ref_id);

-- ===== Ca bán hàng (theo két, tức theo thiết bị) =====

CREATE TABLE shifts (
    id                   TEXT PRIMARY KEY,
    store_id             TEXT NOT NULL,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL,
    deleted_at           TEXT,
    row_version          TEXT NOT NULL,
    updated_by_device    TEXT NOT NULL,
    device_id            TEXT NOT NULL REFERENCES devices(id),
    opened_by            TEXT REFERENCES users(id),
    opened_at            TEXT NOT NULL,
    opening_cash         INTEGER NOT NULL DEFAULT 0
        CHECK (opening_cash BETWEEN 0 AND 1000000000000),
    closed_by            TEXT REFERENCES users(id),
    closed_at            TEXT,
    -- Hai cột sau có thể âm.
    expected_cash        INTEGER,
    counted_cash         INTEGER
        CHECK (counted_cash IS NULL OR counted_cash BETWEEN 0 AND 1000000000000),
    diff                 INTEGER,
    handed_to_store_fund INTEGER NOT NULL DEFAULT 0
        CHECK (handed_to_store_fund BETWEEN 0 AND 1000000000000),
    note                 TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX shifts_open_uq ON shifts(device_id)
    WHERE closed_at IS NULL AND deleted_at IS NULL;
CREATE INDEX shifts_opened_at_idx ON shifts(opened_at);

-- ===== Hoá đơn =====

CREATE TABLE invoices (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    customer_id       TEXT REFERENCES customers(id),
    shift_id          TEXT NOT NULL REFERENCES shifts(id),
    device_id         TEXT NOT NULL REFERENCES devices(id),
    cashier_id        TEXT REFERENCES users(id),
    subtotal          INTEGER NOT NULL DEFAULT 0 CHECK (subtotal BETWEEN 0 AND 1000000000000),
    discount          INTEGER NOT NULL DEFAULT 0 CHECK (discount BETWEEN 0 AND 1000000000000),
    discount_pct      INTEGER CHECK (discount_pct IS NULL OR discount_pct BETWEEN 0 AND 100),
    total             INTEGER NOT NULL DEFAULT 0 CHECK (total BETWEEN 0 AND 1000000000000),
    paid_cash         INTEGER NOT NULL DEFAULT 0 CHECK (paid_cash BETWEEN 0 AND 1000000000000),
    paid_transfer     INTEGER NOT NULL DEFAULT 0
        CHECK (paid_transfer BETWEEN 0 AND 1000000000000),
    change_amount     INTEGER NOT NULL DEFAULT 0
        CHECK (change_amount BETWEEN 0 AND 1000000000000),
    debt_amount       INTEGER NOT NULL DEFAULT 0
        CHECK (debt_amount BETWEEN 0 AND 1000000000000),
    status            TEXT NOT NULL DEFAULT 'completed'
        CHECK (status IN ('completed', 'cancelled')),
    note              TEXT NOT NULL DEFAULT '',
    cancelled_at      TEXT,
    cancelled_by      TEXT REFERENCES users(id),
    cancel_reason     TEXT
);
CREATE UNIQUE INDEX invoices_code_uq ON invoices(code) WHERE deleted_at IS NULL;
CREATE INDEX invoices_created_idx ON invoices(created_at);
CREATE INDEX invoices_customer_idx ON invoices(customer_id);
CREATE INDEX invoices_shift_idx ON invoices(shift_id);

-- Tên hàng, tên đơn vị và mã hàng chụp lại lúc bán để in lại đúng hoá đơn gốc.
CREATE TABLE invoice_lines (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    invoice_id        TEXT NOT NULL REFERENCES invoices(id),
    product_id        TEXT NOT NULL REFERENCES products(id),
    unit_id           TEXT NOT NULL REFERENCES product_units(id),
    sku               TEXT NOT NULL,
    product_name      TEXT NOT NULL,
    unit_name         TEXT NOT NULL,
    factor_milli      INTEGER NOT NULL CHECK (factor_milli >= 1),
    qty_milli         INTEGER NOT NULL CHECK (qty_milli > 0),
    base_qty_milli    INTEGER NOT NULL CHECK (base_qty_milli > 0),
    list_price        INTEGER NOT NULL DEFAULT 0 CHECK (list_price BETWEEN 0 AND 1000000000000),
    unit_price        INTEGER NOT NULL DEFAULT 0 CHECK (unit_price BETWEEN 0 AND 1000000000000),
    discount          INTEGER NOT NULL DEFAULT 0 CHECK (discount BETWEEN 0 AND 1000000000000),
    discount_pct      INTEGER CHECK (discount_pct IS NULL OR discount_pct BETWEEN 0 AND 100),
    line_total        INTEGER NOT NULL DEFAULT 0 CHECK (line_total BETWEEN 0 AND 1000000000000),
    -- Phần giảm giá cả đơn phân bổ vào dòng; net_total = line_total - alloc_discount.
    alloc_discount    INTEGER NOT NULL DEFAULT 0
        CHECK (alloc_discount BETWEEN 0 AND 1000000000000),
    net_total         INTEGER NOT NULL DEFAULT 0 CHECK (net_total BETWEEN 0 AND 1000000000000),
    cost_value        INTEGER NOT NULL DEFAULT 0 CHECK (cost_value BETWEEN 0 AND 1000000000000),
    scale_code        TEXT,
    sort              INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX invoice_lines_invoice_idx ON invoice_lines(invoice_id);
CREATE INDEX invoice_lines_product_idx ON invoice_lines(product_id);

-- lot_id NULL = hàng không theo lô, hoặc phần "không rõ lô". ledger_id không có FK vì
-- stock_ledger có thể phải dựng lại ở migration sau.
CREATE TABLE invoice_line_lots (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    line_id           TEXT NOT NULL REFERENCES invoice_lines(id),
    lot_id            TEXT REFERENCES lots(id),
    qty_milli_base    INTEGER NOT NULL CHECK (qty_milli_base > 0),
    cost_value        INTEGER NOT NULL DEFAULT 0 CHECK (cost_value BETWEEN 0 AND 1000000000000),
    ledger_id         TEXT NOT NULL
);
CREATE INDEX invoice_line_lots_line_idx ON invoice_line_lots(line_id);

-- ===== Trả hàng bán =====

CREATE TABLE sale_returns (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    invoice_id        TEXT NOT NULL REFERENCES invoices(id),
    customer_id       TEXT REFERENCES customers(id),
    refund_method     TEXT NOT NULL DEFAULT 'cash'
        CHECK (refund_method IN ('cash', 'transfer', 'debt')),
    total             INTEGER NOT NULL DEFAULT 0 CHECK (total BETWEEN 0 AND 1000000000000),
    refund_cash       INTEGER NOT NULL DEFAULT 0 CHECK (refund_cash BETWEEN 0 AND 1000000000000),
    refund_transfer   INTEGER NOT NULL DEFAULT 0
        CHECK (refund_transfer BETWEEN 0 AND 1000000000000),
    refund_debt       INTEGER NOT NULL DEFAULT 0 CHECK (refund_debt BETWEEN 0 AND 1000000000000),
    status            TEXT NOT NULL DEFAULT 'completed'
        CHECK (status IN ('completed', 'cancelled')),
    -- NULL = tiền hoàn đi từ quỹ cửa hàng.
    shift_id          TEXT REFERENCES shifts(id),
    device_id         TEXT REFERENCES devices(id),
    created_by        TEXT REFERENCES users(id),
    note              TEXT NOT NULL DEFAULT '',
    cancelled_at      TEXT,
    cancelled_by      TEXT REFERENCES users(id)
);
CREATE UNIQUE INDEX sale_returns_code_uq ON sale_returns(code) WHERE deleted_at IS NULL;
CREATE INDEX sale_returns_invoice_idx ON sale_returns(invoice_id);
CREATE INDEX sale_returns_customer_idx ON sale_returns(customer_id);
CREATE INDEX sale_returns_created_idx ON sale_returns(created_at);

CREATE TABLE sale_return_lines (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    return_id         TEXT NOT NULL REFERENCES sale_returns(id),
    invoice_line_id   TEXT NOT NULL REFERENCES invoice_lines(id),
    product_id        TEXT NOT NULL REFERENCES products(id),
    unit_id           TEXT NOT NULL REFERENCES product_units(id),
    qty_milli         INTEGER NOT NULL CHECK (qty_milli > 0),
    base_qty_milli    INTEGER NOT NULL CHECK (base_qty_milli > 0),
    amount            INTEGER NOT NULL DEFAULT 0 CHECK (amount BETWEEN 0 AND 1000000000000),
    cost_value        INTEGER NOT NULL DEFAULT 0 CHECK (cost_value BETWEEN 0 AND 1000000000000)
);
CREATE INDEX sale_return_lines_return_idx ON sale_return_lines(return_id);
CREATE INDEX sale_return_lines_invoice_line_idx ON sale_return_lines(invoice_line_id);

-- ===== Giữ mã hoá đơn (VietQR) =====
-- Cục bộ, không đồng bộ (như doc_sequences): mã HD giữ trước cho một id hoá đơn do client sinh.
CREATE TABLE doc_code_reservations (
    ref_id     TEXT PRIMARY KEY,
    code       TEXT NOT NULL,
    created_at TEXT NOT NULL
);

-- ===== Sổ quỹ theo ca =====
-- cash_entries.shift_id (từ 0003) không có FK; thêm FK phải dựng lại bảng nên chỉ thêm index,
-- việc kiểm tra ca nằm ở tầng Rust. `created_by` (người lập phiếu) cho sổ quỹ; phiếu của M2
-- để NULL.
ALTER TABLE cash_entries ADD COLUMN created_by TEXT REFERENCES users(id);
CREATE INDEX cash_entries_shift_idx ON cash_entries(shift_id, entry_date);
CREATE INDEX cash_entries_date_idx ON cash_entries(entry_date);
