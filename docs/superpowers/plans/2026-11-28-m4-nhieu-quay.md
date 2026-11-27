# M4 — Nhiều quầy: Kế hoạch triển khai

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Nhiều quầy bán cùng lúc trong LAN, dùng chung một máy chính:

- chế độ **quầy phụ** (desktop) nối tới máy chính: tìm qua mDNS `_posstudio._tcp` hoặc nhập IP:cổng;
- **ghép nối bằng mã 6 số** (hết hạn sau 5 phút) đổi lấy device token; danh sách thiết bị, đổi tên, **thu hồi**, ghép lại;
- **WebSocket `/api/v1/events`**: máy chính phát sự kiện thay đổi (hàng, giá, tồn, nhập, kiểm, cài đặt, hoá đơn, trả hàng, khách, ca, quỹ, thiết bị, phiên, tắt máy); client làm mới cache TanStack Query theo sự kiện;
- **mất kết nối**: banner, khoá thao tác ghi, tự kết nối lại có backoff; **bắt tay phiên bản** với màn hình "không tương thích".

Kèm theo là các việc chặn M4 còn tồn từ M1 và M3:

- device token do **Rust** giữ (không chỉ localStorage), kéo theo cấu hình máy in `printer.<device_id>` không mất khi mất dữ liệu WebView2;
- test thiết bị bị thu hồi khi `authenticate` và phiên dùng từ thiết bị khác;
- tắt server quá thời gian chờ vẫn giữ DB mở (`SERVER_START_FAILED` khi mở lại);
- `validate_server_url` nhận `http://[::1]junk`.

**Architecture:**

- `pos-core`:
  - module mới `auth/devices.rs`: mã ghép nối, ghép nối / ghép lại, danh sách, đổi tên, thu hồi, cấp lại token máy chính (gọi trong tiến trình, không qua mạng), hiện diện;
  - module mới `events.rs`: sau mỗi `Db::write` đã commit, `Db` đọc các dòng `change_log` mới (theo `seq`) và dịch ra `DomainEvent` (kind + danh sách id) đặt vào hộp thư `outbox`. **Sự kiện sinh từ `change_log`, không rải lệnh phát sự kiện ở từng route** (N5);
  - `Db::close()` để nhả file khi tắt server.
- `pos-api`:
  - `hub.rs`: `EventHub` (tokio `broadcast`), danh sách kết nối WS đang mở (để biết thiết bị nào đang online), kiểm lại phiên / thiết bị của từng kết nối;
  - `routes/devices.rs`, `routes/events.rs` (WebSocket, axum feature `ws`);
  - `discovery.rs` (feature `discovery`, mặc định bật): quảng bá / tìm mDNS bằng crate `mdns-sd`, liệt kê IP LAN bằng `if-addrs`; `serve()` quảng bá khi `ServerConfig.advertise` có giá trị;
  - `AppState::db` lấy `outbox` sau closure rồi phát lên hub; `AppState` có cờ `closing` (503 `SERVER_SHUTTING_DOWN`); `ServerHandle::shutdown_and_wait` gửi `server.shutdown`, đóng WS, chờ, rồi `Db::close()`.
- `src-tauri`: `credentials.rs` giữ device token trong `app_data_dir/device.json`; lệnh `save_device_credentials`, `forget_server`, `discover_servers`, `rediscover_server`, `device_hostname`; máy chính tự cấp lại token khi file mất; CSP thêm `ws:`.
- Frontend:
  - `lib/api/events.ts` (client WS thuần: hello, heartbeat, backoff, close code) + `eventMap.ts` (sự kiện → query key) + `EventsBridge` gắn trong phần đã đăng nhập;
  - `stores/connection.ts` (trạng thái kết nối), `ConnectionBanner`, `useWriteLock`; `client.ts` từ chối request ghi khi mất kết nối (`OFFLINE`);
  - `features/connect/*` (chọn chế độ quầy, tìm máy chính, ghép nối, các màn trạng thái, không tương thích);
  - `features/devices/*` (trang Thiết bị trên máy chính), mục "Thiết bị này" trong Cài đặt.

**Tech Stack:** như M3. Thêm các crate sau:

- `axum` bật thêm feature `ws`; `futures-util 0.3` (tách Sink/Stream của WebSocket);
- `mdns-sd` (crate mDNS thuần Rust trên crates.io; lấy bản 0.x mới nhất lúc làm bằng `cargo search mdns-sd`, ghim minor trong workspace `Cargo.toml`). API dùng: `ServiceDaemon::new`, `ServiceInfo::new(..).enable_addr_auto()`, `register`, `unregister`, `browse` → `ServiceEvent::ServiceResolved`;
- `if-addrs` (liệt kê địa chỉ IPv4 của máy chính để hiện trên hộp "Thêm thiết bị"; `mdns-sd` đã kéo crate này nên không tăng cây phụ thuộc);
- dev-dependency `tokio-tungstenite` (client WS trong test; chọn bản cùng dòng `tungstenite` mà `axum` 0.8 dùng, xem `Cargo.lock` sau khi bật `ws`).

**Spec:** [../specs/2026-11-26-pos-studio-design.md](../specs/2026-11-26-pos-studio-design.md), các mục:

- 2.2 (máy chính tắt thì quầy phụ dừng bán), 2.3 (quét → dòng < 150 ms ở quầy phụ);
- 5.1–5.4 (chế độ thiết bị, ghép nối, mất kết nối, bảo mật đường truyền, bắt tay phiên bản);
- 5.5 (phiên gắn với thiết bị, quyền "thiết bị");
- 6.2 (`devices`), 8 (sự kiện WS), 12 (kiểm thử ghép nối, thu hồi, sự kiện WS; kiểm thử tay quầy phụ qua LAN, mất kết nối), 13 (mDNS bị chặn → luôn có nhập IP tay; tường lửa).

Ghi chép các mốc trước:

- [2026-11-26-m1-followups.md](2026-11-26-m1-followups.md): ba việc M4 trong bảng "Việc chặn các mốc sau";
- [2026-11-27-m2-followups.md](2026-11-27-m2-followups.md): K10 (`invalidateInventory`);
- [2026-11-28-m3-followups.md](2026-11-28-m3-followups.md): S11 (cấu hình máy in theo thiết bị), S14 (`invalidateSales`), B9, hai việc chặn M4.

## Global Constraints

- Giữ nguyên ràng buộc của M1–M3 và các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11. Các điểm hay bị quên:
  - `pos-core` không biết HTTP / Tauri / WebSocket; `pos-api` là nơi **duy nhất** kiểm đăng nhập và quyền, **kể cả kết nối WS**; `src-tauri` mỏng, không có nghiệp vụ;
  - chuỗi giao diện nằm trong `src/locales/vi.ts`; lỗi nghiệp vụ dùng `VALIDATION_FAILED{field, reason}` và giao diện hiện nguyên văn `reason` (B8);
  - không thêm biến thể `CoreError` mới. Mã lỗi chỉ ở tầng API: `SERVER_SHUTTING_DOWN` (503, `ApiError::new`). Mã chỉ ở client: `OFFLINE` (không gửi request);
  - bảng mới thuộc loại **cục bộ** (R4: không có 7 cột đồng bộ, không trigger) trừ khi ghi khác.
- **Migration:** chỉ thêm `0005_devices.sql`, không sửa `0001`–`0004`. Số bảng đồng bộ vẫn là 33.
- **Quyền:** quản lý thiết bị (tạo mã ghép nối, xem danh sách, đổi tên, thu hồi) cần `system.devices`. `POST /devices/pair` chỉ cần header phiên bản (thiết bị chưa có token). WS cần **cả** device token và session token (spec 5.5).
- **Token:** device token là `new_token()` 32 byte, DB chỉ lưu `sha256_hex`. Token thô chỉ trả **một lần** (ghép nối / cấp lại). Không bao giờ đặt token vào URL, query string hay log (WS gửi token trong tin nhắn `hello`, N7).
- **Sự kiện không mang dữ liệu** (spec 8): chỉ `kind`, danh sách `ids`, `seq`, `origin_device_id`, `at`. Client tự gọi lại API để lấy dữ liệu theo quyền của mình.
- **Hợp đồng:** sau mỗi thay đổi API chạy `pnpm gen:contract` và commit `contract/openapi.json` + `src/lib/api/schema.d.ts`. Đường WS được ghi trong OpenAPI (mô tả + `EventDto`), để server Go ở Phase 2 làm theo.
- **Windows:**
  - mọi lệnh cargo chạy với `CARGO_TARGET_DIR=D:/Github/techblog/pos-studio/.claude/target` (PowerShell: `$env:CARGO_TARGET_DIR='D:/Github/techblog/pos-studio/.claude/target'`);
  - prettier: `pnpm exec prettier --check --end-of-line auto .` (sửa: `--write`);
  - vitest: `pnpm vitest run --maxWorkers=3 <đường dẫn>`; `pnpm check` chạy `vitest` không giới hạn worker nên khi máy bận thì chạy từng lệnh riêng;
  - tường lửa Windows hỏi quyền lần đầu khi máy chính lắng nghe `0.0.0.0` (TCP cổng API) và UDP 5353 (mDNS): chọn "Private networks".
- **Hiệu năng:** đường nóng (`GET /sales/lookup`, `authenticate`) không thêm truy vấn nào. Việc đọc `change_log` chỉ chạy sau `Db::write` đã commit (một truy vấn theo khoá chính `seq`).

## Review Focus

1. **Ghép nối không đoán được.** Mã 6 số chỉ có một mã hiệu lực mỗi lúc, hết hạn sau 5 phút, sai 5 lần thì mã bị huỷ (xác suất đoán trúng ≤ 5 / 10⁶). Lần sai phải được đếm **dù request lỗi** (đếm ngoài transaction bị rollback). Token chỉ trả một lần, DB chỉ có hash. Test: `pairing_code_burns_after_five_failures`, `pairing_code_expires_after_5_minutes`, `issuing_new_code_invalidates_old` (Task 2); `pair_endpoint_needs_only_version_header` (Task 3).
2. **Thu hồi có hiệu lực ngay ở mọi đường.** Thu hồi thiết bị B: request HTTP kế tiếp của B trả 401 `DEVICE_REVOKED`; kết nối WS của B nhận `device.revoked` rồi đóng mã 4403 trong ≤ 1 giây; mọi phiên của B bị xoá; không thu hồi được máy chính hay thiết bị đang gọi; quầy B về màn ghép nối và xoá token. Test: `authenticate_rejects_revoked_device`, `session_from_other_device_is_rejected`, `revoke_deletes_sessions_not_main_not_self` (Task 2); `revoke_pushes_device_revoked_and_closes_ws` (Task 5); "nhận device.revoked → xoá token, về màn ghép nối" (Task 8).
3. **Sự kiện không sót.** Mọi bảng đồng bộ đều dịch được ra một kind sự kiện hoặc nằm trong danh sách bỏ qua có chủ đích (test quét `sqlite_master`). Mọi query key trong `INVENTORY_KEYS ∪ SALES_KEYS` (và các key khác của dữ liệu dùng chung) đều được ít nhất một sự kiện làm mới. Bán ở quầy A thì quầy B nhận `invoice.changed` + `stock.changed` (kèm `product_id`) trong cùng giây. Test: `every_synced_table_maps_to_event_or_is_ignored`, `checkout_emits_invoice_stock_cash_events` (Task 4); `sale_on_a_reaches_b` (Task 5); "mọi key đều có sự kiện" (Task 8).
4. **Mất kết nối không gây bán trùng.** Khi offline, client từ chối request ghi với `OFFLINE` **trước khi gửi**, nên lỗi này là "chắc chắn chưa ghi", **trừ** tab đã ở trạng thái "chưa rõ kết quả" (vẫn khoá, như B6/M3-review-8). Kết nối lại thì làm mới toàn bộ cache. Tab hoá đơn chờ không mất. Test: `definitelyNotSaved` với `OFFLINE` (Task 8); "offline: F9 bị khoá, tab unknown vẫn khoá" (Task 10).
5. **Tắt server nhả DB và cổng.** Có WS đang mở, `shutdown_and_wait` vẫn xong nhanh (gửi `server.shutdown`, đóng WS trước). Quá thời gian chờ (một request đang giữ khoá DB) thì vẫn đóng file DB; mở lại cùng thư mục và cùng cổng thành công; đổi tên `pos.db` được (Windows). Test: `shutdown_with_open_ws_is_fast`, `shutdown_timeout_still_releases_db` (Task 1, Task 5).
6. **Mất dữ liệu WebView2 không khoá chủ khỏi máy chính.** Xoá localStorage / thư mục `EBWebView` → máy chính vẫn có token (từ `device.json`); xoá cả `device.json` → shell cấp lại token cho **đúng thiết bị máy chính cũ** (cùng `device_id`), nên cấu hình máy in `printer.<device_id>` và ca đang mở vẫn còn. Test: `reissue_main_token_keeps_device_id_and_printer_config` (Task 2), `ensure_main_token_*` (Task 7).

## Kiểm thử và môi trường dev

- **Rust core:** SQLite trong bộ nhớ, đồng hồ giả (`now_ms` truyền vào, `set_wall_clock_for_test`).
- **Rust API:**
  - HTTP: `oneshot` trên router như các mốc trước (`tests/common`), có `send_from` để giả lập IP LAN;
  - WS và vòng đời server: **server axum thật trên cổng tạm** (`127.0.0.1:0`) dựng bằng `serve()` trên thư mục dữ liệu đã seed (`pos_core::testing::seeded_db_at`), client `tokio-tungstenite`. HTTP trong các test này đi qua `ServerHandle::router_for_test()` (cùng `AppState` với server thật) để không cần thêm client HTTP;
  - mDNS: test thuần cho TXT / tên instance / lọc IP; test quảng bá → tìm thấy trên máy thật để `#[ignore]` (multicast hay bị chặn trên CI và Windows chưa mở tường lửa).
- **Frontend (Vitest):** WebSocket giả (`FakeWebSocket` trong `src/test/`), `vi.useFakeTimers()` cho heartbeat / backoff; `native.ts` được mock.
- **Hai quầy trên một máy dev (trình duyệt):**
  - `pnpm seed`, rồi `pnpm dev:api` (lắng nghe `0.0.0.0:47615`), `pnpm dev` (`http://localhost:1420`);
  - mỗi thiết bị là **một profile trình duyệt riêng** (localStorage tách theo profile): máy chính = profile thường (dùng token seed); quầy 1, quầy 2 = hai profile khác (`chrome --user-data-dir=<thư mục>` hoặc Edge + Chrome). Cửa sổ ẩn danh của Chrome dùng chung một kho nên chỉ làm được một quầy;
  - profile quầy mở `http://localhost:1420/?mode=counter` một lần → chọn "Máy bán phụ" → nhập `127.0.0.1:47615` → mã ghép nối lấy ở trang Thiết bị của profile máy chính (hoặc `pos-server --print-pairing-code`);
  - máy chính thứ hai (thử "khác cửa hàng"): `cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata-2 --seed-demo --force`, rồi `cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata-2 --port 47616`.
- **Tauri / LAN thật:** xem Task 11 bước 6.

---

## Cấu trúc file

```
crates/pos-core/
  migrations/0005_devices.sql
  src/auth/devices.rs
  src/events.rs
  src/{db.rs (outbox, seen_seq, close), lib.rs, testing.rs (seeded_db_at, add_paired_device)}
  tests/{devices.rs, events.rs}  (+ sửa auth.rs, db.rs)
crates/pos-api/
  Cargo.toml                       (axum ws, futures-util, mdns-sd, if-addrs; dev: tokio-tungstenite)
  src/{hub.rs, discovery.rs, lib.rs (AppState::new, closing, hub; ServerConfig.advertise;
       ServerHandle::{ensure_main_token, router_for_test}), extract.rs, error.rs, dto.rs}
  src/routes/{devices.rs, events.rs, mod.rs, auth.rs (MeResponse.device), health.rs (store_id)}
  src/bin/pos-server.rs            (--mdns, --print-pairing-code)
  tests/{devices_api.rs, events_ws.rs, discovery.rs}  (+ sửa headers.rs, shutdown.rs, common/mod.rs)
src-tauri/
  src/{credentials.rs, lib.rs, device_config.rs}, tauri.conf.json (CSP ws:)
src/
  lib/native.ts, lib/api/{client.ts, errors.ts, hooks.ts, invalidate.ts, events.ts, eventMap.ts,
                          EventsBridge.tsx}
  stores/{connection.ts, session.ts}
  hooks/useWriteLock.ts
  components/ConnectionBanner.tsx
  features/connect/{ModeSelect.tsx, FindServerPage.tsx, PairPage.tsx, StatusScreens.tsx,
                    IncompatiblePage.tsx, connectModel.ts}
  features/devices/{DevicesPage.tsx, AddDeviceDialog.tsx, devicesModel.ts}
  features/settings/ThisDeviceSection.tsx
  app/{App.tsx, Gate.tsx, Layout.tsx, router.tsx}, main.tsx
  test/FakeWebSocket.ts
docs/superpowers/plans/2026-11-29-m4-followups.md   (Task 11)
```

---

### Task 1: Việc chặn M1 — tắt server nhả DB, `validate_server_url`

**Files:**

- Modify:
  - `crates/pos-core/src/db.rs`: thêm `pub fn close(&mut self) -> Result<(), CoreError>` và `pub fn is_closed(&self) -> bool`;
  - `crates/pos-api/src/lib.rs`: `AppState { db, data_dir, closing: Arc<AtomicBool> }` + `pub fn AppState::new(db: Db, data_dir: PathBuf) -> AppState`; `AppState::db` trả 503 `SERVER_SHUTTING_DOWN` khi `closing`; `ServerHandle` giữ một bản `AppState`; `shutdown_and_wait` đóng DB; `#[doc(hidden)] pub fn ServerHandle::db_for_test(&self) -> Arc<Mutex<Db>>`;
  - `crates/pos-api/src/error.rs`: `pub fn ApiError::shutting_down() -> ApiError`;
  - `crates/pos-api/tests/common/mod.rs`: dùng `AppState::new` (các test dựng `AppState { .. }` bằng tay cũng sửa theo);
  - `src-tauri/src/device_config.rs`: sửa `validate_server_url`.
- Test: `crates/pos-api/tests/shutdown.rs`, `crates/pos-core/tests/db.rs`, `src-tauri/src/device_config.rs` (mod tests)

**Interfaces:**

- Produces:
  - `Db::close`: thay `self.conn` bằng `Connection::open_in_memory()` **trống** (không migration) qua `std::mem::replace`, gọi `close()` trên kết nối file cũ (trả lỗi nếu SQLite báo bận), đặt `closed = true`. Gọi lần hai không làm gì.
  - `ServerHandle::shutdown_and_wait(timeout)`, theo thứ tự:
    1. `closing = true` (request mới vào `AppState::db` nhận 503);
    2. gửi tín hiệu graceful shutdown; chờ tác vụ serve tối đa `timeout`, quá thì `abort()`;
    3. lấy khoá DB trên `spawn_blocking` (chờ thêm tối đa `timeout`; closure đang chạy dở phải xong trước), rồi `Db::close()`; quá hạn thì `eprintln!("[pos-api] SERVER_STOP_TIMEOUT …")`.

    Task 5 chèn thêm bước "phát `server.shutdown` + đóng mọi WS" trước bước 2.

  - `validate_server_url`: dạng `[v6]` chỉ nhận phần sau `]` là rỗng hoặc `:port`; `http://[]` bị từ chối.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/shutdown.rs
#[tokio::test] async fn shutdown_timeout_still_releases_db() { /* serve trên tempdir, cổng 0; lấy db_for_test(); một thread giữ khoá DB 1,5 s;
   trong lúc đó bắn GET /api/v1/health qua TCP thô (request kẹt trong spawn_blocking); shutdown_and_wait(300ms) → trả về sau khi khoá được nhả;
   sau đó: db_for_test().lock().is_closed() == true; std::fs::rename(pos.db, pos.db.bak) Ok (Windows: file không còn bị mở); đổi lại tên;
   serve() lần hai trên CÙNG cổng (local_addr của lần một) và cùng data_dir → Ok */ }
#[tokio::test] async fn requests_after_closing_get_503() { /* AppState::new(seeded_db, tempdir) + closing.store(true) → GET /auth/me (oneshot) → 503 SERVER_SHUTTING_DOWN */ }
// crates/pos-core/tests/db.rs
#[test] fn close_releases_file_and_is_idempotent() { /* Db::open(tempfile) → close() → close() Ok; is_closed; rename file Ok; Db::open lại Ok, schema_version giữ nguyên */ }
// src-tauri/src/device_config.rs
#[test] fn validate_server_url_rejects_junk_after_ipv6() { /* "http://[::1]junk", "http://[::1]:", "http://[]", "http://[::1]:0" → Err; "http://[::1]" → Ok; "http://[fe80::1]:47615" → Ok */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api --test shutdown`, `cargo test -p pos-core --test db`, `cargo test -p pos-studio`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `fix(server): tắt server luôn đóng DB kể cả khi quá thời gian chờ; chặn rác sau địa chỉ IPv6`

### Task 2: Thiết bị và ghép nối (core) + test thu hồi / phiên khác thiết bị

**Files:**

- Create: `crates/pos-core/migrations/0005_devices.sql`, `crates/pos-core/src/auth/devices.rs`, `crates/pos-core/tests/devices.rs`
- Modify:
  - `crates/pos-core/src/db.rs`: thêm `(5, include_str!("../migrations/0005_devices.sql"))`;
  - `crates/pos-core/src/auth/{mod.rs,session.rs}`: `find_device` thành `pub(crate)`; thêm `pub fn session_status(db: &Db, device_id: &str, session_token_hash: &str, now_ms: i64) -> Result<(), CoreError>` (chỉ đọc, **không** gia hạn phiên / ghi hiện diện; dùng cho kiểm lại kết nối WS ở Task 5);
  - `crates/pos-core/src/testing.rs`: `pub fn seeded_db_at(path: &Path) -> (Db, SeedIds)`, `pub fn add_paired_device(db: &mut Db, name: &str) -> (String /*id*/, String /*token*/)`;
  - `crates/pos-core/tests/{auth.rs,db.rs}`: `schema_version` = 5.
- Test: `crates/pos-core/tests/devices.rs`, `crates/pos-core/tests/auth.rs`

**Interfaces:**

- Produces, `0005_devices.sql`:
  - `pairing_codes(code TEXT PRIMARY KEY /*6 chữ số*/, created_by TEXT NOT NULL /*user*/, created_at TEXT NOT NULL, expires_at TEXT NOT NULL, failures INTEGER NOT NULL DEFAULT 0, replace_device_id TEXT)` — bảng **cục bộ** (R4);
  - `ALTER TABLE device_presence ADD COLUMN last_ip TEXT` và `ADD COLUMN app_version TEXT` (cục bộ);
  - `ALTER TABLE devices ADD COLUMN paired_at TEXT` (bảng đồng bộ; trigger tự sinh lại). Dòng cũ: `paired_at = created_at`.
- Produces, `auth::devices`:
  - `pub enum DeviceKind { Main, Counter, Mobile }` (`as_str` `main|counter|mobile`).
  - `pub struct DeviceInfo { pub id, pub name, pub kind: DeviceKind, pub created_at, pub paired_at: String, pub revoked_at: Option<String>, pub last_seen_at: Option<String>, pub last_ip: Option<String>, pub app_version: Option<String> }`.
  - `pub struct PairingCode { pub code: String, pub expires_at: String, pub replace_device_id: Option<String> }`.
  - `pub fn issue_pairing_code(db: &mut Db, actor: &Actor, replace_device_id: Option<&str>, now_ms: i64) -> Result<PairingCode, CoreError>`:
    - cần `system.devices`; xoá mọi mã cũ (mỗi lúc chỉ một mã, N1);
    - mã sinh bằng `getrandom`, lấy mẫu loại bỏ để đều trên `000000..=999999`, đủ 6 chữ số;
    - `replace_device_id` phải là thiết bị `counter|mobile` có thật (field `replace_device_id`), không phải `main`;
    - audit `device.pairing_code` (không ghi mã vào audit).
  - `pub fn cancel_pairing_code(db, actor) -> Result<(), CoreError>` (cần `system.devices`).
  - `pub struct PairInput { pub code: String, pub name: String, pub kind: DeviceKind }`, `pub struct Paired { pub device_id, pub device_token, pub store_id, pub store_name, pub name, pub kind: DeviceKind, pub replaced: bool }`.
  - `pub fn pair(db: &mut Db, input: PairInput, now_ms: i64) -> Result<Paired, CoreError>`, theo thứ tự:
    - `code` không đúng 6 chữ số → field `code` "mã gồm 6 chữ số" (không đếm lần sai);
    - `name` cắt khoảng trắng, 1..=50 ký tự (field `name`); `kind` là `main` → field `kind`;
    - **bước đếm (ngoài transaction ghi, commit ngay):** không có mã hiệu lực → field `code` "chưa có mã ghép nối, hãy tạo mã trên máy chính"; mã hết hạn → xoá mã, "mã đã hết hạn"; mã khác → `failures += 1`, đủ 5 thì xoá mã và trả "nhập sai quá 5 lần, hãy tạo mã mới trên máy chính", chưa đủ thì "mã ghép nối không đúng";
    - **bước ghi (`db.write` với `Actor::system(<id thiết bị mới hoặc thiết bị được thay>)`):** xoá mã; không có `replace_device_id` → `INSERT devices(kind, name, token_hash, paired_at)`; có → `UPDATE devices SET token_hash, revoked_at = NULL, name, paired_at` (kind phải khớp, khác thì field `kind`), xoá mọi phiên của thiết bị đó, `replaced = true`; audit `device.pair` với `user_id = created_by` của mã.
  - `pub fn list_devices(db, actor) -> Result<Vec<DeviceInfo>, CoreError>`: cần `system.devices`; máy chính đầu tiên, rồi theo `paired_at`.
  - `pub fn device_info(db: &Db, device_id: &str) -> Result<DeviceInfo, CoreError>` (không kiểm quyền; dùng cho `/auth/me`).
  - `pub fn rename_device(db, actor, id, name) -> Result<DeviceInfo, CoreError>`: cần `system.devices`; audit `device.rename`.
  - `pub fn revoke_device(db, actor, id, now_ms) -> Result<DeviceInfo, CoreError>`: cần `system.devices`; `main` → field `id` "không thu hồi được máy chính"; `id == actor.device_id` → field `id` "không thu hồi thiết bị đang dùng"; đã thu hồi thì trả nguyên (không ghi); xoá mọi phiên của thiết bị; xoá mã ghép nối đang trỏ `replace_device_id` tới nó; audit `device.revoke`. Ca đang mở của thiết bị **giữ nguyên** (N4).
  - `pub fn reissue_main_token(db: &mut Db, now_ms: i64) -> Result<(String /*device_id*/, String /*token*/), CoreError>`: chưa setup → `SETUP_REQUIRED`; đổi `token_hash` của thiết bị `main` (cùng `device_id`); audit `device.reissue_token`. **Không có route HTTP nào gọi hàm này** (N3).
  - `pub fn check_main_token(db: &Db, token: &str) -> bool`: token khớp thiết bị `main` chưa thu hồi.
  - `pub fn record_presence(db: &mut Db, device_id: &str, ip: Option<&str>, app_version: Option<&str>, now_ms: i64) -> Result<(), CoreError>` (ghi `device_presence`; `app_version` ≤ 32 ký tự).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-core/tests/devices.rs
#[test] fn pair_with_valid_code_creates_counter_device_and_token_works() { /* chủ issue → pair{code, "Quầy 1", Counter} → login(token, thu_ngan) Ok; devices có 2 dòng; token_hash ≠ token; mã đã bị xoá (pair lại cùng mã → "chưa có mã") */ }
#[test] fn pairing_code_expires_after_5_minutes() { /* issue tại T0; pair tại T0+5ph+1ms → field code "mã đã hết hạn"; pair tại T0+4ph59s với mã mới → Ok */ }   // RF1
#[test] fn pairing_code_burns_after_five_failures() { /* 4 lần mã sai → "không đúng" và failures = 4 (đã commit dù lỗi); lần 5 → "nhập sai quá 5 lần"; mã đúng sau đó → "chưa có mã" */ }   // RF1
#[test] fn issuing_new_code_invalidates_old() { /* issue A, issue B → pair(A) sai, pair(B) Ok */ }
#[test] fn malformed_code_and_bad_name_kind_rejected_without_counting() { /* "12345", "12a456" → field code, failures 0; name "" / 51 ký tự → field name; kind Main → field kind */ }
#[test] fn issue_needs_system_devices() { /* thu_ngan → PERMISSION_DENIED system.devices */ }
#[test] fn repair_replaces_token_keeps_device_id_and_unrevokes() { /* pair "Quầy 1" (id D, token T1); thu ngân đăng nhập trên D; revoke D; issue(replace D) → pair "Quầy 1 mới" → device_id == D, replaced, revoked_at NULL, T1 hết dùng (UNAUTHENTICATED), token mới login Ok, phiên cũ của D không còn */ }   // N2
#[test] fn revoke_deletes_sessions_not_main_not_self() { /* revoke main → field id; chủ trên D revoke D → field id; chủ trên main revoke D → sessions của D = 0; revoke lần hai không đổi updated_at; audit device.revoke */ }   // RF2
#[test] fn reissue_main_token_keeps_device_id_and_printer_config() { /* sales::printer::set_for_device(chủ trên main, Network 192.168.1.50:9100); reissue → device_id == main; token cũ → UNAUTHENTICATED; login(token mới) → printer get_for_device trả đúng Network; check_main_token(mới) true, (cũ) false */ }   // RF6
#[test] fn list_devices_has_presence_fields() { /* record_presence(D, "192.168.1.21", "0.1.0") → list có last_ip, app_version, last_seen_at; thiết bị chính đứng đầu */ }
#[test] fn migration_5_adds_pairing_and_presence_columns() { /* open_at_version_for_test(…, 4) rồi Db::open → schema_version 5; devices.paired_at = created_at; pairing_codes không có trigger; synced vẫn 33 */ }
// crates/pos-core/tests/auth.rs (việc chặn M1)
#[test] fn authenticate_rejects_revoked_device() { /* add_paired_device D; login thu_ngan trên D; revoke_device(chủ trên main, D) → authenticate(D token, phiên) → DEVICE_REVOKED; login trên D → DEVICE_REVOKED */ }   // RF2
#[test] fn session_from_other_device_is_rejected() { /* phiên tạo trên D1; authenticate(token D2, phiên D1) → UNAUTHENTICATED; phiên vẫn còn và dùng được trên D1 */ }   // RF2
#[test] fn session_status_is_read_only() { /* session_status không đổi expires_at / device_presence; phiên hết hạn → UNAUTHENTICATED; thiết bị thu hồi → DEVICE_REVOKED */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test devices --test auth --test db`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** migration, `auth::devices`, `session_status`, các hàm `testing`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(devices): mã ghép nối 6 số, ghép nối, thu hồi, cấp lại token máy chính`

### Task 3: API thiết bị, ghép nối, bắt tay phiên bản

**Files:**

- Create: `crates/pos-api/src/routes/devices.rs`, `crates/pos-api/tests/devices_api.rs`
- Modify:
  - `crates/pos-api/src/{lib.rs,dto.rs,routes/mod.rs,extract.rs,error.rs}`;
  - `crates/pos-api/src/routes/{auth.rs,health.rs}`;
  - `crates/pos-api/src/bin/pos-server.rs`: cờ `--print-pairing-code` (in ra một mã mới khi server khởi động, dùng actor hệ thống của máy chính; chỉ để dev / e2e);
  - `crates/pos-api/tests/headers.rs`: thêm `/api/v1/devices/pair` vào `NO_SESSION`;
  - `contract/openapi.json`, `src/lib/api/schema.d.ts`, `src/locales/vi.ts`.
- Test: `crates/pos-api/tests/devices_api.rs`, `crates/pos-api/tests/headers.rs`

**Interfaces:**

- Consumes: `auth::devices` (Task 2).
- Produces, route:
  - `POST /api/v1/devices/pairing-codes` (`system.devices`), body `{replace_device_id?}` → `PairingCodeDto { code, expires_at, replace_device_id?, addresses: Vec<String> }`. `addresses` = các `ip:port` LAN của máy chính (Task 6 điền; task này trả `[]`);
  - `DELETE /api/v1/devices/pairing-codes/current` (`system.devices`) → 204;
  - `POST /api/v1/devices/pair` (chỉ header phiên bản, `VersionOnly`) body `PairRequest { code, name, kind: "counter"|"mobile" }` → `PairResponse { device_id, device_token, store_id, store_name, name, kind, replaced }`. Chưa setup → 409 `SETUP_REQUIRED`;
  - `GET /api/v1/devices` (`system.devices`) → `Vec<DeviceDto>`; `DeviceDto` = `DeviceInfo` + `online: bool` (task này luôn `false`; Task 5 lấy từ hub) + `is_current: bool`;
  - `PATCH /api/v1/devices/{id}` (`system.devices`) body `{name}` → `DeviceDto`;
  - `POST /api/v1/devices/{id}/revoke` (`system.devices`) → `DeviceDto`.
- Produces, thay đổi route có sẵn:
  - `GET /api/v1/health` thêm `store_id: Option<String>` (công khai, N14);
  - `GET /api/v1/auth/me` thêm `device: DeviceSummaryDto { id, name, kind }`;
  - `ApiError::version_mismatch()`: `details` = `{ server: API_VERSION, server_app_version: CARGO_PKG_VERSION }` (giữ khoá `server` cho client cũ);
  - header mới `X-Pos-App-Version` (tuỳ chọn): khai báo `extract::APP_VERSION_HEADER`, thêm vào `allow_headers` của CORS; route chưa dùng (Task 5 ghi vào hiện diện).
- `vi.ts`: `vi.devices.*` (để Task 10 dùng), `vi.error.SERVER_SHUTTING_DOWN`, `vi.error.DEVICE_REVOKED`.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/devices_api.rs
#[tokio::test] async fn pair_flow_over_http_from_lan() { /* chủ POST pairing-codes → code; send_from(192.168.1.21) POST /devices/pair chỉ có x-pos-api-version → 200 có device_token, store_id == health.store_id; login thu_ngan với token mới → 200; GET /auth/me → device.kind "counter" */ }
#[tokio::test] async fn pair_endpoint_needs_only_version_header() { /* thiếu header phiên bản → 409 API_VERSION_MISMATCH; có header, mã sai → 400 field code; JSON hỏng → 400 */ }   // RF1
#[tokio::test] async fn pair_before_setup_is_409() { /* router trên DB chưa setup → SETUP_REQUIRED */ }
#[tokio::test] async fn device_routes_need_system_devices() { /* thu_ngan: GET /devices, POST pairing-codes, PATCH, revoke → 403 system.devices */ }
#[tokio::test] async fn revoke_over_http_then_device_gets_device_revoked() { /* pair D, thu_ngan login trên D; chủ revoke D → 200 revoked_at; D GET /auth/me → 401 DEVICE_REVOKED; chủ revoke main → 400 field id */ }
#[tokio::test] async fn list_marks_current_device() { /* chủ trên main GET /devices → main.is_current true, D false */ }
#[tokio::test] async fn version_mismatch_details_have_server_app_version() { /* header "0" → 409, details.server "1", details.server_app_version == env!("CARGO_PKG_VERSION") */ }
#[tokio::test] async fn health_has_store_id_after_setup() { /* trước setup: không có store_id; sau: = SeedIds.store_id */ }
#[tokio::test] async fn cors_allows_app_version_header() { /* OPTIONS preflight từ http://localhost:1420 với Access-Control-Request-Headers: x-pos-app-version → cho phép */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api --test devices_api --test headers`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** route, DTO (`PairingCodeRequest`, `PairingCodeDto`, `PairRequest`, `PairResponse`, `DeviceKindDto`, `DeviceDto`, `DeviceSummaryDto`, `RenameDeviceRequest`), cờ `--print-pairing-code`; `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, kết quả mong đợi: PASS (bảng test header tự phủ route mới; `contract.rs` khớp file đã sinh).
- [ ] **Step 5: Commit** — `feat(api): ghép nối thiết bị, danh sách và thu hồi; bắt tay phiên bản kèm bản ứng dụng máy chính`

### Task 4: Sự kiện miền sinh từ `change_log` (core)

**Files:**

- Create: `crates/pos-core/src/events.rs`, `crates/pos-core/tests/events.rs`
- Modify: `crates/pos-core/src/{db.rs,lib.rs}`
- Test: `crates/pos-core/tests/events.rs`

**Interfaces:**

- Produces, `events`:
  - `pub enum EventKind { ProductChanged, PriceChanged, StockChanged, CatalogChanged, SupplierChanged, PurchaseChanged, StocktakeChanged, InvoiceChanged, SaleReturnChanged, CustomerChanged, ShiftChanged, CashChanged, SettingsChanged, UserChanged, DeviceChanged, DeviceRevoked }`, `as_str` lần lượt `product.changed`, `price.changed`, `stock.changed`, `catalog.changed`, `supplier.changed`, `purchase.changed`, `stocktake.changed`, `invoice.changed`, `sale_return.changed`, `customer.changed`, `shift.changed`, `cash.changed`, `settings.changed`, `user.changed`, `device.changed`, `device.revoked`.
  - `pub struct DomainEvent { pub kind: EventKind, pub ids: Vec<String>, pub truncated: bool, pub seq: i64 /*seq change_log lớn nhất của nhóm*/, pub origin_device_id: String }`. `ids` tối đa 200 phần tử, nhiều hơn thì `ids = []`, `truncated = true` (client hiểu là "làm mới cả loại").
  - `pub fn table_kind(table: &str) -> Option<EventKind>` và `pub const IGNORED_TABLES: &[&str] = &["audit_log"]`.
  - Bảng dịch (bảng → kind; `ids` là gì):

    | Bảng                                                                                   | Kind                                                                                          | `ids`                                          |
    | -------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------- |
    | `products`, `product_units`, `product_barcodes`, `product_images`                      | `product.changed`                                                                             | `product_id`                                   |
    | `product_units` có trường `sale_price` trong `changed_fields_json`, hoặc insert        | thêm `price.changed`                                                                          | `product_id`                                   |
    | `stock_ledger`, `stock_lots`, `product_cost`, `lots`                                   | `stock.changed`                                                                               | `product_id`                                   |
    | `industries`, `categories`                                                             | `catalog.changed`                                                                             | id dòng                                        |
    | `suppliers`, `supplier_debt_ledger`                                                    | `supplier.changed`                                                                            | `supplier_id`                                  |
    | `purchase_orders`, `purchase_order_lines`, `purchase_returns`, `purchase_return_lines` | `purchase.changed`                                                                            | id phiếu (bảng cha)                            |
    | `stocktakes`, `stocktake_lines`                                                        | `stocktake.changed`                                                                           | id phiếu                                       |
    | `invoices`, `invoice_lines`, `invoice_line_lots`                                       | `invoice.changed`                                                                             | id hoá đơn                                     |
    | `sale_returns`, `sale_return_lines`                                                    | `sale_return.changed`                                                                         | id phiếu trả                                   |
    | `customers`, `customer_debt_ledger`                                                    | `customer.changed`                                                                            | `customer_id`                                  |
    | `shifts`                                                                               | `shift.changed`                                                                               | id ca                                          |
    | `cash_entries`                                                                         | `cash.changed`                                                                                | id phiếu                                       |
    | `settings`                                                                             | `settings.changed`                                                                            | **`key`** (vd. `sales`, `printer.<device_id>`) |
    | `users`, `roles`, `role_permissions`                                                   | `user.changed`                                                                                | id dòng                                        |
    | `devices`                                                                              | `device.changed`; nếu `revoked_at` có trong trường đổi và khác NULL thì thêm `device.revoked` | id thiết bị                                    |

    Bảng con chỉ cần id cha: đọc bằng `SELECT <cột cha> FROM <bảng> WHERE id IN (…)` theo lô 500 id. Nhóm hơn 5.000 dòng `change_log` (vd. nhập Excel 20.000 hàng) thì bỏ tra id, phát mỗi kind một sự kiện `truncated`.
- Produces, `Db`:
  - trường `seen_seq: i64` (khởi tạo `MAX(change_log.seq)` sau migration) và `outbox: Vec<DomainEvent>`;
  - trong `run()` sau `tx.commit()`: đọc `SELECT seq, table_name, row_id, op, changed_fields_json, device_id FROM change_log WHERE seq > ?1 ORDER BY seq`, gọi `events::describe`, gộp theo kind (hợp `ids`, bỏ trùng), đẩy vào `outbox`, cập nhật `seen_seq`. Lỗi đọc không làm hỏng lần ghi đã commit: ghi log, đặt cờ `overflowed` (hub đổi thành `resync`, xem dưới);
  - `pub fn take_events(&mut self) -> Vec<DomainEvent>`; `outbox` quá 1.000 phần tử (không ai lấy, vd. `pos-server --seed-demo`) thì xoá và đặt cờ `overflowed`; `pub fn take_overflowed(&mut self) -> bool` (hub đổi thành sự kiện `resync`).

- [ ] **Step 1: Viết test thất bại:**

```rust
#[test] fn every_synced_table_maps_to_event_or_is_ignored() { /* quét sqlite_master như every_business_table_has_sync_columns_and_triggers: mọi bảng đồng bộ có table_kind Some hoặc nằm trong IGNORED_TABLES */ }   // RF3
#[test] fn product_update_emits_product_and_price_only_when_price_changes() { /* đổi tên hàng → [product.changed{ids:[p]}]; đổi sale_price đơn vị → product.changed + price.changed{ids:[p]} */ }
#[test] fn checkout_emits_invoice_stock_cash_events() { /* mở ca, checkout 2 hàng tiền mặt → take_events có invoice.changed{[inv]}, stock.changed{[p1,p2]}, cash.changed; không có shift.changed (checkout không sửa dòng shifts); mỗi kind một lần */ }   // RF3
#[test] fn settings_event_carries_keys() { /* sales::settings::update → settings.changed{ids:["sales"]}; printer set_for_device → ids ["printer.<main>"] */ }
#[test] fn revoke_emits_device_revoked() { /* revoke D → device.changed{[D]} + device.revoked{[D]}; rename D → chỉ device.changed */ }
#[test] fn origin_device_and_seq_are_set() { /* actor trên D ghi → origin_device_id == D; seq tăng dần giữa hai lần ghi */ }
#[test] fn failed_write_emits_nothing() { /* checkout lỗi STOCK_INSUFFICIENT → take_events rỗng */ }
#[test] fn large_import_is_truncated() { /* load_sample (200 hàng) với ngưỡng thử 50 (hằng #[cfg(feature="testing")] set_event_id_limit_for_test) → product.changed truncated, ids rỗng */ }
#[test] fn outbox_overflow_sets_flag() { /* 1.001 lần ghi không take → take_overflowed true, take_events rỗng */ }
#[test] fn reads_and_local_writes_emit_nothing() { /* authenticate, login, lookup → take_events rỗng */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core --test events`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, rồi `cargo test -p pos-core --release --test sales -- --ignored lookup_under_50ms`, kết quả mong đợi: PASS (tra hàng không chậm đi vì đường đọc không chạm `change_log`).
- [ ] **Step 5: Commit** — `feat(events): dịch change_log thành sự kiện miền sau mỗi lần ghi`

### Task 5: WebSocket `/api/v1/events`, hub, hiện diện, tắt server có WS

**Files:**

- Create: `crates/pos-api/src/hub.rs`, `crates/pos-api/src/routes/events.rs`, `crates/pos-api/tests/events_ws.rs`
- Modify:
  - workspace `Cargo.toml`: `axum` thêm feature `ws`; `futures-util = "0.3"`; dev `tokio-tungstenite`;
  - `crates/pos-api/src/lib.rs`: `AppState.hub: Arc<EventHub>`; `AppState::db` lấy `take_events()` / `take_overflowed()` ngay trong closure chặn rồi `hub.publish(..)` sau khi nhả khoá; `shutdown_and_wait` thêm bước `hub.shutdown()` trước graceful; `#[doc(hidden)] pub fn ServerHandle::router_for_test(&self) -> Router`;
  - `crates/pos-api/src/routes/{devices.rs (online = hub.online_device_ids()), auth.rs (logout → hub.revalidate_soon())}`;
  - `crates/pos-api/src/dto.rs`: `EventDto`, `EventKindDto`, `WsHelloDto`, `WsReadyDto`;
  - `crates/pos-api/tests/headers.rs`: hằng `WEBSOCKET: &[&str] = &["/api/v1/events"]`, bỏ qua trong các bảng kiểm header (đã có test riêng);
  - `crates/pos-api/tests/shutdown.rs`, `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/events_ws.rs`, `crates/pos-api/tests/shutdown.rs`

**Interfaces:**

- Consumes: `Db::take_events`, `session_status`, `record_presence`, `device_info` (Task 2, 4).
- Produces, giao thức WS (N7, N8):
  - URL `ws(s)://<máy chính>/api/v1/events?api_version=1`. Server **luôn** nhận nâng cấp; lỗi báo bằng tin nhắn rồi đóng với mã riêng, vì WebSocket của trình duyệt không đọc được mã HTTP khi nâng cấp thất bại.
  - Client gửi trong 5 giây đầu: `WsHelloDto { type: "hello", device_token, session_token, app_version?, last_seq? }`. Quá hạn hoặc JSON hỏng → đóng **4400**.
  - Kiểm tra: `api_version` ≠ `API_VERSION` → gửi `{kind:"error", code:"API_VERSION_MISMATCH", details:{server, server_app_version}}`, đóng **4409**; thiết bị không có → 4401; thiết bị thu hồi → `{kind:"device.revoked"}`, đóng **4403**; phiên sai / hết hạn / khác thiết bị → `{kind:"session.revoked"}`, đóng **4401**.
  - Thành công: `record_presence(device_id, ip từ ConnectInfo, app_version)`; gửi `WsReadyDto { kind:"ready", device_id, server_app_version, seq }`; đăng ký vào hub.
  - Sự kiện: `EventDto { kind, ids, truncated, seq, origin_device_id, at }` (kind thêm các giá trị chỉ có ở WS: `heartbeat`, `resync`, `server.shutdown`, `session.revoked`, `device.revoked`, `ready`, `error`). `device.revoked` chỉ gửi cho đúng thiết bị bị thu hồi (các thiết bị khác nhận `device.changed`).
  - Server gửi `heartbeat` mỗi 10 giây và WS Ping mỗi 15 giây; 2 lần Ping liền không có Pong → đóng và xoá khỏi danh sách online.
  - Client chậm (broadcast `Lagged`) → gửi `resync` rồi đi tiếp.
  - Client chỉ gửi `hello`; tin nhắn khác bị bỏ qua.
- Produces, `EventHub`:
  - `pub fn new() -> EventHub`; `pub fn publish(&self, events: Vec<DomainEvent>, overflowed: bool)` (bỏ qua khi rỗng);
  - `pub fn online_device_ids(&self) -> HashSet<String>`;
  - `pub fn revalidate_soon(&self)`: đánh thức tác vụ kiểm lại (gộp nhiều lần gọi trong 200 ms). Tác vụ này với mỗi kết nối gọi `session_status` (qua `state.db`), sai thì gửi `session.revoked` / `device.revoked` rồi đóng. Tự chạy khi `publish` có `user.changed` / `device.changed` / `device.revoked`, sau `logout`, và định kỳ mỗi 60 giây (bắt phiên hết hạn);
  - `pub fn shutdown(&self)`: gửi `server.shutdown` cho mọi kết nối, đóng với mã **1001**, chặn đăng ký mới.
- OpenAPI: path `GET /api/v1/events` (tag `events`, response 101 "Nâng cấp WebSocket", mô tả giao thức hello / close code), schema `EventDto`, `EventKindDto`, `WsHelloDto`, `WsReadyDto`.

- [ ] **Step 1: Viết test thất bại** (server thật trên `127.0.0.1:0`, dữ liệu `seeded_db_at`, client `tokio-tungstenite`):

```rust
#[tokio::test] async fn hello_then_ready_and_presence_recorded() { /* hello (token main, phiên chủ, app_version "0.1.0") → ready{device_id main}; GET /devices (router_for_test) → main.online true, app_version "0.1.0", last_ip "127.0.0.1" */ }
#[tokio::test] async fn bad_hello_closes_with_codes() { /* không gửi gì 5 s (tokio::time::pause) → 4400; api_version=2 → error API_VERSION_MISMATCH + 4409; phiên sai → session.revoked + 4401; token lạ → 4401 */ }
#[tokio::test] async fn sale_on_a_reaches_b() { /* pair A, B; thu_ngan trên A, chủ trên B; B mở WS; A mở ca + checkout (router_for_test) → B nhận invoice.changed{[inv]}, stock.changed{ids chứa product}, cash.changed trong < 1 s; origin_device_id == A */ }   // RF3
#[tokio::test] async fn revoke_pushes_device_revoked_and_closes_ws() { /* B mở WS; chủ revoke B → B nhận device.revoked rồi close 4403 trong < 1 s; A (đang mở WS) nhận device.changed, không bị đóng; GET /devices B.online false */ }   // RF2
#[tokio::test] async fn locking_user_revokes_their_ws_session() { /* thu_ngan mở WS trên A; chủ khoá thu_ngan → A nhận session.revoked, close 4401; logout chủ trên B → WS của B đóng 4401 */ }
#[tokio::test] async fn heartbeat_every_10s() { /* tokio::time::pause + advance 10 s → nhận heartbeat */ }
#[tokio::test] async fn lagged_client_gets_resync() { /* kênh broadcast nhỏ (hằng test) + 50 lần ghi khi client không đọc → client nhận resync */ }
// crates/pos-api/tests/shutdown.rs
#[tokio::test] async fn shutdown_with_open_ws_is_fast() { /* 2 WS đang mở; shutdown_and_wait(5 s) → cả hai nhận server.shutdown rồi close 1001; tổng thời gian < 1 s; serve lại cùng cổng Ok */ }   // RF5
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api --test events_ws --test shutdown`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** hub, route WS, đổi `AppState`, `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace` và `cargo clippy --workspace --all-targets -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(api): WebSocket sự kiện, thiết bị online, kiểm lại phiên, tắt server đóng WS trước`

### Task 6: mDNS `_posstudio._tcp` và địa chỉ LAN

**Files:**

- Create: `crates/pos-api/src/discovery.rs`, `crates/pos-api/tests/discovery.rs`
- Modify:
  - workspace `Cargo.toml`: `mdns-sd`, `if-addrs`;
  - `crates/pos-api/Cargo.toml`: `[features] default = ["discovery"]`, `discovery = ["dep:mdns-sd", "dep:if-addrs"]`;
  - `crates/pos-api/src/lib.rs`: `ServerConfig.advertise: bool`; `serve()` quảng bá sau khi lắng nghe, `ServerHandle` gỡ quảng bá trong `shutdown_and_wait`; hub báo `settings.changed{store…}` hoặc setup xong thì đăng ký lại (TXT mới);
  - `crates/pos-api/src/routes/devices.rs`: `PairingCodeDto.addresses = discovery::lan_addresses(port)`;
  - `crates/pos-api/src/bin/pos-server.rs`: cờ `--mdns` (mặc định tắt khi dev);
  - mọi chỗ dựng `ServerConfig` (`src-tauri`, `pos-server`, test): thêm `advertise`.
- Test: `crates/pos-api/tests/discovery.rs`

**Interfaces:**

- Produces, `discovery`:
  - `pub const SERVICE_TYPE: &str = "_posstudio._tcp.local.";`
  - `pub struct Advert { pub store_id: Option<String>, pub store_name: Option<String>, pub api_version: String, pub app_version: String, pub port: u16 }`;
  - `pub fn txt_records(a: &Advert) -> Vec<(String, String)>`: khoá `store_id`, `store` (cắt 60 byte UTF-8 hợp lệ), `api`, `app`; chưa setup thì không có `store_id` / `store`;
  - `pub fn instance_name(a: &Advert) -> String`: `"POS Studio <8 ký tự cuối store_id>"`, chưa setup thì `"POS Studio (chưa thiết lập)"`, chỉ ASCII;
  - `pub struct Advertiser` (giữ `ServiceDaemon` + fullname): `pub fn start(a: &Advert) -> Result<Advertiser, BoxError>` (`ServiceInfo::new(...).enable_addr_auto()`), `pub fn update(&mut self, a: &Advert)`, `pub fn stop(self)`. Lỗi mDNS **không** làm hỏng `serve()`: ghi log, chạy tiếp (mDNS bị chặn thì vẫn nhập IP tay được, spec 13);
  - `pub struct DiscoveredServer { pub instance: String, pub store_id: Option<String>, pub store_name: Option<String>, pub api_version: String, pub app_version: String, pub urls: Vec<String> /*"http://ip:port", IPv4 trước*/ }`;
  - `pub fn parse_resolved(fullname, txt: &[(String,String)], addrs: &[IpAddr], port) -> Option<DiscoveredServer>`: bỏ link-local `169.254.x` và IPv6 link-local;
  - `pub async fn browse(timeout: Duration) -> Result<Vec<DiscoveredServer>, BoxError>`: gom `ServiceResolved` trong `timeout` (mặc định 3 s), gộp theo `store_id`, sắp theo tên cửa hàng;
  - `pub fn lan_addresses(port: u16) -> Vec<String>`: IPv4 riêng (10/8, 172.16/12, 192.168/16) không loopback, dạng `ip:port`; `pub fn is_lan_ipv4(ip: Ipv4Addr) -> bool`.

- [ ] **Step 1: Viết test thất bại:**

```rust
#[test] fn txt_and_instance_name() { /* có setup → store_id, store, api "1", app; tên "POS Studio 3f2a9c1b"; tên cửa hàng 100 ký tự có dấu → cắt ≤ 60 byte không vỡ ký tự; chưa setup → không có store_id */ }
#[test] fn parse_resolved_orders_ipv4_and_drops_link_local() { /* addrs [fe80::1, 169.254.1.2, 192.168.1.10, 10.0.0.5] → urls ["http://10.0.0.5:47615","http://192.168.1.10:47615"] (IPv4 trước, link-local bỏ) */ }
#[test] fn is_lan_ipv4_ranges() { /* 192.168.1.1, 10.1.2.3, 172.20.0.1 true; 172.32.0.1, 8.8.8.8, 127.0.0.1 false */ }
#[tokio::test] async fn pairing_code_lists_lan_addresses() { /* POST pairing-codes → addresses mỗi phần tử parse được "ip:port" và is_lan_ipv4 */ }
#[tokio::test] #[ignore = "cần multicast trên máy thật"] async fn advertise_then_browse_finds_store() { /* serve(advertise) trên dữ liệu seed → browse(3 s) có store_id khớp, urls chứa cổng thật; shutdown → browse lần sau (sau 2 s) không còn */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api --test discovery`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.** Chạy thêm `cargo test -p pos-api --test discovery -- --ignored` trên máy dev (Windows cho phép tường lửa).
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(discovery): quảng bá và tìm máy chính qua mDNS, địa chỉ LAN trên mã ghép nối`

### Task 7: Vỏ Tauri — Rust giữ device token, quầy phụ, tìm máy chính

**Files:**

- Create: `src-tauri/src/credentials.rs`
- Modify:
  - `src-tauri/src/lib.rs`: `ConnectionInfo` thêm `device_token`, `device_id`, `store_id`; `get_connection` thành async và với máy chính gọi `ensure_main_token`; lệnh mới; `start_server` truyền `advertise: true`;
  - `crates/pos-api/src/lib.rs`: `pub async fn ServerHandle::ensure_main_token(&self, saved: Option<&str>) -> Result<Option<(String /*device_id*/, String /*token*/, String /*store_id*/)>, BoxError>`;
  - `src-tauri/tauri.conf.json`: CSP `connect-src` thêm `ws: wss:`;
  - `src-tauri/src/device_config.rs`: không đổi định dạng file (token **không** nằm trong `device-config.json`).
- Test: `src-tauri/src/{credentials.rs,lib.rs}` (mod tests), `crates/pos-api/tests/devices_api.rs` cho `ensure_main_token`

**Interfaces:**

- Produces, `credentials.rs` (file `<app_data_dir>/device.json`, N3):
  - `pub struct Credentials { pub device_token: String, pub device_id: String, pub store_id: String }`;
  - `pub fn load(dir) -> Option<Credentials>` (thiếu hoặc hỏng → `None`, có `eprintln!`), `pub fn save(dir, &Credentials) -> io::Result<()>` (ghi file tạm rồi `rename`), `pub fn clear(dir) -> io::Result<()>`.
- Produces, `ServerHandle::ensure_main_token(saved)`: chưa setup → `None`; `saved` hợp lệ (`check_main_token`) → trả nguyên; không có hoặc sai → `reissue_main_token` (cùng `device_id`). Chạy trong tiến trình, không qua mạng.
- Produces, lệnh Tauri:
  - `get_connection() -> ConnectionInfo`: máy chính đang chạy server → `ensure_main_token(load())`, khác token đã lưu thì `save`; quầy phụ → đọc `device.json`;
  - `save_device_credentials(device_token, device_id, store_id) -> Result<(), String>`: dùng sau setup (máy chính) và sau ghép nối (quầy);
  - `clear_device_credentials() -> Result<(), String>`: khi bị thu hồi (giữ `mode`, `server_url`);
  - `forget_server() -> Result<ConnectionInfo, String>`: chỉ ở quầy phụ; xoá `device.json`, `server_url`, đặt `mode = None` (về màn chọn chế độ);
  - `discover_servers(timeout_ms: u64) -> Result<Vec<DiscoveredServer>, String>` (`timeout_ms` trong 500..=10.000);
  - `rediscover_server() -> Result<ConnectionInfo, String>`: quầy phụ có `store_id` → `browse(3 s)`; thấy cùng `store_id` ở URL khác URL đang lưu → kiểm `validate_server_url`, lưu `server_url` mới (N12);
  - `device_hostname() -> String`: `COMPUTERNAME` / `HOSTNAME`, rỗng thì `"Quầy"`;
  - `set_mode` giữ nguyên chữ ký; đổi sang `counter` không xoá `device.json` (lệnh `forget_server` mới xoá).

- [ ] **Step 1: Viết test thất bại:**

```rust
// src-tauri/src/credentials.rs
#[test] fn save_load_clear_roundtrip_and_corrupt_is_none() { /* tempdir; save → load == ; ghi "{rác" → None; clear → None; save ghi qua file tạm (không còn *.tmp) */ }
// crates/pos-api/tests/devices_api.rs
#[tokio::test] async fn ensure_main_token_before_setup_is_none() { /* serve trên thư mục trống → None */ }
#[tokio::test] async fn ensure_main_token_keeps_valid_and_reissues_missing() { /* thư mục seed: ensure(Some(token seed)) → cùng token; ensure(None) → token mới, cùng device_id main, token seed hết dùng; ensure(Some("rác")) → token mới */ }   // RF6
// src-tauri/src/lib.rs
#[test] fn server_action_unchanged_for_counter_with_credentials() { /* cấu hình counter + có server_url → Stop/Keep như cũ; main → Start */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-studio` và `cargo test -p pos-api --test devices_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace`, `cargo build -p pos-studio`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(shell): Rust giữ token thiết bị, tự cấp lại token máy chính, tìm máy chính qua mDNS`

### Task 8: Frontend nền — native, client, trạng thái kết nối, client WS, làm mới cache theo sự kiện

**Files:**

- Create: `src/lib/api/{events.ts,eventMap.ts,EventsBridge.tsx}`, `src/stores/connection.ts`, `src/hooks/useWriteLock.ts`, `src/test/FakeWebSocket.ts`
- Modify:
  - `src/lib/native.ts`: kiểu `ConnectionInfo` mới; `saveDeviceCredentials`, `clearDeviceCredentials`, `forgetServer`, `discoverServers`, `canDiscover`, `rediscoverServer`, `deviceHostname`; **bản trình duyệt** (N15): đọc / ghi `localStorage['pos.devConnection']` (`{mode, server_url}`) và `['pos.devCredentials']`; không có `pos.devConnection` thì như cũ (máy chính, `VITE_API_URL`), trừ khi URL có `?mode=counter` (trả `mode: null` để hiện màn chọn chế độ);
  - `src/lib/api/client.ts`: header `X-Pos-App-Version`; `opts.isWriteLocked()` → POST / PUT / PATCH / DELETE / upload ném `ApiError('OFFLINE', vi.error.OFFLINE, 0)` **không gửi**; `onDeviceRevoked()` khi 401 `DEVICE_REVOKED`; `onVersionMismatch({server, serverApp})`; `API_VERSION` cho phép ghi đè **chỉ khi dev** bằng `localStorage['pos.devApiVersion']` (N13);
  - `src/lib/api/errors.ts`: `definitelyNotSaved(e, earlierUnknown)` — `OFFLINE` → `!earlierUnknown` (RF4); thêm `isOffline(e)`;
  - `src/lib/api/invalidate.ts`: export `INVENTORY_KEYS`, `SALES_KEYS`; thêm `invalidateAll(qc)`;
  - `src/lib/api/hooks.ts`: `ApiProvider` nối `isWriteLocked` vào `useConnection`, `onDeviceRevoked` vào `useSession.markDeviceRevoked`;
  - `src/stores/session.ts`: `deviceRevoked: boolean`, `markDeviceRevoked()` (xoá `deviceToken`, phiên, đặt cờ), `clearDevice()`;
  - `src/locales/vi.ts`: `vi.error.OFFLINE`, `vi.connection.*`.
- Test: `src/lib/api/events.test.ts`, `src/lib/api/eventMap.test.ts`, `src/lib/api/client.test.ts`, `src/lib/native.test.ts`, `src/lib/api/errors.test.ts`

**Interfaces:**

- Produces, `stores/connection.ts` (zustand, không persist): `status: 'connecting'|'online'|'offline'`, `reason?: 'shutdown'|'lost'|'network'`, `attempt: number`, `nextRetryAt?: number`, `lastOnlineAt?: number`; action `setStatus`, `retryNow` (callback do `EventsBridge` đăng ký). `useWriteLock()` trả `status === 'offline'` (lúc mới mở `connecting` **không** khoá).
- Produces, `events.ts` (thuần, không React):
  - `createEventStream(opts: { url: string; hello: () => WsHello; onEvent: (e: ServerEvent) => void; onStatus: (s, info) => void; onClose4401: () => void; onClose4403: () => void; onIncompatible: (d) => void; WebSocketImpl?: typeof WebSocket; random?: () => number }) => { stop(): void; retryNow(): void }`;
  - `wsUrl(baseUrl)`: `http→ws`, `https→wss`, thêm `/api/v1/events?api_version=<API_VERSION>`;
  - mở → gửi `hello` → nhận `ready` thì `online` (attempt = 0); không có tin nhắn nào trong 25 giây → coi là mất, đóng, `offline/lost`;
  - backoff (N9): `min(10 s, 0.5 s × 2^attempt) × (0.8..1.2)`; `retryNow()` thử ngay; sự kiện `window` `online` cũng thử ngay;
  - mã đóng: 4401 → `onClose4401` (không tự nối lại); 4403 → `onClose4403` (không nối lại); 4409 → `onIncompatible` (không nối lại); 1001 / `server.shutdown` → `offline/shutdown` rồi nối lại theo backoff; khác → `offline/lost` rồi nối lại;
  - lần `ready` thứ hai trở đi (tức kết nối **lại**) → gọi `onEvent({kind:'resync'})`.
- Produces, `eventMap.ts`: `keysForEvent(e) => 'all' | string[]`, gộp với `invalidateQueries({queryKey:[k]})`:

  | Sự kiện                               | Query key                                                                                                    |
  | ------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
  | `product.changed`                     | `products`, `product`, `product-picker`, `barcode`, `stock`                                                  |
  | `price.changed`                       | `products`, `product`, `product-picker`, `barcode`                                                           |
  | `stock.changed`                       | `stock`, `stock-lots`, `stock-ledger`, `products`, `product`, `product-picker`, `barcode`                    |
  | `catalog.changed`                     | `industries`, `categories`, `products`                                                                       |
  | `supplier.changed`                    | `suppliers`, `supplier-debt`                                                                                 |
  | `purchase.changed`                    | `purchases`, `purchase`, `purchase-returns`, `purchase-return`                                               |
  | `stocktake.changed`                   | `stocktakes`, `stocktake`                                                                                    |
  | `invoice.changed`                     | `invoices`, `invoice`, `shift-current`, `shift`                                                              |
  | `sale_return.changed`                 | `sale-returns`, `sale-return`, `invoice`                                                                     |
  | `customer.changed`                    | `customers`, `customer`, `customer-debt`                                                                     |
  | `shift.changed`                       | `shifts`, `shift`, `shift-current`                                                                           |
  | `cash.changed`                        | `cash-book`, `shift-current`, `shift`                                                                        |
  | `settings.changed`                    | `sales-settings`, `inventory-settings`, `store-settings`, `health`; id bắt đầu `printer.` → `printer-config` |
  | `user.changed`                        | `users`, `roles`, `me`                                                                                       |
  | `device.changed`                      | `devices`                                                                                                    |
  | `resync`, `truncated` của kind bất kỳ | `'all'`                                                                                                      |

  `heartbeat`, `ready` không làm gì; `server.shutdown`, `session.revoked`, `device.revoked` do `EventsBridge` xử lý riêng.

- Produces, `EventsBridge` (gắn trong `Authed`, `key` theo `sessionToken`): dựng `createEventStream` với token hiện tại; gộp các key trong 150 ms rồi mới `invalidateQueries` (N22, không bỏ sự kiện của chính thiết bị mình); `session.revoked` / 4401 → `useSession.clearSession()`; `device.revoked` / 4403 → `native.clearDeviceCredentials()` + `markDeviceRevoked()`; 4409 → báo `ApiProvider` hiện màn không tương thích; kết nối lại → `invalidateAll`. Ở quầy phụ chạy Tauri: sau 3 lần thử hỏng liên tiếp thì gọi `native.rediscoverServer()` một lần; URL đổi → `invalidateQueries(['connection'])` (ApiProvider dựng lại theo `base_url`).

- [ ] **Step 1: Viết test thất bại:**

```ts
it('wsUrl đổi http→ws, https→wss và thêm api_version');
it('mở kết nối gửi hello có device_token, session_token, app_version; nhận ready → online');
it(
  '25 giây không có tin nhắn → offline/lost, thử lại sau 0,5 s, 1 s, 2 s … tối đa 10 s (random cố định 0.5)',
);
it('retryNow thử ngay và reset hẹn giờ');
it('close 4403 → onClose4403, không nối lại; 4401 → onClose4401; 4409 → onIncompatible');
it('server.shutdown → offline/shutdown rồi nối lại; lần ready thứ hai phát resync');
it(
  'keysForEvent: stock.changed gồm stock, stock-lots, product-picker; settings.changed printer.x gồm printer-config',
);
it('mọi key trong INVENTORY_KEYS và SALES_KEYS đều có ít nhất một sự kiện làm mới'); // RF3
it(
  'EventsBridge gộp 3 sự kiện trong 150 ms thành một lượt invalidate; resync → invalidate toàn bộ',
);
it('client: offline thì POST ném OFFLINE và fetch không được gọi; GET vẫn gửi');
it(
  'client: 401 DEVICE_REVOKED gọi onDeviceRevoked; 409 mismatch gọi onVersionMismatch với server_app_version',
);
it('definitelyNotSaved(OFFLINE, false) = true; definitelyNotSaved(OFFLINE, true) = false'); // RF4
it(
  'native (trình duyệt): ?mode=counter → mode null; setMode counter lưu pos.devConnection; saveDeviceCredentials lưu pos.devCredentials; forgetServer xoá cả hai',
);
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run --maxWorkers=3 src/lib`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy test và kiểm tra kiểu.** Lệnh `pnpm vitest run --maxWorkers=3` và `pnpm typecheck` và `pnpm lint`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(ui): client WebSocket sự kiện, trạng thái kết nối, khoá ghi khi mất kết nối`

### Task 9: Giao diện chế độ quầy phụ — chọn chế độ, tìm máy chính, ghép nối, màn trạng thái

**Files:**

- Create: `src/features/connect/{ModeSelect.tsx,FindServerPage.tsx,PairPage.tsx,StatusScreens.tsx,IncompatiblePage.tsx,connectModel.ts}`, `src/app/Gate.tsx`
- Modify:
  - `src/app/App.tsx`: tách `ModeSelect` sang `features/connect`, `Gate` sang `app/Gate.tsx`; đồng bộ `useSession.deviceToken` từ `ConnectionInfo.device_token` khi có;
  - `src/features/setup/SetupPage.tsx`: sau setup gọi `native.saveDeviceCredentials` (Tauri) rồi `invalidateQueries(['connection'])`; trình duyệt như cũ;
  - `src/features/auth/LoginPage.tsx`: ở quầy phụ hiện tên thiết bị và "Máy chính: {store_name}";
  - `src/lib/api/hooks.ts`: màn không tương thích dùng `IncompatiblePage`;
  - `src/main.tsx`: **không** áp token seed khi `pos.devConnection.mode === 'counter'` (N15);
  - `src/locales/vi.ts`: `vi.mode.*` (bỏ "sắp có" ở Máy bán phụ), `vi.connect.*`, `vi.pair.*`, `vi.incompatible.*`.
- Test: `src/features/connect/{connectModel.test.ts,FindServerPage.test.tsx,PairPage.test.tsx}`, `src/app/Gate.test.tsx`

**Interfaces:**

- Consumes: `native.ts` (Task 8), `/health`, `/devices/pair`.
- Produces, `connectModel.ts`:
  - `normalizeServerInput(s)`: `"192.168.1.10"` → `"http://192.168.1.10:47615"`; `"192.168.1.10:5000"` → `"http://192.168.1.10:5000"`; có sẵn `http(s)://` thì giữ; sai → `null` (cùng luật `validate_server_url`);
  - `compareApi(client, server) => 'ok' | 'update-this' | 'update-main'` (so số nguyên);
  - `formatCode("482913") => "482 913"`; `cleanCode(s)`: chỉ giữ chữ số, tối đa 6.
- Produces, màn hình:
  - **ModeSelect:** Máy chính (như cũ), **Máy bán phụ** (mở `FindServerPage`), Điện thoại (vẫn "sắp có", M5).
  - **FindServerPage:**
    - Tauri (`canDiscover()`): danh sách máy chính tìm được (`discoverServers(3000)`, nút "Tìm lại"), mỗi dòng: tên cửa hàng, địa chỉ, phiên bản;
    - luôn có ô "Nhập địa chỉ máy chính" (IP hoặc IP:cổng) + gợi ý "Xem địa chỉ ở trang Thiết bị trên máy chính";
    - chọn / nhập → gọi `GET {url}/api/v1/health` (client không token): lỗi → "Không kết nối được {url}"; `compareApi` khác `ok` → `IncompatiblePage`; `setup_required` → "Máy chính chưa thiết lập cửa hàng"; đạt → `setMode('counter', url)` rồi `invalidateQueries(['connection'])`.
  - **PairPage** (quầy phụ có `base_url`, chưa có token): tiêu đề "Ghép nối với {store_name}"; ô mã 6 số (tự định dạng, dán được "482 913"); ô tên thiết bị (mặc định `deviceHostname()`, trình duyệt "Quầy trên trình duyệt"); nút "Ghép nối" → `POST /devices/pair {code, name, kind:'counter'}` → `saveDeviceCredentials` + `useSession.setDevice` → màn đăng nhập. Lỗi hiện nguyên văn `reason` (B8). `deviceRevoked` thì hiện thêm "Thiết bị này đã bị thu hồi. Nhờ chủ cửa hàng tạo mã mới." Có nút "Đổi máy chính" (`forgetServer`).
  - **Gate** (theo thứ tự):
    1. health đang tải → "Đang tải";
    2. health lỗi: máy chính → như cũ; quầy phụ → `UnreachableScreen` ("Không kết nối được máy chính {url}", tự thử lại theo backoff của Task 8, nút "Thử lại", Tauri có thêm "Tìm lại máy chính" → `rediscoverServer`). **Không** có nút quên máy chính ở đây (N16);
    3. `compareApi(API_VERSION, health.api_version) !== 'ok'` → `IncompatiblePage`;
    4. quầy phụ và `conn.store_id` khác `health.store_id` → `StoreMismatchScreen` ("Địa chỉ này là máy chính của cửa hàng khác ({store_name})", nút "Đổi máy chính");
    5. `setup_required`: máy chính → `SetupPage`; quầy phụ → "Máy chính chưa thiết lập cửa hàng";
    6. quầy phụ chưa có device token → `PairPage`;
    7. chưa có phiên → `LoginPage`; còn lại → `Authed`.
  - **IncompatiblePage:** `update-this` → "Cần cập nhật ứng dụng trên thiết bị này lên bản {server_app_version} (máy chính dùng API {server}, thiết bị này API {client})."; `update-main` → "Máy chính đang chạy bản cũ hơn ({server_app_version}). Hãy cập nhật máy chính trước, rồi tới các thiết bị khác." Nút "Thử lại" (tải lại health).

- [ ] **Step 1: Viết test thất bại:**

```ts
it(
  'normalizeServerInput: IP trơn thêm http và cổng 47615; IP:cổng giữ cổng; "http://[::1]junk" → null',
);
it('compareApi: "1" vs "1" ok; "1" vs "2" update-this; "2" vs "1" update-main');
it(
  'FindServerPage: nhập 192.168.1.10 → gọi health tại http://192.168.1.10:47615 rồi setMode("counter", url)',
);
it('FindServerPage: health api_version "2" → hiện "Cần cập nhật ứng dụng trên thiết bị này"');
it(
  'FindServerPage (Tauri giả): danh sách discoverServers hiện tên cửa hàng; bấm chọn → kiểm health',
);
it(
  'PairPage: dán "482 913" thành 482913; Ghép nối gửi {code, name, kind:"counter"}; thành công gọi saveDeviceCredentials và setDevice',
);
it('PairPage: lỗi 400 hiện nguyên văn "mã đã hết hạn"; deviceRevoked hiện dòng thu hồi');
it(
  'Gate: quầy phụ không token → PairPage; store_id khác → màn khác cửa hàng; setup_required ở quầy phụ không hiện SetupPage',
);
it('Gate: máy chính giữ nguyên luồng cũ (setup → login)');
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run --maxWorkers=3 src/features/connect src/app`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy test và kiểm tra kiểu.** Lệnh `pnpm vitest run --maxWorkers=3`, `pnpm typecheck`, `pnpm lint`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(ui): chế độ máy bán phụ, tìm máy chính, ghép nối, màn không tương thích`

### Task 10: Giao diện mất kết nối, khoá ghi, trang Thiết bị, "Thiết bị này"

**Files:**

- Create: `src/components/ConnectionBanner.tsx`, `src/features/devices/{DevicesPage.tsx,AddDeviceDialog.tsx,devicesModel.ts}`, `src/features/settings/ThisDeviceSection.tsx`
- Modify:
  - `src/app/{Layout.tsx,router.tsx}`: banner trên đầu vùng nội dung; mục menu "Thiết bị" (`/devices`, quyền `system.devices`, icon `MonitorSmartphone`);
  - `src/features/pos/{PosPage.tsx,PaymentDialog.tsx,OpenShiftDialog.tsx}`: banner ở thanh trên; F9 và nút xác nhận thanh toán khoá khi `useWriteLock()`; lỗi `OFFLINE` khi tab `unknown` giữ khoá (RF4);
  - các nút ghi chính dùng `useWriteLock()`: `CloseShiftDialog`, `CashEntryDialog`, `CollectDebtDialog`, `SaleReturnPage` (gửi), `InvoiceDetailPage` (huỷ), `PurchaseFormPage` (quét / thêm / hoàn thành), `StocktakePage` (quét / sửa / cân bằng), `ImportPage` (nạp). Màn khác dựa vào lỗi `OFFLINE` từ client (toast);
  - `src/features/settings/StoreSettingsPage.tsx`: thêm `ThisDeviceSection`;
  - `src/locales/vi.ts`.
- Test: `src/components/ConnectionBanner.test.tsx`, `src/features/devices/DevicesPage.test.tsx`, `src/features/pos/PosPage.test.tsx` (thêm ca), `src/features/settings/ThisDeviceSection.test.tsx`

**Interfaces:**

- Consumes: route Task 3 / 5, `useConnection`, `useWriteLock`, `native.forgetServer`.
- Produces:
  - **ConnectionBanner:** `offline/lost|network` → nền đỏ "Mất kết nối máy chính. Chưa bán / nhập / kiểm được. Đang thử lại{ sau n giây}." + nút "Thử ngay" (`retryNow`); `offline/shutdown` → "Máy chính đã tắt. Đang chờ máy chính mở lại…"; `online` → ẩn (khi vừa nối lại, hiện "Đã kết nối lại" xanh 3 giây). Có `role="status"`.
  - **DevicesPage** (`/devices`):
    - bảng: Tên (badge "Thiết bị này" khi `is_current`), Loại (Máy chính / Máy bán phụ / Điện thoại), Trạng thái ("Đang kết nối" khi `online`; "Lần cuối {thời gian}" khi không; "Đã thu hồi {ngày}"), IP, Phiên bản ứng dụng (đỏ khi khác bản máy chính), Ghép nối lúc;
    - thao tác: "Đổi tên" (PATCH), "Thu hồi" (không có ở máy chính và thiết bị đang dùng; `ConfirmDialog` "Thiết bị sẽ bị đăng xuất ngay và phải ghép nối lại"), "Ghép lại" (mở `AddDeviceDialog` với `replace_device_id`);
    - nút "Thêm thiết bị" → `AddDeviceDialog`.
  - **AddDeviceDialog:** `POST /devices/pairing-codes` khi mở; hiện mã cỡ lớn `formatCode`, đếm ngược `mm:ss` tới `expires_at` (hết hạn → "Mã đã hết hạn" + nút "Tạo mã mới"); danh sách "Địa chỉ máy chính" (`addresses`) để nhập tay; hướng dẫn 3 bước trên quầy. Đóng hộp → `DELETE …/pairing-codes/current`. Khi danh sách `devices` (được `device.changed` làm mới) có thiết bị với `paired_at` ≥ lúc tạo mã → đóng hộp, toast "Đã ghép nối {name}".
  - `devicesModel.ts`: `deviceStatus(d, now)`, `countdown(expiresAt, now)`.
  - **ThisDeviceSection** (Cài đặt): tên thiết bị, loại, chế độ, địa chỉ máy chính (quầy phụ), phiên bản ứng dụng; quầy phụ + quyền `system.devices` có nút "Quên máy chính" (`ConfirmDialog`: "Thiết bị sẽ phải ghép nối lại. Các hoá đơn đang chờ trên quầy này sẽ bị xoá." nếu `pos.tabs.v1` còn tab có dòng) → `forgetServer()`, xoá `pos.tabs.v1`, xoá phiên (N16, N21).

- [ ] **Step 1: Viết test thất bại:**

```ts
it(
  'ConnectionBanner: offline/lost hiện "Mất kết nối máy chính" và nút Thử ngay gọi retryNow; shutdown hiện "Máy chính đã tắt"; online ẩn',
);
it('PosPage: offline thì F9 không mở thanh toán và nút Thanh toán bị khoá; tab đang soạn vẫn còn');
it('PosPage: tab unknown, Thử lại khi offline → vẫn khoá, banner chưa rõ kết quả còn'); // RF4
it(
  'DevicesPage: máy chính không có nút Thu hồi; thiết bị đang dùng không có nút Thu hồi; quầy online hiện "Đang kết nối"',
);
it('DevicesPage: Thu hồi phải xác nhận rồi gửi POST /devices/{id}/revoke');
it(
  'AddDeviceDialog: hiện "482 913", đếm ngược 04:59 sau 1 giây (fake timers), hết hạn hiện Tạo mã mới; thiết bị mới xuất hiện → đóng và toast',
);
it('AddDeviceDialog: Ghép lại gửi replace_device_id');
it(
  'ThisDeviceSection: quầy phụ có quyền thấy Quên máy chính; xác nhận gọi forgetServer và xoá pos.tabs.v1',
);
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run --maxWorkers=3 src/components src/features/devices src/features/pos src/features/settings`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy test và kiểm tra kiểu.** Lệnh `pnpm vitest run --maxWorkers=3`, `pnpm typecheck`, `pnpm lint`, `pnpm exec prettier --check --end-of-line auto .`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(ui): banner mất kết nối, khoá ghi, trang thiết bị và ghép nối, mục thiết bị này`

### Task 11: Kiểm tra tổng, e2e hai quầy, ghi chép M4

**Files:**

- Create: `docs/superpowers/plans/2026-11-29-m4-followups.md` (quyết định N đã làm rõ / thay đổi, quyết định mới, việc chặn M5–M7, việc nhỏ để sau; theo mẫu `2026-11-28-m3-followups.md`)
- Modify: chỉ sửa lỗi phát hiện khi e2e (mỗi lỗi một commit `fix(...)`).

- [ ] **Step 1: Kiểm tra tĩnh và test.** Với `CARGO_TARGET_DIR` như Global Constraints:
  - `pnpm lint`, `pnpm typecheck`, `pnpm vitest run --maxWorkers=3`;
  - `pnpm exec prettier --check --end-of-line auto .`, `cargo fmt --all --check`;
  - `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`;
  - `cargo test -p pos-core --release --test sales -- --ignored lookup_under_50ms`, `cargo test -p pos-api --test discovery -- --ignored`;
  - `pnpm build`, `cargo build -p pos-studio`; `pnpm gen:contract` không tạo diff.

  Kết quả mong đợi: tất cả PASS.

- [ ] **Step 2: Chuẩn bị e2e trên trình duyệt.** `pnpm seed`; `pnpm dev:api`; `pnpm dev`. Ba profile trình duyệt: **M** (máy chính, profile thường), **A**, **B** (quầy).
- [ ] **Step 3: Ghép nối và bán song song.**
  1. M đăng nhập `chu` / `matkhau123` → Thiết bị → "Thêm thiết bị": mã 6 số, đếm ngược, địa chỉ LAN.
  2. A mở `http://localhost:1420/?mode=counter` → Máy bán phụ → nhập `127.0.0.1` → màn ghép nối "Tạp hoá Mẫu" → nhập mã, tên "Quầy 1" → đăng nhập `thu_ngan` PIN `1234`. Hộp trên M tự đóng, toast "Đã ghép nối Quầy 1".
  3. B làm như A với mã mới, tên "Quầy 2", đăng nhập `chu`. Thử nhập sai mã 5 lần trên B → mã bị huỷ, thông báo đúng; tạo mã mới mới ghép được.
  4. M: Thiết bị hiện 3 dòng "Đang kết nối", IP `127.0.0.1`, phiên bản.
  5. A và B cùng mở ca (mỗi quầy một ca) và cùng bán một hàng. Trang Tồn kho đang mở trên M và trên B cập nhật trong khoảng 1 giây, không phải tải lại. Bán ghi nợ trên A → Khách hàng trên B cập nhật công nợ. Sổ quỹ trên M thấy phiếu của cả hai ca.
  6. M đổi giá bán một hàng đang nằm trong tab chờ của A → A thanh toán → luồng `PRICE_CHANGED` của M3; danh sách hàng trên B hiện giá mới.
- [ ] **Step 4: Mất kết nối và kết nối lại.**
  1. Ctrl+C `pnpm dev:api` → A, B hiện ngay "Máy chính đã tắt"; F9 bị khoá; tab đang soạn còn nguyên. Bật lại API → banner tắt trong ≤ 10 giây, dữ liệu được làm mới.
  2. Kết thúc cứng tiến trình server (`Stop-Process -Name pos-server -Force`) → banner "Mất kết nối máy chính" trong ≤ 25 giây.
  3. Đang offline, thanh toán trên A bằng Enter trong hộp thanh toán (nếu hộp đã mở trước) → không gửi gì, tab không chuyển "chưa rõ kết quả". Bật lại API → thanh toán được, đúng một hoá đơn.
- [ ] **Step 5: Thu hồi, phiên, phiên bản, khác cửa hàng.**
  1. M cài máy in cho B (Cài đặt → Máy in, lưu khi đăng nhập `chu` trên B). M thu hồi B → B về màn ghép nối kèm dòng "đã bị thu hồi" trong ≤ 1 giây. M "Ghép lại" B với mã mới → B ghép lại, Thiết bị vẫn một dòng "Quầy 2" cùng id, cấu hình máy in của B còn nguyên.
  2. M khoá tài khoản `thu_ngan` → A về màn đăng nhập ngay.
  3. Trên A, DevTools đặt `localStorage['pos.devApiVersion'] = '2'` rồi tải lại → "Máy chính đang chạy bản cũ hơn…"; đặt `'0'` → "Cần cập nhật ứng dụng trên thiết bị này…"; xoá khoá → bình thường.
  4. Tạo máy chính thứ hai (xem "Kiểm thử và môi trường dev"), chạy cổng 47616. Trên A sửa `pos.devConnection.server_url` thành `http://127.0.0.1:47616` rồi tải lại → "máy chính của cửa hàng khác"; "Đổi máy chính" đưa về màn chọn chế độ.
- [ ] **Step 6: Trong Tauri / LAN thật** (máy chính Windows + một máy quầy, hoặc máy chính Tauri + profile trình duyệt làm quầy):
  1. Máy chính `pnpm tauri dev` → Máy chính → thiết lập. `%APPDATA%\vn.posstudio.app\device.json` có token. Cho phép tường lửa (Private).
  2. Đóng app, xoá `%LOCALAPPDATA%\vn.posstudio.app\EBWebView`, mở lại → không phải thiết lập lại, đăng nhập được. Xoá thêm `device.json`, mở lại → vẫn đăng nhập được, Thiết bị vẫn một dòng máy chính cùng id, cấu hình máy in còn.
  3. Máy quầy `pnpm tauri dev` → Máy bán phụ → danh sách tìm thấy "Tạp hoá…" trong ≤ 3 giây → ghép nối → bán. Quét → dòng hiện < 150 ms (Performance panel).
  4. Đổi IP máy chính (hoặc tắt / bật lại Wi-Fi để DHCP cấp IP khác) → quầy tự tìm lại theo `store_id` sau 3 lần thử hỏng, không phải ghép nối lại.
  5. Đóng app máy chính khi quầy đang kết nối → quầy hiện "Máy chính đã tắt"; mở lại máy chính ngay → không có `SERVER_START_FAILED` / `PORT_IN_USE`; quầy tự nối lại.
  6. Router chặn multicast (hoặc tắt mDNS bằng tường lửa) → danh sách trống, nhập IP tay vẫn ghép được.

  Kết quả mong đợi: mọi bước như mô tả, không có lỗi console. Dừng hết tiến trình, xoá `.devdata-2`.

- [ ] **Step 7: Viết ghi chép** `2026-11-29-m4-followups.md`.
- [ ] **Step 8: Commit** — `docs: ghi chép M4 — quyết định và việc còn tồn`

---

## Quyết định mở / giả định

Mỗi dòng ghi kèm hậu quả nếu quyết định sai.

1. **N1 — Mã ghép nối:** 6 chữ số ngẫu nhiên đều, mỗi lúc **một** mã (tạo mã mới huỷ mã cũ), hết hạn 5 phút, sai 5 lần thì huỷ mã; lưu thô trong bảng cục bộ `pairing_codes` (sống 5 phút, không đồng bộ, không sao lưu ý nghĩa). Lỗi trả `VALIDATION_FAILED` field `code` với `reason` tiếng Việt, không thêm mã lỗi. Mọi thiết bị có `system.devices` đều tạo được mã (không chỉ màn hình của máy chính). _Nếu sai:_ nhiều quầy ghép cùng lúc phải lần lượt; muốn song song thì cho nhiều mã, mỗi mã một tên thiết bị đặt trước.
2. **N2 — "Ghép lại" giữ nguyên `device_id`** (mã tạo kèm `replace_device_id`): đổi token, bỏ `revoked_at`, xoá phiên cũ. Nhờ vậy cấu hình máy in `printer.<device_id>`, ca đang mở và lịch sử chứng từ của quầy không bị tách sang thiết bị mới. _Nếu sai:_ chủ ghép lại nhầm máy khác vào id cũ thì ca / máy in "đi theo" máy sai; khi đó chỉ cho ghép lại thiết bị đã thu hồi.
3. **N3 — Token máy chính do Rust giữ** ở `app_data_dir/device.json` (không nằm trong `device-config.json`, không phụ thuộc WebView2). Mất file thì shell cấp lại token **trong tiến trình** (`ServerHandle::ensure_main_token` → `reissue_main_token`, cùng `device_id`); **không** có route HTTP cấp lại token, kể cả qua loopback, vì mọi tiến trình trên máy đều gọi được loopback. Trình duyệt dev vẫn dùng localStorage. _Nếu sai:_ nếu cần cấp lại từ công cụ ngoài (vd. dịch vụ Windows ở M7) thì thêm lệnh `pos-server --reissue-main-token`.
4. **N4 — Thu hồi:** không thu hồi được máy chính và thiết bị đang gọi; thu hồi xoá mọi phiên của thiết bị; ca đang mở của thiết bị **giữ nguyên** (chủ chốt từ máy khác bằng `cash.view_all_shifts`, S20). Không xoá thiết bị (chỉ thu hồi), để chứng từ cũ vẫn tra được tên quầy. _Nếu sai:_ cần nút "Xoá thiết bị" (xoá mềm) khi danh sách quá dài.
5. **N5 — Sự kiện sinh từ `change_log`** ngay sau commit của `Db::write` (hộp thư `outbox` trong `Db`, `pos-api` lấy ra sau mỗi closure), không gọi phát sự kiện ở từng route. Lý do: trigger đã phủ mọi bảng đồng bộ nên không sót, và test quét `sqlite_master` giữ cho bảng mới cũng có sự kiện. Bảng cục bộ (`sessions`, `device_presence`, `pairing_codes`) không có trong `change_log`, nên `session.revoked` đi đường riêng: hub kiểm lại phiên của từng kết nối. _Nếu sai:_ cần sự kiện nghiệp vụ không gắn với bảng (vd. "in xong") thì thêm `Db::emit` tường minh.
6. **N6 — Danh sách sự kiện** rộng hơn spec 8: thêm `catalog`, `supplier`, `invoice`, `sale_return`, `customer`, `shift`, `cash`, `user`, `device` `.changed`, cùng `resync`, `heartbeat`, `ready`, `error`. Sự kiện chỉ mang `ids` (tối đa 200, quá thì `truncated`), `settings.changed` mang **khoá** cài đặt. Không lọc theo quyền vì không có dữ liệu. _Nếu sai:_ nếu Phase 2 cần đẩy dữ liệu thì thêm trường `data` tuỳ chọn, client cũ bỏ qua.
7. **N7 — Xác thực WS bằng tin nhắn `hello` đầu tiên**, phiên bản API qua query `api_version`; server luôn nhận nâng cấp rồi báo lỗi bằng tin nhắn + mã đóng 4400 / 4401 / 4403 / 4409 (1001 khi tắt). Lý do: WebSocket của trình duyệt không gắn được header và không đọc được mã HTTP khi nâng cấp thất bại; token không được nằm trong URL. _Nếu sai:_ chuyển sang subprotocol `Sec-WebSocket-Protocol` mang token.
8. **N8 — Nhịp tim:** server gửi `heartbeat` mỗi 10 s và Ping mỗi 15 s (2 Ping không Pong thì đóng); client coi là mất khi 25 s không nhận được gì. Mất điện máy chính thì quầy biết trong ≤ 25 s; tắt êm thì biết ngay (`server.shutdown`). _Nếu sai:_ chỉnh hằng số; muốn nhanh hơn thì 5 s / 12 s.
9. **N9 — Kết nối lại:** backoff `0,5 s × 2^n`, trần 10 s, nhiễu ±20 %, thử ngay khi bấm "Thử ngay" hoặc khi hệ điều hành báo có mạng. Kết nối lại thì **làm mới toàn bộ cache**, không phát lại sự kiện đã lỡ; `seq` và `last_seq` trong `hello` chỉ để dành cho máy dự phòng ở M7. _Nếu sai:_ cache lớn làm mới cùng lúc gây giật; khi đó phát lại từ `change_log` theo `last_seq`.
10. **N10 — Khoá ghi ở client:** khi `offline`, `client.ts` từ chối mọi request ghi bằng `OFFLINE` trước khi gửi; các nút ghi chính bị khoá kèm banner. Lúc mới mở (`connecting`) không khoá. Đọc vẫn gửi (nếu HTTP còn sống thì vẫn xem được). _Nếu sai:_ WS rớt mà HTTP vẫn sống (proxy lạ) thì quầy bị khoá oan; khi đó dùng thêm `/health` để xác nhận trước khi khoá.
11. **N11 — mDNS bằng crate `mdns-sd`** trong `pos_api::discovery` (feature `discovery`, mặc định bật), dùng chung cho vỏ Tauri và `pos-server --mdns`. Dịch vụ `_posstudio._tcp.local.`, tên instance "POS Studio <8 ký tự cuối store_id>", TXT `store_id`, `store`, `api`, `app`. Lỗi mDNS không làm hỏng server. _Giả định chưa kiểm chứng:_ `mdns-sd` chạy được trên Windows cạnh dịch vụ mDNS của hệ điều hành (cổng 5353 dùng chung). _Phương án dự phòng:_ quảng bá bằng UDP broadcast riêng trên cổng API + 1.
12. **N12 — Tự tìm lại máy chính theo `store_id`** khi IP đổi (DHCP): quầy Tauri sau 3 lần nối lại hỏng gọi `rediscover_server`, thấy cùng `store_id` ở địa chỉ khác thì tự lưu địa chỉ mới, không phải ghép lại. Trình duyệt không có. _Nếu sai:_ hai máy cùng `store_id` (máy dự phòng M7 bị nâng nhầm) thì quầy có thể nhảy sang máy kia; M7 phải chặn hai máy chính như spec 11.2.
13. **N13 — Bắt tay phiên bản:** client gửi `X-Pos-App-Version` mọi request (server chỉ ghi lúc `hello` WS vào `device_presence`); `API_VERSION_MISMATCH` thêm `server_app_version`; màn không tương thích nói rõ cập nhật **thiết bị này** hay **máy chính trước** theo so sánh số API. Dev ghi đè phiên bản client bằng `localStorage['pos.devApiVersion']` (chỉ khi `import.meta.env.DEV`). _Nếu sai:_ nếu muốn chặn theo bản ứng dụng (không chỉ API) thì thêm khoảng bản tối thiểu vào `/health`.
14. **N14 — `/health` công khai trả `store_id`**, để quầy kiểm "đúng cửa hàng" trước khi ghép và sau khi đổi IP; `store_id` cũng nằm trong TXT mDNS. `store_id` không phải bí mật. _Nếu sai:_ nếu `store_id` sau này dùng làm khoá bản quyền thì chỉ trả hash.
15. **N15 — Chế độ quầy trên trình duyệt (chỉ dev):** `?mode=counter` → màn chọn chế độ; cấu hình nằm ở `localStorage['pos.devConnection']`, token ở `['pos.devCredentials']`; `main.tsx` không áp token seed cho profile quầy. Hai quầy = hai profile trình duyệt. _Nếu sai:_ cần chạy nhiều quầy trong một profile thì tách khoá localStorage theo tham số `?device=<n>`.
16. **N16 — Không đổi chế độ máy chính ↔ quầy trong Cài đặt ở M4.** Quầy phụ chỉ có "Quên máy chính" (cần `system.devices`, ở mục "Thiết bị này") và "Đổi máy chính" trên màn bị thu hồi / khác cửa hàng / ghép nối. Màn "không kết nối được" chỉ có "Thử lại" và "Tìm lại máy chính", để thu ngân không lỡ tay bỏ ghép nối khi máy chính đang khởi động lại. Đổi vai trò máy chính để cho M7 (máy dự phòng). _Nếu sai:_ cài nhầm một máy thành máy chính thì phải xoá thư mục dữ liệu bằng tay; M7 bổ sung.
17. **N17 — Trang Thiết bị riêng** (`/devices`, menu "Thiết bị", quyền `system.devices`), không nằm trong Cài đặt (Cài đặt cần `system.settings`, khác quyền). Cài đặt chỉ có mục "Thiết bị này". _Nếu sai:_ chuyển trang vào một tab của Cài đặt.
18. **N18 — Tắt server:** đặt `closing` (503 `SERVER_SHUTTING_DOWN`), phát `server.shutdown` và đóng WS (1001) trước graceful shutdown, quá hạn thì `abort`, rồi **luôn** `Db::close()` (thay kết nối file bằng kết nối bộ nhớ trống). Không thêm `CoreError`. _Nếu sai:_ một closure DB chạy rất lâu (nhập Excel lớn) làm tắt chậm hơn `2 × timeout`; khi đó cho closure dài kiểm `closing` giữa chừng.
19. **N19 — Online = đang có WS mở** (theo hub, không lưu DB); `device_presence` thêm `last_ip`, `app_version` ghi lúc `hello`. _Nếu sai:_ máy chính khởi động lại thì mọi quầy hiện "offline" vài giây cho tới khi nối lại; chấp nhận được.
20. **N20 — WS cần đủ device token + session token** (spec 5.5). Màn đăng nhập chưa có WS nên phát hiện mất kết nối ở đó bằng lỗi `/health` (Gate tự thử lại). _Nếu sai:_ quầy đang ở màn đăng nhập không biết bị thu hồi cho tới khi bấm đăng nhập (nhận `DEVICE_REVOKED` → về màn ghép nối); chấp nhận được.
21. **N21 — "Quên máy chính" xoá các tab hoá đơn chờ** (`pos.tabs.v1`) sau khi xác nhận, vì tab chứa id hàng của cửa hàng cũ. Bị thu hồi rồi ghép lại **cùng** cửa hàng thì giữ tab. _Nếu sai:_ mất hoá đơn đang soạn khi chủ lỡ tay; khi đó giữ tab và kiểm lại từng dòng lúc thanh toán (đã có `PRICE_CHANGED` / 404).
22. **N22 — Client không bỏ sự kiện của chính thiết bị mình** (đơn giản, không lệch); gộp mọi key trong 150 ms thành một lượt làm mới. _Nếu sai:_ mỗi lần thanh toán quầy tự làm mới hai lần; khi đó bỏ qua sự kiện có `origin_device_id` = thiết bị này với các kind mà màn hình đã tự `invalidate*`.

## Xung đột giữa spec và code đã phát hiện

- **Nơi đặt mDNS:** spec 5.2 ghi mDNS ở `src-tauri`, kế hoạch đặt ở `pos_api::discovery` để `pos-server` (chạy dev, chạy dịch vụ) cũng quảng bá được và test nằm cạnh `serve()`; `src-tauri` chỉ gọi (N11).
- **Phiên bản qua WS:** spec 5.4 muốn "mỗi request / kết nối WS gửi phiên bản ứng dụng và phiên bản API" bằng header như HTTP, nhưng WebSocket của trình duyệt không gắn được header. Giải quyết bằng query `api_version` + tin nhắn `hello` + mã đóng 4409 (N7).
- **Danh sách sự kiện:** spec 8 chỉ có `product/price/stock/purchase/stocktake/settings.changed`, `device.revoked`, `session.revoked`, `server.shutdown`; M3 cần thêm sự kiện bán hàng / khách / ca / quỹ (việc chặn M4 của M3). Mở rộng ở N6.
- **Bảng `devices`:** spec 6.2 có cột `last_seen_at` trên `devices`, còn M1 tách ra bảng cục bộ `device_presence` (R4) để không sinh `change_log` mỗi phút. Giữ cách của M1, thêm `last_ip`, `app_version` vào `device_presence`.
- **Token lưu ở đâu:** spec 5.3 chỉ nói "Token lưu trên thiết bị"; M1 lưu trong localStorage của webview. M4 chuyển sang file do Rust giữ (N3).
- **`authenticate` đã chặn phiên khác thiết bị** (truy vấn lọc `s.device_id`) và đã trả `DEVICE_REVOKED`; ghi chép M1 chỉ thiếu test bằng tính năng thu hồi thật (thay cho `UPDATE devices` bằng SQL như `headers.rs` hiện có). Task 2 thêm test, không đổi logic.
- **Tắt server với WS:** graceful shutdown của axum chờ mọi kết nối xong; kết nối WS sống mãi nên **thêm WS sẽ làm việc chặn M1 về thời gian chờ tệ hơn** nếu không đóng WS trước. Task 1 + Task 5 (N18).
- **CSP Tauri:** `connect-src` hiện chỉ có `http: https:`, thiếu `ws: wss:` nên WebSocket trong vỏ Tauri sẽ bị chặn. Sửa ở Task 7.
- **CORS:** `allow_headers` chưa có `X-Pos-App-Version`. Sửa ở Task 3.
- **Test header:** `headers.rs` duyệt mọi path trong OpenAPI và kỳ vọng 409/401 theo header; route WS không theo luật header. Thêm danh sách ngoại lệ `WEBSOCKET` và test riêng (Task 5).
- **Màn hình hiện có:** `ModeSelect` để "Máy bán phụ — sắp có"; `Gate` hiện `SetupPage` cho mọi thiết bị khi `setup_required`, nhưng `/setup` chỉ nhận từ loopback (F6) nên quầy phụ sẽ luôn lỗi 403. Gate mới tách theo chế độ (Task 9).
- **Client chỉ xử lý `UNAUTHENTICATED`:** 401 `DEVICE_REVOKED` hiện không đưa về đâu cả (màn hình chỉ báo lỗi). Task 8 thêm `onDeviceRevoked`.
- **Thông báo lệch phiên bản:** `vi.versionMismatch` luôn bảo cập nhật thiết bị này, kể cả khi máy chính mới là bản cũ, trái quy trình "cập nhật máy chính trước" của spec 5.4. Sửa ở N13.
- **Đổi chế độ:** spec 5.3 cho đổi chế độ trong Cài đặt (quyền chủ), spec 9.2 có mục "chế độ thiết bị". M4 chỉ làm "Quên máy chính" ở quầy; đổi máy chính ↔ quầy để M7 (N16).
- **Ai tạo mã ghép nối:** spec 5.3 ghi "Máy chính bấm Thêm thiết bị"; kế hoạch cho mọi thiết bị có `system.devices` (N1) vì quyền đã kiểm ở API, và chủ có thể đứng ở quầy.
- **Thu hồi và ca:** spec không nói ca đang mở của thiết bị bị thu hồi xử lý thế nào; giữ nguyên, chủ chốt từ máy khác (N4).
- **`invalidateInventory` / `invalidateSales` không phủ hết:** `stocktakes`, `stocktake`, `industries`, `categories`, `users`, `roles`, các key cài đặt và `devices` không nằm trong hai danh sách. `eventMap.ts` liệt kê đủ và có test "mọi key đều có sự kiện" (RF3).
- **Mất kết nối ở màn đăng nhập:** spec 5.3 gắn phát hiện mất kết nối với WebSocket + heartbeat, nhưng WS cần phiên (spec 5.5). Trước khi đăng nhập, Gate dựa vào `/health` (N20).
