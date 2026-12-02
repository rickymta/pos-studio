# M7 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m7-sao-luu` (worktree `.claude/worktrees/m7-sao-luu`), chưa merge. Kế hoạch gốc: [2026-12-02-m7-an-toan-phat-hanh.md](2026-12-02-m7-an-toan-phat-hanh.md).

## M7 đã giao

| Commit    | Task     | Nội dung                                                                                                                                                                                           |
| --------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `7db4877` | —        | Kế hoạch M7                                                                                                                                                                                        |
| `36d8d6a` | 1        | Gói sao lưu `.posbak` (online backup API, kho ảnh chung), giữ N bản, sao lưu trước migration, migration `0008_safety` (bảng cục bộ `db_identity`, `replica_state`, `replica_peers`, `backup_runs`) |
| `f66561b` | 2        | Kiểm tra toàn vẹn (`integrity_check`, khoá ngoại, sổ kho, công nợ, chỉ mục tìm, số chứng từ), dựng lại số dư từ sổ                                                                                 |
| `99dd821` | 3        | Phản hồi lỗi chung trong OpenAPI (V19), trả nợ NCC idempotent (V17), chặn bán / ca / báo cáo / hệ thống trên điện thoại (V18)                                                                      |
| `35b98a9` | 4        | Dịch vụ sao lưu (tay, hằng ngày + chạy bù, khi chốt ca), route `/backups`, `/integrity` qua kết nối đọc                                                                                            |
| `a866758` | 5        | Khôi phục tại chỗ (bảo trì, ngắt thiết bị, mở lại `Db` + `ReadDb`), khôi phục khi chưa thiết lập, `pos-server --restore`                                                                           |
| `4ddb0c5` | 6        | Bản sao theo `change_log` (lô tới đầu, ảnh chụp, áp lô idempotent), nâng bản sao thành CSDL máy chính                                                                                              |
| `b643441` | 7        | Luồng bản sao WebSocket, chỉ định máy dự phòng, trạng thái độ trễ, `Replicator`, `pos-server --pair` / `--standby-of`                                                                              |
| `711d5a7` | 8        | Nâng máy dự phòng, kỷ nguyên máy chính, chặn hai máy chính (mDNS / peer, file đánh dấu, tự lùi khi bị thay), `pos-server --promote-standby` / `--guard-peer`                                       |
| `fc582c6` | 9        | Vỏ Tauri: máy dự phòng trong ứng dụng, lệnh nâng / lùi, màn máy chính bị thay, hộp thoại chọn thư mục / file, lưu file (V16)                                                                       |
| `f69983f` | 10       | Trình cài NSIS (luật tường lửa), updater cấu hình lúc build (tắt mặc định), `docs/release.md`                                                                                                      |
| `d11382d` | 11       | Trang Sao lưu & an toàn (sao lưu, khôi phục, kiểm tra toàn vẹn, cập nhật), banner cảnh báo, khoá ghi khi bảo trì, lưu file qua hộp thoại trên desktop                                              |
| `ba1edb3` | 12       | Giao diện máy dự phòng (chỉ định, trạng thái, nâng, màn bị thay), rào kỷ nguyên, đổi địa chỉ máy chính giữ ghép nối (V20)                                                                          |
| `f593595` | review   | `fix(backup)`: giữ gói đang khôi phục và bản vừa tạo khi dọn, giờ máy lùi, bản hằng ngày chạy bù                                                                                                   |
| `b24e0c2` | review   | `fix(restore)`: khôi phục bản chụp từ bản sao ra CSDL máy chính đầy đủ; giữ số chứng từ, thu hồi, khoá người dùng                                                                                  |
| `c2d38af` | review   | `fix(replica)`: nâng máy dự phòng làm tiếp được sau khi lỗi giữa chừng                                                                                                                             |
| `424db8e` | review   | `fix(guard)`: khôi phục lúc thiết lập từ chối khi máy chính cũ còn chạy; máy kỷ nguyên cao hơn phải chứng minh có CSDL                                                                             |
| `d595f54` | 13 (e2e) | `fix(ui)`: màn không kết nối được không bị dựng lại mỗi lần tự thử, giữ hộp đổi địa chỉ đang mở                                                                                                    |

Việc chặn M7 của các mốc trước đã đóng: rà OpenAPI 401 / 409 / 429 / 503 (M1, V19); màn kiểm tra toàn vẹn cho `/stock/verify` (M2 / T7); khôi phục mở lại `ReadDb` (M6 / T10); `<a download>` trong WebView2 → hộp thoại lưu trên desktop (M2 / T11, V16, **chưa chạy trong Tauri**); chặn hai máy chính khi máy dự phòng có bản sao (M4, V12); chặn theo loại thiết bị (M5 / A4, V18); trả nợ NCC idempotent (M3, V17); điện thoại đổi địa chỉ máy chính không ghép lại (M5 / A8 một phần, V20). TLS trong LAN giữ HTTP ở Phase 1 (V13).

**Kiểm tra cuối** (Task 13, sau khi sửa lỗi review và lỗi e2e):

- Vitest **448** test (96 file);
- `cargo test --workspace -j 2` **624** test (gồm 35 test `pos-studio`), **5 test bỏ qua mặc định**: `lookup_under_50ms_with_20000_products`, `reports_perf_one_year`, `search_perf_20k`, `safety_perf_one_year` (đo hiệu năng, `--release`), `advertise_then_browse_finds_store` (cần multicast thật). Ba test đo hiệu năng release và test mDNS **không chạy lại ở Task 13** (tránh dựng release thêm lần nữa trên máy dev ít đĩa / RAM; test mDNS có thể bật hộp thoại tường lửa Windows); số đo dưới đây là lần đo release ở Task 6–7;
- `pnpm lint`, `pnpm typecheck`, `prettier --check --end-of-line auto .`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -j 2 -- -D warnings`;
- `pnpm check:android` (cargo check + clippy `-D warnings`, `aarch64-linux-android`): đạt;
- `pnpm build` (vẫn cảnh báo bundle > 500 kB), `cargo build -p pos-studio -j 2`;
- `pnpm gen:contract` không tạo diff; `src-tauri/gen/schemas` không đổi sau build.

Tiến trình số test: M6 514 / 4 bỏ qua, vitest 409 → Task 1–2 537 → Task 3 542 / 410 → Task 4 553 → Task 5 562 → Task 6–7 585 / 5 bỏ qua → Task 8–9 600 → Task 10–11 613 / 427 → Task 12 614 / 446 → review 624 / 447 → Task 13 624 / 448.

**Hiệu năng** (`cargo test -p pos-core --release --test replica -- --ignored safety_perf_one_year --nocapture`, đo ở Task 6–7; CSDL một năm 1,14 GB):

| Việc                                | Đo được    | Ghi chú                                        |
| ----------------------------------- | ---------- | ---------------------------------------------- |
| Sao lưu (online backup + zip + SHA) | 24,5 s     | Chạy nền một luồng, không chặn ghi (WAL, V2)   |
| Ảnh chụp bản sao (gửi máy dự phòng) | 8,8 s      | Lần đầu / khác thế hệ / tồn > 50.000 dòng (V7) |
| Cài ảnh chụp trên máy dự phòng      | 7,7 s      | SHA + `quick_check` + `user_version`           |
| Lô 5.000 dòng: đọc ở máy chính / áp | 30 / 35 ms | Một giao dịch đọc tới đầu `change_log`         |

Trên dữ liệu e2e (219 hàng, 30 ngày bán ~ 820 hoá đơn, bản debug): sao lưu 1,45 MB trong < 1 s; ảnh chụp bản sao 10 MB; kiểm tra toàn vẹn đầy đủ 38–39 ms.

## Kiểm thử đầu-cuối (Task 13)

Chạy trên một máy: `pos-server` M ở **47617** (`.devdata`, `--guard-peer http://127.0.0.1:47618`), máy dự phòng S ở `.devdata/e2e-standby` (nâng lên ở **47618**), vite `127.0.0.1:1420` với `VITE_API_URL=http://127.0.0.1:47617`; M = `http://localhost:1420` (chủ), Q = `http://127.0.0.1:1420/?mode=counter` (quầy phụ trên trình duyệt, profile riêng theo origin). Cổng 47615 / 47616 của kế hoạch đổi thành 47617 / 47618 vì 47615 đang bị dùng trên máy dev. Dữ liệu: `--seed-demo --force --demo-sales 30`.

**Đã chạy, đạt:**

- Bước 3 — Sao lưu: đặt thư mục `…\.devdata\e2e-backups`, giữ 5 → lưu được (thư mục phải có sẵn: chưa có thì báo "thư mục không tồn tại"); "Sao lưu ngay" không / có "Kèm ảnh" → 2 gói trong danh sách và trên đĩa; cảnh báo "cùng ổ với dữ liệu" hiện. Kiểm tra đầy đủ → mọi mục tốt. `POST /integrity/repair` khi không lệch → không đổi gì (không có audit — đúng V6: chỉ audit khi có sửa; nút "Dựng lại số dư" chỉ hiện khi có lệch). `thu_ngan` không có mục Sao lưu trên menu, `GET /api/v1/backups` → 403 `PERMISSION_DENIED`.
- Bước 3.2 — Gói `shift_close`: chốt ca trên Q ở máy chính đã nâng → có `…-shift_close.posbak` sau vài giây. Ở M lần đầu **không** ra gói vì bản hằng ngày chạy bù lúc khởi động mới cách < 15 phút (gộp theo V3 — đúng thiết kế).
- Bước 4 — Khôi phục: Q bán HD000822; M khôi phục gói sao lưu tay trước đó (hai bước, gõ `KHÔI PHỤC`) → M về màn đăng nhập; HD000822 không còn; Tổng quan hôm nay vẫn 20 hoá đơn (kết nối đọc đã mở lại); danh sách có gói `pre_restore`; khôi phục gói `pre_restore` (qua API) → HD000822 có lại. **Khác kế hoạch:** Q ghép nối **sau** thời điểm sao lưu nên về màn ghép nối với lời giải thích `DEVICE_UNKNOWN` (đúng V5 / P1), không phải màn đăng nhập; quầy đã xoá token khi gặp `DEVICE_UNKNOWN` nên khôi phục lại `pre_restore` (có thiết bị đó) cũng phải ghép lại.
- Bước 5 — Máy dự phòng: `--pair` (mã từ `--print-pairing-code`) → `device.json`; M → Thiết bị → "Đặt làm máy dự phòng"; `--standby-of` in `connecting` → `snapshot` (10 MB, khung 1 MiB) → `streaming`; thẻ trạng thái trên M "Đang sao chép", "Đã kịp". Bán 2 hoá đơn + thêm ảnh (API) → độ trễ 0 sau ≤ 4 s, ảnh có trong `e2e-standby/standby/images`. Tắt tiến trình dự phòng → `connected: false`, thẻ "7 thay đổi chưa sao, chậm 7 giây"; bật lại → nối tiếp từ `last_seq`, **không chụp lại** (`snapshots: 0`).
- Bước 6.1 — `--promote-standby --password sai` → `INVALID_CREDENTIALS`; mật khẩu đúng khi M còn chạy → `MAIN_STILL_RUNNING`.
- Bước 6.2 — Tắt M, nâng ở 47618 → in "kỷ nguyên máy chính 2, …, thu hồi 1 máy chính cũ; số chứng từ nhảy 6 dãy; toàn vẹn ổn" + đường dẫn gói `pre_promote`; `/health` `main_epoch: 2`.
- Bước 6.3 — Q: màn "Không kết nối được" → "Đổi địa chỉ máy chính (giữ ghép nối)" → `http://127.0.0.1:47618` → nối được **không ghép lại**; đăng nhập `thu_ngan`; HD000825 (hoá đơn cuối trước khi tắt M) có mặt; bán hoá đơn mới → **HD000926** (= 825 + 101). **Lỗi tìm thấy và đã sửa** (`d595f54`): màn không kết nối được tự dựng lại ~1,5 s một lần (TanStack đưa query `/health` chưa có data về `pending` mỗi lần hỏi lại) nên hộp đổi địa chỉ bị đóng ngay — xem W7.
- Bước 6.4 — Bật lại M với `--guard-peer http://127.0.0.1:47618` → từ chối `MAIN_SUPERSEDED`, có `.devdata/main-superseded.json` (kỷ nguyên 2, url máy mới); bật lại không `--guard-peer` → vẫn từ chối (không cần mạng).
- Bước 6.5 — Rào kỷ nguyên: chạy một bản sao CSDL M cũ (kỷ nguyên 1, không có file đánh dấu) ở 47617. Q đổi địa chỉ về 47617 → hộp báo "Địa chỉ này là máy chính cũ …", không đổi; đặt tay địa chỉ đã lưu về 47617 rồi tải lại → màn **"Đây là máy chính cũ"**; đổi địa chỉ từ màn đó về 47618 → nối lại được.
- Thêm — Máy chính cũ đang chạy bị thay: bản sao M cũ chạy với `--guard-peer` khi 47618 đang tắt (khởi động được), bật 47618 → sau 41 s (dò mỗi 60 s) M cũ chuyển `status: superseded`, ghi file đánh dấu, mọi request 503 `MAIN_SUPERSEDED`; trình duyệt M (đang đăng nhập) chuyển sang màn **"Máy này không còn là máy chính"** (không bấm "Chuyển thành quầy phụ": lệnh chỉ có trong Tauri).
- Kiểm tra đầy đủ trên máy chính đã nâng → mọi mục tốt.

**Chưa chạy:**

- Banner "Máy dự phòng mất kết nối" sau > 10 phút (chỉ thấy độ trễ tăng; ngưỡng V10 không rút ngắn được khi chạy dev).
- Đổi giá một hàng rồi kiểm trên bản sao (đã kiểm bằng hoá đơn và ảnh).
- `pos-server --restore` (khôi phục offline), "Khôi phục từ bản sao lưu" ở màn thiết lập, "Khôi phục từ file…" (cần hộp thoại Tauri) — có test tự động.
- Mọi phần chỉ có trong Tauri (bước 7): xem "Việc cần người dùng / làm tay".

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11, N1–N22, P1–P8, A1–A21, Q1–Q11, T1–T24, U1–U8 và V1–V24 (kế hoạch M7) vẫn còn hiệu lực. Các mục V dưới đây **làm rõ hoặc thay đổi** mục V cùng số; mục W là quyết định mới.

### Làm rõ / thay đổi V1–V24

1. **V1 — Gói `.posbak`:** `backup/{mod.rs (BackupKind, MANIFEST_FORMAT = 1, KEEP_SPECIAL = 10), archive.rs, settings.rs, restore.rs}`. Tạo gói xong đọc lại SHA-256 từ zip; hai gói cùng giây có hậu tố `-2`, `-3`…; tên gói có phần cửa hàng `00000000` khi chưa thiết lập; `restore_images` từ chối tên ảnh không an toàn; `extract_db` kiểm `user_version`.
2. **V2 / V3 — Dịch vụ sao lưu:** `pos-api` `backup_worker.rs`: `BackupService` một luồng (`request` gửi không chờ, `run_now` chờ, `hold()` khi khôi phục), lịch hằng ngày kiểm lúc khởi động (chạy bù) rồi định kỳ; bản hằng ngày lỗi thử lại sau 30 phút. **Sau review:** bản chạy bù trước giờ `daily_at` tính là của **hôm qua** (`daily_covers`), `last_daily` ở tương lai bị bỏ qua, dọn bản cũ không bao giờ xoá gói vừa tạo và gói đang khôi phục (`prune_except`), giữ cả gói không đọc được; giờ máy lùi → `BackupStatus.clock_behind` (cảnh báo `clockBehind`). Gộp khi chốt ca đo từ **lần yêu cầu gần nhất** (trong bộ nhớ, 15 phút). Thư mục rỗng = mặc định `<data>/backups`; thư mục phải có sẵn và ghi được; đổi thư mục từ thiết bị không phải máy chính → 403 `MAIN_DEVICE_REQUIRED`. CSDL trong bộ nhớ không tự sao lưu. `serve` sao lưu trước migration (thư mục cài đặt, lỗi thì mặc định; cả hai lỗi thì không khởi động).
3. **V4 — Route:** `GET /backups`, `PUT /backups/settings`, `POST /backups`, `POST /backups/restore` (`file_name` xor `path`), `GET /integrity?quick=` (mặc định `true`, trên kết nối đọc), `POST /integrity/repair`, `POST /setup/restore` (loopback; trả `{store_id, device_id, device_token, restore}`).
4. **V5 — Khôi phục tại chỗ:** `ServerGate` Open / Maintenance / Superseded trong `AppState.gate` (`db()` / `read()` kiểm; `/health` bỏ qua); `ApiError::maintenance / superseded / restore_failed`; hub `restart_all()` (sự kiện `server.restarted`, đóng 1012), WS lúc bảo trì → 1012. `prepare_restore`: `SCHEMA_TOO_NEW` (409) trước khi giải nén, gói của cửa hàng khác → field `file`. `finalize_restored`: xoá phiên / mã ghép nối / lượt đăng nhập, thế hệ mới, kỷ nguyên = max(gói, hiện tại) (+1 khi khôi phục lúc thiết lập), máy này là máy chính (giữ token), máy chính khác → thu hồi, audit `backup.restore`. **Sau review:** ảnh chụp "mang sang" trước khi khôi phục tại chỗ: `doc_sequences` = max(hiện tại, gói), thiết bị đã thu hồi vẫn thu hồi, người dùng đã khoá vẫn khoá; gói lấy từ bản sao (vd `pre_promote`) được `unreplica` (tạo lại UNIQUE, xoá `replica_state` / `replica_peers`) + số chứng từ nhảy 100 + dựng FTS; `/setup/restore` dò máy chính còn sống (mDNS / peer) → 409 `MAIN_STILL_RUNNING` (`details.url`). Test hook `RestoreFaults` / `RestorePause` (`#[doc(hidden)]`).
5. **V6 — Toàn vẹn:** kiểm / sửa số chứng từ chỉ cho tiền tố chứng từ `HD/TH/PN/TN/KK/PT/PC` (mã `SP/KH/NCC` bỏ qua: nhập mẫu không tăng dãy và sinh mã đã bỏ mã trùng); chỉ mục tìm báo cả nội dung cũ / lệch; `repair` chỉ audit khi có thay đổi, chạy lại không đổi gì; `ledger::verify_balances_conn(conn, with_cost)`. Giao diện chỉ hiện "Dựng lại số dư" khi có lệch.
6. **V7 / V8 — Bản sao:** `replica/{batch.rs, apply.rs, promote.rs, standby.rs, peers.rs}`. Lý do chụp lại: `no_position | generation | schema_version | ahead | backlog`. WS: mã đóng 4409 / 4400 / 4404 / 4403 (thu hồi), `error SCHEMA_MISMATCH` rồi 1000, 1012 (khôi phục), 4410 (bị thay); khung ảnh chụp 1 MiB, lô gửi sau khi xác nhận, ảnh xin theo id, nhàn mỗi 10 s. `install_snapshot` kiểm SHA + `quick_check` + `user_version`, bỏ trigger và UNIQUE phụ (định nghĩa lưu ở `replica_state.unique_indexes_json`); `apply` nhận `from_seq <= last_seq <= batch.last_seq`, khe hở → field `seq`.
7. **V9 — Chỉ định:** nút "Đặt làm máy dự phòng" hiện cho mọi quầy phụ chưa thu hồi (`DeviceDto` không có nền tảng), tooltip ghi cần ứng dụng desktop. Vỏ chỉ chạy `Replicator` trên quầy desktop có token (`standby_action`), đối chiếu lại khi thiết lập / đổi chế độ / lưu hoặc xoá token / quên / tìm lại. `pos-server --standby-of` đã ở `not_standby` thì nằm chờ tới khi khởi động lại.
8. **V10 — Trạng thái:** `lag_seconds` là `null` tới lần nối đầu; banner không cảnh báo trạng thái `never`. Khi vừa mất kết nối (< 60 s) thẻ vẫn ghi "Đang sao chép" kèm độ trễ tăng (ngưỡng V10), chỉ chuyển "chậm" / "mất kết nối" sau 60 s / 10 phút.
9. **V11 — Nâng:** `verify_owner` cần `system.backup`, mật khẩu ≤ 256; trước khi nâng sao lưu `pre_promote` từ bản sao thô vào `<data>/backups` (thư mục mặc định của máy dự phòng — chưa đọc cài đặt); `pos.db` cũ → `pos.db.before-promote-<stamp>`. **Sau review:** nâng tách `commit` + `finish`, `is_promoted_by` / `resume_promote` (API làm tiếp bản sao đã nâng mà chưa chuyển file; chuyển ảnh lỗi không chặn, `Promoted.images_error`); vỏ không khởi động lại `Replicator` lên CSDL đã nâng; `ReplicaSummary.promoted` → ghi chú "làm tiếp" trong `PromoteWizard`. Lệnh vỏ: `CONFIRM_MISMATCH`, `NO_REPLICA`.
10. **V12 — Chặn hai máy chính:** `guard.rs` `GuardMode Off | Mdns | Peers(urls)` (mặc định Off; vỏ dùng Mdns; `pos-server --mdns` / `--guard-peer`), tự nhận ra mình theo url / cổng; file đánh dấu `<data>/main-superseded.json` có `store_id`, chỉ áp khi kỷ nguyên trong file > của CSDL; dò mỗi 60 s, chờ 2 s; `ServeError::AnotherMainRunning{url}` / `MainSuperseded{url, epoch}`; `/health` có `main_epoch`, `main_device_id`, `status ok | superseded`; TXT mDNS `epoch`; `ReplicaStatusDto.conflict` (`another_main | other_is_stale`). **Sau review:** máy kỷ nguyên cao hơn phải chứng minh có CSDL của cửa hàng qua `POST /devices/prove` (tối đa 6 thiết bị, so `token_hash`); không chứng minh được → chỉ `Conflict` (cảnh báo, không tự lùi, không ghi file; lúc khởi động → `AnotherMainRunning`).
11. **V14 / V15 — Phát hành:** `tauri-plugin-updater` 2.14.1 (desktop, `native-tls`); plugin panic khi thiếu khối cấu hình nên `tauri.conf.json` có `plugins.updater {pubkey: "", endpoints: []}` + `updater::ensure_plugin_config`. Khoá / địa chỉ lúc build qua `POS_UPDATER_PUBKEY` / `POS_UPDATER_ENDPOINT` (chỉ https), `update.json` chỉ đổi địa chỉ. `install_update`: sao lưu `pre_update` (`BACKUP_FAILED`), sự kiện `update-progress`, dừng máy dự phòng + server, lỗi thì khôi phục. `createUpdaterArtifacts: false`; `tauri.release.conf.example.json`; `.gitignore` chặn `tauri.release.conf.json`, `*.key`, `*.key.pub`; `conf_tests.rs` quét không có khoá bí mật.
12. **V16 — Lưu file:** `tauri-plugin-dialog` 2.8.4 (desktop), hộp thoại mở từ Rust (capabilities không đổi; `gen/schemas` sinh lại và commit theo V24). `save_file` nhận thân IPC thô, tên file ở header `x-file-name` mã hoá URI; huỷ → `None`. `saveDownload` dùng cho ExportButton / ImportPage / StockPage.
13. **V18 — Điện thoại:** `MOBILE_DENIED` (tiền tố `sale.`, `cash.`, `report.`, `system.`) + `MOBILE_DENIED_EXACT` (`partner.debt`) áp trong `build_actor` (cả quyền trả về khi đăng nhập và `/auth/me`); `Actor.device_kind`.
14. **V19 — OpenAPI:** `CommonResponses` thêm 401 cho route cần thiết bị / phiên, 409 cho route có `api_version`, 503 cho mọi route trừ `/health`, 429 + `Retry-After` cho đăng nhập.
15. **V20 — Đổi địa chỉ:** fixture chung `crates/pos-api/tests/fixtures/device_proof.json`; `verifyServer.ts` (WebCrypto HMAC), `epochFence.ts`; `useSession.knownEpoch` tăng đơn điệu, lưu trong `pos.session`, giữ khi xoá thiết bị. Có ở màn đăng nhập quầy, MorePage (điện thoại), màn không kết nối được, màn máy chính cũ.

### Quyết định mới

16. **W1 — `pos-server` cho dev / cứu hộ:** `--pair` ghi `device.json` đúng định dạng của vỏ; `--standby-of` sao vào `<data>/standby` và in trạng thái JSON mỗi lần đổi; `--promote-standby --owner --password` ghi `device-token.txt` rồi phục vụ như máy chính.
17. **W2 — `ANOTHER_MAIN_RUNNING` không có "lùi":** màn gợi ý "Thử lại" (`setMode('main')`) hoặc "Chuyển thành quầy phụ" của máy kia (`setMode('counter', error_url)`); `demote_to_counter` chỉ khi bị thay, đặt `pos.db` sang `pos.db.superseded-<ts>`, xoá file đánh dấu + `device.json`.
18. **W3 — Bảo trì ở giao diện:** 503 `SERVER_MAINTENANCE` → khoá ghi 15 s; WS 1012 → offline / bảo trì (banner hổ phách); 4410 → không tự nối lại (quầy tìm lại máy chính, máy chính đọc lại kết nối).
19. **W4 — Máy chính chỉ tin `status` của chính nó;** so kỷ nguyên chỉ ở thiết bị khách (máy chính không bị rào kỷ nguyên của chính nó).
20. **W5 — Kiểm cập nhật khi mở trang**, không theo lịch 1 lần / ngày như V15 (updater mặc định tắt nên chưa cần lịch).
21. **W6 — "Khôi phục từ file…"** chỉ hiện đường dẫn đã chọn (không có API đọc manifest của file ngoài thư mục sao lưu).
22. **W7 — Gate chỉ hiện "Đang tải" cho lần hỏi `/health` đầu tiên** (sửa ở e2e, `d595f54`): sau khi đã lỗi một lần thì giữ màn lỗi trong lúc tự thử lại, để hộp "Đổi địa chỉ" không bị đóng và backoff tăng dần. Test: `Gate.test` "màn không kết nối được giữ nguyên khi tự thử lại …".

## Sửa lỗi review M7

Review độc lập phạm vi `e9619be..ba1edb3`, 8 điểm. Mỗi điểm có test hồi quy.

1. **Khôi phục lúc thiết lập trên máy mới khi máy chính cũ còn chạy** → hai máy chính. **Đã sửa** (`424db8e`): `/setup/restore` dò máy chính còn sống → 409 `MAIN_STILL_RUNNING`. Kèm cứng hoá chặn hai máy chính: máy kỷ nguyên cao hơn phải chứng minh có CSDL (V12).
2. **Gói `pre_promote` (chụp từ bản sao) khôi phục ra CSDL không đầy đủ** (thiếu UNIQUE, còn `replica_state`). **Đã sửa** (`b24e0c2`, V5).
3. **Dọn bản cũ có thể xoá gói đang khôi phục** (và ảnh của nó). **Đã sửa** (`f593595`, `prune_except`).
4. **Dọn có thể xoá gói vừa tạo; giờ máy lùi làm bản hằng ngày không bao giờ chạy.** **Đã sửa** (`f593595`, V3).
5. **Nâng lỗi giữa chừng để lại máy dự phòng không nâng tiếp được.** **Đã sửa** (`c2d38af`, V11).
6. **Bản chạy bù trước `daily_at` chặn bản của hôm nay.** **Đã sửa** (`f593595`, `daily_covers`).
7. **Khôi phục tại chỗ làm số chứng từ lùi** (mã đã in bị cấp lại). **Đã sửa** (`b24e0c2`, `doc_sequences` = max).
8. **Khôi phục làm sống lại thiết bị đã thu hồi / người dùng đã khoá.** **Đã sửa** (`b24e0c2`).

## Rủi ro còn lại

- **Không có khoá chứng minh:** máy kỷ nguyên cao hơn mà không có thiết bị nào để `devices/prove` (cửa hàng chỉ có máy chính) → lời khai được chấp nhận không kiểm.
- **Cửa hàng một máy khôi phục lúc thiết lập trên máy mới** trong khi máy cũ vẫn chạy và mDNS bị chặn: máy cũ chỉ thấy `Conflict` (cảnh báo), không tự lùi.
- **`pos-server --restore` (offline) không dò máy chính còn sống.**
- **mDNS bị chặn** → khôi phục lúc thiết lập không thấy máy chính cũ; quầy chưa từng nối máy mới vẫn có thể ghi vào máy cũ tới khi máy cũ tự dò thấy (V12).
- **Kẻ giả mạo trong LAN** vẫn làm máy chính từ chối khởi động (`AnotherMainRunning`) dù không chiếm được vai trò.
- **Giờ máy lùi:** chỉ cảnh báo; các lần dọn sau có thể bỏ gói có ngày ở tương lai.
- **Bản sao đã nâng mà bỏ dở** chỉ huỷ được bằng cách xoá `standby/pos.db`; làm tiếp cần máy chính cũ đã tắt.
- **Máy chính cũ bị thay vẫn chạy migration** trước khi kiểm chặn hai máy chính (lần khởi động sau khi cập nhật).
- **Mạng bị chia cắt khi nâng** (máy chính chưa chết): dữ liệu máy cũ ghi trong lúc chia cắt không tự gộp (V11).
- **Mất dữ liệu khi nâng** = phần máy chính ghi sau lần xác nhận cuối của máy dự phòng (V21).
- **HTTP trong LAN** (V13), cleartext Android (A16).

## Dọn dẹp chưa làm (file để lại trên đĩa)

Không có cơ chế nào xoá các file / thư mục sau; chủ phải xoá tay khi chắc không cần:

- `pos.db.before-restore-<stamp>` sau mỗi lần khôi phục tại chỗ (kèm gói `pre_restore` nên trùng lặp);
- `pos.db.before-promote-<stamp>` trên máy dự phòng sau khi nâng;
- `pos.db.superseded-<ts>` sau khi máy chính bị thay chuyển thành quầy phụ;
- `pos.db.old` khi cài ảnh chụp bản sao bị ngắt giữa chừng;
- thư mục rỗng `restore-tmp/`, `replica-tmp/`; sau khi nâng bằng `pos-server`: `standby/` (rỗng) và `device.json` (token quầy phụ cũ, máy chính mới không dùng) vẫn còn trong thư mục dữ liệu;
- máy dự phòng sau khi nâng có gói `pre_promote` ở `<data>/backups` (không theo thư mục cài đặt), ngoài vòng giữ N bản của thư mục cài đặt.

## Việc nhỏ để sau (không chặn)

- Thẻ trạng thái máy dự phòng ghi "Đang sao chép" khi máy dự phòng vừa ngắt (< 60 s, `connected: false`): nên ghi "Đang nối lại" theo `connected`.
- Tên truy cập (accessible name) của nút "Đặt làm máy dự phòng" là chuỗi tooltip, không phải nhãn hiện trên nút.
- Đường dẫn thư mục mặc định hiện lẫn dấu `/` và `\` (`./.devdata\backups`).
- Ô tiền (mở ca, tiền đếm được) có sẵn `0`: bấm vào giữa ô rồi gõ có thể ra số ×10 (con trỏ đứng trước `0`) — thấy khi chạy e2e tự động, cần thử tay.
- Thư mục sao lưu chưa có thì báo lỗi, không đề nghị tạo.
- Từ M6: bundle JS > 500 kB chưa tách chunk; `pnpm check` chưa gồm prettier / fmt / `--all-targets` / build / android; `cargo test` cần `-j 2` trên máy dev; `ProductPicker.test.tsx` "gõ tay mã vạch có onScan" chập chờn khi máy bận.

## Việc cần người dùng / làm tay

Không làm được trong phiên agent (cần khoá / tài khoản / phần cứng, hoặc đụng dữ liệu thật của máy dev):

1. **Khoá ký updater:** `pnpm tauri signer generate`, giữ khoá bí mật **ngoài repo** (`.gitignore` đã chặn `*.key`); khoá công khai đưa vào `POS_UPDATER_PUBKEY` lúc build (xem `docs/release.md`).
2. **Nơi phát hành** `latest.json` + bản cài (GitHub Releases của repo nào hay máy chủ riêng, chỉ https) → `POS_UPDATER_ENDPOINT`; tạo `src-tauri/tauri.release.conf.json` từ file mẫu.
3. **Chứng chỉ ký số Windows** (không có thì SmartScreen cảnh báo khi cài).
4. **`pnpm tauri build` thật** (tải NSIS) và cài trên Windows sạch: luật tường lửa có, quầy khác trong LAN nối được, gỡ cài đặt xoá luật, dữ liệu còn; cập nhật thật bằng khoá + nơi phát hành ở trên (bản cũ → bản mới, có gói `pre_update`).
5. **`pnpm tauri dev`** (chưa chạy: đụng `%APPDATA%` thật và cổng 47615 đang bị dùng trên máy dev — chạy trên máy / profile Windows sạch): ứng dụng mở được (updater không panic), Cài đặt → Cập nhật báo "chưa cấu hình" (`check_update` `enabled: false`); "Chọn thư mục…", "Chọn file…" mở hộp thoại; xuất Excel ở Báo cáo mở hộp thoại lưu và file mở được (đóng việc chặn M2 / T11); quầy phụ: "Dùng máy này làm máy dự phòng" → thư mục `standby` xuất hiện; nâng từ giao diện (`PromoteWizard`); máy chính bị thay → "Chuyển thành quầy phụ" (`demote_to_counter`).
6. **LAN thật với hai PC** (việc M4 bước 6): mDNS giữa hai máy (chặn hai máy chính, quầy tự tìm lại máy chính mới), DHCP đổi IP, tắt nguồn máy chính rồi nâng máy dự phòng, router chặn multicast (chỉ còn kỷ nguyên + "Đổi địa chỉ"); test `advertise_then_browse_finds_store` (`--ignored`, cần cho phép UDP 5353).
7. **Phần cứng in** (danh sách dưới, từ M6).
8. **JDK 17** cho các việc Android còn tồn của M5 (`pnpm android:build`, thử trên điện thoại: chặn bán / ca / báo cáo theo V18, "Đổi địa chỉ máy chính" bằng QR).
9. Trước merge: chạy lại ba test hiệu năng release (`lookup_under_50ms`, `reports_perf_one_year`, `safety_perf_one_year`) nếu máy có đủ đĩa.

## Danh sách in thật (**chưa chạy**)

Như ghi chép M6, chạy trong app Tauri (`pnpm tauri dev`) trên máy có phần cứng. Ký hiệu: [x] đã có kiểm tra tự động / xem trước, [ ] chưa chạy trên phần cứng.

**Máy in nhiệt (58 mm và 80 mm)**

- [x] Ảnh hoá đơn / phiếu chốt ca dựng đúng (`tests/render.rs`, test `logo.rs`).
- [ ] Hoá đơn có logo: logo rõ sau hoà sắc; tắt `show_logo` → không in logo.
- [ ] Phiếu chốt ca từ hộp chốt ca và từ ngăn kéo ca: số khớp màn hình, chênh lệch có dấu, ca chưa chốt có "TẠM TÍNH", không có `-0`.

**Tem mã vạch qua hộp thoại HĐH**

- [x] Chuỗi module khớp `barcoders`; "Xem trước" ba mẫu.
- [ ] `roll-40x30`, `roll-2x35x22`: cỡ giấy khớp `@page`, không trôi sau 20 tem.
- [ ] `a4-65` trên máy in văn phòng, giấy decal: lề khớp.
- [ ] Quét lại EAN-13 (mã nội bộ `29…`), EAN-8, Code128 bằng máy quét USB.
- [ ] Hộp thoại in mở được qua `print_page` (WebView2); đóng hộp thoại không treo.

**A4 qua hộp thoại HĐH**

- [ ] Phiếu chốt ca A4: một trang, số khớp phiếu nhiệt.
- [ ] Phiếu nhập A4: có / không có giá theo `product.view_cost`; nhiều dòng sang trang hai không mất dòng.

**Lưu file trên desktop** (M7 đổi sang hộp thoại lưu, V16)

- [x] Trình duyệt: file tải về đúng tên (`ReportsPage.test`, `saveDownload`).
- [ ] Tauri: xuất Excel / mẫu nhập / tồn kho mở hộp thoại lưu, file mở được bằng Excel / LibreOffice, tên file đúng (tiếng Việt trong tên), huỷ hộp thoại không báo lỗi.
