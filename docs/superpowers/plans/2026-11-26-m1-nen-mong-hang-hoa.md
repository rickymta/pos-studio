# M1 — Nền móng & hàng hoá: Kế hoạch triển khai

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Cài POS Studio trên một máy (chế độ máy chính), tạo cửa hàng và tài khoản chủ, đăng nhập, quản lý người dùng / vai trò và toàn bộ danh mục hàng hoá (ngành hàng, danh mục, NCC, sản phẩm, đơn vị tính, mã vạch, ảnh, tìm kiếm), qua API HTTP có phân quyền.

**Architecture:** Cargo workspace gồm `pos-core` (nghiệp vụ + SQLite, không biết HTTP/Tauri), `pos-api` (axum: auth, quyền, DTO, OpenAPI, binary `pos-server` chạy không cần Tauri) và `src-tauri` (vỏ mỏng: chọn chế độ, khởi động server nhúng khi là máy chính). React gọi dữ liệu **chỉ** qua HTTP (`src/lib/api`), gọi thiết bị qua `src/lib/native`. Trong lúc phát triển: chạy `pos-server` + `vite` trên trình duyệt.

**Tech Stack:** Rust edition 2024, rusqlite 0.43 `bundled`, uuid 1.29 (`v7`), argon2 0.6, axum 0.8, tower-http (cors), utoipa 5, image (thu nhỏ ảnh), Tauri 2.12; React 19, TypeScript 6, Vite 8, Tailwind 4, radix-ui, lucide-react, zustand 5, @tanstack/react-query 5, @tanstack/react-virtual 3, react-router 7, openapi-typescript, vitest 5 + jsdom + @testing-library/react; pnpm.

**Spec:** [../specs/2026-11-26-pos-studio-design.md](../specs/2026-11-26-pos-studio-design.md) — mục 3, 5.2–5.5, 6.1, 6.2 (phần Hệ thống, Hàng hoá), 7.2, 7.9, 8, 9.1, 9.2 (Hàng hoá, Cài đặt người dùng). Lộ trình: [2026-11-26-roadmap.md](2026-11-26-roadmap.md).

## Global Constraints

- Workspace lints: `unsafe_code = "forbid"`, clippy `all = warn`; `rustfmt.toml` và `eslint.config.js` sao theo `H:\Work\curl-studio`.
- Khoá chính: UUID v7, kiểu `TEXT`.
- Mọi bảng nghiệp vụ có đủ: `id, store_id, created_at, updated_at, deleted_at, row_version, updated_by_device`. Thời gian là UTC ISO-8601 có mili-giây (`2026-11-26T08:15:30.123Z`).
- Tiền là `INTEGER` VND, nằm trong khoảng `0..=1_000_000_000_000`. Số lượng là `INTEGER` theo phần nghìn đơn vị cơ bản; `factor_milli` của đơn vị cơ bản bằng `1000`.
- Xoá chỉ là xoá mềm (`deleted_at`). Mọi danh sách mặc định bỏ qua dòng đã xoá.
- Có trigger `change_log` trên mọi bảng nghiệp vụ. Các bảng `sessions`, `change_log`, `schema_migrations` không có trigger.
- Header của request: `X-Pos-Api-Version: 1`, `X-Device-Token: <token>`, `Authorization: Bearer <session_token>`. `API_VERSION = "1"`.
- Lỗi trả về dạng `{ "code": "...", "message": "<tiếng Việt>", "details"?: {...} }`. Bảng mã lỗi ở Task 1; không tự đặt mã mới ngoài bảng đó trừ khi task ghi rõ.
- Cổng mặc định của máy chính: `47615`. Phiên đăng nhập hết hạn sau **12 giờ** không dùng.
- Ảnh: tối đa **10 MB** khi tải lên. Lưu JPEG chất lượng 85, bản `full` cạnh dài tối đa **1024 px**, bản `thumb` tối đa **256 px**, nằm trong thư mục `<data_dir>/images/`.
- Giao diện chỉ có tiếng Việt, mọi chuỗi gom trong `src/locales/vi.ts`. Tiền hiển thị dạng `1.234.000đ`, ngày dạng `dd/MM/yyyy`.
- Typecheck frontend bằng `pnpm typecheck` (`tsc -p tsconfig.app.json --noEmit`), **không** dùng `tsc -p .`.
- Commit message tiếng Việt, kiểu `feat(core): …`, cuối message có dòng `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Tìm hàng tiếng Việt không dấu, gõ dở, khác hoa thường.** Gõ `sua ong tho`, `SỮA ÔNG`, `đuong` phải tìm ra "Sữa Ông Thọ" / "Đường Biên Hoà". Test nằm ở Task 6.
2. **Mã vạch UPC-A 12 số và EAN-13 có số 0 ở đầu là cùng một mã.** Máy quét có thể đọc ra `036000291452` hoặc `0036000291452`, cả hai đều phải tìm ra cùng sản phẩm. Ngoài ra, mã có khoảng trắng ở hai đầu được cắt bỏ trước khi lưu và trước khi tra. Test ở Task 6.
3. **Tải lên file không phải ảnh, ảnh hỏng hoặc quá 10 MB.** Phải trả `IMAGE_INVALID` / `IMAGE_TOO_LARGE`, không được làm sập server hay để lại file rác. Test ở Task 7.
4. **Người dùng bị khoá, hoặc bị đổi mật khẩu, khi đang có phiên.** Request kế tiếp phải bị trả `UNAUTHENTICATED` ngay. Test ở Task 3.
5. **Hai sản phẩm khác nhau cùng một mã vạch** (kể cả khi trùng giữa các đơn vị quy đổi) phải bị từ chối với `DUPLICATE_BARCODE`, kèm thông tin sản phẩm đang giữ mã. Ngược lại, mã của một sản phẩm đã xoá mềm thì được dùng lại. Test ở Task 6.

---

## Cấu trúc file

```
pos-studio/
  Cargo.toml  rustfmt.toml  package.json  pnpm-lock.yaml  vite.config.ts
  tsconfig.json  tsconfig.app.json  tsconfig.node.json  eslint.config.js  index.html
  contract/openapi.json                      # sinh từ pos-api, commit
  crates/pos-core/
    Cargo.toml
    migrations/0001_init.sql                 # bảng M1 (không gồm trigger)
    src/lib.rs
    src/error.rs        CoreError + code()/message()
    src/ids.rs          new_id(), now_utc()
    src/hlc.rs          Hlc
    src/db.rs           Db, WriteCtx, Stamp, migrations, sinh trigger change_log
    src/text.rs         normalize_search(), normalize_barcode()
    src/audit.rs        record()
    src/auth/{mod.rs, permission.rs, password.rs, setup.rs, session.rs, users.rs, roles.rs}
    src/catalog/{mod.rs, industries.rs, categories.rs, suppliers.rs, products.rs, search.rs, images.rs}
    src/store.rs        thông tin cửa hàng (settings)
    src/testing.rs      seeded_db() — feature "testing"
    tests/{db.rs, auth.rs, catalog_groups.rs, products.rs}
  crates/pos-api/
    Cargo.toml
    src/lib.rs          API_VERSION, AppState, build_router(), serve(), openapi()
    src/error.rs        ApiError (CoreError -> HTTP)
    src/extract.rs      Auth extractor, kiểm phiên bản
    src/routes/{health.rs, setup.rs, auth.rs, users.rs, roles.rs, store.rs, industries.rs, categories.rs, suppliers.rs, products.rs, images.rs}
    src/dto.rs          DTO + lọc trường theo quyền
    src/bin/pos-server.rs
    tests/{common/mod.rs, auth_api.rs, catalog_api.rs, images_api.rs, contract.rs}
  src-tauri/
    Cargo.toml  tauri.conf.json  capabilities/default.json
    src/{main.rs, lib.rs, device_config.rs}
  src/
    main.tsx  index.css
    locales/vi.ts
    lib/api/{client.ts, errors.ts, schema.d.ts (sinh), hooks.ts}
    lib/native.ts  lib/format.ts
    stores/session.ts
    hooks/useBarcodeScanner.ts
    app/{App.tsx, router.tsx, Layout.tsx, RequirePermission.tsx}
    features/setup/SetupPage.tsx
    features/auth/LoginPage.tsx
    features/catalog/{GroupsPage.tsx, SuppliersPage.tsx, ProductListPage.tsx, ProductForm.tsx, UnitsEditor.tsx, unitsModel.ts, ImagesTab.tsx}
    features/users/{UsersPage.tsx, RolesPage.tsx}
    features/settings/StoreSettingsPage.tsx
    (test cạnh file: *.test.ts / *.test.tsx)
```

---

### Task 1: Workspace, CSDL, ID, HLC, trigger `change_log`

**Files:**

- Create: `Cargo.toml`, `rustfmt.toml`, `.gitignore`, `crates/pos-core/Cargo.toml`, `crates/pos-core/src/{lib.rs,error.rs,ids.rs,hlc.rs,db.rs}`, `crates/pos-core/src/auth/{mod.rs,permission.rs}`, `crates/pos-core/migrations/0001_init.sql`
- Test: `crates/pos-core/tests/db.rs`

**Interfaces:**

- Produces:
  - `pos_core::ids::new_id() -> String` (UUID v7), `pos_core::ids::now_utc() -> String`
  - `pos_core::hlc::Hlc::new(node: &str) -> Hlc`, `Hlc::tick(&mut self, wall_ms: i64) -> String`, `Hlc::observe(&mut self, remote: &str)`. Định dạng chuỗi: `{wall_ms:013}-{counter:05}-{node8}`, trong đó `node8` là 8 ký tự đầu của node; so sánh chuỗi theo từ điển phải ra đúng thứ tự thời gian.
  - `pos_core::error::CoreError` (thiserror). Mỗi biến thể có `code() -> &'static str` và `message() -> String` (tiếng Việt). Mã lỗi M1: `VALIDATION_FAILED{field, reason}`, `NOT_FOUND`, `UNAUTHENTICATED`, `DEVICE_REVOKED`, `INVALID_CREDENTIALS`, `PERMISSION_DENIED{permission}`, `SETUP_REQUIRED`, `SETUP_ALREADY_DONE`, `DUPLICATE_BARCODE{barcode, product_id, product_name}`, `DUPLICATE_SKU`, `DUPLICATE_SCALE_PLU`, `CATEGORY_NOT_EMPTY`, `BUILTIN_ROLE_LOCKED`, `LAST_OWNER`, `IMAGE_INVALID`, `IMAGE_TOO_LARGE`, `DATABASE(String)`.
  - `pos_core::db::Db::open(path: &Path) -> Result<Db, CoreError>`, `Db::open_in_memory() -> Result<Db, CoreError>`, `Db::conn(&self) -> &rusqlite::Connection`, `Db::schema_version(&self) -> i64`, `Db::store_id(&self) -> Option<String>`.
  - `Db::write<T>(&mut self, actor: &Actor, f: impl FnOnce(&WriteCtx) -> Result<T, CoreError>) -> Result<T, CoreError>`: chạy trong một transaction `IMMEDIATE`, lỗi thì rollback.
  - `WriteCtx { tx: &Transaction, actor: &Actor, store_id: String }`, `WriteCtx::stamp(&self) -> Stamp`. `Stamp { now: String, row_version: String, device_id: String }`, mỗi lần gọi `stamp()` thì HLC tăng.
  - Chưa có `store_id` (chưa setup) thì `Db::write` trả `SETUP_REQUIRED`. Riêng setup ở Task 2 dùng `Db::write_setup(&mut self, store_id: &str, actor: &Actor, f)`, một hàm `pub(crate)`.
  - `pos_core::db::next_code(ctx: &WriteCtx, prefix: &str) -> Result<String, CoreError>` tăng số trong `doc_sequences` và trả về chuỗi dạng `{prefix}{n:06}`, ví dụ `SP000001`.
  - `pos_core::auth::Permission` là enum đủ 30 quyền. Danh sách khoá chuỗi ghi ở Task 2, nhưng enum khai báo ngay trong file `auth/permission.rs` của task này.
  - `pos_core::auth::Actor { user_id: Option<String>, device_id: String, permissions: HashSet<Permission>, discount_max_pct: Option<u8> }` và `Actor::system(device_id) -> Actor` (actor có mọi quyền, dùng cho setup và test).

**Ghi chú thiết kế:** `0001_init.sql` tạo mọi bảng M1 theo mục 6.2 của spec (Hệ thống + Hàng hoá), cộng thêm `schema_migrations`. Bảng FTS `product_search` để dành cho Task 6. Trigger `change_log` **không viết tay**: sau khi chạy SQL migration, `db.rs` đọc `PRAGMA table_info` của từng bảng có cột `row_version` rồi sinh trigger `AFTER INSERT/UPDATE` dạng `CREATE TRIGGER IF NOT EXISTS`. Trigger UPDATE ghi `changed_fields_json` là mảng JSON tên các cột mà `OLD.c IS NOT NEW.c`. `op` nhận `insert` hoặc `update` (xoá mềm cũng là `update`). `device_id` lấy từ `NEW.updated_by_device`. Migration đánh số bằng `PRAGMA user_version`. Pragma bắt buộc: `foreign_keys=ON`, `busy_timeout=5000`, `synchronous=FULL`; với file trên đĩa thêm `journal_mode=WAL`.

- [ ] **Step 1: Tạo workspace** (sao cấu hình `[workspace.lints]`, `[profile.*]` từ `H:\Work\curl-studio\Cargo.toml`; members `crates/pos-core`). Chạy `cargo build -p pos-core`, kết quả mong đợi: build thành công.
- [ ] **Step 2: Viết test thất bại** trong `tests/db.rs`:

```rust
#[test] fn open_in_memory_applies_all_migrations() { let db = Db::open_in_memory().unwrap(); assert_eq!(db.schema_version(), 1); }
#[test] fn file_db_uses_wal_and_foreign_keys() { /* tempfile; PRAGMA journal_mode == "wal", foreign_keys == 1, synchronous == 2 */ }
#[test] fn new_id_is_v7_and_sortable() { let a = new_id(); let b = new_id(); assert_eq!(Uuid::parse_str(&a).unwrap().get_version_num(), 7); assert!(a < b); }
#[test] fn hlc_monotonic_when_wall_clock_goes_back() { let mut h = Hlc::new("devA1234xyz"); let a = h.tick(1000); let b = h.tick(900); let c = h.tick(900); assert!(a < b && b < c); assert!(a.ends_with("-devA1234")); }
#[test] fn hlc_observe_moves_past_remote() { let mut h = Hlc::new("a"); h.observe("0000000005000-00003-zzzzzzzz"); assert!(h.tick(1000) > "0000000005000-00003-zzzzzzzz".to_string()); }
#[test] fn every_business_table_has_sync_columns_and_triggers() { /* với mọi bảng có row_version: đủ 7 cột chung; có trigger <bảng>_cl_ins và <bảng>_cl_upd; sessions/change_log không có trigger */ }
#[test] fn update_records_changed_fields() { /* insert industries qua db.write → change_log op='insert'; update name → changed_fields_json chứa "name","updated_at","row_version" và KHÔNG chứa "created_at" */ }
#[test] fn write_rolls_back_on_error() { /* trong closure insert industry rồi trả Err → bảng industries và change_log đều rỗng */ }
```

- [ ] **Step 3: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test db`, kết quả mong đợi: FAIL (thiếu module).
- [ ] **Step 4: Hiện thực** `ids.rs`, `hlc.rs`, `error.rs`, `db.rs`, `0001_init.sql` theo Interfaces và ghi chú ở trên.
- [ ] **Step 5: Chạy lại test, xác nhận đạt.** Lệnh `cargo test -p pos-core --test db`, kết quả mong đợi: PASS 8/8. Lệnh `cargo clippy -p pos-core -- -D warnings`, kết quả mong đợi: không có cảnh báo.
- [ ] **Step 6: Commit** — `feat(core): workspace, SQLite, UUID v7, HLC và trigger change_log`

### Task 2: Quyền, mật khẩu, khởi tạo cửa hàng

**Files:**

- Create: `crates/pos-core/src/auth/{password.rs,setup.rs}`, `crates/pos-core/src/audit.rs`, `crates/pos-core/src/store.rs`, `crates/pos-core/src/testing.rs`
- Modify: `crates/pos-core/src/auth/{mod.rs,permission.rs}`
- Test: `crates/pos-core/tests/auth.rs`

**Interfaces:**

- Consumes: `Db`, `WriteCtx`, `Actor`, `new_id` (Task 1).
- Produces:
  - Enum `Permission`, có `as_str()`, `FromStr`, `Permission::ALL: &[Permission]`. Khoá chuỗi **chính xác** như sau: `product.view, product.edit, product.delete, product.view_cost, product.edit_price, product.import, purchase.create, purchase.complete, purchase.return, purchase.edit_cost, stocktake.count, stocktake.balance, sale.sell, sale.discount, sale.sell_out_of_stock, sale.return, sale.cancel, sale.customer_debt, partner.view, partner.edit, partner.debt, cash.shift, cash.view_all_shifts, cash.entry, report.sales, report.profit, system.settings, system.users, system.devices, system.backup`.
  - `Actor::require(&self, p: Permission) -> Result<(), CoreError>` (trả về `PERMISSION_DENIED{permission}`).
  - `password::hash(secret: &str) -> String` (argon2id), `password::verify(secret: &str, hash: &str) -> bool`.
  - `setup::is_setup_done(db: &Db) -> bool`.
  - `setup::setup_store(db: &mut Db, input: SetupInput) -> Result<SetupOutput, CoreError>`, với `SetupInput { store_name, owner_username, owner_display_name, owner_password, device_name }` và `SetupOutput { store_id, owner_user_id, device_id, device_token }`. Hàm tạo `store_id`, ba vai trò dựng sẵn, user chủ, và device `kind='main'`. Device token gồm 32 byte ngẫu nhiên mã hoá base64url; DB chỉ lưu SHA-256 của token.
  - Vai trò dựng sẵn **[Đề xuất của thiết kế — giữ nguyên]**:
    - `owner` "Chủ cửa hàng": mọi quyền, `is_builtin=1`.
    - `cashier` "Thu ngân": `product.view, sale.sell, sale.discount(value=10), sale.return, partner.view, partner.edit, cash.shift`.
    - `warehouse` "Thủ kho": `product.view, product.edit, product.view_cost, purchase.create, purchase.return, stocktake.count, partner.view, partner.edit`.
  - `audit::record(ctx: &WriteCtx, action: &str, entity_type: &str, entity_id: &str, before: Option<serde_json::Value>, after: Option<serde_json::Value>) -> Result<(), CoreError>`.
  - `store::get_store_info(db: &Db) -> StoreInfo { store_id, name, address, phone }` và `store::update_store_info(db: &mut Db, actor: &Actor, patch: StoreInfoPatch) -> Result<StoreInfo, CoreError>`, yêu cầu quyền `system.settings`. Dữ liệu lưu trong `settings` với key `store`.
  - `testing::seeded_db() -> (Db, SeedIds)` (bật bằng feature `testing`): DB đã setup sẵn, có thêm user `thu_ngan` (vai trò cashier) và `thu_kho` (vai trò warehouse), mật khẩu đều là `matkhau123`. `SeedIds` chứa id của user, role, device và device token.

- [ ] **Step 1: Viết test thất bại** trong `tests/auth.rs`:

```rust
#[test] fn setup_creates_store_owner_roles_and_main_device() { /* is_setup_done false→true; 3 roles; users=1; devices kind='main'; device_token không nằm trong bảng devices */ }
#[test] fn setup_twice_fails() { /* lần 2 → CoreError code "SETUP_ALREADY_DONE" */ }
#[test] fn setup_validates_input() { /* store_name rỗng / password < 8 ký tự → VALIDATION_FAILED field "store_name"/"owner_password" */ }
#[test] fn permission_keys_roundtrip() { for p in Permission::ALL { assert_eq!(p.as_str().parse::<Permission>().unwrap(), *p); } assert_eq!(Permission::ALL.len(), 30); }
#[test] fn password_hash_verifies_and_differs_each_time() { let a = hash("matkhau123"); assert!(verify("matkhau123", &a)); assert!(!verify("sai", &a)); assert_ne!(a, hash("matkhau123")); }
#[test] fn store_info_update_requires_permission_and_audits() { /* thu_ngan → PERMISSION_DENIED; chủ → name đổi, audit_log 1 dòng action "store.update" */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test auth`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** các module trên theo Interfaces.
- [ ] **Step 4: Chạy lại test, xác nhận đạt.** Lệnh `cargo test -p pos-core --test auth`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(core): quyền, mật khẩu argon2, khởi tạo cửa hàng`

### Task 3: Phiên đăng nhập, người dùng, vai trò

**Files:**

- Create: `crates/pos-core/src/auth/{session.rs,users.rs,roles.rs}`
- Test: `crates/pos-core/tests/auth.rs` (thêm vào)

**Interfaces:**

- Consumes: Task 1–2.
- Produces:
  - `enum Credential { Password(String), Pin(String) }`.
  - `session::login(db: &mut Db, device_token: &str, username: &str, cred: Credential, now_ms: i64) -> Result<LoginOutput, CoreError>`, với `LoginOutput { session_token, user: UserInfo, permissions: Vec<Permission> }`. Sai tên đăng nhập hoặc mật khẩu đều trả `INVALID_CREDENTIALS` (không cho biết sai phần nào). Device token sai trả `UNAUTHENTICATED`; device đã thu hồi trả `DEVICE_REVOKED`.
  - `session::authenticate(db: &mut Db, device_token: &str, session_token: &str, now_ms: i64) -> Result<Actor, CoreError>`. Phiên quá 12 giờ không dùng, user `active=0`, hoặc phiên bị huỷ đều trả `UNAUTHENTICATED`. Mỗi lần gọi thành công thì gia hạn phiên và cập nhật `devices.last_seen_at`.
  - `session::logout(db, session_token)`.
  - `session::revoke_user_sessions(tx, user_id)`: được gọi khi khoá user, đổi mật khẩu, hoặc đổi vai trò.
  - `UserInfo { id, username, display_name, role_id, role_name, active, has_pin }`.
  - `users::list_users(db, actor) -> Vec<UserInfo>`, `users::create_user(db, actor, NewUser { username, display_name, password, role_id, pin: Option<String> }) -> UserInfo`, `users::update_user(db, actor, id, UserPatch { display_name?, role_id?, active? }) -> UserInfo`, `users::set_password(db, actor, id, password)`, `users::set_pin(db, actor, id, Option<String>)`. Mọi hàm ghi đều yêu cầu `system.users`. PIN phải gồm 4–6 chữ số. Username theo regex `^[a-z0-9_.]{3,32}$` và không được trùng.
  - `RoleInfo { id, name, is_builtin, permissions: Vec<PermissionGrant { permission, value: Option<i64> }> }`.
  - `roles::list_roles(db, actor) -> Vec<RoleInfo>`, `roles::create_role(db, actor, name, grants) -> RoleInfo`, `roles::update_role(db, actor, id, name?, grants?) -> RoleInfo`, `roles::delete_role(db, actor, id)`. Không được sửa quyền hay xoá vai trò `owner` (`BUILTIN_ROLE_LOCKED`). Vai trò `cashier` và `warehouse` sửa được quyền nhưng không xoá được. Xoá vai trò còn người dùng cũng trả `VALIDATION_FAILED`.
  - Không được khoá hoặc đổi vai trò người chủ cuối cùng đang hoạt động (`LAST_OWNER`).
  - Ghi `audit_log` cho: `user.create`, `user.update`, `user.password`, `role.create`, `role.update`, `role.delete`.

- [ ] **Step 1: Viết test thất bại:**

```rust
#[test] fn login_with_password_and_pin() { /* chủ login password ok; set_pin "1234" rồi login Pin ok; permissions chủ = 30 */ }
#[test] fn login_wrong_credentials_same_error() { /* sai username và sai password đều "INVALID_CREDENTIALS" */ }
#[test] fn session_expires_after_12h_idle() { /* authenticate tại now+11h59m ok, sau đó now+11h59m+12h01m → UNAUTHENTICATED */ }
#[test] fn deactivated_user_session_rejected_immediately() { /* thu_ngan login; chủ update_user active=false; authenticate → UNAUTHENTICATED */ }   // Review Focus 4
#[test] fn password_change_kills_existing_sessions() { /* set_password → phiên cũ UNAUTHENTICATED */ }   // Review Focus 4
#[test] fn cashier_actor_has_role_permissions_and_discount_cap() { /* actor.permissions chứa sale.sell, không chứa product.view_cost; discount_max_pct == Some(10) */ }
#[test] fn cashier_cannot_create_user() { /* PERMISSION_DENIED permission "system.users" */ }
#[test] fn owner_role_locked_and_last_owner_protected() { /* update_role(owner) → BUILTIN_ROLE_LOCKED; update_user(chủ, active=false) → LAST_OWNER */ }
#[test] fn custom_role_grants_apply_after_relogin() { /* tạo role "Quản lý ca" có report.sales; gán cho thu_kho; phiên cũ bị huỷ; login lại có report.sales */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test auth`, kết quả mong đợi: các test mới FAIL.
- [ ] **Step 3: Hiện thực** `session.rs`, `users.rs`, `roles.rs`. Token phiên gồm 32 byte ngẫu nhiên base64url, DB chỉ lưu SHA-256. `now_ms` được truyền vào hàm để test điều khiển được thời gian.
- [ ] **Step 4: Chạy lại test, xác nhận đạt.** Lệnh `cargo test -p pos-core --test auth`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(core): phiên đăng nhập, người dùng, vai trò`

### Task 4: `pos-api` khung, auth API, hợp đồng OpenAPI, `pos-server`

**Files:**

- Create: `crates/pos-api/Cargo.toml`, `crates/pos-api/src/{lib.rs,error.rs,extract.rs,dto.rs}`, `crates/pos-api/src/routes/{mod.rs,health.rs,setup.rs,auth.rs,users.rs,roles.rs,store.rs}`, `crates/pos-api/src/bin/pos-server.rs`, `contract/openapi.json`
- Modify: `Cargo.toml` (thêm member)
- Test: `crates/pos-api/tests/{common/mod.rs,auth_api.rs,contract.rs}`

**Interfaces:**

- Consumes: toàn bộ API công khai của `pos-core` ở Task 1–3.
- Produces:
  - `pub const API_VERSION: &str = "1"`.
  - `AppState { db: Arc<std::sync::Mutex<Db>>, data_dir: PathBuf }`. Handler gọi `pos-core` trong `tokio::task::spawn_blocking`.
  - `build_router(state: AppState) -> axum::Router`.
  - `ServerConfig { data_dir: PathBuf, bind: SocketAddr }`, `serve(config) -> Result<ServerHandle>`, trong đó `ServerHandle { local_addr: SocketAddr, shutdown: oneshot::Sender<()> }`. `serve` mở `<data_dir>/pos.db` và tạo thư mục `images/`.
  - `openapi() -> utoipa::openapi::OpenApi`.
  - Extractor `Auth(Actor)`: đọc 3 header. Thiếu hoặc sai `X-Pos-Api-Version` trả **409** `API_VERSION_MISMATCH`, `details: { server: "1" }` (mã lỗi riêng của tầng API). Gặp `SETUP_REQUIRED` khi chưa setup.
  - Ánh xạ HTTP: 400 cho `VALIDATION_FAILED`, `IMAGE_INVALID`; 401 cho `UNAUTHENTICATED`, `DEVICE_REVOKED`, `INVALID_CREDENTIALS`; 403 cho `PERMISSION_DENIED`; 404 cho `NOT_FOUND`; 409 cho `DUPLICATE_*`, `SETUP_*`, `CATEGORY_NOT_EMPTY`, `BUILTIN_ROLE_LOCKED`, `LAST_OWNER`, `API_VERSION_MISMATCH`; 413 cho `IMAGE_TOO_LARGE`; 500 cho `DATABASE`. Lỗi 500 trả về **không chứa** chi tiết SQL.
  - Endpoint:
    - `GET /api/v1/health` (không cần header) → `{ api_version, app_version, setup_required, store_name? }`
    - `POST /api/v1/setup` → `SetupOutput`
    - `POST /api/v1/auth/login` (cần device token) → `LoginOutput`
    - `POST /api/v1/auth/logout`, `GET /api/v1/auth/me` → `{ user, permissions, discount_max_pct }`
    - `GET|POST /api/v1/users`, `PATCH /api/v1/users/{id}`, `PUT /api/v1/users/{id}/password`, `PUT /api/v1/users/{id}/pin`
    - `GET|POST /api/v1/roles`, `PATCH|DELETE /api/v1/roles/{id}`, `GET /api/v1/permissions` → danh sách khoá + nhãn tiếng Việt
    - `GET|PATCH /api/v1/settings/store`
  - CORS (tower-http): cho phép origin `tauri://localhost`, `http://tauri.localhost`, `https://tauri.localhost`, `http://localhost:1420`, `http://127.0.0.1:1420`, các header ở Global Constraints, và các method GET/POST/PATCH/PUT/DELETE.
  - Binary `pos-server --data-dir <dir> [--port 47615] [--print-openapi]`. Với `--print-openapi`, in JSON ra stdout rồi thoát.
  - Test helper `common::TestApp::new() -> TestApp` (dựng trên `seeded_db`), có `TestApp::login(&self, username) -> Tokens` và `TestApp::call(&self, method, path, body: Option<Value>, tokens: Option<&Tokens>) -> (StatusCode, Value)`. Helper dùng `tower::ServiceExt::oneshot`.

- [ ] **Step 1: Viết test thất bại** trong `auth_api.rs` và `contract.rs`:

```rust
#[tokio::test] async fn health_reports_setup_required_on_fresh_db() { /* router trên Db::open_in_memory; GET /health → 200, setup_required true, api_version "1" */ }
#[tokio::test] async fn setup_then_login_then_me() { /* POST /setup → device_token; login chủ → session; GET /auth/me → permissions len 30 */ }
#[tokio::test] async fn missing_version_header_is_409() { /* GET /auth/me không có X-Pos-Api-Version → 409 code "API_VERSION_MISMATCH", details.server "1" */ }
#[tokio::test] async fn cashier_gets_403_on_create_user() { /* body.code "PERMISSION_DENIED" */ }
#[tokio::test] async fn errors_are_vietnamese_json() { /* login sai → 401 {code:"INVALID_CREDENTIALS", message: không rỗng} */ }
#[tokio::test] async fn cors_allows_tauri_origin() { /* OPTIONS với Origin http://tauri.localhost → access-control-allow-origin khớp */ }
#[test] fn contract_is_up_to_date() { let gen = serde_json::to_value(pos_api::openapi()).unwrap(); let file: Value = serde_json::from_str(include_str!("../../../contract/openapi.json")).unwrap(); assert_eq!(gen, file, "chạy `pnpm gen:contract` để cập nhật contract/openapi.json"); }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** crate `pos-api` theo Interfaces. Mọi DTO và route đều gắn annotation `utoipa`.
- [ ] **Step 4: Sinh hợp đồng.** Lệnh `cargo run -q -p pos-api --bin pos-server -- --print-openapi > contract/openapi.json`, kết quả mong đợi: file JSON hợp lệ, có đủ các path liệt kê ở trên.
- [ ] **Step 5: Chạy lại test, xác nhận đạt.** Lệnh `cargo test -p pos-api`, kết quả mong đợi: PASS.
- [ ] **Step 6: Chạy thử server thật.** Chạy `cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata`, rồi ở terminal khác gọi `curl http://127.0.0.1:47615/api/v1/health`. Kết quả mong đợi: có chuỗi `"setup_required":true`.
- [ ] **Step 7: Commit** — `feat(api): khung axum, auth, người dùng, vai trò, hợp đồng OpenAPI`

### Task 5: Ngành hàng, danh mục, nhà cung cấp (core + API)

**Files:**

- Create: `crates/pos-core/src/catalog/{mod.rs,industries.rs,categories.rs,suppliers.rs}`, `crates/pos-api/src/routes/{industries.rs,categories.rs,suppliers.rs}`
- Modify: `crates/pos-api/src/routes/mod.rs`, `contract/openapi.json`
- Test: `crates/pos-core/tests/catalog_groups.rs`, `crates/pos-api/tests/catalog_api.rs`

**Interfaces:**

- Consumes: Task 1–4.
- Produces:
  - `Industry { id, name, sort }`; `industries::{list, create(name, sort?), update(id, name?, sort?), delete(id)}`. Hàm đọc cần `product.view`, hàm ghi cần `product.edit`.
  - `Category { id, industry_id, parent_id: Option<String>, name, sort }`; `categories::{list(industry_id?) -> Vec<Category>, create(NewCategory), update(id, CategoryPatch), delete(id)}`. Quy tắc:
    - `parent_id` phải cùng `industry_id`.
    - Không được tạo vòng (cha không được là chính nó hay con cháu của nó).
    - Không xoá được nếu còn danh mục con hoặc còn sản phẩm chưa xoá (`CATEGORY_NOT_EMPTY`). Ngành hàng còn danh mục cũng trả `CATEGORY_NOT_EMPTY`.
  - `Supplier { id, code, name, phone, address, tax_code, note, debt_balance }`; `suppliers::{list(q?, cursor?, limit), get(id), create(NewSupplier), update(id, SupplierPatch), delete(id)}`. Đọc cần `partner.view`, ghi cần `partner.edit`. `code` để trống thì tự sinh `NCC000001` qua `doc_sequences` (prefix `NCC`). `debt_balance` chỉ đọc, ở M1 luôn bằng 0. Tìm kiếm dùng `normalize_search` (Task 6 định nghĩa; Task 5 dùng tạm `LIKE` trên `name`/`phone`, Task 6 sẽ chuyển sang).
  - `Page<T> { items: Vec<T>, next_cursor: Option<String> }`: dùng chung cho mọi danh sách. Cursor là chuỗi mờ (opaque), mã hoá `(sort_key, id)`.
  - API: `GET|POST /api/v1/industries`, `PATCH|DELETE /api/v1/industries/{id}`, và tương tự cho `/categories` (query `industry_id`), `/suppliers` (query `q`, `cursor`, `limit`, mặc định 50, tối đa 200) và `GET /api/v1/suppliers/{id}`.

- [ ] **Step 1: Viết test thất bại:**

```rust
#[test] fn category_tree_rules() { /* cha khác ngành → VALIDATION_FAILED field "parent_id"; đặt cha là con của chính nó → VALIDATION_FAILED; xoá danh mục có con → CATEGORY_NOT_EMPTY */ }
#[test] fn supplier_code_autogenerated_and_unique() { /* 2 NCC không code → "NCC000001","NCC000002"; tạo code trùng → VALIDATION_FAILED field "code" */ }
#[test] fn soft_deleted_groups_hidden_from_list() { /* delete industry rỗng → list không còn; change_log có op update với "deleted_at" */ }
#[tokio::test] async fn warehouse_can_edit_cashier_cannot() { /* thu_kho POST /industries 201; thu_ngan POST → 403 */ }
#[tokio::test] async fn suppliers_paginate_with_cursor() { /* tạo 120; limit 50 → 50 + next_cursor; trang 3 → 20, next_cursor null */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test catalog_groups` và `cargo test -p pos-api --test catalog_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** core rồi tới route.
- [ ] **Step 4: Sinh lại hợp đồng, chạy toàn bộ test.** Lệnh `cargo run -q -p pos-api --bin pos-server -- --print-openapi > contract/openapi.json` rồi `cargo test --workspace`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(catalog): ngành hàng, danh mục, nhà cung cấp`

### Task 6: Sản phẩm, đơn vị tính, mã vạch, tìm kiếm (core + API)

**Files:**

- Create: `crates/pos-core/src/text.rs`, `crates/pos-core/src/catalog/{products.rs,search.rs}`, `crates/pos-core/migrations/0002_product_search.sql`, `crates/pos-api/src/routes/products.rs`
- Modify: `crates/pos-core/src/catalog/suppliers.rs` (chuyển sang dùng `search_text`), `crates/pos-api/src/dto.rs`, `contract/openapi.json`
- Test: `crates/pos-core/tests/products.rs`, `crates/pos-api/tests/catalog_api.rs`

**Interfaces:**

- Consumes: Task 1–5.
- Produces:
  - `text::normalize_search(s: &str) -> String`: bỏ dấu (tách NFD, bỏ dấu kết hợp), đổi `đ/Đ` thành `d`, chữ thường, gộp khoảng trắng.
  - `text::normalize_barcode(s: &str) -> String`: cắt khoảng trắng hai đầu; chuỗi đúng 12 chữ số (UPC-A) thì thêm `0` ở đầu thành EAN-13. Áp dụng **cả khi lưu lẫn khi tra**.
  - `ProductUnitInput { id: Option<String>, name, factor_milli: i64, sale_price: i64, last_purchase_price: i64, for_purchase: bool, for_sale: bool, is_default_purchase: bool, is_default_sale: bool, barcodes: Vec<String> }`.
  - `ProductInput { sku: Option<String>, name, category_id: Option<String>, brand: Option<String>, base_unit: String, track_lot: bool, is_weighed: bool, scale_plu: Option<String>, min_stock_milli: i64, description: Option<String>, active: bool, units: Vec<ProductUnitInput> }`.
  - `Product { id, sku, name, category_id, brand, base_unit, track_lot, is_weighed, scale_plu, min_stock_milli, description, active, units: Vec<ProductUnit>, images: Vec<ProductImage>, primary_image_id: Option<String>, updated_at }`. `ProductUnit` giống input, có thêm `id`, `sort`, và `barcodes` đã chuẩn hoá.
  - `products::create(db, actor, ProductInput) -> Product`, `products::update(db, actor, id, ProductInput) -> Product` (thay toàn bộ, đơn vị khớp theo `id`), `products::get(db, actor, id) -> Product`, `products::delete(db, actor, id)` (xoá mềm sản phẩm, đơn vị và mã vạch).
  - Quy tắc kiểm tra (vi phạm thì trả `VALIDATION_FAILED{field}`, ngoại trừ các mã trùng có lỗi riêng):
    - `name` dài 1–200 ký tự; `base_unit` 1–20 ký tự.
    - Có **đúng một** đơn vị `factor_milli == 1000`, và tên đơn vị đó bằng `base_unit`. Mọi `factor_milli` đều > 0; không có hai đơn vị trùng tên hay trùng `factor_milli`.
    - Có ít nhất một đơn vị `for_sale` và một đơn vị `for_purchase`; trong đó có đúng một `is_default_sale` (phải là đơn vị `for_sale`) và đúng một `is_default_purchase` (phải là đơn vị `for_purchase`).
    - Giá nằm trong khoảng `0..=1_000_000_000_000`.
    - Mã vạch sau chuẩn hoá phải không rỗng, gồm 1–48 ký tự in được. Mã đang thuộc sản phẩm **chưa xoá** khác (hoặc một đơn vị khác) thì trả `DUPLICATE_BARCODE{barcode, product_id, product_name}`.
    - `sku` trùng thì trả `DUPLICATE_SKU`; để trống thì tự sinh `SP000001` (prefix `SP`).
    - `is_weighed` thì bắt buộc `scale_plu` gồm 4–6 chữ số và không trùng (`DUPLICATE_SCALE_PLU`). Không phải hàng cân thì `scale_plu` phải là `None`.
    - Đổi `sale_price` của một đơn vị đã có cần quyền `product.edit_price`, và ghi `audit_log` action `product.price` (before/after theo đơn vị). Tạo sản phẩm mới thì chỉ cần `product.edit`.
  - `search_text` = `normalize_search(name + " " + sku + " " + brand)`. Bảng FTS5 `product_search(product_id UNINDEXED, search_text)` dùng tokenizer `unicode61 remove_diacritics 2` (migration `0002`), được đồng bộ trong `products::create/update/delete`.
  - `search::search_products(db, actor, ProductQuery { q: Option<String>, industry_id, category_id (gồm cả danh mục con), active: Option<bool>, cursor, limit }) -> Page<ProductListItem>`. `ProductListItem { id, sku, name, base_unit, default_sale_unit_name, default_sale_price, primary_image_id, active }`. Cách tìm `q`:
    - Nếu `q` sau chuẩn hoá khớp chính xác một mã vạch thì trả sản phẩm đó trước.
    - Còn lại, mỗi từ của `q` thành truy vấn tiền tố FTS (`"tu"*`), các từ nối bằng AND, xếp theo `bm25`.
  - `search::lookup_barcode(db, actor, code: &str) -> Option<BarcodeHit { product_id, unit_id, unit_name, factor_milli, sale_price, product_name, primary_image_id }>`.
  - Lọc trường ở API (`dto.rs`): thiếu `product.view_cost` thì **bỏ hẳn** trường `last_purchase_price` khỏi JSON. Hàm `ProductDto::from_product(p, &actor)`.
  - API: `GET /api/v1/products` (query `q, industry_id, category_id, active, cursor, limit`), `POST /api/v1/products`, `GET|PUT|DELETE /api/v1/products/{id}`, `GET /api/v1/barcodes/{code}` (không thấy thì trả 404 `NOT_FOUND`).

- [ ] **Step 1: Viết test thất bại** trong `tests/products.rs` và `catalog_api.rs`:

```rust
#[test] fn normalize_search_vietnamese() { assert_eq!(normalize_search("  Đường  Biên Hoà "), "duong bien hoa"); assert_eq!(normalize_search("SỮA Ông Thọ"), "sua ong tho"); }
#[test] fn normalize_barcode_upc_to_ean() { assert_eq!(normalize_barcode(" 036000291452 "), "0036000291452"); assert_eq!(normalize_barcode("8934563138165"), "8934563138165"); }
#[test] fn create_product_with_carton_and_bottle_units() { /* Coca: chai 1000 (bán, mặc định bán, mã 8935049500469), lốc 6000 (bán), thùng 24000 (nhập, mặc định nhập, mã 18935049500466) → get trả 3 đơn vị đúng cờ, sku "SP000001" */ }
#[test] fn unit_rules_enforced() { /* không có đơn vị 1000 → field "units"; hai default_sale → field "units"; default_purchase trên đơn vị không for_purchase → field "units"; factor 0 → field "units" */ }
#[test] fn duplicate_barcode_reports_owner_and_soft_deleted_is_reusable() { /* SP A giữ mã X; SP B dùng X → DUPLICATE_BARCODE product_name "A"; xoá A; tạo B với X → ok */ }   // Review Focus 5
#[test] fn duplicate_barcode_across_units_of_same_product_rejected() { /* chai và thùng cùng mã → DUPLICATE_BARCODE */ }   // Review Focus 5
#[test] fn upc_and_ean_forms_find_same_product() { /* lưu "036000291452" → lookup "0036000291452" và "036000291452" đều ra cùng unit_id */ }   // Review Focus 2
#[test] fn search_without_diacritics_and_prefix() { /* "Sữa Ông Thọ", "Sữa tươi Vinamilk", "Đường Biên Hoà": q "sua ong" → 1 (Ông Thọ); q "SUA" → 2; q "đuong" và "duong bi" → Đường Biên Hoà */ }   // Review Focus 1
#[test] fn search_exact_barcode_first() { /* q = mã vạch của SP thứ 2 → items[0] là SP đó */ }
#[test] fn weighed_product_requires_unique_plu() { /* is_weighed không plu → field "scale_plu"; plu trùng → DUPLICATE_SCALE_PLU */ }
#[test] fn price_change_needs_permission_and_is_audited() { /* thu_kho (không có product.edit_price) đổi sale_price → PERMISSION_DENIED; chủ đổi → audit_log "product.price" có before/after */ }
#[tokio::test] async fn cashier_does_not_see_purchase_price() { /* thu_ngan GET /products/{id} → units[*] không có khoá "last_purchase_price"; chủ thì có */ }
#[tokio::test] async fn barcode_endpoint_404_when_unknown() { /* GET /barcodes/0000 → 404 NOT_FOUND */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test products` và `cargo test -p pos-api --test catalog_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** `text.rs`, migration `0002`, `products.rs`, `search.rs`, rồi route và DTO. `suppliers` chuyển sang tìm theo `search_text` (thêm cột vào migration `0002`).
- [ ] **Step 4: Sinh lại hợp đồng, chạy toàn bộ test.** Lệnh như Task 5 Step 4, kết quả mong đợi: PASS.
- [ ] **Step 5: Đo hiệu năng tìm kiếm** bằng test `#[ignore]` `search_perf_20k`: dựng 20.000 sản phẩm, mỗi sản phẩm 2 mã vạch. Lệnh `cargo test -p pos-core --release --test products -- --ignored search_perf_20k`. Kết quả mong đợi: tra mã vạch trung bình < 5 ms, tìm theo tên trung bình < 50 ms; in các con số ra.
- [ ] **Step 6: Commit** — `feat(catalog): sản phẩm, đơn vị tính, mã vạch, tìm kiếm không dấu`

### Task 7: Ảnh sản phẩm (core + API)

**Files:**

- Create: `crates/pos-core/src/catalog/images.rs`, `crates/pos-api/src/routes/images.rs`
- Modify: `contract/openapi.json`
- Test: `crates/pos-api/tests/images_api.rs`

**Interfaces:**

- Consumes: Task 6 (`Product.images`, `primary_image_id`).
- Produces:
  - `ProductImage { id, product_id, sort, is_primary }`.
  - `images::add_image(db, actor, images_dir: &Path, product_id, bytes: &[u8]) -> Result<ProductImage, CoreError>`: cần `product.edit`. Ảnh lớn hơn 10 MB trả `IMAGE_TOO_LARGE`. Giải mã thất bại (chấp nhận JPEG, PNG, WebP) trả `IMAGE_INVALID`. Ảnh hợp lệ thì ghi `<id>.jpg` (cạnh dài ≤ 1024 px) và `<id>_thumb.jpg` (≤ 256 px), JPEG chất lượng 85, có xử lý xoay theo EXIF. File được ghi ra tên tạm rồi đổi tên; nếu ghi DB lỗi thì xoá file. Ảnh đầu tiên của sản phẩm tự thành ảnh đại diện.
  - `images::delete_image(db, actor, images_dir, product_id, image_id)`: xoá mềm dòng, xoá file. Nếu ảnh bị xoá là ảnh đại diện thì ảnh có `sort` nhỏ nhất kế tiếp thành ảnh đại diện.
  - `images::reorder(db, actor, product_id, ordered_ids: Vec<String>)`: ảnh đứng đầu danh sách là ảnh đại diện.
  - `images::image_path(images_dir, image_id, size: ImageSize) -> PathBuf`, với `enum ImageSize { Full, Thumb }`.
  - API:
    - `POST /api/v1/products/{id}/images`: multipart, field `file`. Giới hạn body của route này là 10 MB + 64 KB.
    - `DELETE /api/v1/products/{id}/images/{image_id}`.
    - `PUT /api/v1/products/{id}/images/order` với body `{ ids: [...] }`.
    - `GET /api/v1/images/{image_id}?size=full|thumb`: **không cần đăng nhập, không cần header phiên bản**. Trả `Content-Type: image/jpeg`, `Cache-Control: public, max-age=31536000, immutable`. Không thấy ảnh thì 404.

- [ ] **Step 1: Viết test thất bại:**

```rust
#[tokio::test] async fn upload_png_creates_full_and_thumb() { /* PNG 3000x2000 tạo bằng crate image → 201; GET full: image/jpeg, cạnh dài 1024; GET thumb: cạnh dài 256; product.primary_image_id == id */ }
#[tokio::test] async fn non_image_rejected_without_leftover_files() { /* bytes "hello" → 400 IMAGE_INVALID; thư mục images rỗng */ }   // Review Focus 3
#[tokio::test] async fn truncated_jpeg_rejected() { /* cắt đôi một JPEG hợp lệ → 400 IMAGE_INVALID */ }   // Review Focus 3
#[tokio::test] async fn over_10mb_rejected() { /* 10 MB + 1 byte → 413 IMAGE_TOO_LARGE */ }   // Review Focus 3
#[tokio::test] async fn image_get_needs_no_auth_and_delete_moves_primary() { /* GET không header → 200; xoá ảnh đại diện → ảnh còn lại thành đại diện; GET ảnh đã xoá → 404 */ }
#[tokio::test] async fn cashier_cannot_upload() { /* 403 PERMISSION_DENIED */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api --test images_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** `images.rs` (core) và route.
- [ ] **Step 4: Sinh lại hợp đồng, chạy toàn bộ test.** Kết quả mong đợi: `cargo test --workspace` PASS.
- [ ] **Step 5: Commit** — `feat(catalog): ảnh sản phẩm có thu nhỏ và thumbnail`

### Task 8: Vỏ Tauri — chọn chế độ, server nhúng

**Files:**

- Create: `src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,icons/*}`, `src-tauri/src/{main.rs,lib.rs,device_config.rs}`
- Modify: `Cargo.toml` (thêm member)
- Test: unit test trong `src-tauri/src/device_config.rs`

**Interfaces:**

- Consumes: `pos_api::{serve, ServerConfig, ServerHandle}` (Task 4).
- Produces:
  - `DeviceConfig { mode: Option<DeviceMode>, port: u16 (mặc định 47615), server_url: Option<String> }` với `enum DeviceMode { Main, Counter, Mobile }` (serde `snake_case`). Cấu hình lưu ở `<app_config_dir>/device-config.json`. Có hai hàm `DeviceConfig::load(dir) -> DeviceConfig` (file không có hoặc hỏng thì trả mặc định, không panic) và `DeviceConfig::save(&self, dir)`.
  - Lệnh Tauri cho frontend:
    - `get_connection() -> ConnectionInfo { mode: Option<DeviceMode>, base_url: Option<String>, app_version: String }`. Ở chế độ `Main`, `base_url` là `http://127.0.0.1:<port>`; ở chế độ `Counter` hoặc `Mobile`, `base_url` lấy từ `server_url`.
    - `set_mode(mode, server_url: Option<String>) -> ConnectionInfo`. Khi chuyển sang `Main`, lệnh khởi động server nhúng ngay mà không cần chạy lại ứng dụng.
  - Ở chế độ `Main`, trong hook `setup` gọi `pos_api::serve` với `data_dir = <app_data_dir>` và `bind = 0.0.0.0:<port>`. Bind lỗi (cổng bận) thì `get_connection` trả thêm trường `error: Some("PORT_IN_USE")` để giao diện báo lỗi. Khi thoát ứng dụng thì gửi tín hiệu shutdown cho server.
  - Tên package Cargo là `pos-studio`, tên lib là `pos_studio_lib`.
  - Dùng `tauri-plugin-single-instance` trên desktop, như curl-studio. Cửa sổ có `minWidth` 1366, `minHeight` 768, tiêu đề "POS Studio". Vite dev chạy cổng 1420.
  - Ở M1, chế độ `Counter` và `Mobile` chỉ lưu `server_url`; phần ghép nối thiết bị làm ở M4.

- [ ] **Step 1: Viết test thất bại** trong `device_config.rs`:

```rust
#[test] fn load_missing_or_corrupt_returns_default() { /* thư mục rỗng → mode None, port 47615; file "{rác" → mặc định */ }
#[test] fn save_then_load_roundtrip() { /* Main, port 50000 → load ra y hệt */ }
#[test] fn base_url_per_mode() { /* Main → "http://127.0.0.1:47615"; Counter + server_url "http://192.168.1.10:47615" → url đó; None → None */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-studio --lib`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** `device_config.rs`, `lib.rs` (gồm các lệnh, state chứa `Option<ServerHandle>`, hook setup), `tauri.conf.json`.
- [ ] **Step 4: Chạy lại test, xác nhận đạt.** Lệnh `cargo test -p pos-studio --lib`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(shell): vỏ Tauri, cấu hình chế độ, server nhúng ở máy chính`

### Task 9: Khung frontend — API client, phiên, khởi tạo, đăng nhập

**Files:**

- Create: `package.json`, `vite.config.ts`, `tsconfig*.json`, `eslint.config.js`, `index.html`, `src/main.tsx`, `src/index.css`, `src/locales/vi.ts`, `src/lib/api/{client.ts,errors.ts,hooks.ts}`, `src/lib/api/schema.d.ts` (sinh), `src/lib/native.ts`, `src/lib/format.ts`, `src/stores/session.ts`, `src/app/{App.tsx,router.tsx,Layout.tsx,RequirePermission.tsx}`, `src/features/setup/SetupPage.tsx`, `src/features/auth/LoginPage.tsx`, `src/test/setup.ts`
- Test: `src/lib/api/client.test.ts`, `src/lib/format.test.ts`, `src/stores/session.test.ts`

**Interfaces:**

- Consumes: hợp đồng `contract/openapi.json` (Task 4–7), lệnh Tauri `get_connection`/`set_mode` (Task 8).
- Produces:
  - Script trong `package.json`:
    - `dev` = `vite`, `build` = `tsc -b && vite build`, `typecheck` = `tsc -p tsconfig.app.json --noEmit`, `lint`, `test` = `vitest run`, `tauri`.
    - `server` = `cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata`.
    - `gen:contract` = sinh `contract/openapi.json` (như Task 4 Step 4) rồi chạy `openapi-typescript contract/openapi.json -o src/lib/api/schema.d.ts`.
    - `check` = `pnpm lint && pnpm typecheck && pnpm test && cargo clippy --workspace -- -D warnings && cargo test --workspace`.
  - `native.ts`: `getConnection(): Promise<ConnectionInfo>` và `setMode(mode, serverUrl?)`. Ngoài Tauri (khi `isTauri()` là false), trả `{ mode: "main", base_url: import.meta.env.VITE_API_URL ?? "http://127.0.0.1:47615", app_version: "dev" }`.
  - `class ApiError extends Error { code: string; status: number; details?: unknown }` trong `errors.ts`.
  - `createApiClient(opts: { baseUrl: string; getTokens: () => { device?: string; session?: string }; onUnauthenticated: () => void; onVersionMismatch: (server: string) => void })`. Client trả về object có các hàm `get<T>(path, query?)`, `post<T>(path, body?)`, `put`, `patch`, `del`, `upload<T>(path, file: File)`. Hành vi:
    - Luôn gửi `X-Pos-Api-Version: 1`, và gửi các token đang có.
    - Response không thành công → ném `ApiError` lấy từ JSON lỗi. Nếu body không phải JSON thì `code` là `NETWORK_ERROR` hoặc `HTTP_<status>`.
    - Status 401 có `code` `UNAUTHENTICATED` → gọi `onUnauthenticated`. Status 409 có `code` `API_VERSION_MISMATCH` → gọi `onVersionMismatch(details.server)`.
  - Kiểu dữ liệu lấy từ `schema.d.ts` qua `components["schemas"][...]`, không định nghĩa tay.
  - `useSession` (zustand persist, key `pos.session`): state `{ deviceToken?, sessionToken?, user?, permissions: string[], discountMaxPct? }`; action `setDevice(token)`, `setLogin(out: LoginOutput)`, `clearSession()` (xoá phiên, **giữ** device token), và `can(p: string): boolean`.
  - `hooks.ts`: `ApiProvider` cung cấp client qua context, `useApi()`, cùng `QueryClient` mặc định `staleTime: 30_000`, `retry: 1` (không retry các lỗi 4xx).
  - `format.ts`:
    - `formatVnd(n: number): string` → `1.234.000đ`
    - `formatQty(milli: number, unit: string): string` → `1.234 kg` / `5 chai` (bỏ số 0 thừa, tối đa 3 chữ số thập phân, dấu thập phân là dấu phẩy)
    - `parseVnd(s: string): number | null` (chấp nhận `1.234.000`, `1234000`, `1,234,000`)
    - `formatDate(iso: string): string` → `dd/MM/yyyy`
  - Luồng điều hướng: `App` gọi `getConnection`. Chưa có `mode` → màn hình chọn chế độ; ở M1 chỉ bật được "Máy chính", hai chế độ còn lại hiện nhãn "Sẽ có ở bản sau". Có `mode` → gọi `GET /health`. `setup_required` → vào `SetupPage` (form tên cửa hàng, tên đăng nhập, tên hiển thị, mật khẩu nhập hai lần; lưu `device_token` trả về). Đã setup nhưng chưa có phiên → `LoginPage` (tên đăng nhập + mật khẩu, hoặc PIN). Đã đăng nhập → `Layout`.
  - `Layout`: thanh bên gồm các mục Hàng hoá, Nhóm hàng, Nhà cung cấp, Người dùng, Cài đặt. Mục bị ẩn nếu thiếu quyền (dùng `can`). Góc trên hiện tên cửa hàng, người dùng và nút Đăng xuất.
  - `RequirePermission({ perm, children })`: thiếu quyền thì hiện "Bạn không có quyền xem mục này".
  - Lỗi `API_VERSION_MISMATCH` → hiện màn chặn với nội dung "Cần cập nhật ứng dụng trên thiết bị này lên bản phù hợp với máy chính (API {server})".

- [ ] **Step 1: Tạo dự án frontend.** Sao `vite.config.ts`, `tsconfig*.json`, `eslint.config.js` từ `H:\Work\curl-studio` rồi đổi tên. Cài các dependency ở Tech Stack. Chạy `pnpm gen:contract`, kết quả mong đợi: sinh ra `src/lib/api/schema.d.ts`.
- [ ] **Step 2: Viết test thất bại:**

```ts
// format.test.ts
expect(formatVnd(1234000)).toBe('1.234.000đ');
expect(formatVnd(0)).toBe('0đ');
expect(formatQty(1234, 'kg')).toBe('1,234 kg');
expect(formatQty(5000, 'chai')).toBe('5 chai');
expect(formatQty(350, 'kg')).toBe('0,35 kg');
expect(parseVnd('1.234.000')).toBe(1234000);
expect(parseVnd('1,234,000')).toBe(1234000);
expect(parseVnd('abc')).toBeNull();
expect(formatDate('2026-11-26T08:15:30.123Z')).toMatch(/^26\/11\/2026$/);
// client.test.ts (fetch giả bằng vi.fn)
it('gửi header phiên bản và token'); // X-Pos-Api-Version "1", X-Device-Token, Authorization "Bearer s1"
it('401 UNAUTHENTICATED gọi onUnauthenticated và ném ApiError');
it("409 API_VERSION_MISMATCH gọi onVersionMismatch('2')");
it('lỗi mạng ném ApiError code NETWORK_ERROR');
// session.test.ts
it('clearSession giữ deviceToken');
it('can() theo permissions');
```

- [ ] **Step 3: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run src/lib src/stores`, kết quả mong đợi: FAIL.
- [ ] **Step 4: Hiện thực** các module, rồi tới các trang Setup, Login, Layout, router.
- [ ] **Step 5: Chạy test, typecheck, lint.** Lệnh `pnpm test && pnpm typecheck && pnpm lint`, kết quả mong đợi: tất cả PASS.
- [ ] **Step 6: Kiểm tra trên trình duyệt.** Chạy `pnpm server` và `pnpm dev`, mở `http://localhost:1420`. Đi lần lượt: chọn chế độ máy chính → tạo cửa hàng → đăng nhập → thấy Layout. Kết quả mong đợi: không có lỗi console; tải lại trang vẫn giữ phiên.
- [ ] **Step 7: Commit** — `feat(ui): khung React, API client, khởi tạo cửa hàng, đăng nhập`

### Task 10: Màn hình hàng hoá

**Files:**

- Create: `src/hooks/useBarcodeScanner.ts`, `src/features/catalog/{GroupsPage.tsx,SuppliersPage.tsx,ProductListPage.tsx,ProductForm.tsx,UnitsEditor.tsx,unitsModel.ts,ImagesTab.tsx}`
- Modify: `src/app/router.tsx`, `src/locales/vi.ts`
- Test: `src/hooks/useBarcodeScanner.test.ts`, `src/features/catalog/unitsModel.test.ts`, `src/features/catalog/ProductForm.test.tsx`

**Interfaces:**

- Consumes: `useApi`, `useSession.can`, `format.ts` (Task 9); các endpoint của Task 5–7.
- Produces:
  - `useBarcodeScanner(onScan: (code: string) => void, opts?: { minLength?: number /*6*/; maxGapMs?: number /*35*/; enabled?: boolean })`. Hook lắng nghe `keydown` trên `window`. Một chuỗi ký tự có khoảng cách giữa các phím ≤ `maxGapMs`, dài ≥ `minLength` và kết thúc bằng Enter thì gọi `onScan` và `preventDefault` phím Enter. Nếu chuỗi đó được gõ vào một ô input, chuỗi bị xoá khỏi ô đó. Gõ tay chậm thì không bị coi là quét.
  - `unitsModel.ts` gồm:
    - `type UnitDraft` (cùng hình với `ProductUnitInput`, có thêm `key` cục bộ)
    - `validateUnits(units: UnitDraft[], baseUnit: string): Record<string, string>`: trả lỗi theo `key`/trường, kiểm cùng các quy tắc như Task 6, câu thông báo tiếng Việt
    - `defaultUnits(baseUnit: string): UnitDraft[]` (một đơn vị cơ bản, bật cả bán lẫn nhập, mặc định cả hai)
    - `setDefault(units, key, kind: "sale" | "purchase"): UnitDraft[]`
    - `describeFactor(factorMilli: number, baseUnit: string): string` → `"= 24 chai"`
  - Các màn hình:
    - **GroupsPage:** cột trái là danh sách ngành hàng, cột phải là cây danh mục của ngành đang chọn. Thêm, sửa, xoá ngay trên dòng. Lỗi `CATEGORY_NOT_EMPTY` hiện bằng toast.
    - **SuppliersPage:** bảng có tìm kiếm và phân trang con trỏ (nút "Tải thêm"). Form trong dialog.
    - **ProductListPage:**
      - Ô tìm kiếm debounce 250 ms, lọc theo ngành/danh mục và trạng thái.
      - Danh sách cuộn ảo (`@tanstack/react-virtual`), tải thêm khi cuộn tới cuối. Mỗi dòng có thumbnail, mã, tên, đơn vị bán mặc định và giá.
      - Quét mã vạch (`useBarcodeScanner`) gọi `/barcodes/{code}`: có hàng thì mở form sản phẩm đó; không có thì mở form tạo mới, điền sẵn mã vào đơn vị cơ bản.
    - **ProductForm:** chia các thẻ "Thông tin", "Đơn vị & giá", "Ảnh".
      - **Thông tin:** mã, tên, ngành/danh mục, thương hiệu, đơn vị cơ bản, hai công tắc "Theo dõi lô / hạn dùng" và "Hàng cân" (bật thì hiện ô mã PLU), tồn tối thiểu, mô tả, đang kinh doanh.
      - **Đơn vị & giá (UnitsEditor):** bảng gồm các cột: tên, quy đổi (`describeFactor`), giá bán, giá nhập gần nhất (chỉ hiện khi `can("product.view_cost")`), dùng để bán, dùng để nhập, mặc định bán (radio), mặc định nhập (radio), danh sách mã vạch dạng chip (khi focus vào ô thì quét được). Ô giá bán của đơn vị đã có bị khoá nếu thiếu `product.edit_price`.
      - **Ảnh (ImagesTab):** kéo thả hoặc chọn file, xem lưới, kéo để đổi thứ tự (ảnh đầu tiên là ảnh đại diện), xoá.
      - **Lỗi server:** `DUPLICATE_BARCODE` hiện ngay dưới chip mã, kèm câu "Mã đang dùng cho {product_name}" và link mở sản phẩm đó. Các lỗi `VALIDATION_FAILED` đặt đúng vào ô theo `field`.
    - **Phím tắt** trên ProductForm: Ctrl+S lưu, Esc đóng (hỏi xác nhận nếu có thay đổi chưa lưu).

- [ ] **Step 1: Viết test thất bại:**

```ts
// useBarcodeScanner.test.ts (vi.useFakeTimers, phát keydown)
it("chuỗi nhanh + Enter gọi onScan('8935049500469')");
it('gõ chậm (gap 120ms) không gọi onScan');
it('chuỗi ngắn hơn minLength không gọi onScan');
// unitsModel.test.ts
expect(validateUnits(defaultUnits('chai'), 'chai')).toEqual({});
it('hai mặc định bán → lỗi trên trường is_default_sale');
it("thiếu đơn vị cơ bản → lỗi chung 'units'");
it('trùng mã vạch giữa hai đơn vị → lỗi barcodes');
expect(describeFactor(24000, 'chai')).toBe('= 24 chai');
expect(describeFactor(500, 'kg')).toBe('= 0,5 kg');
// ProductForm.test.tsx (testing-library, API giả)
it('ẩn cột giá nhập khi thiếu product.view_cost');
it("hiện 'Mã đang dùng cho Coca lon' khi server trả DUPLICATE_BARCODE");
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run src/hooks src/features/catalog`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** hook, model, rồi các màn hình.
- [ ] **Step 4: Chạy test, typecheck, lint.** Lệnh `pnpm test && pnpm typecheck && pnpm lint`, kết quả mong đợi: PASS.
- [ ] **Step 5: Kiểm tra trên trình duyệt** (`pnpm server` + `pnpm dev`):
  - Tạo ngành "Đồ uống" > danh mục "Nước ngọt".
  - Tạo "Coca-Cola lon 330ml": chai/lốc 6/thùng 24, mỗi đơn vị một mã, có 1 ảnh.
  - Tìm `coca` và `nuoc ngot` đều ra sản phẩm.
  - Đăng nhập `thu_ngan` (tạo ở Task 11, hoặc tạo bằng API) thì không thấy giá nhập.

  Kết quả mong đợi: mọi bước như mô tả, không có lỗi console.

- [ ] **Step 6: Commit** — `feat(ui): màn hình nhóm hàng, nhà cung cấp, sản phẩm, đơn vị tính, ảnh`

### Task 11: Màn hình người dùng, vai trò, thông tin cửa hàng + kiểm tra tổng

**Files:**

- Create: `src/features/users/{UsersPage.tsx,RolesPage.tsx}`, `src/features/settings/StoreSettingsPage.tsx`
- Modify: `src/app/router.tsx`, `src/locales/vi.ts`
- Test: `src/features/users/RolesPage.test.tsx`

**Interfaces:**

- Consumes: endpoint của Task 4 (`/users`, `/roles`, `/permissions`, `/settings/store`), `useApi`, `useSession` (Task 9).
- Produces:
  - **UsersPage:** bảng người dùng (tên, vai trò, trạng thái, có PIN). Dialog tạo / sửa người dùng (vai trò, khoá / mở), đặt lại mật khẩu, đặt / xoá PIN. Lỗi `LAST_OWNER` hiện câu "Phải còn ít nhất một chủ cửa hàng đang hoạt động".
  - **RolesPage:** danh sách vai trò. Vai trò đang chọn hiện ma trận quyền nhóm theo bảng ở mục 5.5 của spec, nhãn lấy từ `/permissions`. Quyền `sale.discount` có thêm ô "% tối đa". Vai trò `owner` chỉ xem, không sửa.
  - **StoreSettingsPage:** tên, địa chỉ, SĐT cửa hàng.
  - Sau khi lưu thay đổi vai trò của chính mình mà server huỷ phiên, ứng dụng đưa về màn đăng nhập (đã có sẵn nhờ `onUnauthenticated`).

- [ ] **Step 1: Viết test thất bại:**

```ts
it('vai trò owner hiển thị chỉ đọc');
it('tích sale.discount hiện ô % tối đa và gửi value khi lưu'); // body PATCH chứa {permission:"sale.discount", value: 15}
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run src/features/users`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** ba trang.
- [ ] **Step 4: Chạy kiểm tra tổng.** Lệnh `pnpm check`, kết quả mong đợi: lint, typecheck, vitest, clippy, cargo test đều PASS.
- [ ] **Step 5: Kiểm tra bản Tauri thật.** Chạy `pnpm tauri dev` trên máy sạch (xoá app data trước), đi lần lượt: chọn Máy chính → tạo cửa hàng → tạo user thu ngân có PIN → đăng xuất → đăng nhập bằng PIN → thấy menu đúng theo quyền → tạo sản phẩm có ảnh. Kết quả mong đợi: mọi bước đều chạy. Cuối cùng, gọi `curl http://<IP-LAN>:47615/api/v1/health` từ máy khác (hoặc chính máy đó), kết quả mong đợi: trả về JSON.
- [ ] **Step 6: Commit** — `feat(ui): người dùng, vai trò, thông tin cửa hàng`
