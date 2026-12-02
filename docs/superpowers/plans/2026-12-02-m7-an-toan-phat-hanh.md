# M7 — An toàn dữ liệu & phát hành: Kế hoạch triển khai

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sẵn sàng dùng thật ở cửa hàng — ổ cứng máy chính hỏng hẳn thì gần như không mất dữ liệu, cài và cập nhật được mà không cần lập trình viên:

- **Sao lưu định kỳ** (spec 11.1): tự sao lưu hằng ngày (giờ cấu hình, chạy bù khi máy bật lại) và khi chốt ca, bằng SQLite online backup API, kèm ảnh; giữ N bản gần nhất (mặc định 30) ở thư mục cấu hình được (ổ khác, USB); **sao lưu tay** trong Cài đặt; tự sao lưu trước khi chạy migration (spec 6.1), trước khi khôi phục, trước khi cập nhật, trước khi nâng máy dự phòng;
- **Khôi phục** (spec 11.1): ngắt mọi thiết bị, luôn sao lưu bản hiện tại trước, thay dữ liệu, mở lại server (kể cả kết nối đọc `ReadDb` của M6); khôi phục được lên máy mới chưa thiết lập;
- **Kiểm tra toàn vẹn** (spec 11.1): `PRAGMA integrity_check`, khoá ngoại, đối chiếu số dư kho với sổ kho (màn hình cho `GET /stock/verify` của M2), công nợ khách / NCC với sổ, chỉ mục tìm, số chứng từ; nút "Dựng lại số dư từ sổ";
- **Máy dự phòng** (spec 11.2): một quầy phụ desktop giữ bản sao đầy đủ (CSDL + ảnh), kéo liên tục theo `change_log` qua WebSocket có xác nhận, độ trễ vài giây; máy chính hiện trạng thái / độ trễ và cảnh báo; **nâng làm máy chính** (quyền chủ, hai bước), quầy phụ tự tìm lại máy chính mới mà không ghép nối lại; **không cho hai máy chính cùng chạy**;
- **Trình cài đặt** (spec 5.4, 13): NSIS cho Windows, thêm luật tường lửa; **updater** trỏ tới địa chỉ phát hành cấu hình được, người dùng bấm để cập nhật, tắt khi bản dựng chưa có khoá;
- **Đóng các việc chặn M7** của M1–M6 (xem "Ghi chép các mốc trước").

**Architecture:**

- `pos-core`:
  - migration `0008_safety.sql`: **chỉ bảng cục bộ** (`db_identity`, `replica_state`, `replica_peers`, `backup_runs`);
  - `backup/*`: chụp CSDL (online backup API), gói `.posbak` (zip: `pos.db`, `manifest.json`, `images/` tuỳ chọn), kho ảnh chung, danh sách, giữ N bản, đọc / kiểm gói, chuẩn bị khôi phục, sao lưu trước migration; cài đặt `backup` trong `settings`;
  - `integrity.rs`: kiểm tra toàn vẹn chạy trên `&Connection` (chạy được trên `ReadDb`), dựng lại số dư / chỉ mục tìm / số chứng từ;
  - `replica/*`: kế hoạch đồng bộ (ảnh chụp hay lô), đọc lô **tới đầu** `change_log` trong một giao dịch đọc, `ReplicaDb` (bản sao không ghi trực tiếp) áp lô idempotent, nâng bản sao thành CSDL máy chính, kiểm tài khoản chủ trên bản sao;
  - `store::main_epoch` (kỷ nguyên máy chính, khoá `settings.main_epoch`).
- `pos-api`:
  - `AppState`: `gate` (mở / bảo trì / bị thay), `backups` (dịch vụ sao lưu một luồng + lịch), `replica` (theo dõi máy dự phòng), `db_path`;
  - route `backups.rs`, `integrity.rs`, `replica.rs` (REST + WS `/api/v1/replica/stream`), `POST /setup/restore`; `restore.rs` (khôi phục tại chỗ), `guard.rs` (chặn hai máy chính), `promote.rs` (nâng máy dự phòng), `replica/client.rs` (`Replicator`, dùng `tokio-tungstenite`), `http_lite.rs` (client HTTP/1.1 tối giản tách từ `proof.rs`);
  - `Modify` thêm phản hồi lỗi chung vào OpenAPI; trả nợ NCC idempotent; actor của điện thoại bị bớt quyền (A4);
  - `pos-server`: `--restore`, `--pair`, `--pairing-code`, `--device-name`, `--standby-of`, `--promote-standby --owner --password`, `--guard-peer`.
- `src-tauri`: `standby.rs` (vòng đời `Replicator` trên quầy, lệnh nâng), `files.rs` (hộp thoại chọn thư mục / file, lưu file), `updater.rs`; `tauri.conf.json` (NSIS, hooks tường lửa), `windows/hooks.nsh`, `tauri.release.conf.example.json`.
- Frontend: `features/backup/*` (trang Sao lưu & an toàn), `features/standby/*`, `features/connect/{verifyServer.ts, ChangeAddressDialog.tsx, epochFence.ts}`, `components/SafetyBanner.tsx`; `downloadFile` trên desktop đi qua `native.saveFile`.

**Tech Stack:** như M6. Phụ thuộc thêm:

- Rust:
  - `rusqlite` thêm feature `backup` (cùng crate, không tải gì);
  - `zip` (đã có trong `Cargo.lock` qua `rust_xlsxwriter`, dùng feature `deflate`) cho `pos-core`;
  - `tokio-tungstenite`, `futures-util` từ dev-dependency thành dependency thường của `pos-api` (đã có trong lock), sau feature `replica` (mặc định bật);
  - `tauri-plugin-dialog` 2.x (đã có trong cache cargo), `tauri-plugin-updater` 2.x (**mới, tải qua cargo**, `default-features = false`, feature `native-tls` — tránh `aws-lc-rs` cần cmake/NASM trên Windows; người làm kiểm tên feature trong registry sau khi resolve), cả hai chỉ cho desktop.
- JS: **không thêm** (plugin gọi từ lệnh Rust; giao diện dùng `invoke`).

**Spec:** [../specs/2026-11-26-pos-studio-design.md](../specs/2026-11-26-pos-studio-design.md), các mục:

- 2.3 (mất dữ liệu khi máy chính hỏng / mất điện là thất bại; thu ngân không chậm), 3 (Windows là chính, LAN, không cần Internet để bán);
- **5.3** (chế độ thiết bị, máy dự phòng là vai trò thêm của quầy phụ, bảo mật đường truyền), **5.4** (trình cài, updater, bắt tay phiên bản), 5.5 (quyền "sao lưu & khôi phục", audit khôi phục);
- 6.1 (`change_log`, migration "sao lưu tự động trước khi chạy migration"), 6.2 (`devices`, `sessions`, `doc_sequences`, `stock_ledger` là nguồn sự thật);
- **11.1, 11.2** (sao lưu, khôi phục, toàn vẹn, máy dự phòng, nâng, chặn hai máy chính), **13** (rủi ro: máy chính hỏng, hai máy chính, HTTP trong LAN, tường lửa, mDNS bị chặn), 14 (`change_log` dùng chung cho Phase 2).

Ghi chép các mốc trước — việc M7 phải đóng (và task đóng):

- [2026-11-26-m1-followups.md](2026-11-26-m1-followups.md): "Trước bản cài đầu tiên — rà OpenAPI thiếu 409/401/429" → Task 3 (V19).
- [2026-11-27-m2-followups.md](2026-11-27-m2-followups.md): `<a download>` trong WebView2 → Task 9, 11 (V16); `GET /stock/verify` chưa có màn hình → Task 2, 4, 11.
- [2026-11-28-m3-followups.md](2026-11-28-m3-followups.md): in thật trên phần cứng → danh sách tay ở Task 13 (cần phần cứng, không đóng bằng code); S16 (tiền trả nợ NCC vào quỹ cửa hàng) giữ nguyên.
- [2026-11-29-m4-followups.md](2026-11-29-m4-followups.md): Tauri + LAN thật (tường lửa → Task 10; hai máy thật → Task 13 danh sách tay); **máy dự phòng có bản sao DB qua được `devices/prove` → phải chặn hai máy chính** → Task 8 (V12); `pos-server --reissue-main-token` khi chạy máy chính dạng dịch vụ → không làm (V23); TLS trong LAN → V13.
- [2026-11-29-m5-followups.md](2026-11-29-m5-followups.md): TLS / cleartext Android (A16) → V13; điện thoại không tự tìm lại máy chính (A8) → Task 12 "Đổi địa chỉ máy chính (giữ ghép nối)" (V20); API không chặn theo loại thiết bị (A4) → Task 3 (V18); việc cần JDK → vẫn chờ người dùng.
- [2026-11-30-m6-followups.md](2026-11-30-m6-followups.md): màn kiểm tra toàn vẹn cho `/stock/verify` (T7) → Task 2, 11; **khôi phục phải mở lại `ReadDb`** (T10) → Task 5; `<a download>` WebView2 (T11) → V16.
- Trả nợ NCC chưa idempotent (thu nợ khách đã idempotent từ M3, mục 4 phần "Mã lỗi mới" ghi chép M3) → Task 3 (V17).

## Global Constraints

- Giữ nguyên ràng buộc của M1–M6 và các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11, N1–N22, P1–P8, A1–A21, Q1–Q11, T1–T24, U1–U8. Quyết định của kế hoạch này ký hiệu **V** (T đã dùng cho M6); ghi chép M7 dùng **W**. Các điểm hay bị quên:
  - `pos-core` không biết HTTP / Tauri (zip và file là I/O như ảnh M1, được phép); `pos-api` là nơi **duy nhất** kiểm đăng nhập và quyền; `src-tauri` mỏng (lệnh nâng, chọn file, updater chỉ gọi `pos-api` / plugin);
  - chuỗi giao diện trong `src/locales/vi.ts`;
  - **không thêm biến thể `CoreError`** (B8): lỗi tham số dùng `VALIDATION_FAILED{field, reason}` (field `dir`, `keep`, `daily_at`, `file`, `path`, `id`, `device_id`, `password`…), lỗi file dùng `CoreError::Database(...)` như `images::io_err`. Mã lỗi chỉ có ở tầng API (như `DEVICE_UNKNOWN`): `SERVER_MAINTENANCE` (503), `MAIN_SUPERSEDED` (503), `MAIN_STILL_RUNNING` (409), `MAIN_DEVICE_REQUIRED` (403), `RESTORE_FAILED` (500), `NOT_STANDBY` (WS 4403), mã vỏ `ANOTHER_MAIN_RUNNING`, `MAIN_SUPERSEDED`, `UPDATER_DISABLED`.
- **Migration:** chỉ thêm `0008_safety.sql`, **chỉ bảng cục bộ** (không có bộ ba `id` + `row_version` + `updated_by_device` nên không có trigger / sự kiện). `schema_version` = 8, số bảng đồng bộ vẫn **33**; test sự kiện quét `sqlite_master` (N6) không đổi. Cài đặt mới (`backup`, `standby`, `main_epoch`) nằm trong `settings` (key–value, `serde(default)`; thiếu `main_epoch` = kỷ nguyên 1, máy chính = dòng `devices.kind = 'main'` cũ nhất).
- **Quyền:** không thêm quyền. `system.backup` (đã có từ M1) cho sao lưu, khôi phục, toàn vẹn, máy dự phòng, nâng; giá trị tiền trong báo cáo toàn vẹn kho chỉ khi có `product.view_cost`. **Khôi phục, đổi thư mục sao lưu, khôi phục theo đường dẫn** chỉ nhận từ **thiết bị máy chính** (`MAIN_DEVICE_REQUIRED`) vì đường dẫn là của máy chính; khôi phục lúc chưa thiết lập chỉ nhận từ loopback.
- **Không chặn quầy bán:** sao lưu, ảnh chụp bản sao, đọc lô bản sao mở **kết nối đọc riêng** tới `pos.db` (không dùng khoá của `AppState::db` hay `AppState::reader`); kiểm tra toàn vẹn chạy qua `AppState::read`. Đường nóng (`/barcodes/{code}`, `/sales/lookup`, `authenticate`, `checkout`) không thêm truy vấn (đo lại `lookup_under_50ms` ở Task 3 vì `authenticate` đổi).
- **Hợp đồng:** sau mỗi thay đổi API chạy `pnpm gen:contract`, commit `contract/openapi.json` + `src/lib/api/schema.d.ts`. Route WS `/api/v1/replica/stream` có trong OpenAPI như `/events` (101 / 400).
- **Bí mật:** **không commit** khoá ký updater, chứng chỉ, mật khẩu thật. `tauri.release.conf.json` và `*.key` vào `.gitignore`; chỉ commit `tauri.release.conf.example.json` với chỗ giữ `REPLACE_WITH_PUBLIC_KEY`. Không tạo tag, không push, không phát hành.
- **Không chạy `tauri build`** (tải NSIS / WiX): cấu hình bundle + test cấu hình + `cargo build -p pos-studio`; bản cài thật là việc tay trong ghi chép.
- **Desktop / Android:** lệnh Tauri mới chỉ desktop (`#[cfg(desktop)]`, trong `handlers()` desktop); plugin mới là phụ thuộc target desktop. Sau mỗi task chạm `src-tauri`: `cargo test -p pos-studio`, `cargo build -p pos-studio`, `pnpm check:android`. **A20 điều chỉnh (V24):** plugin mới làm `src-tauri/gen/schemas/*` đổi thật ở bản desktop — commit phần đổi do `cargo build -p pos-studio` sinh **trước** khi chạy `pnpm check:android`, sau đó `git checkout -- src-tauri/gen/schemas` như cũ.
- **Windows:**
  - mọi lệnh cargo chạy với `CARGO_TARGET_DIR=D:/Github/techblog/pos-studio/.claude/target` và **`-j 2`** (`os error 1455` khi link song song);
  - prettier: `pnpm exec prettier --check --end-of-line auto .`; vitest: `pnpm vitest run --maxWorkers=3 <đường dẫn>`; máy bận thì chạy từng lệnh thay cho `pnpm check`;
  - test hiệu năng release chỉ chạy ở Task 6 và Task 13 (tránh dựng release nhiều lần).
- **Kiểm thử không cần hai máy:** mọi luồng máy dự phòng / nâng / chặn hai máy chính chạy được **trong tiến trình** (hai `serve()` cổng 0, hai thư mục `tempdir`) hoặc bằng hai `pos-server` khác cổng và thư mục dữ liệu; chặn hai máy chính có nguồn dò `Peers(urls)` thay cho mDNS (`--guard-peer`).

## Review Focus

1. **Bản sao lưu luôn khôi phục được.** Gói được kiểm `quick_check` + SHA-256 **trước** khi đổi tên từ `.tmp`; mở lại được, cùng số dòng mọi bảng; ghi song song trong lúc sao lưu không làm hỏng / lệch ảnh chụp; gói hỏng bị từ chối khi khôi phục, dữ liệu hiện tại không bị đụng. Test: `snapshot_is_consistent_while_writing`, `create_backup_roundtrip`, `corrupted_archive_rejected`, `restore_failure_rolls_back` (Task 1, 5).
2. **Bản sao dự phòng giống máy chính từng dòng.** Sau chuỗi thao tác thật (bán, huỷ, trả, nhập, kiểm kho, đổi user, thêm ảnh, đổi barcode qua lại), digest mọi bảng đồng bộ + `change_log` của bản sao = máy chính; áp một lô hai lần không đổi gì; xác nhận chỉ gửi **sau** commit; máy chính khởi động lại thì bản sao nối tiếp từ `last_seq`, không chụp lại. Test: `replica_matches_main_after_random_ops`, `apply_is_idempotent_and_checks_continuity`, `unique_swap_applies`, `replicator_follows_main_end_to_end`, `replicator_survives_main_restart` (Task 6, 7).
3. **Không bao giờ có hai máy chính ghi cùng lúc.** Máy chính thứ hai cùng cửa hàng cùng kỷ nguyên không khởi động được; máy chính cũ sau khi nâng không khởi động được (kể cả khi mDNS bị chặn, nhờ file đánh dấu), và nếu đang chạy thì tự chuyển "bị thay" (503 + đóng WS); nâng bị từ chối khi máy chính còn trả lời; client không nói chuyện với máy kỷ nguyên thấp hơn kỷ nguyên đã thấy. Test: `second_main_same_store_refuses_to_start`, `old_main_superseded_after_promotion_refuses_and_marks`, `running_main_demotes_itself_when_higher_epoch_appears`, `promote_refuses_while_main_reachable`, `epochFence.test` (Task 8, 12).
4. **Khôi phục an toàn và đầy đủ.** Luôn có bản `pre_restore`; request trong lúc khôi phục nhận 503 `SERVER_MAINTENANCE`; mọi WS bị đóng 1012, mọi phiên bị xoá; `ReadDb` được mở lại (báo cáo đọc dữ liệu đã khôi phục); lỗi giữa chừng đưa file cũ về và server vẫn chạy; bản sao dự phòng tự chụp lại (thế hệ mới). Test: `restore_replaces_data_and_logs_everyone_out`, `requests_during_restore_get_503_maintenance`, `restore_failure_rolls_back`, `replicator_resnapshots_after_restore` (Task 5, 7).
5. **Nâng máy dự phòng giữ được cửa hàng chạy tiếp.** Token quầy vẫn hợp lệ (`verify_server` với máy mới → `true`); `change_log.seq` tiếp tục lớn hơn mọi seq đã sao; số chứng từ không trùng (nhảy +100); chỉ mục UNIQUE / trigger / FTS được dựng lại; số dư lệch được dựng lại từ sổ và ghi audit. Test: `promote_rebuilds_everything`, `promote_repairs_balance_mismatch`, `change_log_seq_continues_after_promote`, `promote_end_to_end_counter_token_still_valid` (Task 6, 8).
6. **Không chặn quầy.** Trong lúc sao lưu / truyền ảnh chụp / kiểm tra toàn vẹn chạy, `POST /sales/checkout` vẫn xong < 200 ms (debug). Test: `backup_does_not_block_checkout`, `checkout_not_blocked_by_snapshot`; số đo release ở `safety_perf_one_year` (Task 4, 7, 6).
7. **Bề mặt tấn công không rộng thêm.** Luồng bản sao chỉ nhận token của **đúng** thiết bị được chỉ định (quầy desktop, chưa thu hồi); đường dẫn file chỉ nhận từ thiết bị máy chính / loopback; tên file lưu bị làm sạch; updater kiểm chữ ký bằng khoá **cố định lúc build** (đổi được địa chỉ, không đổi được khoá); không có khoá bí mật trong repo. Test: `stream_rejects_non_standby_and_unknown`, `restore_requires_main_device`, `save_file_name_sanitized`, `endpoint_override_cannot_change_key`, `no_private_key_in_repo` (Task 5, 7, 9, 10).
8. **Hợp đồng đầy đủ trước bản cài.** Mọi operation có bảo mật thiết bị / phiên có 401; mọi operation cần header phiên bản có 409; mọi operation (trừ `/health`) có 503; đăng nhập có 429. Test: `every_operation_documents_common_errors` (Task 3).

## Kiểm thử và môi trường dev

- **Rust core:** SQLite trong bộ nhớ (`seeded_db`) cho toàn vẹn; **DB trên đĩa** (`seeded_db_at(tmp)`) cho sao lưu / bản sao vì cần online backup và WAL. Digest bảng để so bản sao: `pos_core::testing::table_digest(conn, table) -> String` (SHA-256 của mọi dòng sắp theo `id`, cột theo `PRAGMA table_info`), `synced_tables(conn)`.
- **Rust API:** như M6 (`TestApp`, `oneshot`). Luồng thật dùng `serve_with_hub` cổng 0 trên `tempdir` (mẫu `tests/shutdown.rs`); quầy dự phòng là `add_paired_device` + `Replicator::spawn` vào `tempdir` khác. Chặn hai máy chính dùng `GuardMode::Peers(vec![url])`. Thời gian chờ trong test qua cấu hình (`HubConfig` / `SafetyConfig`: debounce sao lưu, chu kỳ dò, ngưỡng trễ) để test < 10 s.
- **Hiệu năng (release, bỏ qua mặc định):** `cargo test -p pos-core --release --test replica -- --ignored safety_perf_one_year --nocapture -j 2`: `perf_xlsx(20_000)` + `perf_sales(365 × 500 × 4)` trên DB file → thời gian sao lưu (mục tiêu < 30 s), gói (< 60 s), ảnh chụp bản sao (< 30 s), đọc lô 1 phút bán (≈ 60 dòng `change_log`, < 20 ms), lô 5.000 dòng (< 300 ms). Ghi số đo vào ghi chép.
- **Dev một máy, hai "máy":**
  ```powershell
  pnpm seed
  # máy chính M (cổng 47615), dò máy chính khác ở 47616
  cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata --guard-peer http://127.0.0.1:47616 --print-pairing-code
  # máy dự phòng S: ghép nối một lần rồi chạy bản sao (chủ chỉ định S ở trang Thiết bị của M)
  cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata-standby --pair http://127.0.0.1:47615 --pairing-code <mã> --device-name "Quầy dự phòng"
  cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata-standby --standby-of http://127.0.0.1:47615
  # nâng S thành máy chính ở cổng 47616 (sau khi tắt M)
  cargo run -p pos-api --bin pos-server -- --data-dir ./.devdata-standby --promote-standby --owner chu --password matkhau123 --port 47616 --guard-peer http://127.0.0.1:47615
  ```
- **Frontend (Vitest):** `stubApi` / `loginAs` (Q1); lệnh `native.*` được mock; HMAC `devices/prove` kiểm bằng file chung `crates/pos-api/tests/fixtures/device_proof.json` (Rust và TS cùng đọc, như `barcode/fixtures.json` của M6). `globalThis.crypto.subtle` có sẵn trong Node của Vitest.
- **Trình duyệt (Browser pane):** `pnpm dev --host 127.0.0.1` + các `pos-server` trên; **M** = `http://localhost:1420`, **Q** = `http://127.0.0.1:1420/?mode=counter`. Hộp thoại chọn file / updater chỉ có trong Tauri: kiểm bằng `pnpm tauri dev` (không bundling, không tải gì) ở Task 10 và 13.

---

## Cấu trúc file

```
Cargo.toml                                 (rusqlite + backup; zip; tokio-tungstenite/futures-util workspace)
crates/pos-core/
  migrations/0008_safety.sql (mới)
  src/{lib.rs, db.rs (migration 8, generation, snapshot_to), store.rs (main_epoch), testing.rs (table_digest)}
  src/auth/{mod.rs (Actor.device_kind), session.rs (bớt quyền điện thoại), setup.rs (main_epoch 1)}
  src/backup/{mod.rs, archive.rs, settings.rs, restore.rs} (mới)
  src/integrity.rs (mới), src/inventory/ledger.rs (verify trên Connection)
  src/replica/{mod.rs, batch.rs, apply.rs, promote.rs} (mới)
  src/purchasing/supplier_debt.rs (id idempotent)
  tests/{backup.rs, integrity.rs, replica.rs (mới), db.rs, auth.rs, purchasing.rs, devices.rs}
crates/pos-api/
  Cargo.toml (feature replica)
  src/{lib.rs (gate, backups, replica, SafetyConfig, CommonResponses), dto.rs, hub.rs (restart_all, close 1012/4410)}
  src/{backup_worker.rs, restore.rs, guard.rs, promote.rs, http_lite.rs} (mới), src/proof.rs (dùng http_lite)
  src/replica/{mod.rs, server.rs, client.rs} (mới)
  src/routes/{backups.rs, integrity.rs, replica.rs (mới), setup.rs, health.rs, shifts.rs, supplier_debt.rs, devices.rs, events.rs}
  src/discovery.rs (TXT epoch)
  src/bin/pos-server.rs (--restore, --pair, --pairing-code, --device-name, --standby-of, --promote-standby, --owner, --password, --guard-peer)
  tests/{backups_api.rs, integrity_api.rs, restore_api.rs, replica_api.rs, guard_api.rs (mới), contract.rs, inventory_api.rs, auth_api.rs}
  tests/fixtures/device_proof.json (mới)
src-tauri/
  Cargo.toml (tauri-plugin-dialog, tauri-plugin-updater: desktop)
  tauri.conf.json, tauri.release.conf.example.json (mới), windows/hooks.nsh (mới)
  src/{lib.rs, desktop.rs, standby.rs (mới), files.rs (mới), updater.rs (mới), conf_tests.rs (mới, #[cfg(test)])}
  gen/schemas/* (đổi do plugin mới, V24)
.gitignore                                 (src-tauri/tauri.release.conf.json, *.key)
docs/release.md (mới)
src/
  lib/native.ts (pickFolder, pickBackupFile, saveFile, standby*, promoteStandby, demoteToCounter, checkUpdate, installUpdate)
  lib/api/{client.ts (downloadFile, 503 bảo trì), events.ts (1012, 4410), EventsBridge.tsx (settings.changed 'standby')}
  components/SafetyBanner.tsx (mới)
  features/backup/{BackupPage.tsx, BackupSettingsForm.tsx, BackupList.tsx, RestoreDialog.tsx, IntegrityPanel.tsx, UpdateSection.tsx, backupModel.ts} (mới)
  features/standby/{StandbySection.tsx, StandbyStatusCard.tsx, PromoteWizard.tsx, SupersededScreen.tsx, standbyModel.ts} (mới)
  features/connect/{verifyServer.ts, ChangeAddressDialog.tsx, epochFence.ts (mới), checkServer.ts, IncompatiblePage.tsx, StatusScreens.tsx}
  features/{devices/DevicesPage.tsx, settings/ThisDeviceSection.tsx, setup/SetupPage.tsx, mobile/MorePage.tsx, purchasing/SuppliersPage.tsx (hộp trả nợ)}
  stores/session.ts (knownEpoch), app/{router.tsx, Layout.tsx}, locales/vi.ts
docs/superpowers/plans/2026-12-02-m7-followups.md   (Task 13)
```

---

### Task 1: Lõi — migration 0008, danh tính CSDL, kỷ nguyên máy chính, gói sao lưu `.posbak`, giữ N bản, sao lưu trước migration

**Files:**

- Create: `crates/pos-core/migrations/0008_safety.sql`, `crates/pos-core/src/backup/{mod.rs, archive.rs, settings.rs}`, `crates/pos-core/tests/backup.rs`
- Modify:
  - `Cargo.toml` (workspace): `rusqlite` thêm feature `backup`; `zip = { version = "9", default-features = false, features = ["deflate"] }` (cùng phiên bản đã có trong lock; kiểm tên feature trong `~/.cargo/registry/src/*/zip-9.*/Cargo.toml`);
  - `crates/pos-core/Cargo.toml` (`zip`), `src/lib.rs` (`pub mod backup`);
  - `src/db.rs`: migration 8; `pub fn generation(conn) -> Result<String>`; `pub fn snapshot_to(src: &Connection, dest: &Path) -> Result<(), CoreError>` (online backup API, một bước `step(-1)`, đích không WAL);
  - `src/store.rs`: `pub struct MainEpoch { pub epoch: i64, pub device_id: Option<String>, pub since: Option<String> }`, `pub fn main_epoch(conn) -> MainEpoch` (thiếu khoá → `epoch 1`, `device_id` = dòng `kind='main'` cũ nhất), `pub(crate) fn set_main_epoch(ctx, MainEpoch)`;
  - `src/auth/setup.rs`: ghi `main_epoch` `{epoch:1, device_id, since}`;
  - `src/testing.rs`: `table_digest`, `synced_tables`;
  - `tests/{db.rs, auth.rs}`: `schema_version` = 8.
- Test: `crates/pos-core/tests/backup.rs`, `tests/db.rs`

**Interfaces:**

- Produces, `0008_safety.sql` (cục bộ, chú thích như 0005 / 0006):
  - `db_identity(id INTEGER PRIMARY KEY CHECK (id = 1), generation TEXT NOT NULL, created_at TEXT NOT NULL)` + `INSERT … VALUES (1, lower(hex(randomblob(16))), strftime(...))` — thế hệ CSDL, đổi khi khôi phục / nâng (bản sao dùng để biết phải chụp lại);
  - `replica_state(id INTEGER PRIMARY KEY CHECK (id = 1), source_generation TEXT NOT NULL, last_seq INTEGER NOT NULL, consistent INTEGER NOT NULL, applied_at TEXT NOT NULL, source_url TEXT, unique_indexes_json TEXT NOT NULL DEFAULT '[]')` — chỉ có dòng trên bản sao;
  - `replica_peers(device_id TEXT PRIMARY KEY, acked_seq INTEGER NOT NULL DEFAULT 0, acked_at TEXT, connected_at TEXT, disconnected_at TEXT, snapshot_at TEXT)` — máy chính theo dõi máy dự phòng;
  - `backup_runs(id TEXT PRIMARY KEY, kind TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT, file_name TEXT, size_bytes INTEGER, ok INTEGER NOT NULL DEFAULT 0, error TEXT)` + chỉ mục `(kind, started_at)`.
- Produces, `backup/settings.rs`:
  - `pub struct BackupSettings { pub enabled: bool /*true*/, pub dir: Option<String> /*None = <data_dir>/backups*/, pub keep: u32 /*30, 1..=365*/, pub daily_at: String /*"22:00"*/, pub on_shift_close: bool /*true*/ }` (`serde(default)`, khoá `settings.backup`);
  - `pub fn get(conn) -> BackupSettings`; `pub fn update(db, actor, s, dir_check: impl Fn(&Path) -> Result<(), String>) -> Result<BackupSettings>`: cần `system.backup`; `keep` ngoài khoảng → field `keep`; `daily_at` không phải `HH:MM` 00:00–23:59 → field `daily_at`; `dir` không tuyệt đối / không tồn tại / không ghi được (hàm `dir_check` thử ghi rồi xoá file `.posstudio-write-test`) → field `dir`.
- Produces, `backup/archive.rs` + `mod.rs`:
  - `pub enum BackupKind { Daily, ShiftClose, Manual, PreRestore, PreMigrate, PreUpdate, PrePromote }` (serde snake_case; `is_auto()` = Daily | ShiftClose);
  - `pub struct Manifest { pub format: u32 /*1*/, pub app_version, pub schema_version: i64, pub store_id: Option<String>, pub store_name: Option<String>, pub generation: String, pub main_epoch: i64, pub kind: BackupKind, pub created_at: String, pub db_size: u64, pub db_sha256: String, pub images: Vec<String> /*tên file*/, pub images_included: bool }`;
  - `pub struct BackupInfo { pub file_name: String, pub path: PathBuf, pub size_bytes: u64, pub manifest: Result<Manifest, String> }`;
  - `pub enum BackupSource<'a> { File(&'a Path), Conn(&'a Connection) }` (`File`: mở kết nối **chỉ đọc mới**; `Conn`: DB bộ nhớ của test);
  - `pub fn create_backup(src, images_dir: &Path, dest_dir: &Path, kind, include_images: bool, app_version: &str) -> Result<BackupInfo, CoreError>`: `snapshot_to` vào `dest_dir/.tmp-<id>.db` → `quick_check` = `ok` → SHA-256 → chép ảnh còn dùng (`product_images` chưa xoá, cả `_thumb`) vào `dest_dir/images/` nếu chưa có (hoặc vào gói nếu `include_images`) → zip `pos.db` (deflate) + `manifest.json` vào `.tmp` → `sync_all` → đổi tên `posbak-<8 ký tự cuối store_id>-<YYYYMMDD-HHMMSS giờ máy>-<kind>.posbak`; lỗi giữa chừng xoá file tạm;
  - `pub fn list_backups(dir) -> Result<Vec<BackupInfo>, CoreError>` (mới nhất trước; gói đọc không được vẫn liệt kê với `manifest: Err`);
  - `pub fn read_manifest(path) -> Result<Manifest, CoreError>`; `pub fn extract_db(archive, dest: &Path) -> Result<Manifest, CoreError>` (SHA-256 khớp, `quick_check` = ok, sai → field `file` "bản sao lưu bị hỏng");
  - `pub fn restore_images(archive, images_dir) -> Result<ImagesReport { copied, missing: Vec<String> }, CoreError>` (lấy từ gói, thiếu thì từ `<thư mục của gói>/images/`);
  - `pub fn prune(dir, keep_auto: usize, keep_special: usize /*10*/) -> Result<PruneReport { removed: Vec<String>, images_removed: usize }, CoreError>` (theo `created_at` của manifest; dọn ảnh trong kho chung mà không gói nào còn nhắc tới);
  - `pub fn backup_before_migrate(db_path, images_dir, dest_dir, app_version) -> Result<Option<BackupInfo>, CoreError>`: file có và `user_version` < `supported_schema_version()` → gói kind `PreMigrate`; không có file / đã mới → `None`.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-core/tests/db.rs
#[test] fn migration_8_adds_local_tables_only() { /* open_at_version_for_test(7) → Db::open → schema 8; 4 bảng mới; số bảng đồng bộ vẫn 33; db_identity có 1 dòng, generation 32 ký tự hex; dữ liệu cũ giữ nguyên */ }
#[test] fn setup_writes_main_epoch_1_and_missing_epoch_defaults() { /* seeded_db: main_epoch = 1, device_id = máy chính; xoá khoá → vẫn 1 */ }
// crates/pos-core/tests/backup.rs
#[test] fn snapshot_is_consistent_while_writing() { /* luồng phụ checkout liên tục qua Db khác trên cùng file; snapshot_to 5 lần; mỗi bản: quick_check ok, Σ stock_ledger = product_cost (verify_balances rỗng), MAX(seq) change_log khớp số dòng */ }   // RF1
#[test] fn create_backup_roundtrip() { /* seeded_db_at + load_sample + 1 ảnh; create_backup(Manual) → list_backups có 1, manifest đúng store/schema/kind; extract_db → digest mọi bảng = bản gốc; ảnh nằm ở dir/images */ }   // RF1
#[test] fn backup_with_images_included_is_self_contained() { /* include_images → gói có images/; chép riêng gói sang thư mục khác → restore_images lấy được đủ */ }
#[test] fn corrupted_archive_rejected() { /* sửa 1 byte trong pos.db của zip → extract_db lỗi field file; manifest hỏng → list_backups vẫn liệt kê kèm Err */ }   // RF1
#[test] fn prune_keeps_n_auto_and_10_special_and_gcs_pool() { /* 35 daily + 12 manual (created_at giả lập) → còn 30 + 10; ảnh chỉ còn trong gói đã xoá bị dọn, ảnh còn được nhắc giữ lại */ }
#[test] fn backup_settings_validation() { /* keep 0/366, daily_at "25:00"/"7:5", dir tương đối / không tồn tại / dir_check Err → đúng field; thu_ngan → PERMISSION_DENIED; mặc định 30 / 22:00 / true */ }
#[test] fn backup_before_migrate_only_when_older() { /* file ở version 7 → Some(kind pre_migrate, manifest.schema_version 7); file version 8 → None; không có file → None */ }
#[test] fn backup_file_name_format() { /* posbak-<8>-YYYYMMDD-HHMMSS-<kind>.posbak, ASCII */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core -j 2 --test backup --test db --test auth`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.** `snapshot_to` dùng `rusqlite::backup::Backup::new(src, &mut dst)` rồi `step(-1)` tới `Done` (một giao dịch đọc: nhất quán, không chặn ghi trong WAL). Thời điểm trong tên file theo `chrono::Local`. Không thêm `CoreError`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(backup): gói sao lưu .posbak (online backup API, kho ảnh chung), giữ N bản, sao lưu trước migration, migration 0008`

### Task 2: Lõi — kiểm tra toàn vẹn và dựng lại số dư / chỉ mục tìm / số chứng từ

**Files:**

- Create: `crates/pos-core/src/integrity.rs`, `crates/pos-core/tests/integrity.rs`
- Modify: `crates/pos-core/src/inventory/ledger.rs` (`pub(crate) fn verify_balances_conn(conn, with_cost)`; `verify_balances` giữ API cũ và quyền `system.settings`), `src/lib.rs`
- Test: `crates/pos-core/tests/integrity.rs`

**Interfaces:**

- Produces, `integrity.rs`:
  - `pub struct IntegrityReport { pub checked_at: String, pub duration_ms: i64, pub quick: bool, pub sqlite: Vec<String> /*["ok"]*/, pub foreign_keys: FkSummary { total: i64, samples: Vec<FkIssue { table, rowid, parent }> /*≤100*/ }, pub stock: Vec<StockIssue { product_id, sku, name, lot_id, lot_no, expected_qty_milli, actual_qty_milli, expected_value: Option<i64>, actual_value: Option<i64> }>, pub customer_debt: Vec<DebtIssue { id, code, name, expected, actual }>, pub supplier_debt: Vec<DebtIssue>, pub search_index: Option<SearchIssue { products: i64, indexed: i64 }>, pub sequences: Vec<SeqIssue { prefix, next_value, max_used }>, pub ok: bool }`;
  - `pub fn check(conn: &Connection, actor: &Actor, quick: bool) -> Result<IntegrityReport, CoreError>`: cần `system.backup`; `quick` → `PRAGMA quick_check`, không thì `integrity_check`; `PRAGMA foreign_key_check`; kho từ `verify_balances_conn` (giá trị chỉ khi `product.view_cost`, tên / mã hàng / số lô nối vào); công nợ `customers.debt_balance` vs Σ `customer_debt_ledger.delta`, `suppliers` tương tự; FTS: số hàng chưa xoá vs số dòng `product_search`; số chứng từ: với mỗi nguồn trong `SEQUENCE_SOURCES` (`HD` invoices.code, `TH` sale_returns.code, `PN` purchase_orders.code, `TN` purchase_returns.code, `KK` stocktakes.code, `PT`/`PC` cash_entries.code, `SP` products.sku, `KH` customers.code, `NCC` suppliers.code; chỉ mã khớp `^PREFIX\d{6,}$`) `next_value ≤ max_used` là lỗi;
  - `pub struct RepairReport { pub stock_rows: usize, pub cost_rows: usize, pub customers: usize, pub suppliers: usize, pub search_rebuilt: bool, pub sequences: Vec<(String, i64, i64)> }`;
  - `pub fn repair(db: &mut Db, actor: &Actor) -> Result<RepairReport, CoreError>`: cần `system.backup`; trong **một** `Db::write`: `stock_lots` / `product_cost` (`qty_milli`, `value`; giữ `last_unit_cost`) / `debt_balance` từ sổ, chỉ `UPDATE` dòng lệch (stamp mới → `change_log` → bản sao nhận), dòng `stock_lots` thiếu thì `INSERT`; sau đó `rebuild_product_search`, `rebuild_doc_sequences(conn, 0)`; audit `integrity.repair` (before/after số dòng);
  - `pub fn rebuild_doc_sequences(conn, gap: i64) -> Result<Vec<(String, i64, i64)>, CoreError>`: **chỉ tăng**: `next_value = max(next_value, max_used + 1 + gap)`;
  - `pub fn rebuild_product_search(conn) -> Result<(), CoreError>`: xoá hết rồi nạp lại `SELECT id, search_text FROM products WHERE deleted_at IS NULL`.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-core/tests/integrity.rs
#[test] fn clean_db_is_ok() { /* seeded + load_sample + vài hoá đơn: ok = true, sqlite ["ok"], mọi danh sách rỗng */ }
#[test] fn detects_stock_mismatch_and_hides_value_without_view_cost() { /* UPDATE stock_lots/product_cost thẳng → stock có dòng kèm sku/name; vai trò có system.backup không view_cost → value None */ }
#[test] fn detects_debt_mismatch() { /* UPDATE customers.debt_balance, suppliers.debt_balance → customer_debt / supplier_debt có dòng */ }
#[test] fn detects_search_index_mismatch() { /* DELETE FROM product_search WHERE … → search_index Some */ }
#[test] fn detects_sequence_behind() { /* doc_sequences HD = 1 khi đã có HD000005 → sequences [HD, 1, 5]; SKU tay "ABC" không tính */ }
#[test] fn detects_fk_violation() { /* foreign_keys OFF, chèn invoice_lines product_id lạ → foreign_keys.total 1 */ }
#[test] fn repair_rebuilds_balances_and_is_audited() { /* lệch kho + nợ + FTS + số → repair → check ok; change_log có dòng update stock_lots/product_cost/customers; audit integrity.repair; gọi lần hai không đổi gì */ }   // RF5
#[test] fn rebuild_doc_sequences_raise_only_with_gap() { /* gap 100 → HD next = max+101; next_value đang lớn hơn thì giữ */ }
#[test] fn integrity_requires_system_backup() { /* thu_ngan → PERMISSION_DENIED (check và repair) */ }
#[test] fn check_runs_on_read_db() { /* seeded_db_at; ReadDb::open; check(read.conn()) ok */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core -j 2 --test integrity`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực** `integrity.rs`, tách `verify_balances_conn`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(integrity): kiểm tra toàn vẹn (integrity_check, khoá ngoại, sổ kho, công nợ, chỉ mục tìm, số chứng từ) và dựng lại số dư từ sổ`

### Task 3: Cứng hoá trước bản cài — phản hồi lỗi chung trong OpenAPI, trả nợ NCC idempotent, chặn theo loại thiết bị

**Files:**

- Modify:
  - `crates/pos-api/src/lib.rs`: `struct CommonResponses; impl Modify` (thêm vào `openapi()` sau `SecuritySchemes`);
  - `crates/pos-core/src/purchasing/supplier_debt.rs`: `SupplierPayment.id: Option<String>`; `CashEntry.replayed`; `crates/pos-api/src/{dto.rs (SupplierPaymentRequest.id), routes/supplier_debt.rs (201 mới / 200 gửi lại)}`;
  - `crates/pos-core/src/auth/{mod.rs, session.rs}`: `Actor.device_kind: Option<DeviceKind>` (`Actor::system` = `None`); `authenticate` bỏ quyền theo `MOBILE_DENIED`;
  - `src/features/purchasing/SuppliersPage.tsx` (hộp trả nợ sinh `id` lúc mở, lỗi mạng / 5xx → "Thử lại" gửi lại cùng id, như hộp thu nợ khách M3);
  - `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/{contract.rs, inventory_api.rs, auth_api.rs}`, `crates/pos-core/tests/{purchasing.rs, devices.rs}`, `src/features/purchasing/SuppliersPage.test.tsx`

**Interfaces:**

- Produces, `CommonResponses` (V19): với mọi operation: security có `device` hoặc `session` → thêm `401` (`ErrorBody`: `UNAUTHENTICATED`, `DEVICE_UNKNOWN`, `DEVICE_REVOKED`); có `api_version` → thêm `409` (`API_VERSION_MISMATCH`, và các 409 nghiệp vụ đã có giữ nguyên); mọi operation trừ `GET /api/v1/health` → `503` (`SERVER_SHUTTING_DOWN`, `SERVER_MAINTENANCE`, `MAIN_SUPERSEDED`); `POST /api/v1/auth/login` → `429` (`LOGIN_LOCKED`, header `Retry-After`). Không ghi đè mô tả đã có.
- Produces, trả nợ NCC (V17): như `customer_debt::collect` — `id` (UUID v7, `ids::is_uuid_v7`) là bước đầu trong giao dịch ghi; đã có phiếu chi cùng `id`, cùng NCC, category `supplier_payment` → trả phiếu cũ `replayed: true`, không ghi; `id` của phiếu khác loại / NCC khác → field `id`. Route trả 201 khi mới, 200 khi gửi lại.
- Produces, chặn theo loại thiết bị (V18): `pub const MOBILE_DENIED: &[&str] = &["sale.", "cash.", "report.", "system."]` (tiền tố) + `partner.debt`; `authenticate` gỡ các quyền này khỏi actor khi `devices.kind = 'mobile'` (truy vấn thiết bị đã có trong `authenticate`, không thêm truy vấn); `/auth/me` trả quyền đã gỡ.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/contract.rs
#[test] fn every_operation_documents_common_errors() { /* duyệt openapi(): op có security device/session → có "401"; có api_version → "409"; mọi op trừ /health → "503"; /auth/login → "429" */ }   // RF8
// crates/pos-core/tests/purchasing.rs
#[test] fn supplier_payment_idempotent_by_id() { /* pay id X → 1 phiếu, 1 bút toán; pay lại X → replayed, không thêm dòng; X với NCC khác → field id; id sai dạng → field id */ }
// crates/pos-api/tests/inventory_api.rs
#[tokio::test] async fn supplier_payment_replay_returns_200() { /* 201 rồi 200 replayed true, số dư nợ đổi một lần */ }
// crates/pos-core/tests/devices.rs
#[test] fn mobile_actor_loses_sales_cash_reports_system() { /* chu trên thiết bị mobile: không sale.sell, cash.shift, report.sales, system.backup, partner.debt; vẫn product.view, purchase.create, stocktake.count */ }
// crates/pos-api/tests/auth_api.rs
#[tokio::test] async fn mobile_device_cannot_checkout_or_open_shift() { /* POST /sales/checkout, POST /shifts → 403; /auth/me không có các quyền đó; thiết bị counter vẫn được */ }
```

```ts
// src/features/purchasing/SuppliersPage.test.tsx
it('Trả nợ: lỗi mạng → nút Thử lại gửi lại cùng id; 200 replayed đóng hộp và làm mới công nợ');
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core -j 2 --test purchasing --test devices`, `cargo test -p pos-api -j 2 --test contract --test inventory_api --test auth_api`, `pnpm vitest run --maxWorkers=3 src/features/purchasing`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực**; `pnpm gen:contract`. Rà giao diện điện thoại (`features/mobile/*`) không gọi route nào nay bị 403 (Trang chủ điện thoại không hỏi ca / báo cáo); nếu có thì bỏ theo quyền.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, `cargo test -p pos-core --release -j 2 --test sales -- --ignored lookup_under_50ms` (authenticate đổi), `pnpm vitest run --maxWorkers=3`, `pnpm typecheck`, `pnpm lint`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `fix(api): phản hồi lỗi chung trong OpenAPI, trả nợ NCC idempotent, chặn bán / ca / báo cáo trên điện thoại`

### Task 4: API — sao lưu tay và tự động (hằng ngày, chốt ca), kiểm tra toàn vẹn qua kết nối đọc

**Files:**

- Create: `crates/pos-api/src/backup_worker.rs`, `crates/pos-api/src/routes/{backups.rs, integrity.rs}`, `crates/pos-api/tests/{backups_api.rs, integrity_api.rs}`
- Modify:
  - `crates/pos-api/src/lib.rs`: `AppState.db_path: Option<PathBuf>`, `AppState.backups: Arc<BackupService>`; `pub struct SafetyConfig { backup_scheduler: bool, shift_backup_debounce: Duration /*15 phút*/, scheduler_tick: Duration /*60 s*/, guard: GuardMode /*Task 8*/, guard_every: Duration, replica_*: … }` (trong `ServerConfig`, mặc định cho vỏ; test tắt / rút ngắn); `serve`: `backup_before_migrate` **trước** `Db::open` (thư mục theo cài đặt đọc bằng kết nối chỉ đọc nếu được, không thì `<data_dir>/backups`), khởi động lịch; route mới;
  - `crates/pos-api/src/routes/shifts.rs`: `close` thành công → `state.backups.request(BackupKind::ShiftClose)` (không chờ);
  - `crates/pos-api/src/dto.rs`, `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/{backups_api.rs, integrity_api.rs}`

**Interfaces:**

- Produces, `backup_worker.rs`:
  - `pub struct BackupService` (một tác vụ tokio + hàng đợi; **một lần một bản**); `request(kind)` (không chờ; ShiftClose bỏ qua nếu bản tự động gần nhất xong < `shift_backup_debounce`); `async run_now(kind, include_images) -> Result<BackupInfo, ApiError>` (chờ xong; đang chạy thì xếp hàng sau);
  - `pub struct BackupStatus { running: bool, last_ok: Option<BackupInfo>, last_error: Option<(String /*at*/, String)>, last_daily_date: Option<NaiveDate>, dir_effective: PathBuf, dir_warning: Option<DirWarning /*SameDiskAsData | Unavailable*/> }` (lưu vào `backup_runs`, đọc lại khi khởi động);
  - `pub fn daily_due(now_local: NaiveDateTime, daily_at: NaiveTime, last_daily: Option<NaiveDate>) -> bool` (hôm nay chưa có bản Daily và đã qua giờ → chạy, kể cả lúc khởi động muộn — "chạy bù");
  - sau mỗi bản: `prune(keep, 10)`; thư mục trong cài đặt không dùng được → bản vào `<data_dir>/backups` + `dir_warning = Unavailable`; cùng ổ với `data_dir` (so gốc ổ đĩa / `st_dev` trên Unix) → `SameDiskAsData`.
- Produces, route (tag `backup`, cần `system.backup`):
  - `GET /api/v1/backups` → `BackupOverviewDto { settings, status, items: Vec<BackupDto { file_name, size_bytes, created_at, kind, schema_version, store_name, images_included, error: Option<String> }> }`;
  - `PUT /api/v1/backups/settings` (`BackupSettingsDto`) — đổi `dir` cần thiết bị máy chính (`MAIN_DEVICE_REQUIRED`);
  - `POST /api/v1/backups` `{include_images: bool}` → 201 `BackupDto` (sao lưu tay, chờ xong);
  - `GET /api/v1/integrity?quick=true|false` → `IntegrityReportDto` (qua `AppState::read`);
  - `POST /api/v1/integrity/repair` → `RepairReportDto` (qua `AppState::db`, phát sự kiện như mọi lần ghi).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/backups_api.rs
#[tokio::test] async fn manual_backup_creates_archive_and_lists() { /* serve tempdir; POST /backups → 201; GET → 1 item kind manual; file tồn tại; status.last_ok */ }
#[tokio::test] async fn backup_routes_require_system_backup() { /* thu_ngan → 403 cả GET, PUT, POST */ }
#[tokio::test] async fn settings_dir_change_requires_main_device() { /* chủ đăng nhập ở quầy phụ: đổi keep được, đổi dir → 403 MAIN_DEVICE_REQUIRED; ở máy chính → 200; dir không ghi được → 400 field dir */ }
#[tokio::test] async fn shift_close_triggers_backup_debounced() { /* debounce 500 ms: chốt 2 ca liền → 1 bản shift_close; sau 600 ms chốt ca thứ 3 → bản thứ 2 */ }
#[test] fn daily_due_cases() { /* 21:59 chưa; 22:00 có; đã có hôm nay → không; máy bật 08:00 hôm sau, hôm qua chưa có → có (chạy bù, tính là bản của hôm nay) */ }
#[tokio::test] async fn backup_does_not_block_checkout() { /* DB ~5.000 hàng + 2.000 hoá đơn; POST /backups đang chạy → checkout xong < 200 ms */ }   // RF6
#[tokio::test] async fn serve_backs_up_before_migrating() { /* tạo pos.db ở version 7 trong data_dir → serve → <data_dir>/backups có 1 gói pre_migrate schema 7; serve lại → không thêm */ }
#[tokio::test] async fn unusable_dir_falls_back_with_warning() { /* settings.dir trỏ thư mục đã xoá → bản vào <data_dir>/backups, status.dir_warning = unavailable */ }
// crates/pos-api/tests/integrity_api.rs
#[tokio::test] async fn integrity_over_http_matches_core_and_runs_on_reader() { /* làm lệch stock_lots qua db_for_test → GET /integrity có dòng kho kèm tên hàng; khi reader đang bị khoá (giữ mutex) thì POST /sales/checkout vẫn xong */ }
#[tokio::test] async fn repair_over_http() { /* POST /integrity/repair → 200; GET lại ok = true; sự kiện stock.changed được phát */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api -j 2 --test backups_api --test integrity_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực**; `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(api): sao lưu tay và tự động (hằng ngày, chốt ca), kiểm tra toàn vẹn qua kết nối đọc`

### Task 5: API — khôi phục tại chỗ, khôi phục khi chưa thiết lập, `pos-server --restore`

**Files:**

- Create: `crates/pos-core/src/backup/restore.rs`, `crates/pos-api/src/restore.rs`, `crates/pos-api/tests/restore_api.rs`
- Modify:
  - `crates/pos-api/src/lib.rs`: `pub struct ServerGate` (`Open` / `Maintenance` / `Superseded`, `AtomicU8`); `AppState::db` / `AppState::read` kiểm gate (Maintenance → 503 `SERVER_MAINTENANCE`, Superseded → 503 `MAIN_SUPERSEDED`); `/health` bỏ qua `Superseded`;
  - `crates/pos-api/src/hub.rs`: `Control::Restart` + `pub fn restart_all(&self)` (đóng mọi WS với 1012 kèm tin `server.restarted`, **không** tắt hub); `src/routes/events.rs` xử lý `Restart`;
  - `crates/pos-api/src/routes/{backups.rs (POST /backups/restore), setup.rs (POST /setup/restore)}`, `dto.rs`;
  - `crates/pos-api/src/bin/pos-server.rs`: `--restore <file.posbak>` (offline: server chưa chạy; xong thì thoát);
  - `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/restore_api.rs`, `crates/pos-core/tests/backup.rs`

**Interfaces:**

- Produces, `pos_core::backup::restore`:
  - `pub struct CurrentIdentity { pub store_id: Option<String>, pub main_epoch: i64, pub main_device_id: Option<String> }`;
  - `pub fn prepare_restore(archive: &Path, work_dir: &Path, current: &CurrentIdentity) -> Result<PreparedRestore { pub db_path: PathBuf, pub manifest: Manifest }, CoreError>`: `extract_db`; `schema_version` > ứng dụng → `SCHEMA_TOO_NEW`; đã thiết lập mà `store_id` khác → field `file` "bản sao lưu của cửa hàng khác";
  - `pub fn finalize_restored(db: &mut Db, this_main_device_id: Option<&str>, epoch_floor: i64, bump_epoch: bool, by_user: Option<&str>, source: &str) -> Result<(), CoreError>`: xoá `sessions`, `pairing_codes`, `login_attempts`, `device_presence`; `db_identity.generation` mới; `main_epoch = max(epoch trong bản, epoch_floor) (+1 nếu bump)`; `this_main_device_id` có trong bản → dòng đó `kind='main'`, các dòng `main` khác → `counter` + `revoked_at`; audit `backup.restore` (người, file, kind, created_at của bản).
- Produces, `pos_api::restore`:
  - `pub async fn restore_in_place(state: &AppState, archive: PathBuf, by: &Actor) -> Result<RestoreReport { manifest, pre_restore: BackupInfo, images: ImagesReport }, ApiError>`: (1) `prepare_restore` vào `<data_dir>/restore-tmp/` (lỗi → 400, chưa đụng gì); (2) `backups.run_now(PreRestore)`; (3) gate `Maintenance`, `hub.restart_all()`; (4) khoá `db` rồi `reader`, `close()` cả hai; (5) đổi tên `pos.db` (+`-wal`, `-shm`) → `pos.db.before-restore-<ts>`, chuyển bản đã chuẩn bị vào; (6) `Db::open` (migrate nếu cũ hơn) + `finalize_restored(this main device, epoch hiện tại, false)` + `ReadDb::open`, thay vào `Mutex` (`*guard = new`); (7) `restore_images`; (8) gate `Open`, `hub` quảng bá lại mDNS (`store_changed`). Lỗi ở bước 5–6 → xoá file mới, trả `pos.db.before-restore-*` về chỗ cũ, mở lại, gate `Open`, 500 `RESTORE_FAILED`;
  - `pub fn restore_offline(data_dir, archive) -> Result<RestoreReport, BoxError>` (cho `--restore`, cùng các bước không có hub).
- Produces, route:
  - `POST /api/v1/backups/restore` `{file_name?: string, path?: string}` (đúng một trong hai; `file_name` trong thư mục sao lưu, `path` tuyệt đối tới `.posbak`): `system.backup` + thiết bị máy chính → 200 `RestoreReportDto` (trả trước khi đóng WS của chính máy chính? Không: trả sau khi xong, client tự về màn đăng nhập khi WS 1012 / 401);
  - `POST /api/v1/setup/restore` `{path}`: chỉ khi **chưa thiết lập**, chỉ từ **loopback** (`PeerIp`), không cần phiên → `finalize_restored(None, 0, bump_epoch = true)` (máy mới thay máy cũ, V5); vỏ cấp lại token máy chính cho dòng `main` của bản (N3).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-core/tests/backup.rs
#[test] fn prepare_restore_checks_store_and_schema() { /* bản cửa hàng khác khi đã thiết lập → field file; chưa thiết lập → nhận; schema 9 giả → SCHEMA_TOO_NEW */ }
#[test] fn finalize_restored_resets_identity() { /* sessions rỗng; generation khác; epoch = max(bản, floor); thiết bị này thành main, main cũ counter + revoked; audit backup.restore */ }
// crates/pos-api/tests/restore_api.rs
#[tokio::test] async fn restore_replaces_data_and_logs_everyone_out() { /* sao lưu; bán HĐ X; WS mở; restore → HĐ X không còn; phiên cũ → 401; WS nhận server.restarted rồi đóng 1012; GET /reports/sales (qua ReadDb) không còn HĐ X */ }   // RF4
#[tokio::test] async fn restore_keeps_pre_restore_backup() { /* thư mục có thêm gói pre_restore chứa HĐ X */ }   // RF4
#[tokio::test] async fn requests_during_restore_get_503_maintenance() { /* điểm dừng test trong bước 4 → request khác nhận 503 SERVER_MAINTENANCE */ }   // RF4
#[tokio::test] async fn restore_failure_rolls_back() { /* lỗi giả ở bước 6 (hook test) → 500 RESTORE_FAILED; dữ liệu cũ còn nguyên, server vẫn bán được, gate Open */ }   // RF1, RF4
#[tokio::test] async fn restore_requires_main_device() { /* chủ ở quầy phụ → 403 MAIN_DEVICE_REQUIRED; thu_ngan → 403 PERMISSION_DENIED; path không phải .posbak → 400 field path */ }   // RF7
#[tokio::test] async fn setup_restore_only_when_not_setup_and_loopback() { /* chưa thiết lập + 127.0.0.1 → 200, epoch +1, /health có store; IP LAN → 403; đã thiết lập → 409 SETUP_ALREADY_DONE */ }
#[tokio::test] async fn restore_offline_for_cli() { /* restore_offline trên data_dir đã tắt → serve lại thấy dữ liệu của bản */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core -j 2 --test backup`, `cargo test -p pos-api -j 2 --test restore_api --test events_ws --test shutdown`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực**; hook lỗi chỉ dưới `#[cfg(any(test, feature = "testing"))]` (`RestoreFaults` trong `SafetyConfig`); `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(api): khôi phục sao lưu tại chỗ (bảo trì, ngắt thiết bị, mở lại kết nối đọc), khôi phục khi chưa thiết lập, pos-server --restore`

### Task 6: Lõi — bản sao theo `change_log` và nâng bản sao thành máy chính

**Files:**

- Create: `crates/pos-core/src/replica/{mod.rs, batch.rs, apply.rs, promote.rs}`, `crates/pos-core/tests/replica.rs`
- Modify: `crates/pos-core/src/{lib.rs, db.rs (pub(crate) helper liệt kê bảng đồng bộ dùng chung với regenerate_change_log_triggers)}`
- Test: `crates/pos-core/tests/replica.rs`

**Interfaces:**

- Produces, `replica/batch.rs` (phía máy chính, chỉ đọc):
  - `pub enum SqlValue { Null, Int(i64), Real(f64), Text(String), Blob { b64: String } }` (serde untagged; Blob dạng `{"b64": …}`);
  - `pub struct TableRows { pub table: String, pub cols: Vec<String>, pub rows: Vec<Vec<SqlValue>> }`;
  - `pub struct ChangeRow { pub seq, pub table_name, pub row_id, pub op, pub changed_fields_json: Option<String>, pub row_version, pub changed_at, pub device_id }`;
  - `pub struct Batch { pub generation: String, pub schema_version: i64, pub from_seq: i64, pub last_seq: i64, pub tables: Vec<TableRows>, pub change_log: Vec<ChangeRow>, pub image_ids: Vec<String> /*product_images chưa xoá có trong lô*/ }`;
  - `pub struct ClientPos { pub generation: String, pub schema_version: i64, pub last_seq: i64 }`;
  - `pub enum Plan { Snapshot { reason: &'static str }, UpToDate { head_seq: i64 }, Batch(Batch) }`;
  - `pub const MAX_BATCH_ROWS: i64 = 50_000;`
  - `pub fn plan(conn: &Connection, client: Option<&ClientPos>) -> Result<Plan, CoreError>`: trong **một** giao dịch đọc: không có vị trí / khác `generation` / khác `schema_version` / `last_seq > head` / `head − last_seq > MAX_BATCH_ROWS` → `Snapshot`; bằng → `UpToDate`; còn lại đọc **mọi** dòng `change_log` `(last_seq, head]` (V7: lô luôn tới đầu, nên bản sao luôn ở một trạng thái đã commit), gom `(bảng, id)` không trùng, đọc **trạng thái hiện tại** (`SELECT * … WHERE id IN (…)` theo lô 500), kèm nguyên các dòng `change_log`;
  - `pub fn write_snapshot(conn_path: &Path, dest: &Path) -> Result<SnapshotInfo { seq, generation, schema_version, size, sha256 }, CoreError>` (dùng `db::snapshot_to` qua kết nối chỉ đọc mới; `seq` = `MAX(seq)` **của chính bản chụp**).
- Produces, `replica/apply.rs` (phía máy dự phòng):
  - `pub struct ReplicaDb { conn: Connection }`; `pub struct ReplicaState { pub generation, pub schema_version, pub store_id: Option<String>, pub last_seq: i64, pub applied_at: String, pub source_url: Option<String> }`;
  - `ReplicaDb::install_snapshot(dir: &Path, incoming: &Path, expect_sha256: &str, source_url: &str) -> Result<ReplicaDb, CoreError>`: SHA khớp, `quick_check`, `user_version == supported_schema_version()` (khác → field `schema_version`); **chuẩn bị bản sao (V8)**: bỏ mọi trigger `*_cl_ins` / `*_cl_upd`, lưu rồi bỏ mọi chỉ mục `CREATE UNIQUE INDEX` (không phải PK) vào `replica_state.unique_indexes_json`, ghi `replica_state`; WAL, `synchronous=FULL`; đổi tên thành `dir/pos.db` (bản cũ chỉ bị thay sau khi mọi bước đạt);
  - `ReplicaDb::open(dir) -> Result<Option<ReplicaDb>, CoreError>` (`foreign_keys=OFF`); `state()`;
  - `apply(&mut self, b: &Batch) -> Result<(), CoreError>`: khác `generation` / `schema_version` hoặc `b.from_seq != state.last_seq` → field `seq` "cần chụp lại" (client hiểu là chụp lại); trong một giao dịch: upsert từng dòng `INSERT … ON CONFLICT(id) DO UPDATE SET …` theo cột giao giữa lô và `PRAGMA table_info`, chép `change_log` (giữ `seq`, `INSERT OR IGNORE`), cập nhật `replica_state.last_seq`; idempotent;
  - `missing_images(&self, images_dir, ids) -> Vec<String>`.
- Produces, `replica/promote.rs`:
  - `pub fn verify_owner(conn, username, password) -> Result<String /*user_id*/, CoreError>`: người dùng hoạt động, vai trò có `system.backup`, argon2 (`INVALID_CREDENTIALS` / `PERMISSION_DENIED`);
  - `pub struct PromoteInput<'a> { pub this_device_id: &'a str, pub by_user: &'a str, pub seq_gap: i64 /*100*/ }`;
  - `pub fn promote(replica_db: &Path, input) -> Result<PromoteReport { epoch, generation, revoked_devices: Vec<String>, sequences: Vec<(String,i64,i64)>, integrity: IntegrityReport, repaired: Option<RepairReport> }, CoreError>`: tạo lại chỉ mục UNIQUE đã lưu (lỗi → field `replica` "bản sao không nhất quán"); xoá `replica_state`; `Db::open` (sinh lại trigger, `foreign_keys=ON`); trong một `Db::write` với actor hệ thống của thiết bị này: xoá bảng cục bộ (`sessions`, `pairing_codes`, `login_attempts`, `device_presence`, `doc_code_reservations`, `applied_requests`, `replica_peers`), `devices`: thiết bị này `kind='main'`, các `main` khác → `counter` + `revoked_at`, `main_epoch` +1 (`device_id` = thiết bị này), `settings.standby` xoá mềm, `db_identity.generation` mới, audit `standby.promote`; rồi `rebuild_doc_sequences(gap)` (V11), `rebuild_product_search`, `integrity::check(quick)`; lệch số dư → `integrity::repair` (ghi vào báo cáo).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-core/tests/replica.rs
#[test] fn plan_snapshot_when_no_position_generation_schema_or_backlog() { /* None → Snapshot; generation khác; schema khác; last_seq > head; backlog > MAX (hằng số test nhỏ qua hàm _with_limit) → Snapshot; bằng head → UpToDate */ }
#[test] fn batch_reads_to_head_in_one_snapshot() { /* 2 lần ghi sau vị trí → lô có last_seq = head, dòng hiện tại (giá đã đổi lần 2), change_log nguyên văn, image_ids khi thêm ảnh */ }
#[test] fn replica_matches_main_after_random_ops() { /* main: seeded_db_at + load_sample + demo_sales(3); snapshot → install; rồi: checkout ×20, huỷ 1, trả 1, nhập + hoàn thành, kiểm kho cân bằng, đổi tên user, thêm ảnh, đổi giá, thu nợ; sau mỗi 3 thao tác plan+apply; cuối: table_digest mọi bảng đồng bộ + change_log bằng nhau */ }   // RF2
#[test] fn apply_is_idempotent_and_checks_continuity() { /* apply lô 2 lần → digest không đổi; lô from_seq ≠ last_seq → lỗi field seq */ }   // RF2
#[test] fn unique_swap_applies() { /* main đổi chéo mã vạch hai đơn vị (qua mã tạm) → bản sao áp được, mã vạch đúng */ }   // RF2
#[test] fn replica_has_no_change_log_triggers_and_unique_indexes_saved() { /* sau install: không trigger *_cl_*, không chỉ mục UNIQUE phụ, unique_indexes_json đủ */ }
#[test] fn install_snapshot_rejects_bad_sha_and_keeps_old() { /* sha sai → lỗi, dir/pos.db cũ còn nguyên */ }
#[test] fn promote_rebuilds_everything() { /* chỉ mục UNIQUE + trigger có lại; FTS = số hàng; HD next = max+101; sessions rỗng; thiết bị này main, main cũ revoked; epoch 2; generation mới; audit standby.promote; integrity.ok */ }   // RF5
#[test] fn promote_repairs_balance_mismatch() { /* sửa stock_lots trong bản sao trước khi nâng → repaired Some, integrity sau sửa ok */ }   // RF5
#[test] fn change_log_seq_continues_after_promote() { /* lần ghi đầu sau nâng có seq > mọi seq đã sao */ }   // RF5
#[test] fn verify_owner_cases() { /* sai mật khẩu → INVALID_CREDENTIALS; thu_ngan → PERMISSION_DENIED; chủ bị khoá → INVALID_CREDENTIALS */ }
#[test] #[ignore] fn safety_perf_one_year() { /* perf_xlsx(20.000) + perf_sales(365×500×4) trên DB file: create_backup, write_snapshot, plan 1 phút (~60 dòng), plan 5.000 dòng; in thời gian; mục tiêu ở "Kiểm thử và môi trường dev" */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-core -j 2 --test replica`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.** Tên bảng / cột ghép vào SQL chỉ lấy từ `sqlite_master` / `PRAGMA table_info` của **chính** CSDL nhận (không tin tên trong lô: bảng lạ → lỗi field `table`).
- [ ] **Step 4: Chạy toàn bộ test và đo.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, `cargo test -p pos-core --release -j 2 --test replica -- --ignored safety_perf_one_year --nocapture`, kết quả mong đợi: PASS; chép số đo vào ghi chép.
- [ ] **Step 5: Commit** — `feat(replica): bản sao theo change_log (lô tới đầu, ảnh chụp, áp lô idempotent) và nâng bản sao thành máy chính`

### Task 7: API — luồng bản sao WebSocket, chỉ định máy dự phòng, trạng thái / độ trễ, `Replicator`, `pos-server --pair / --standby-of`

**Files:**

- Create: `crates/pos-api/src/replica/{mod.rs, server.rs, client.rs}`, `crates/pos-api/src/http_lite.rs`, `crates/pos-api/src/routes/replica.rs`, `crates/pos-api/tests/replica_api.rs`
- Modify:
  - `crates/pos-api/Cargo.toml`: feature `replica = ["dep:tokio-tungstenite", "dep:futures-util"]` (mặc định bật, như `discovery`);
  - `crates/pos-api/src/lib.rs`: `AppState.replica: Arc<ReplicaHub>`; route; `serve` truyền ngưỡng từ `SafetyConfig`;
  - `crates/pos-api/src/proof.rs`: dùng `http_lite`;
  - `crates/pos-api/src/{dto.rs (ReplicaStatusDto, DeviceDto.is_standby), routes/devices.rs}`;
  - `crates/pos-api/src/bin/pos-server.rs`: `--pair <url> --pairing-code <mã> [--device-name <tên>]` (ghi `<data-dir>/device.json` cùng định dạng `credentials.rs` của vỏ), `--standby-of <url>` (chạy `Replicator` vào `<data-dir>/standby`, in trạng thái mỗi lần đổi);
  - `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/replica_api.rs`

**Interfaces:**

- Produces, REST (tag `replica`, cần `system.backup`):
  - `PUT /api/v1/replica/standby` `{device_id}`: thiết bị `kind='counter'`, chưa thu hồi → `settings.standby = {device_id, since}` (một máy; đổi máy thì máy cũ bị ngắt); lỗi field `device_id` ("chỉ quầy phụ desktop"). Vì `settings.standby` là cài đặt đồng bộ nên mọi client nhận `settings.changed` với id `standby` (V9);
  - `DELETE /api/v1/replica/standby` → xoá mềm, đóng luồng đang mở;
  - `GET /api/v1/replica/status` → `ReplicaStatusDto { standby: Option<{ device_id, name, connected, state: "streaming"|"snapshotting"|"lagging"|"disconnected"|"never", acked_seq, head_seq, lag_rows, lag_seconds: Option<i64>, last_ack_at, connected_at, disconnected_at, snapshot_at }>, conflict: Option<ConflictDto /*Task 8*/> }`;
  - `pub fn standby_state(now, peer, head_seq, first_unacked_at, thresholds) -> State` (hàm thuần): chậm khi `lag_seconds > 60`; mất kết nối khi ngắt > 10 phút (V10).
- Produces, WS `GET /api/v1/replica/stream?api_version=1` (giao thức JSON + khung nhị phân, V7):
  - client → server: `hello {device_token, app_version, position: Option<ClientPos>}`, `ack {seq}`, `images_req {ids /*≤200*/}`;
  - server → client: `ready {store_id, generation, schema_version, head_seq, main_epoch}`; `snapshot_begin {generation, seq, schema_version, size, sha256}` + khung nhị phân 1 MiB + `snapshot_end`; `batch {Batch}` (gửi lô kế **chỉ sau** `ack` lô trước); `image {id, size: "full"|"thumb", len}` + một khung nhị phân / `image_missing {id}`; `idle {head_seq}` mỗi 10 s; `error {code, message}`;
  - mã đóng: 4400 hello hỏng / quá 5 s, 4403 `NOT_STANDBY` (không phải máy được chỉ định / thu hồi), 4404 token lạ, 4409 `api_version` khác; schema khác **không** đóng: `error SCHEMA_MISMATCH {server, client}` rồi đóng 1000 (vỏ hiện "cập nhật máy chính trước rồi máy dự phòng");
  - phía server đọc lô / ảnh chụp trên **kết nối chỉ đọc riêng** mở cho mỗi phiên luồng (không dùng `reader`), chờ lô mới bằng `hub` (đăng ký broadcast) + nhịp 1 s; ghi `replica_peers` (bảng cục bộ, qua `db.conn()` khi giữ khoá ngắn).
- Produces, `replica/client.rs`:
  - `pub struct ReplicatorConfig { pub server_url, pub device_id, pub device_token, pub dir: PathBuf, pub app_version: String, pub backoff_max: Duration }`;
  - `pub enum ReplicaRunState { Idle, NotStandby, Connecting, Snapshot { received: u64, total: u64 }, Streaming, Paused { code: String } }`;
  - `pub struct ReplicaStatus { pub state, pub last_seq: Option<i64>, pub head_seq: Option<i64>, pub applied_at: Option<String>, pub store_id: Option<String>, pub error: Option<String> }` (serde, để vỏ trả thẳng cho giao diện);
  - `pub fn spawn(cfg) -> ReplicatorHandle { pub status: watch::Receiver<ReplicaStatus>, refresh(), stop().await }`: nối → hello với vị trí của `ReplicaDb` → chụp (ghi `dir/pos.db.incoming`, `install_snapshot`) hoặc áp lô (`apply` → **commit rồi mới** `ack`) → xin ảnh thiếu (ghi nguyên tử vào `dir/images/`); lỗi `seq` khi áp → hello lại không vị trí (chụp lại); `NotStandby` → chờ `refresh()` hoặc 30 phút; lỗi mạng → backoff 1–30 s.
- Produces, `http_lite.rs`: `get_json`, `post_json` (HTTP/1.1, `Content-Length`, `Connection: close`, thời hạn) dùng chung cho `proof::verify_server`, `--pair`, guard (Task 8), kiểm máy chính còn sống khi nâng.

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/replica_api.rs
#[tokio::test] async fn designate_standby_rules() { /* chỉ counter chưa thu hồi; mobile / main → 400 field device_id; thu_ngan → 403; DeviceDto.is_standby; DELETE → false; settings.changed id standby được phát */ }
#[tokio::test] async fn stream_rejects_non_standby_and_unknown() { /* counter chưa chỉ định → 4403 NOT_STANDBY; token lạ → 4404; api_version 2 → 4409; hello quá hạn → 4400 */ }   // RF7
#[tokio::test] async fn replicator_follows_main_end_to_end() { /* serve main tempdir; add_paired_device; PUT standby; Replicator vào tempdir khác; 3 checkout + 1 ảnh → trong 5 s status.last_seq = head; digest bản sao = main; ảnh có trên đĩa; GET /replica/status: connected, lag_rows 0 */ }   // RF2
#[tokio::test] async fn replicator_survives_main_restart() { /* shutdown_and_wait main, serve lại cùng dir → Replicator nối lại, không chụp lại (đếm snapshot_begin), tiếp tục từ last_seq */ }   // RF2
#[tokio::test] async fn replicator_resnapshots_after_restore() { /* restore_in_place trên main → generation khác → Replicator chụp lại, digest bằng */ }   // RF4
#[tokio::test] async fn undesignate_closes_stream() { /* DELETE standby → luồng đóng 4403, status NotStandby */ }
#[tokio::test] async fn checkout_not_blocked_by_snapshot() { /* DB ~5.000 hàng + 2.000 HĐ; trong lúc truyền ảnh chụp → checkout < 200 ms */ }   // RF6
#[test] fn standby_state_thresholds() { /* lag 61 s → lagging; ngắt 11 phút → disconnected; chưa từng nối → never */ }
#[tokio::test] async fn pair_cli_writes_device_json() { /* hàm pair_device(url, code, name, data_dir) của pos-server (tách ra lib) với server thật → device.json đúng định dạng vỏ đọc được */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api -j 2 --test replica_api --test devices_api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực**; `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, `cargo build -p pos-studio -j 2`, `pnpm check:android` (feature `replica` của `pos-api` chỉ được dùng ở desktop; Android không phụ thuộc `pos-api`), kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(api): luồng bản sao WebSocket, chỉ định máy dự phòng, trạng thái độ trễ, Replicator và pos-server --pair / --standby-of`

### Task 8: API — nâng máy dự phòng, kỷ nguyên máy chính, chặn hai máy chính

**Files:**

- Create: `crates/pos-api/src/{guard.rs, promote.rs}`, `crates/pos-api/tests/guard_api.rs`
- Modify:
  - `crates/pos-api/src/lib.rs`: `pub enum GuardMode { Off, Mdns, Peers(Vec<String>) }` trong `SafetyConfig` (vỏ: `Mdns`; `pos-server --mdns`: `Mdns`; `--guard-peer`: `Peers`; test: `Off` / `Peers`); `serve` chạy guard **trước** khi lắng nghe; tác vụ dò định kỳ (`guard_every`, mặc định 60 s); `ServeError` có kiểu (`AnotherMainRunning { url }`, `MainSuperseded { url, epoch }`) để vỏ đọc mã;
  - `crates/pos-api/src/discovery.rs`: TXT `epoch`; `DiscoveredServer.epoch: Option<i64>`;
  - `crates/pos-api/src/routes/health.rs` + `dto.rs`: `HealthResponse.main_epoch: Option<i64>`, `main_device_id: Option<String>`, `status: "ok"|"superseded"`;
  - `crates/pos-api/src/hub.rs`: đóng WS 4410 `MAIN_SUPERSEDED`;
  - `crates/pos-api/src/routes/replica.rs`: `ReplicaStatusDto.conflict`;
  - `crates/pos-api/src/bin/pos-server.rs`: `--promote-standby --owner <u> --password <p>` (nâng `<data-dir>/standby` rồi phục vụ như máy chính ở `--port`), `--guard-peer <url>` (lặp được);
  - `contract/openapi.json`, `src/lib/api/schema.d.ts`.
- Test: `crates/pos-api/tests/guard_api.rs`, `crates/pos-api/tests/discovery.rs` (TXT)

**Interfaces:**

- Produces, `guard.rs` (V12):
  - `pub struct OwnIdentity { pub store_id: String, pub epoch: i64, pub device_id: String, pub port: u16 }`; `pub struct PeerHealth { pub url, pub store_id: Option<String>, pub epoch: i64, pub main_device_id: Option<String>, pub superseded: bool }`;
  - `pub enum GuardOutcome { Clear, Conflict { url: String }, Superseded { url: String, epoch: i64 }, OtherIsStale { url: String } }`;
  - `pub fn decide(own: &OwnIdentity, peers: &[PeerHealth]) -> GuardOutcome` (thuần): bỏ máy chưa thiết lập / khác cửa hàng / chính mình (`main_device_id` = mình) / đã `superseded`; kỷ nguyên cao hơn → `Superseded`; bằng → `Conflict`; thấp hơn → `OtherIsStale` (mình vẫn chạy; cảnh báo);
  - `pub async fn probe(mode: &GuardMode, timeout) -> Vec<PeerHealth>` (mDNS 2 s → URL của máy cùng `store_id` → `GET /health` bằng `http_lite`; `Peers` → hỏi thẳng);
  - **file đánh dấu** `<data_dir>/main-superseded.json` `{epoch, by_device_id, url, at}`: có file → `serve` trả `MainSuperseded` **không cần mạng**;
  - lúc khởi động: `Superseded` → ghi file đánh dấu + lỗi; `Conflict` → lỗi `AnotherMainRunning` (không ghi file); khi đang chạy, dò định kỳ: `Superseded` → ghi file, `gate = Superseded` (mọi route trừ `/health` 503 `MAIN_SUPERSEDED`), `hub` đóng mọi WS 4410; `Conflict` / `OtherIsStale` → `ReplicaHub.conflict` (banner trên máy chính).
- Produces, `promote.rs`:
  - `pub struct PromoteRequest { pub data_dir: PathBuf, pub standby_dir: PathBuf, pub main_url: Option<String>, pub store_id: String, pub device_id: String, pub username: String, pub password: String, pub guard: GuardMode }`;
  - `pub async fn promote_standby(req, stop_replicator: impl Future) -> Result<PromoteReport, PromoteError>`: (1) mở `ReplicaDb` (không có → `NO_REPLICA`); (2) `verify_owner` trên bản sao (argon2 trên luồng chặn); (3) dừng `Replicator`; (4) máy chính cũ còn trả lời `GET /health` (`main_url`, 3 s) **hoặc** `probe` thấy máy cùng cửa hàng → `MAIN_STILL_RUNNING` (V11); (5) sao lưu bản sao (kind `PrePromote`) vào `<data_dir>/backups`; (6) `pos_core::replica::promote`; (7) dời `standby/pos.db` → `data_dir/pos.db` (file cũ nếu có → `pos.db.before-promote-<ts>`), `standby/images/*` → `data_dir/images/` (không ghi đè); trả báo cáo. Vỏ / `pos-server` sau đó chạy `serve` như máy chính (guard vẫn chạy).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/tests/guard_api.rs
#[test] fn decide_guard_cases() { /* bảng: khác cửa hàng, chưa thiết lập, chính mình, cao hơn, bằng, thấp hơn, đã superseded */ }
#[tokio::test] async fn second_main_same_store_refuses_to_start() { /* serve A; chép pos.db của A sang B (cùng epoch, khác máy) → serve B Peers([A]) → AnotherMainRunning; không có file đánh dấu */ }   // RF3
#[tokio::test] async fn old_main_superseded_after_promotion_refuses_and_marks() { /* A + standby S (Replicator); tắt A; promote S → serve P; serve A Peers([P]) → MainSuperseded + file đánh dấu; serve A lần nữa GuardMode::Off → vẫn MainSuperseded */ }   // RF3
#[tokio::test] async fn running_main_demotes_itself_when_higher_epoch_appears() { /* A chạy guard_every 200 ms Peers([url P]); P xuất hiện → A: request 503 MAIN_SUPERSEDED, /health status superseded, WS đóng 4410 */ }   // RF3
#[tokio::test] async fn promote_refuses_while_main_reachable() { /* A còn chạy → MAIN_STILL_RUNNING; bản sao không bị đụng, Replicator khởi động lại được */ }   // RF3
#[tokio::test] async fn promote_rejects_wrong_password_and_cashier() { /* INVALID_CREDENTIALS / PERMISSION_DENIED, không dời file */ }
#[tokio::test] async fn promote_end_to_end_counter_token_still_valid() { /* quầy Q (token) ghép với A; nâng S → P; proof::verify_server(P, Q) = true; Q đăng nhập được bằng token cũ; HĐ kế tiếp = max+101; /health main_epoch 2, main_device_id = S */ }   // RF5
// crates/pos-api/tests/discovery.rs
#[test] fn txt_records_include_epoch() { /* có epoch khi đã thiết lập; parse_resolved đọc lại */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api -j 2 --test guard_api --test discovery`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực**; `pnpm gen:contract`.
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test --workspace -j 2`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, `cargo test -p pos-api -j 2 --test discovery -- --ignored` (mDNS thật trên máy dev, có epoch), kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(api): nâng máy dự phòng, kỷ nguyên máy chính, chặn hai máy chính (mDNS / peer, file đánh dấu, tự lùi khi bị thay)`

### Task 9: Vỏ — máy dự phòng trong ứng dụng, lệnh nâng, màn máy chính bị thay, hộp thoại file

**Files:**

- Create: `src-tauri/src/{standby.rs, files.rs}`
- Modify:
  - `src-tauri/Cargo.toml`: `tauri-plugin-dialog = "2"` (desktop target);
  - `src-tauri/src/lib.rs`: `Shell.standby` (desktop), `.plugin(tauri_plugin_dialog::init())` (desktop), lệnh mới trong `handlers()` desktop;
  - `src-tauri/src/desktop.rs`: `error_code` đọc `ServeError` → `ANOTHER_MAIN_RUNNING` / `MAIN_SUPERSEDED`; `start_server` truyền `SafetyConfig { guard: Mdns, backup_scheduler: true, … }`; đổi chế độ dừng / mở `Replicator`;
  - `src-tauri/gen/schemas/*` (V24).
- Test: unit test trong `standby.rs`, `files.rs`, `desktop.rs`

**Interfaces:**

- Produces, lệnh Tauri (desktop):
  - `standby_status() -> ReplicaStatus` (`Idle` khi không phải quầy phụ / chưa ghép nối);
  - `standby_refresh()` (giao diện gọi khi thấy `settings.changed` id `standby`);
  - `promote_standby(username, password, confirm_store_name) -> ConnectionInfo`: tên cửa hàng phải khớp `store_name` của bản sao (bước 2 của "xác nhận hai bước"); giữ `shell.op`; `pos_api::promote::promote_standby` (dừng `Replicator`, `main_url` = `server_url` hiện tại, `GuardMode::Mdns`) → chế độ `Main` → `reconcile_server` → `refresh_main_credentials` (token của chính quầy này nay là token máy chính, N3 giữ nguyên) → trả thông tin mới; lỗi trả mã (`MAIN_STILL_RUNNING`, `NO_REPLICA`, `INVALID_CREDENTIALS`, `PERMISSION_DENIED`, `CONFIRM_MISMATCH`);
  - `demote_to_counter() -> ConnectionInfo`: chỉ khi `error ∈ {MAIN_SUPERSEDED}`: dừng server, `pos.db` (+wal/shm) → `pos.db.superseded-<ts>`, xoá `device.json`, chế độ `None` (về màn chọn chế độ / ghép nối với máy chính mới);
  - `pick_folder(title) -> Option<String>`, `pick_backup_file() -> Option<String>` (lọc `*.posbak`);
  - `save_file(request: tauri::ipc::Request)`: thân là byte thô, header `x-file-name` (URI-encoded) → hộp thoại lưu (tên gợi ý đã làm sạch) → ghi file; người dùng huỷ → `Ok(None)`; trả đường dẫn đã lưu.
- Produces, `standby.rs`:
  - `pub fn standby_action(mode: Option<DeviceMode>, creds: Option<&Credentials>, running: bool) -> StandbyAction { Start, Stop, Keep }` (thuần): chạy khi chế độ `Counter` + có token (mọi quầy desktop thử một lần lúc mở; `NotStandby` thì nằm chờ, V9);
  - thư mục `<app_data_dir>/standby/`; `pub fn move_replica_into(data_dir, standby_dir, now) -> io::Result<MoveReport>` (dùng lại bởi `pos-server`? Không: `pos_api::promote` làm việc dời; vỏ chỉ dựng đường dẫn).
- Produces, `files.rs`: `pub fn sanitize_file_name(raw: &str) -> String` (bỏ `\ / : * ? " < > |`, ký tự điều khiển, `..`, cắt 120 ký tự, rỗng → `xuat-file`).

- [ ] **Step 1: Viết test thất bại:**

```rust
// src-tauri/src/standby.rs
#[test] fn standby_action_follows_mode() { /* counter + token → Start; đang chạy + đổi sang main / mất token → Stop; mobile / main → Keep(không chạy) */ }
#[test] fn standby_dir_layout() { /* <data>/standby/pos.db, <data>/standby/images */ }
// src-tauri/src/files.rs
#[test] fn save_file_name_sanitized() { /* "..\\..\\x.xlsx" → "x.xlsx"; "báo cáo:1.xlsx" giữ dấu tiếng Việt, bỏ ':'; rỗng → "xuat-file" */ }   // RF7
// src-tauri/src/desktop.rs
#[test] fn error_code_maps_guard_errors() { /* ServeError::MainSuperseded → "MAIN_SUPERSEDED"; AnotherMainRunning → "ANOTHER_MAIN_RUNNING"; AddrInUse → "PORT_IN_USE" */ }
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-studio -j 2`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `cargo test -p pos-studio -j 2`, `cargo build -p pos-studio -j 2` (commit `gen/schemas` đổi do plugin, V24), `pnpm check:android`, `git checkout -- src-tauri/gen/schemas`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(shell): máy dự phòng trong ứng dụng, lệnh nâng cấp, màn máy chính bị thay, hộp thoại chọn thư mục / file và lưu file`

### Task 10: Phát hành — trình cài đặt NSIS, updater cấu hình lúc build, hướng dẫn phát hành

**Files:**

- Create: `src-tauri/windows/hooks.nsh`, `src-tauri/tauri.release.conf.example.json`, `src-tauri/src/{updater.rs, conf_tests.rs}`, `docs/release.md`
- Modify:
  - `src-tauri/tauri.conf.json`:
    - `bundle.targets`: `["nsis", "dmg", "appimage", "deb"]` (bỏ `"all"`: MSI cần WiX tải về; V14);
    - `bundle.createUpdaterArtifacts: false`;
    - `bundle.windows`: `{ "webviewInstallMode": { "type": "embedBootstrapper" }, "nsis": { "installMode": "perMachine", "installerHooks": "windows/hooks.nsh" } }`;
    - `plugins.updater` **chỉ khi** plugin bắt buộc có khối cấu hình (kiểm `config.rs` của `tauri-plugin-updater` trong registry sau khi resolve): `{ "pubkey": "", "endpoints": [] }` và `updater.rs` luôn truyền khoá / địa chỉ qua `updater_builder()`;
  - `src-tauri/Cargo.toml`: `tauri-plugin-updater = { version = "2", default-features = false, features = ["native-tls"] }` (desktop target);
  - `src-tauri/src/lib.rs`: `.plugin(tauri_plugin_updater::Builder::new().build())` (desktop), lệnh `check_update`, `install_update`, `mod conf_tests` (`#[cfg(test)]`);
  - `.gitignore`: `src-tauri/tauri.release.conf.json`, `*.key`, `*.key.pub`.
- Test: `src-tauri/src/{conf_tests.rs, updater.rs}`

**Interfaces:**

- Produces, `updater.rs` (V15):
  - `pub enum UpdaterConfig { Disabled, Enabled { pubkey: String, endpoint: Url } }`;
  - `pub fn resolve(build_pubkey: Option<&str>, build_endpoint: Option<&str>, override_file: Option<UpdateOverride>) -> UpdaterConfig`: khoá **chỉ** từ `option_env!("POS_UPDATER_PUBKEY")`; địa chỉ từ `option_env!("POS_UPDATER_ENDPOINT")`, `<app_config_dir>/update.json` `{endpoint}` thay được địa chỉ (bắt buộc `https://`), không thay được khoá; thiếu khoá hoặc địa chỉ → `Disabled`;
  - lệnh `check_update() -> UpdateInfo { enabled: bool, current_version, available: Option<{version, date, notes}>, error: Option<String> }` (`Disabled` → `enabled: false`, không gọi mạng);
  - lệnh `install_update()`: máy chính → `ServerHandle::backup_now(PreUpdate)` (thêm vào `pos_api::ServerHandle`, gọi `backups.run_now`) → tải (phát sự kiện `update-progress {downloaded, total}`) → `stop_server(EXIT_TIMEOUT)` → cài (Windows: trình cài NSIS chạy chế độ passive và ứng dụng thoát; nền tảng khác `app.restart()`); quầy / thiết bị khác chỉ tải và cài.
- Produces, `windows/hooks.nsh`: `!macro NSIS_HOOK_POSTINSTALL` chạy `nsExec::ExecToLog 'netsh advfirewall firewall add rule name="POS Studio" dir=in action=allow program="$INSTDIR\${MAINBINARYNAME}.exe" enable=yes profile=any'` (luật theo chương trình phủ TCP cổng API và UDP 5353 của mDNS; xoá luật cũ cùng tên trước); `NSIS_HOOK_PREUNINSTALL` xoá luật. Tên biến `MAINBINARYNAME` kiểm trong mẫu `installer.nsi` của Tauri (`node_modules/@tauri-apps/cli` không có mẫu thì xem tài liệu Tauri 2 "NSIS installer hooks" và ghi lại).
- Produces, `tauri.release.conf.example.json`: `{ "bundle": { "createUpdaterArtifacts": true, "windows": { "certificateThumbprint": null, "signCommand": null } }, "plugins": { "updater": { "pubkey": "REPLACE_WITH_PUBLIC_KEY", "endpoints": ["https://REPLACE_WITH_HOST/pos-studio/latest.json"] } } }`.
- Produces, `docs/release.md`: (1) sinh khoá `pnpm tauri signer generate -w "%USERPROFILE%\.tauri\pos-studio.key"`, giữ ngoài repo, sao lưu khoá ở hai nơi; (2) đặt `TAURI_SIGNING_PRIVATE_KEY` / `…_PASSWORD`, `POS_UPDATER_PUBKEY`, `POS_UPDATER_ENDPOINT`; (3) nâng phiên bản ở `Cargo.toml` (workspace), `package.json`, `tauri.conf.json` (test bắt khớp); (4) chép `tauri.release.conf.example.json` → `tauri.release.conf.json`, điền khoá công khai; (5) `pnpm tauri build --config src-tauri/tauri.release.conf.json` (lần đầu tải NSIS); (6) dựng `latest.json` (`version`, `notes`, `pub_date`, `platforms.windows-x86_64 {signature, url}`) và tải lên nơi phát hành; (7) ký số Windows khi có chứng chỉ (`certificateThumbprint` hoặc `signCommand`), không có thì SmartScreen cảnh báo; (8) thứ tự cập nhật ở cửa hàng: máy chính trước, rồi quầy / máy dự phòng (spec 5.4); (9) cài lần đầu: chọn mạng **Private**, luật tường lửa do trình cài thêm, khuyến nghị LAN riêng (V13).

- [ ] **Step 1: Viết test thất bại:**

```rust
// src-tauri/src/conf_tests.rs
#[test] fn conf_versions_match() { /* tauri.conf.json version = CARGO_PKG_VERSION = package.json version */ }
#[test] fn conf_bundle_is_nsis_per_machine_with_hooks() { /* targets có nsis, không msi/"all"; installMode perMachine; installerHooks tồn tại; webviewInstallMode embedBootstrapper */ }
#[test] fn conf_does_not_create_updater_artifacts() { /* bundle.createUpdaterArtifacts false; nếu có plugins.updater thì pubkey rỗng */ }
#[test] fn release_example_parses_and_has_placeholders_only() { /* JSON hợp lệ; pubkey = REPLACE_WITH_PUBLIC_KEY; endpoint https */ }
#[test] fn hooks_add_and_remove_firewall_rule() { /* hooks.nsh có NSIS_HOOK_POSTINSTALL với "advfirewall firewall add rule" và PREUNINSTALL với "delete rule" */ }
#[test] fn no_private_key_in_repo() { /* quét src-tauri/, docs/, scripts/: không có "rsign encrypted secret key", "TAURI_SIGNING_PRIVATE_KEY=" kèm giá trị, file *.key */ }   // RF7
// src-tauri/src/updater.rs
#[test] fn updater_disabled_without_build_env() { /* resolve(None, None, None) → Disabled; chỉ có khoá → Disabled */ }
#[test] fn endpoint_override_cannot_change_key() { /* override {endpoint https} → Enabled với khoá build; override http → bỏ qua (giữ địa chỉ build); override có "pubkey" → bị bỏ */ }   // RF7
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-studio -j 2`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.** **Không** chạy `pnpm tauri build`.
- [ ] **Step 4: Chạy toàn bộ test và thử khởi động một lần.** Lệnh `cargo test -p pos-studio -j 2`, `cargo build -p pos-studio -j 2` (commit `gen/schemas`, V24), `pnpm check:android`, `git checkout -- src-tauri/gen/schemas`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, kết quả mong đợi: PASS. Rồi `pnpm tauri dev` (không bundling): ứng dụng mở được (plugin updater không panic khi thiếu cấu hình), lệnh `check_update` trả `enabled: false`; đóng ứng dụng. Nếu không chạy được GUI trên máy dev thì ghi "chưa thử" vào ghi chép và giữ bước này cho Task 13.
- [ ] **Step 5: Commit** — `feat(release): trình cài đặt NSIS (luật tường lửa), updater cấu hình lúc build (tắt mặc định), hướng dẫn phát hành`

### Task 11: Giao diện — Sao lưu & an toàn, kiểm tra toàn vẹn, cập nhật, banner cảnh báo, lưu file qua hộp thoại

**Files:**

- Create: `src/features/backup/{BackupPage.tsx, BackupSettingsForm.tsx, BackupList.tsx, RestoreDialog.tsx, IntegrityPanel.tsx, UpdateSection.tsx, backupModel.ts}` (+ test), `src/components/SafetyBanner.tsx` (+ test)
- Modify:
  - `src/app/{router.tsx (/backup, quyền system.backup), Layout.tsx (mục "Sao lưu & an toàn" dưới Cài đặt, SafetyBanner)}`;
  - `src/lib/native.ts`: `pickFolder`, `pickBackupFile`, `saveFile(bytes, name)`, `checkUpdate`, `installUpdate`, `onUpdateProgress`; `canPickFiles()` (desktop Tauri);
  - `src/lib/api/client.ts`: `downloadFile` → desktop `native.saveFile`, trình duyệt giữ `<a download>` (V16); 503 `SERVER_MAINTENANCE` coi như mất kết nối tạm (khoá ghi, banner "Máy chính đang khôi phục dữ liệu");
  - `src/lib/api/events.ts`: đóng 1012 (`server.restarted`) → nối lại ngay (không chờ backoff), `resync`;
  - `src/features/connect/{IncompatiblePage.tsx (nút "Kiểm tra cập nhật" trên desktop), StatusScreens.tsx}`;
  - `src/features/setup/SetupPage.tsx`: "Khôi phục từ bản sao lưu" (máy chính, desktop: chọn file; trình duyệt dev: gõ đường dẫn) → `POST /setup/restore`;
  - `src/locales/vi.ts`.
- Test: các file `*.test.ts(x)` tương ứng, `src/lib/api/client.test.ts`, `src/lib/native.test.ts`

**Interfaces:**

- Produces, trang `/backup` (`system.backup`), bốn phần:
  1. **Sao lưu:** trạng thái (bản gần nhất, lỗi gần nhất, giờ chạy kế tiếp, cảnh báo thư mục cùng ổ / không dùng được), "Sao lưu ngay" (tuỳ chọn "Kèm ảnh — mang sang máy khác được"), danh sách (ngày giờ, loại, cỡ, có ảnh, lỗi);
  2. **Cài đặt sao lưu:** bật / tắt, thư mục ("Chọn thư mục…" qua `pickFolder`, chỉ trên máy chính; nơi khác hiện đường dẫn chỉ đọc), giữ N bản, giờ hằng ngày, sao lưu khi chốt ca;
  3. **Khôi phục** (`RestoreDialog`, chỉ trên máy chính): chọn từ danh sách hoặc "Chọn file…" → bước 1 hiện manifest (cửa hàng, ngày, phiên bản, kèm ảnh) và cảnh báo "mọi thiết bị bị ngắt, dữ liệu sau thời điểm này mất; bản hiện tại được sao lưu trước" → bước 2 gõ `KHÔI PHỤC` → `POST /backups/restore` → màn chờ → về đăng nhập;
  4. **Kiểm tra toàn vẹn** (`IntegrityPanel`): "Kiểm tra nhanh" / "Kiểm tra đầy đủ", từng mục ✓ / ✗ (CSDL, khoá ngoại, tồn kho theo hàng / lô với tên hàng, công nợ khách, công nợ NCC, chỉ mục tìm, số chứng từ); có lệch → "Dựng lại số dư từ sổ" (xác nhận) → `POST /integrity/repair` → kiểm lại;
  5. **Cập nhật** (`UpdateSection`, desktop): phiên bản hiện tại, "Kiểm tra cập nhật", có bản mới → ghi chú + "Cập nhật ngay" (máy chính: "sẽ sao lưu, tắt máy chính, các quầy mất kết nối ít phút") + thanh tiến độ; `enabled: false` → "Bản này chưa cấu hình tự cập nhật, cài bản mới bằng tay".
- Produces, `backupModel.ts`: `validateDailyAt`, `formatBytes`, `backupKindLabel`, `nextDailyRun(now, dailyAt, lastDaily)`, `backupWarnings(status, now) -> Warning[]` (không có bản tự động thành công > 36 giờ; có lỗi gần nhất; thư mục cùng ổ / không dùng được).
- Produces, `SafetyBanner` (chỉ người có `system.backup`, hỏi `GET /backups` và `GET /replica/status` mỗi 60 s, ẩn khi không có cảnh báo): cảnh báo sao lưu, máy dự phòng chậm / mất kết nối (Task 12 thêm phần này), máy chính khác cùng cửa hàng (`conflict`).

- [ ] **Step 1: Viết test thất bại:**

```ts
// src/features/backup/backupModel.test.ts
it('validateDailyAt nhận 00:00–23:59, từ chối 24:00 / 7:5');
it('backupWarnings: không có bản tự động 37 giờ → cảnh báo; thư mục cùng ổ → cảnh báo');
// src/features/backup/BackupPage.test.tsx
it('liệt kê bản sao lưu; Sao lưu ngay có tuỳ chọn kèm ảnh gửi include_images');
it('Lưu cài đặt gửi keep / daily_at; lỗi field dir hiện nguyên văn reason');
it('ở quầy phụ: không có Chọn thư mục và không có Khôi phục');
// src/features/backup/RestoreDialog.test.tsx
it('hai bước: xem manifest → gõ KHÔI PHỤC mới bật nút → POST /backups/restore với file_name');
it('Chọn file… dùng pickBackupFile và gửi path');
// src/features/backup/IntegrityPanel.test.tsx
it('hiện dòng lệch tồn kho kèm tên hàng; Dựng lại số dư hỏi xác nhận, gọi repair rồi kiểm lại');
// src/features/backup/UpdateSection.test.tsx
it('enabled false → thông báo cài tay; có bản mới → Cập nhật ngay gọi installUpdate, hiện tiến độ');
// src/lib/api/client.test.ts
it('downloadFile trên desktop gọi saveFile với byte và tên file; trình duyệt dùng <a download>');
it('503 SERVER_MAINTENANCE: khoá ghi như mất kết nối');
// src/components/SafetyBanner.test.tsx
it('chỉ hiện cho system.backup; hiện cảnh báo sao lưu quá hạn');
// src/features/setup/SetupPage.test.tsx
it('Khôi phục từ bản sao lưu: gửi POST /setup/restore với path rồi tải lại kết nối');
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `pnpm vitest run --maxWorkers=3 src/features/backup src/components/SafetyBanner.test.tsx src/lib src/features/setup`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test và xem trên trình duyệt** (M: tạo bản sao lưu, đổi cài đặt, chạy kiểm tra toàn vẹn — không bấm Khôi phục ở bước này). Lệnh `pnpm vitest run --maxWorkers=3`, `pnpm typecheck`, `pnpm lint`, `pnpm exec prettier --check --end-of-line auto .`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(ui): trang Sao lưu & an toàn — sao lưu, khôi phục, kiểm tra toàn vẹn, cập nhật, banner cảnh báo; lưu file qua hộp thoại trên desktop`

### Task 12: Giao diện — máy dự phòng, nâng làm máy chính, màn bị thay, rào kỷ nguyên, đổi địa chỉ giữ ghép nối

**Files:**

- Create: `src/features/standby/{StandbySection.tsx, StandbyStatusCard.tsx, PromoteWizard.tsx, SupersededScreen.tsx, standbyModel.ts}` (+ test), `src/features/connect/{verifyServer.ts, ChangeAddressDialog.tsx, epochFence.ts}` (+ test), `crates/pos-api/tests/fixtures/device_proof.json`
- Modify:
  - `src/features/settings/ThisDeviceSection.tsx` (quầy phụ desktop: `StandbySection`);
  - `src/features/devices/DevicesPage.tsx` (nhãn "Máy dự phòng", "Đặt làm máy dự phòng" / "Bỏ vai trò dự phòng" cho quầy desktop, `StandbyStatusCard`);
  - `src/features/backup/BackupPage.tsx` (`StandbyStatusCard`), `src/components/SafetyBanner.tsx` (máy dự phòng chậm / mất kết nối, `conflict`);
  - `src/lib/api/EventsBridge.tsx`: `settings.changed` có id `standby` trên quầy desktop → `native.standbyRefresh()`; đóng 4410 → coi như mất máy chính, gọi `rediscoverServer`;
  - `src/features/connect/{checkServer.ts (kind 'stale' khi main_epoch < đã biết), StatusScreens.tsx (ANOTHER_MAIN_RUNNING, MAIN_SUPERSEDED)}`, `src/app/Gate.tsx` (hoặc nơi đọc `ConnectionInfo.error`);
  - màn đăng nhập quầy phụ (`N16`, "Đổi máy chính / ghép nối lại") thêm "Đổi địa chỉ máy chính (giữ ghép nối)"; `src/features/mobile/MorePage.tsx` thêm cùng mục (A8, V20);
  - `src/stores/session.ts`: `knownEpoch: Record<store_id, number>` (lưu cùng `pos.session`);
  - `src/lib/native.ts`: `standbyStatus`, `standbyRefresh`, `promoteStandby`, `demoteToCounter`;
  - `crates/pos-api/src/proof.rs` test đọc `fixtures/device_proof.json`; `src/locales/vi.ts`.
- Test: các file `*.test.ts(x)` tương ứng, `src/lib/api/EventsBridge.test.tsx`, `src/app/Gate.test.tsx`

**Interfaces:**

- Produces, `standbyModel.ts`: `standbyStateLabel`, `formatLag(rows, seconds)`, `promoteBlockers(status)` (chưa có bản sao → không nâng; bản sao chưa nối lần nào trong 24 giờ → cảnh báo đỏ).
- Produces, `StandbySection` (trên quầy phụ desktop, người có `system.backup`): "Dùng máy này làm máy dự phòng" → `PUT /replica/standby {device_id: self}` → `standbyRefresh`; trạng thái `standbyStatus()` mỗi 3 s (đang chụp x / y MB, đang sao chép, dữ liệu tới HH:MM:SS, lỗi `SCHEMA_MISMATCH` → "cập nhật máy chính trước rồi máy này"); nút **"Nâng làm máy chính"** luôn hiện khi máy có bản sao (kể cả khi không đăng nhập được vì máy chính đã chết: cũng có ở màn "không kết nối được" của quầy dự phòng).
- Produces, `PromoteWizard` (V11, hai bước): bước 1 — thời điểm dữ liệu cuối cùng của bản sao, cảnh báo "chỉ nâng khi máy chính đã hỏng hoặc đã tắt; dữ liệu ghi trên máy chính sau HH:MM:SS sẽ mất; máy chính cũ phải cài lại làm quầy phụ"; bước 2 — gõ đúng tên cửa hàng + tên đăng nhập + mật khẩu chủ → `promoteStandby` → `MAIN_STILL_RUNNING` hiện lời giải thích; thành công → tải lại kết nối (nay là máy chính) → màn đăng nhập.
- Produces, `SupersededScreen`: `MAIN_SUPERSEDED` — "Máy này không còn là máy chính (đã có máy chính mới). Chuyển máy này thành quầy phụ?" → `demoteToCounter` (xác nhận); `ANOTHER_MAIN_RUNNING` — "Một máy chính khác của cửa hàng đang chạy ở <url>. Tắt máy đó hoặc chuyển máy này thành quầy phụ" + "Thử lại".
- Produces, `verifyServer.ts` (V20): `async function verifyServer(url, deviceId, deviceToken): Promise<boolean>`: nonce ngẫu nhiên 32 byte hex → `POST /api/v1/devices/prove` → so `proof` với `HMAC-SHA256(key = sha256hex(token), "pos-studio/device-proof/v1\n{device_id}\n{nonce}\n{Host}")` (WebCrypto, so sánh thời gian hằng) — cùng công thức P2; `Host` = `host:port` của `url`.
- Produces, `ChangeAddressDialog`: nhập IP:cổng (điện thoại: cả quét QR ghép nối của máy chính mới, lấy `addresses`) → `checkServer` (cùng `store_id`, kỷ nguyên ≥ đã biết) → `verifyServer` → `setMode(mode, url)` (vỏ giữ `device.json`) → nối lại; sai → lời giải thích ("không phải máy chính của cửa hàng này" / "máy này không xác nhận được thiết bị — có thể là máy giả mạo").
- Produces, `epochFence.ts`: `noteEpoch(storeId, epoch)`, `isStale(storeId, epoch)`; `checkServer` trả `{kind:'stale'}` khi máy trả lời có kỷ nguyên thấp hơn → màn "Đây là máy chính cũ" + tự gọi `rediscoverServer` (desktop).

- [ ] **Step 1: Viết test thất bại:**

```rust
// crates/pos-api/src/proof.rs (tests)
#[test] fn device_proof_matches_shared_fixture() { /* đọc tests/fixtures/device_proof.json: {token, device_id, nonce, host, proof} */ }
```

```ts
// src/features/connect/verifyServer.test.ts
it('tính đúng proof theo fixture chung với Rust; proof sai / Host khác → false');
// src/features/connect/ChangeAddressDialog.test.tsx
it(
  'máy cùng cửa hàng, chứng minh được → setMode giữ token và nối lại; khác store_id → lỗi; proof sai → lỗi giả mạo',
);
// src/features/connect/epochFence.test.ts
it('đã thấy kỷ nguyên 2 → máy kỷ nguyên 1 là stale; kỷ nguyên mới cao hơn được ghi nhớ');
// src/features/standby/standbyModel.test.ts
it('formatLag và nhãn trạng thái; promoteBlockers khi chưa có bản sao');
// src/features/standby/StandbySection.test.tsx
it(
  'Dùng máy này làm máy dự phòng: PUT /replica/standby với device_id của máy này rồi gọi standbyRefresh',
);
// src/features/standby/PromoteWizard.test.tsx
it(
  'bước 2 chỉ bật khi tên cửa hàng khớp; MAIN_STILL_RUNNING hiện giải thích; thành công tải lại kết nối',
);
// src/features/devices/DevicesPage.test.tsx
it('Đặt làm máy dự phòng chỉ cho quầy phụ desktop; nhãn Máy dự phòng; thẻ trạng thái hiện độ trễ');
// src/app/Gate.test.tsx
it(
  'ConnectionInfo.error MAIN_SUPERSEDED → SupersededScreen; Chuyển thành quầy phụ gọi demoteToCounter',
);
// src/lib/api/EventsBridge.test.tsx
it(
  'settings.changed id standby trên quầy desktop gọi standbyRefresh; máy chính / điện thoại thì không; đóng 4410 gọi rediscoverServer',
);
```

- [ ] **Step 2: Chạy test, xác nhận thất bại.** Lệnh `cargo test -p pos-api -j 2 --lib proof`, `pnpm vitest run --maxWorkers=3 src/features/standby src/features/connect src/features/devices src/app src/lib/api`, kết quả mong đợi: FAIL.
- [ ] **Step 3: Hiện thực.**
- [ ] **Step 4: Chạy toàn bộ test.** Lệnh `pnpm vitest run --maxWorkers=3`, `pnpm typecheck`, `pnpm lint`, `pnpm exec prettier --check --end-of-line auto .`, `cargo test -p pos-api -j 2`, kết quả mong đợi: PASS.
- [ ] **Step 5: Commit** — `feat(ui): máy dự phòng — chỉ định, trạng thái, nâng làm máy chính, màn bị thay, rào kỷ nguyên, đổi địa chỉ giữ ghép nối`

### Task 13: Kiểm tra tổng, e2e trên trình duyệt, ghi chép M7

**Files:**

- Create: `docs/superpowers/plans/2026-12-02-m7-followups.md` (theo mẫu `2026-11-30-m6-followups.md`): kiểm tra cuối, số đo (`safety_perf_one_year`), quyết định V làm rõ / thay đổi, quyết định mới (**W**), việc cần người dùng trước khi phát hành, danh sách tay (Tauri, hai máy, phần cứng in), việc nhỏ để sau
- Modify: chỉ sửa lỗi phát hiện khi e2e (mỗi lỗi một commit `fix(...)`).

- [ ] **Step 1: Kiểm tra tĩnh và test.** Với `CARGO_TARGET_DIR` như Global Constraints:
  - `pnpm lint`, `pnpm typecheck`, `pnpm vitest run --maxWorkers=3`;
  - `pnpm exec prettier --check --end-of-line auto .`, `cargo fmt --all --check`;
  - `cargo clippy --workspace --all-targets -j 2 -- -D warnings`, `cargo test --workspace -j 2`;
  - `cargo test -p pos-core --release -j 2 --test sales -- --ignored lookup_under_50ms`;
  - `cargo test -p pos-core --release -j 2 --test replica -- --ignored safety_perf_one_year --nocapture` (chép số đo);
  - `cargo test -p pos-api -j 2 --test discovery -- --ignored`;
  - `pnpm check:android`; `pnpm build`, `cargo build -p pos-studio -j 2`; `pnpm gen:contract` không tạo diff; `git checkout -- src-tauri/gen/schemas`.

  Kết quả mong đợi: tất cả PASS.

- [ ] **Step 2: Chuẩn bị e2e** (xem "Dev một máy, hai máy"): `pnpm seed` (thêm `--demo-sales 30`); M `pos-server --data-dir ./.devdata --guard-peer http://127.0.0.1:47616 --print-pairing-code`; `pnpm dev --host 127.0.0.1`. **M** = `http://localhost:1420`, **Q** = `http://127.0.0.1:1420/?mode=counter` (ghép nối như M4).
- [ ] **Step 3: Sao lưu và toàn vẹn.**
  1. M (`chu`) → Sao lưu & an toàn: đặt thư mục `D:\…\.devdata-backups` (gõ đường dẫn trên trình duyệt), giữ 5; "Sao lưu ngay" (có / không kèm ảnh) → 2 gói trong danh sách và trên đĩa.
  2. Q chốt một ca → trong ≤ 1 phút có thêm gói `shift_close`.
  3. Kiểm tra đầy đủ → mọi mục ✓; "Dựng lại số dư" → vẫn ✓, có dòng audit.
  4. `thu_ngan` không thấy mục; gọi tay `GET /api/v1/backups` → 403.
- [ ] **Step 4: Khôi phục.** Ghi số hoá đơn hiện tại; Q bán HĐ X; M khôi phục gói ở bước 3 (hai bước) → M và Q về màn đăng nhập; đăng nhập lại: HĐ X không còn; trang Báo cáo hôm nay không tính HĐ X (kết nối đọc đã mở lại); danh sách có gói `pre_restore`; khôi phục gói `pre_restore` → HĐ X có lại.
- [ ] **Step 5: Máy dự phòng.**
  1. M "Thêm thiết bị" lấy mã; `pos-server --data-dir ./.devdata-standby --pair http://127.0.0.1:47615 --pairing-code <mã> --device-name "Quầy dự phòng"`; M → Thiết bị → "Đặt làm máy dự phòng" cho "Quầy dự phòng".
  2. `pos-server --data-dir ./.devdata-standby --standby-of http://127.0.0.1:47615` → in "đang chụp" rồi "đang sao chép"; M: thẻ trạng thái "Đang kết nối", độ trễ 0.
  3. Q bán 3 hoá đơn, M đổi giá một hàng, thêm ảnh → độ trễ về 0 trong ≤ 5 s; `.devdata-standby/standby/images` có ảnh mới.
  4. Tắt tiến trình dự phòng 11 phút (hoặc ngưỡng dev rút ngắn) → banner "Máy dự phòng mất kết nối"; bật lại → nối tiếp, không chụp lại.
- [ ] **Step 6: Nâng và chặn hai máy chính.**
  1. `pos-server … --promote-standby --owner chu --password sai` → `INVALID_CREDENTIALS`; khi M còn chạy, mật khẩu đúng → `MAIN_STILL_RUNNING`.
  2. Tắt M (Ctrl+C). Nâng: `--promote-standby --owner chu --password matkhau123 --port 47616 --guard-peer http://127.0.0.1:47615` → phục vụ ở 47616, in báo cáo (epoch 2, số chứng từ nhảy, toàn vẹn ok).
  3. Q: mất kết nối → màn đăng nhập → "Đổi địa chỉ máy chính (giữ ghép nối)" → `http://127.0.0.1:47616` → nối được **không ghép lại**; đăng nhập `thu_ngan`; hoá đơn cuối cùng trước khi tắt M có mặt; bán HĐ mới → mã = mã lớn nhất + 101.
  4. Bật lại M (`--guard-peer http://127.0.0.1:47616`) → từ chối `MAIN_SUPERSEDED`, có `.devdata/main-superseded.json`; bật lại M không `--guard-peer` → vẫn từ chối.
  5. Rào kỷ nguyên: Q đổi địa chỉ về `http://127.0.0.1:47615` (khi chạy một bản sao M giả không có file đánh dấu, hoặc bỏ qua nếu không dựng được) → "Đây là máy chính cũ".
- [ ] **Step 7: Danh sách tay ngoài Browser pane** (ghi "đã chạy" / "chưa chạy" vào ghi chép):
  - `pnpm tauri dev` trên máy dev: Cài đặt → Cập nhật báo "chưa cấu hình"; "Chọn thư mục…" và "Chọn file…" mở hộp thoại; xuất Excel ở Báo cáo mở hộp thoại lưu và file mở được (đóng việc chặn M2 / T11); quầy phụ trong Tauri: "Dùng máy này làm máy dự phòng" → thư mục `standby` xuất hiện; nâng từ giao diện;
  - **cần người dùng:** `pnpm tauri build` thật (tải NSIS), cài trên Windows sạch: luật tường lửa có, quầy khác trong LAN nối được, gỡ cài đặt xoá luật, dữ liệu còn; cập nhật thật với khoá và nơi phát hành của người dùng; ký số;
  - **cần hai máy thật** (việc M4 bước 6): mDNS giữa hai máy, DHCP đổi IP, tắt nguồn máy chính rồi nâng máy dự phòng, quầy tự tìm lại qua mDNS, router chặn multicast;
  - **cần phần cứng in** (danh sách cuối ghi chép M6): giữ nguyên, chép sang ghi chép M7 với trạng thái mới.
- [ ] **Step 8: Viết ghi chép** `2026-12-02-m7-followups.md`.
- [ ] **Step 9: Commit** — `docs: ghi chép M7 — quyết định, số đo, việc cần người dùng trước khi phát hành`

---

## Quyết định mở / giả định

Mỗi dòng ghi kèm hậu quả nếu quyết định sai.

1. **V1 — Định dạng `.posbak`** = zip (`pos.db` nén deflate, `manifest.json`, `images/` khi chọn "kèm ảnh"). Bản tự động đưa ảnh vào **kho ảnh chung** `<thư mục sao lưu>/images/` (chỉ thêm, dọn khi không gói nào nhắc tới), vì 30 bản × toàn bộ ảnh (tới vài GB với 20.000 hàng có ảnh) là quá nặng. _Nếu sai_ (chủ chép riêng một gói tự động sang USB rồi mất ổ gốc): ảnh không đi theo — CSDL vẫn đủ, hàng chỉ mất ảnh; giao diện ghi rõ "chọn Kèm ảnh khi mang đi".
2. **V2 — Chụp bằng online backup API** (rusqlite `backup`, một bước `step(-1)` trên kết nối chỉ đọc mở riêng): nhất quán, không chặn ghi trong WAL, đúng chữ spec 11.1; kiểm `quick_check` + SHA-256 trước khi đổi tên. Không dùng `VACUUM INTO` (dựng lại chỉ mục, chậm hơn với CSDL lớn). _Nếu sai_ (WAL phình trong lúc sao lưu lâu): checkpoint chạy lại sau khi xong; nếu vẫn lớn thì chụp theo bước nhỏ trên kết nối nguồn chính.
3. **V3 — Lịch và giữ bản:** hằng ngày lúc `daily_at` (mặc định 22:00 giờ máy) + **chạy bù** khi máy bật lại; khi chốt ca (gộp: bỏ nếu bản tự động gần nhất < 15 phút — nhiều quầy chốt cùng lúc chỉ ra một bản); giữ N = 30 bản tự động (1–365) + 10 bản đặc biệt (tay, trước khôi phục / migration / cập nhật / nâng). Thư mục mặc định `<data_dir>/backups` kèm cảnh báo "cùng ổ với dữ liệu". Cài đặt nằm trong `settings` (đồng bộ, đi theo bản sao); thư mục không dùng được trên máy hiện tại (sau khi nâng) → về mặc định + cảnh báo. _Nếu sai:_ hằng số / cài đặt.
4. **V4 — Quyền và nơi gọi:** `system.backup` cho mọi việc của M7. Khôi phục, đổi thư mục và mọi tham số là **đường dẫn** chỉ nhận từ thiết bị máy chính (`MAIN_DEVICE_REQUIRED`), vì đường dẫn là của máy chính và không được để quầy LAN bắt máy chính đọc file tuỳ ý. Khôi phục khi chưa thiết lập chỉ từ loopback. Không có tải gói lên qua HTTP (gói nhiều trăm MB). _Nếu sai_ (chủ muốn khôi phục từ quầy): thêm upload theo luồng ở mốc sau.
5. **V5 — Khôi phục tại chỗ** (không khởi động lại tiến trình): bảo trì 503 → sao lưu `pre_restore` → đóng WS (1012) → đóng / thay / mở lại `Db` và `ReadDb` (đóng việc chặn T10) → xoá mọi phiên (mọi người đăng nhập lại, kể cả phiên cũ trong bản sao lưu) → thế hệ CSDL mới (máy dự phòng tự chụp lại) → kỷ nguyên = max(hiện tại, của bản), khôi phục lúc chưa thiết lập thì +1 (máy mới thay máy cũ). Thiết bị máy chính đang chạy giữ vai trò máy chính trong CSDL đã khôi phục. Bản của cửa hàng khác bị từ chối khi đã thiết lập. Thiết bị ghép nối sau thời điểm sao lưu phải ghép lại (`DEVICE_UNKNOWN`, P1). _Nếu sai_ (chủ muốn giữ phiên): bỏ bước xoá `sessions` — không khuyến nghị.
6. **V6 — Kiểm tra toàn vẹn** chạy trên kết nối đọc (đầy đủ có thể mất vài chục giây với CSDL nhiều năm, không chặn quầy); "Dựng lại số dư" chỉ sửa **số dư cache** theo **sổ** (sổ là nguồn sự thật, spec 6.2) qua `Db::write` (có `change_log`, audit, bản sao nhận); số chứng từ chỉ tăng. Không tự sửa lỗi `integrity_check` / khoá ngoại (cần khôi phục bản sao lưu). _Nếu sai:_ thêm sửa tay từng mục ở mốc sau.
7. **V7 — Giao thức bản sao:** kéo theo `seq` qua WS có xác nhận (dừng-chờ); **mỗi lô luôn tới đầu** `change_log` và đọc trạng thái hiện tại trong **một** giao dịch đọc, nên bản sao luôn bằng đúng một trạng thái đã commit của máy chính (không có lô "nửa giao dịch"). Tồn > 50.000 dòng, khác thế hệ, khác schema → chụp lại toàn bộ (vài chục giây trong LAN). Ảnh xin theo id sau mỗi lô. Bán hàng không chờ máy dự phòng (spec 11.2). _Nếu sai_ (lô tới đầu quá lớn khi bán dồn dập): giảm `MAX_BATCH_ROWS`; nếu cần chia lô thì phải thêm id giao dịch vào `change_log` (migration) — để Phase 2.
8. **V8 — Bản sao không ghi trực tiếp:** bỏ trigger `change_log` và chỉ mục UNIQUE phụ (lưu định nghĩa), `foreign_keys=OFF`, chép nguyên `change_log` (cùng `seq`, để sau khi nâng `seq` tiếp tục và client không lẫn sự kiện). Lý do bỏ UNIQUE: áp trạng thái hiện tại theo từng dòng có thể tạm trùng (đổi chéo mã vạch). Nâng thì dựng lại tất cả. _Nếu sai_ (chỉ mục không tạo lại được khi nâng): nâng dừng với lỗi rõ ràng, chủ dùng bản sao lưu gần nhất.
9. **V9 — Chỉ định ở máy chủ** (`settings.standby`, đúng một quầy phụ **desktop**), làm từ quầy đó ("Dùng máy này làm máy dự phòng") hoặc từ trang Thiết bị của máy chính. Quầy biết qua sự kiện `settings.changed` id `standby` (không thêm `EventKind`); vỏ mọi quầy desktop thử nối một lần lúc mở, `NOT_STANDBY` thì nằm chờ. Luồng xác thực bằng **token thiết bị**, không cần phiên (máy dự phòng sao chép cả khi không ai đăng nhập). _Nếu sai_ (cần nhiều máy dự phòng): `settings.standby` thành danh sách; giao thức không đổi.
10. **V10 — Trạng thái trên máy chính:** độ trễ theo dòng và giây (thời điểm dòng chưa xác nhận đầu tiên); chậm khi > 60 s, mất kết nối khi > 10 phút; hỏi định kỳ (`GET /replica/status`, 60 s ở banner), không thêm sự kiện. _Nếu sai:_ hằng số.
11. **V11 — Nâng:** chỉ trên máy dự phòng; xác thực chủ bằng **chính bản sao** (máy chính đã chết nên không hỏi được); hai bước (gõ tên cửa hàng + mật khẩu); từ chối khi máy chính cũ còn trả lời `/health` hoặc mDNS còn thấy cùng cửa hàng; sao lưu bản sao trước; kỷ nguyên +1, thế hệ mới, máy chính cũ bị thu hồi, máy này thành `main`, xoá bảng cục bộ, **số chứng từ nhảy +100** (mã đã in trên giấy ở máy chính nhưng chưa kịp sao không bị cấp lại), dựng FTS, kiểm toàn vẹn và dựng lại số dư nếu lệch. _Nếu sai_ (mạng bị chia cắt chứ máy chính chưa chết): V12 phát hiện khi mạng nối lại; dữ liệu máy cũ ghi trong lúc chia cắt không tự gộp (ghi chép).
12. **V12 — Chặn hai máy chính** bằng **kỷ nguyên** (`settings.main_epoch`) ngoài mDNS (spec 11.2), vì mDNS có thể bị chặn (spec 13): kỷ nguyên trong `/health` và TXT mDNS; khởi động dò mDNS 2 s (hoặc `--guard-peer`): cùng cửa hàng kỷ nguyên cao hơn → `MAIN_SUPERSEDED` + file đánh dấu (lần sau từ chối **không cần mạng**), bằng → `ANOTHER_MAIN_RUNNING`; đang chạy dò mỗi 60 s, thấy kỷ nguyên cao hơn → tự chuyển "bị thay" (503, đóng WS 4410); client nhớ kỷ nguyên cao nhất đã thấy và không nối máy thấp hơn. _Nếu sai_ (quầy chưa từng nối máy mới, mDNS bị chặn, máy cũ sống lại): quầy đó vẫn có thể ghi vào máy cũ cho tới khi máy cũ tự dò thấy máy mới — rủi ro còn lại ghi trong ghi chép.
13. **V13 — Giữ HTTP trong LAN ở Phase 1** (spec 5.3, 13; quyết định chặn M7 của M4 / M5): chứng chỉ tự ký không dùng được trong WebView, ghim chứng chỉ qua Rust làm phức tạp mọi request, và M7 không có thời gian kiểm trên Android (không JDK). Giảm thiểu: token thiết bị + phiên, `devices/prove`, hướng dẫn dùng LAN riêng (không chung Wi-Fi khách). Cleartext Android (A16) giữ nguyên. _Nếu sai:_ HTTPS + ghim lúc ghép nối ở Phase 2.
14. **V14 — Trình cài đặt:** chỉ NSIS trên Windows (MSI cần WiX tải lúc build và updater của Tauri chạy được với NSIS); `perMachine` (cần quyền quản trị để thêm luật tường lửa; cập nhật sẽ hỏi UAC); luật theo **chương trình**, mọi profile (máy cửa hàng hay nhận mạng "Public"); WebView2 `embedBootstrapper` (Windows 10/11 đa số có sẵn WebView2); giao diện trình cài tiếng Anh (chưa kiểm được tên ngôn ngữ "Vietnamese" của NSIS trong Tauri CLI); không ký số. macOS / Linux chỉ khai báo target, không kiểm ở M7. _Nếu sai_ (luật mọi profile quá rộng với máy xách tay): đổi `profile=private,domain` và hướng dẫn đặt mạng Private.
15. **V15 — Updater:** `tauri-plugin-updater` gọi từ lệnh Rust; khoá công khai **cố định lúc build** (`POS_UPDATER_PUBKEY`), địa chỉ lúc build (`POS_UPDATER_ENDPOINT`), đổi được lúc chạy qua `update.json` (chỉ `https`), thiếu → tắt và giao diện báo cài tay (đúng spec 5.4 "không có Internet thì cài bằng tay"). `createUpdaterArtifacts` chỉ bật trong `tauri.release.conf.json` (người dùng tạo từ file mẫu). Người dùng bấm mới cập nhật; tự kiểm 1 lần / ngày khi bật. Máy chính sao lưu `pre_update` và tắt server trước khi cài. _Nếu sai_ (plugin bắt buộc khối cấu hình): khối có `pubkey` rỗng, mọi lần kiểm vẫn truyền khoá qua `updater_builder()`.
16. **V16 — Lưu file trên desktop qua hộp thoại** (`tauri-plugin-dialog` + lệnh `save_file` nhận byte thô), trình duyệt giữ `<a download>`. Đóng việc chặn M2 / T11 mà không phụ thuộc hành vi tải về của WebView2 (chưa kiểm được). _Nếu sai:_ chỉ thêm một lần bấm chọn chỗ lưu.
17. **V17 — Trả nợ NCC idempotent theo `id`** như thu nợ khách (M3): gửi lại → 200 `replayed`. _Nếu sai:_ không có.
18. **V18 — Chặn theo loại thiết bị (A4)** ở `authenticate`: actor của thiết bị `mobile` mất `sale.*`, `cash.*`, `report.*`, `system.*`, `partner.debt`; `/auth/me` khớp nên giao diện không cần sửa. _Nếu sai_ (chủ muốn xem báo cáo trên điện thoại, T14): bỏ `report.` khỏi danh sách.
19. **V19 — Phản hồi lỗi chung trong OpenAPI** thêm tự động bằng `Modify` (401 / 409 / 503 / 429 đăng nhập) thay vì sửa tay hơn 100 route; test hợp đồng giữ cho route mới. _Nếu sai_ (server Go cần mô tả lỗi chi tiết theo route): bổ sung `details` từng route ở Phase 2.
20. **V20 — Đổi địa chỉ máy chính giữ ghép nối** (quầy và điện thoại, đóng một phần A8): kiểm `/health` (cùng `store_id`, kỷ nguyên ≥) + `devices/prove` bằng WebCrypto HMAC (công thức P2, fixture chung với Rust). Điện thoại vẫn không tự tìm qua mDNS (cần plugin Kotlin + JDK). _Nếu sai:_ chủ "Ghép lại" như cũ.
21. **V21 — Dữ liệu có thể mất khi nâng** = phần máy chính ghi sau lần xác nhận cuối của máy dự phòng (mục tiêu vài giây); hộp nâng hiện "dữ liệu tới HH:MM:SS". Hoá đơn đang soạn ở quầy không mất (lưu ở quầy, M3). _Nếu sai_ (chủ cần 0 mất mát): phải cho máy chính chờ xác nhận đồng bộ — trái spec 11.2 "bán không chờ máy dự phòng".
22. **V22 — `pos-server` có đủ cờ để chạy máy dự phòng / nâng / khôi phục không cần giao diện** (`--pair`, `--standby-of`, `--promote-standby`, `--restore`, `--guard-peer`), để e2e được trên một máy và để cứu dữ liệu khi ứng dụng không mở được. Mật khẩu chủ trên dòng lệnh chỉ dùng khi dev / cứu hộ. _Nếu sai:_ chỉ ảnh hưởng dev.
23. **V23 — Không làm `pos-server --reissue-main-token`** (N3, cho máy chính chạy dạng dịch vụ): Phase 1 máy chính là ứng dụng Tauri (N3 đã tự cấp lại token). _Nếu sai:_ thêm cờ gọi `devices::reissue_main_token`.
24. **V24 — `src-tauri/gen/schemas`:** plugin mới làm file sinh đổi thật ở bản desktop → commit phần đổi do `cargo build -p pos-studio` sinh, rồi mới chạy `pnpm check:android` và `git checkout -- src-tauri/gen/schemas` (A20). _Nếu sai_ (Android sinh khác desktop): như A20, luôn bỏ phần đổi của Android.

## Cần người dùng quyết định / làm (không tự quyết được)

- **Khoá ký updater:** người dùng tự sinh (`pnpm tauri signer generate`) và giữ khoá bí mật ngoài repo; agent không tạo, không commit.
- **Nơi phát hành** `latest.json` + bản cài (GitHub Releases của repo nào, hay máy chủ riêng): cần tài khoản / quyền.
- **Chứng chỉ ký số Windows** (tốn tiền; không có thì SmartScreen cảnh báo khi cài).
- **Chạy `pnpm tauri build` thật** (tải NSIS về) và cài thử trên Windows sạch.
- **Kiểm thử trên hai máy thật trong LAN** và **phần cứng in** (việc chặn M3–M6 còn lại).
- **Cài JDK 17** cho các việc Android còn tồn (M5).

## Xung đột giữa spec và code đã phát hiện

- **Spec 11.2 "kéo `change_log` … lấy trạng thái hiện tại của các dòng thay đổi"** không đủ để dựng bản sao từ đầu: `change_log` thiếu các thay đổi làm khi trigger bị gỡ (backfill của migration 0002 / 0005, `perf_sales`), không có bảng cục bộ (`doc_sequences`, `sessions`, …) và FTS `product_search` (giữ bằng code). Cần **ảnh chụp ban đầu** và chụp lại khi đổi schema / thế hệ (V7).
- **`doc_sequences` là bảng cục bộ** (R4) nên không có trong luồng sao chép: dựng lại khi nâng, kèm khoảng nhảy +100 cho mã đã in nhưng chưa sao kịp (V11).
- **`product_search` không có trigger** (giữ bởi `products::create/update/delete`): bản sao không cập nhật FTS; dựng lại khi nâng, và kiểm tra toàn vẹn có mục FTS.
- **Chỉ mục UNIQUE theo từng câu lệnh** làm áp "trạng thái hiện tại theo từng dòng" có thể vỡ (đổi chéo mã vạch): bản sao bỏ UNIQUE phụ, nâng thì tạo lại (V8).
- **Spec 11.2 "các quầy khác tìm lại qua mDNS … không cần ghép nối lại"**: đúng với quầy desktop (N12 / P2 — bản sao có hash token nên chứng minh được), **không** đúng với điện thoại (A8: không mDNS) → "Đổi địa chỉ máy chính (giữ ghép nối)" (V20).
- **Spec 11.2 "máy chính khởi động kiểm tra mDNS"** không đủ khi mDNS bị chặn (spec 13) → thêm kỷ nguyên, file đánh dấu, dò định kỳ, rào ở client (V12). Ghi chép M4 đã nêu: máy dự phòng có bản sao qua được `devices/prove` — đúng ý sau khi nâng, chặn hai máy chính lo phần còn lại.
- **Spec 11.1 "khôi phục … khởi động lại server"**: làm tại chỗ trong cùng tiến trình (bảo trì + thay kết nối), vì `pos-server` / vỏ / test đều cần cùng một đường; hiệu quả như khởi động lại (V5). Hub của M4 chỉ có `shutdown` một chiều → thêm `restart_all` (đóng 1012) không tắt hub.
- **`ReadDb` (M6, T10) giữ file cũ** sau khi thay `pos.db`: khôi phục mở lại cả hai kết nối (đóng việc chặn M7 của M6).
- **Spec 11.1 "sao lưu … kèm thư mục ảnh; giữ N bản"**: mỗi bản tự động không chép lại toàn bộ ảnh mà dùng kho ảnh chung (V1).
- **Spec 6.1 "sao lưu tự động trước khi chạy migration"** chưa có ở M1–M6: thêm ở `serve` (Task 1, 4).
- **Spec 5.4 "Windows (NSIS/MSI)"**: chỉ NSIS (V14). **Spec 5.4 updater "trỏ tới một địa chỉ cấu hình được"** nhưng chưa có khoá / nơi phát hành: cấu hình lúc build, tắt mặc định (V15).
- **Spec 13 "trình cài đặt thêm luật tường lửa nếu được"**: thêm bằng hook NSIS, cần cài `perMachine` (V14).
- **`verify_balances` (M2) cần `system.settings`**, còn spec 5.5 xếp "sao lưu & khôi phục" vào `system.backup`: `GET /stock/verify` giữ quyền cũ, kiểm tra toàn vẹn (gồm cùng phép đối chiếu) cần `system.backup`.
- **Spec 2.2 "không bán trên Android"** mới chỉ giữ ở giao diện (A4): chặn ở `authenticate` (V18).
- **OpenAPI thiếu 401 / 409 / 429 / 503** (việc "trước bản cài đầu tiên" của M1): bổ sung tự động (V19).
- **Spec 5.3 / 13 HTTP trong LAN**: giữ ở Phase 1 (V13), đóng câu hỏi để ngỏ từ M4 / M5.
- **`<a download>` trong WebView2** (M2–M6) chưa từng kiểm: chuyển desktop sang hộp thoại lưu (V16), không chờ kiểm.
