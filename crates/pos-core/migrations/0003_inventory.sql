-- 0003: Kho (lô, sổ kho, số dư, giá vốn), nhập / trả NCC / kiểm kho, công nợ NCC, sổ quỹ.
-- Mọi bảng có 7 cột đồng bộ; trigger change_log được sinh trong db.rs.
-- Tiền là INTEGER VND trong 0..=1_000_000_000_000, trừ value_delta, delta và
-- product_cost.value (có thể âm). Số lượng là phần nghìn đơn vị cơ bản.
-- kind của stock_ledger chưa gồm các kind bán hàng: M3 thêm bằng migration riêng.

-- ===== Lô và sổ kho =====

CREATE TABLE lots (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    lot_no            TEXT,
    expiry_date       TEXT NOT NULL
);
CREATE UNIQUE INDEX lots_uq ON lots(product_id, COALESCE(lot_no, ''), expiry_date)
    WHERE deleted_at IS NULL;
CREATE INDEX lots_product_idx ON lots(product_id);
CREATE INDEX lots_expiry_idx ON lots(expiry_date);

CREATE TABLE stock_ledger (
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
        'purchase_return_cancel', 'stocktake_adjust', 'cost_adjust')),
    ref_type          TEXT,
    ref_id            TEXT,
    ref_line_id       TEXT,
    user_id           TEXT REFERENCES users(id),
    device_id         TEXT
);
CREATE INDEX stock_ledger_product_idx ON stock_ledger(product_id);
CREATE INDEX stock_ledger_ref_idx ON stock_ledger(ref_type, ref_id);

CREATE TABLE stock_lots (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    lot_id            TEXT REFERENCES lots(id),
    qty_milli         INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX stock_lots_uq ON stock_lots(product_id, COALESCE(lot_id, ''))
    WHERE deleted_at IS NULL;
CREATE INDEX stock_lots_product_idx ON stock_lots(product_id);

CREATE TABLE product_cost (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    qty_milli         INTEGER NOT NULL DEFAULT 0,
    value             INTEGER NOT NULL DEFAULT 0,
    last_unit_cost    INTEGER NOT NULL DEFAULT 0
        CHECK (last_unit_cost BETWEEN 0 AND 1000000000000)
);
CREATE UNIQUE INDEX product_cost_uq ON product_cost(product_id) WHERE deleted_at IS NULL;

-- ===== Công nợ NCC =====

CREATE TABLE supplier_debt_ledger (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    supplier_id       TEXT NOT NULL REFERENCES suppliers(id),
    delta             INTEGER NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN (
        'opening', 'purchase', 'purchase_return', 'payment', 'purchase_cancel',
        'purchase_return_cancel')),
    ref_type          TEXT,
    ref_id            TEXT,
    note              TEXT NOT NULL DEFAULT ''
);
CREATE INDEX supplier_debt_ledger_supplier_idx ON supplier_debt_ledger(supplier_id);
CREATE INDEX supplier_debt_ledger_ref_idx ON supplier_debt_ledger(ref_type, ref_id);

-- ===== Phiếu nhập =====

CREATE TABLE purchase_orders (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    -- NULL = phiếu nháp chưa chọn NCC (bắt buộc khi còn nợ lúc hoàn thành).
    supplier_id       TEXT REFERENCES suppliers(id),
    status            TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'completed', 'cancelled')),
    subtotal          INTEGER NOT NULL DEFAULT 0 CHECK (subtotal BETWEEN 0 AND 1000000000000),
    discount          INTEGER NOT NULL DEFAULT 0 CHECK (discount BETWEEN 0 AND 1000000000000),
    total             INTEGER NOT NULL DEFAULT 0 CHECK (total BETWEEN 0 AND 1000000000000),
    paid              INTEGER NOT NULL DEFAULT 0 CHECK (paid BETWEEN 0 AND 1000000000000),
    paid_method       TEXT CHECK (paid_method IN ('cash', 'transfer')),
    debt              INTEGER NOT NULL DEFAULT 0 CHECK (debt BETWEEN 0 AND 1000000000000),
    note              TEXT NOT NULL DEFAULT '',
    created_by        TEXT REFERENCES users(id),
    completed_at      TEXT
);
CREATE UNIQUE INDEX purchase_orders_code_uq ON purchase_orders(code) WHERE deleted_at IS NULL;
CREATE INDEX purchase_orders_supplier_idx ON purchase_orders(supplier_id);

CREATE TABLE purchase_order_lines (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    order_id          TEXT NOT NULL REFERENCES purchase_orders(id),
    product_id        TEXT NOT NULL REFERENCES products(id),
    unit_id           TEXT NOT NULL REFERENCES product_units(id),
    qty_milli         INTEGER NOT NULL CHECK (qty_milli > 0),
    unit_price        INTEGER NOT NULL DEFAULT 0 CHECK (unit_price BETWEEN 0 AND 1000000000000),
    discount          INTEGER NOT NULL DEFAULT 0 CHECK (discount BETWEEN 0 AND 1000000000000),
    line_total        INTEGER NOT NULL DEFAULT 0 CHECK (line_total BETWEEN 0 AND 1000000000000),
    lot_no            TEXT,
    expiry_date       TEXT,
    sort              INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX purchase_order_lines_order_idx ON purchase_order_lines(order_id);
CREATE INDEX purchase_order_lines_product_idx ON purchase_order_lines(product_id);

-- ===== Trả hàng NCC =====

CREATE TABLE purchase_returns (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    supplier_id       TEXT NOT NULL REFERENCES suppliers(id),
    purchase_order_id TEXT REFERENCES purchase_orders(id),
    refund_method     TEXT NOT NULL DEFAULT 'debt'
        CHECK (refund_method IN ('debt', 'cash', 'transfer')),
    status            TEXT NOT NULL DEFAULT 'completed'
        CHECK (status IN ('completed', 'cancelled')),
    total             INTEGER NOT NULL DEFAULT 0 CHECK (total BETWEEN 0 AND 1000000000000),
    note              TEXT NOT NULL DEFAULT '',
    created_by        TEXT REFERENCES users(id)
);
CREATE UNIQUE INDEX purchase_returns_code_uq ON purchase_returns(code) WHERE deleted_at IS NULL;
CREATE INDEX purchase_returns_supplier_idx ON purchase_returns(supplier_id);
CREATE INDEX purchase_returns_order_idx ON purchase_returns(purchase_order_id);

CREATE TABLE purchase_return_lines (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    return_id         TEXT NOT NULL REFERENCES purchase_returns(id),
    product_id        TEXT NOT NULL REFERENCES products(id),
    unit_id           TEXT NOT NULL REFERENCES product_units(id),
    lot_id            TEXT REFERENCES lots(id),
    qty_milli         INTEGER NOT NULL CHECK (qty_milli > 0),
    unit_price        INTEGER NOT NULL DEFAULT 0 CHECK (unit_price BETWEEN 0 AND 1000000000000),
    line_total        INTEGER NOT NULL DEFAULT 0 CHECK (line_total BETWEEN 0 AND 1000000000000),
    base_qty_milli    INTEGER NOT NULL CHECK (base_qty_milli > 0),
    cost_value        INTEGER NOT NULL DEFAULT 0 CHECK (cost_value BETWEEN 0 AND 1000000000000)
);
CREATE INDEX purchase_return_lines_return_idx ON purchase_return_lines(return_id);
CREATE INDEX purchase_return_lines_product_idx ON purchase_return_lines(product_id);

-- ===== Kiểm kho =====

CREATE TABLE stocktakes (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'counting'
        CHECK (status IN ('counting', 'balanced', 'cancelled')),
    category_id       TEXT REFERENCES categories(id),
    scope_note        TEXT NOT NULL DEFAULT '',
    created_by        TEXT REFERENCES users(id),
    balanced_at       TEXT
);
CREATE UNIQUE INDEX stocktakes_code_uq ON stocktakes(code) WHERE deleted_at IS NULL;

CREATE TABLE stocktake_lines (
    id                         TEXT PRIMARY KEY,
    store_id                   TEXT NOT NULL,
    created_at                 TEXT NOT NULL,
    updated_at                 TEXT NOT NULL,
    deleted_at                 TEXT,
    row_version                TEXT NOT NULL,
    updated_by_device          TEXT NOT NULL,
    stocktake_id               TEXT NOT NULL REFERENCES stocktakes(id),
    product_id                 TEXT NOT NULL REFERENCES products(id),
    lot_id                     TEXT REFERENCES lots(id),
    -- Lô chưa tồn tại trong `lots` (đếm thấy lô mới): ghi số lô và hạn để tạo lúc cân bằng.
    lot_no                     TEXT,
    expiry_date                TEXT,
    -- NULL = chưa đếm.
    counted_qty_milli          INTEGER CHECK (counted_qty_milli IS NULL OR counted_qty_milli >= 0),
    counted_at                 TEXT,
    system_qty_at_count_milli  INTEGER
);
CREATE UNIQUE INDEX stocktake_lines_uq ON stocktake_lines(
    stocktake_id, product_id, COALESCE(lot_id, ''), COALESCE(lot_no, ''), COALESCE(expiry_date, ''))
    WHERE deleted_at IS NULL;
CREATE INDEX stocktake_lines_product_idx ON stocktake_lines(product_id);

-- ===== Sổ quỹ =====

CREATE TABLE cash_entries (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    code              TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('receipt', 'payment')),
    method            TEXT NOT NULL CHECK (method IN ('cash', 'transfer')),
    amount            INTEGER NOT NULL CHECK (amount BETWEEN 0 AND 1000000000000),
    category          TEXT NOT NULL,
    ref_type          TEXT,
    ref_id            TEXT,
    partner_type      TEXT,
    partner_id        TEXT,
    -- NULL = quỹ cửa hàng; M3 gắn ca.
    shift_id          TEXT,
    note              TEXT NOT NULL DEFAULT '',
    entry_date        TEXT NOT NULL
);
CREATE UNIQUE INDEX cash_entries_code_uq ON cash_entries(code) WHERE deleted_at IS NULL;
CREATE INDEX cash_entries_ref_idx ON cash_entries(ref_type, ref_id);
