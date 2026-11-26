-- 0001: Hệ thống + Hàng hoá.
-- Mọi bảng đồng bộ có 7 cột chung: id, store_id, created_at, updated_at, deleted_at,
-- row_version, updated_by_device. Trigger change_log được sinh trong db.rs.
-- Bảng cục bộ (không đồng bộ, không trigger): sessions, change_log, schema_migrations,
-- doc_sequences, device_presence, login_attempts.

CREATE TABLE schema_migrations (
    version    INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL
);

-- ===== Hệ thống =====

CREATE TABLE settings (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    key               TEXT NOT NULL,
    value_json        TEXT NOT NULL
);
CREATE UNIQUE INDEX settings_key_uq ON settings(key) WHERE deleted_at IS NULL;

CREATE TABLE roles (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    name              TEXT NOT NULL,
    is_builtin        INTEGER NOT NULL DEFAULT 0 CHECK (is_builtin IN (0, 1)),
    code              TEXT
);
CREATE UNIQUE INDEX roles_name_uq ON roles(name COLLATE NOCASE) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX roles_code_uq ON roles(code) WHERE code IS NOT NULL AND deleted_at IS NULL;

CREATE TABLE role_permissions (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    role_id           TEXT NOT NULL REFERENCES roles(id),
    permission        TEXT NOT NULL,
    value             INTEGER
);
CREATE UNIQUE INDEX role_permissions_uq ON role_permissions(role_id, permission)
    WHERE deleted_at IS NULL;

CREATE TABLE users (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    username          TEXT NOT NULL,
    display_name      TEXT NOT NULL,
    password_hash     TEXT NOT NULL,
    pin_hash          TEXT,
    role_id           TEXT NOT NULL REFERENCES roles(id),
    active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
);
CREATE UNIQUE INDEX users_username_uq ON users(username COLLATE NOCASE) WHERE deleted_at IS NULL;

CREATE TABLE devices (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    name              TEXT NOT NULL,
    kind              TEXT NOT NULL CHECK (kind IN ('main', 'counter', 'mobile')),
    token_hash        TEXT NOT NULL,
    revoked_at        TEXT
);

-- Cục bộ, không đồng bộ: lần cuối mỗi thiết bị hoạt động (không ghi change_log).
CREATE TABLE device_presence (
    device_id    TEXT PRIMARY KEY,
    last_seen_at TEXT NOT NULL
);
CREATE UNIQUE INDEX devices_token_uq ON devices(token_hash);

-- Cục bộ, không đồng bộ: đếm lần đăng nhập sai theo (thiết bị, tên đăng nhập).
CREATE TABLE login_attempts (
    device_id    TEXT NOT NULL,
    username     TEXT NOT NULL,
    failures     INTEGER NOT NULL,
    locked_until TEXT,
    PRIMARY KEY (device_id, username)
);

CREATE TABLE sessions (
    id           TEXT PRIMARY KEY,
    user_id      TEXT NOT NULL REFERENCES users(id),
    device_id    TEXT NOT NULL REFERENCES devices(id),
    token_hash   TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    expires_at   TEXT NOT NULL
);
CREATE UNIQUE INDEX sessions_token_uq ON sessions(token_hash);
CREATE INDEX sessions_user_idx ON sessions(user_id);

CREATE TABLE audit_log (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    user_id           TEXT,
    action            TEXT NOT NULL,
    entity_type       TEXT,
    entity_id         TEXT,
    before_json       TEXT,
    after_json        TEXT
);
CREATE INDEX audit_log_created_idx ON audit_log(created_at);

CREATE TABLE change_log (
    seq                 INTEGER PRIMARY KEY AUTOINCREMENT,
    table_name          TEXT NOT NULL,
    row_id              TEXT NOT NULL,
    op                  TEXT NOT NULL CHECK (op IN ('insert', 'update')),
    changed_fields_json TEXT,
    row_version         TEXT NOT NULL,
    changed_at          TEXT NOT NULL,
    device_id           TEXT NOT NULL
);

CREATE TABLE doc_sequences (
    prefix     TEXT PRIMARY KEY,
    next_value INTEGER NOT NULL CHECK (next_value >= 1)
);

-- ===== Hàng hoá =====

CREATE TABLE industries (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    name              TEXT NOT NULL,
    sort              INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE categories (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    industry_id       TEXT NOT NULL REFERENCES industries(id),
    parent_id         TEXT REFERENCES categories(id),
    name              TEXT NOT NULL,
    sort              INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX categories_industry_idx ON categories(industry_id);
CREATE INDEX categories_parent_idx ON categories(parent_id);

CREATE TABLE suppliers (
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
    address           TEXT NOT NULL DEFAULT '',
    tax_code          TEXT,
    note              TEXT NOT NULL DEFAULT '',
    debt_balance      INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX suppliers_code_uq ON suppliers(code) WHERE deleted_at IS NULL;

CREATE TABLE products (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    sku               TEXT NOT NULL,
    name              TEXT NOT NULL,
    search_text       TEXT NOT NULL DEFAULT '',
    category_id       TEXT REFERENCES categories(id),
    brand             TEXT,
    base_unit         TEXT NOT NULL,
    track_lot         INTEGER NOT NULL DEFAULT 0 CHECK (track_lot IN (0, 1)),
    is_weighed        INTEGER NOT NULL DEFAULT 0 CHECK (is_weighed IN (0, 1)),
    scale_plu         TEXT,
    min_stock_milli   INTEGER NOT NULL DEFAULT 0 CHECK (min_stock_milli >= 0),
    description       TEXT NOT NULL DEFAULT '',
    active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
);
CREATE UNIQUE INDEX products_sku_uq ON products(sku COLLATE NOCASE) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX products_scale_plu_uq ON products(scale_plu)
    WHERE scale_plu IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX products_category_idx ON products(category_id);

CREATE TABLE product_units (
    id                    TEXT PRIMARY KEY,
    store_id              TEXT NOT NULL,
    created_at            TEXT NOT NULL,
    updated_at            TEXT NOT NULL,
    deleted_at            TEXT,
    row_version           TEXT NOT NULL,
    updated_by_device     TEXT NOT NULL,
    product_id            TEXT NOT NULL REFERENCES products(id),
    name                  TEXT NOT NULL,
    factor_milli          INTEGER NOT NULL CHECK (factor_milli >= 1),
    sale_price            INTEGER NOT NULL DEFAULT 0
        CHECK (sale_price BETWEEN 0 AND 1000000000000),
    last_purchase_price   INTEGER NOT NULL DEFAULT 0
        CHECK (last_purchase_price BETWEEN 0 AND 1000000000000),
    for_purchase          INTEGER NOT NULL DEFAULT 1 CHECK (for_purchase IN (0, 1)),
    for_sale              INTEGER NOT NULL DEFAULT 1 CHECK (for_sale IN (0, 1)),
    is_default_purchase   INTEGER NOT NULL DEFAULT 0 CHECK (is_default_purchase IN (0, 1)),
    is_default_sale       INTEGER NOT NULL DEFAULT 0 CHECK (is_default_sale IN (0, 1)),
    sort                  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX product_units_product_idx ON product_units(product_id);

CREATE TABLE product_barcodes (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    barcode           TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    unit_id           TEXT NOT NULL REFERENCES product_units(id)
);
CREATE UNIQUE INDEX product_barcodes_uq ON product_barcodes(barcode) WHERE deleted_at IS NULL;
CREATE INDEX product_barcodes_product_idx ON product_barcodes(product_id);

CREATE TABLE product_images (
    id                TEXT PRIMARY KEY,
    store_id          TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    deleted_at        TEXT,
    row_version       TEXT NOT NULL,
    updated_by_device TEXT NOT NULL,
    product_id        TEXT NOT NULL REFERENCES products(id),
    file_name         TEXT NOT NULL,
    sort              INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX product_images_product_idx ON product_images(product_id);
