# M5 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m5-android` (worktree `.claude/worktrees/m5-android`), chưa merge. Kế hoạch gốc: [2026-11-29-m5-android.md](2026-11-29-m5-android.md).

**Kiểm tra cuối** (Task 9 bước 1, sau khi sửa lỗi review) gồm:

- Vitest 354 test (70 file);
- `cargo test --workspace` 447 test (3 test bỏ qua mặc định), kèm `lookup_under_50ms_with_20000_products` (release, `--ignored`): đạt;
- lint, typecheck, `prettier --check --end-of-line auto .`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -D warnings`;
- `pnpm check:android` (cargo check + clippy `-D warnings`, `aarch64-linux-android`, NDK 28.2) và `pnpm check:android --build` (link được `libpos_studio_lib.so`): đạt;
- `pnpm build` (vẫn cảnh báo bundle > 500 kB) và `cargo build -p pos-studio`;
- `pnpm gen:contract` không tạo diff;
- `node scripts/android-postinit.mjs --check` thoát 1 vì chưa có `src-tauri/gen/android` (đúng như mong đợi, xem "Task 1 bước 4").

**Kiểm thử đầu-cuối trên trình duyệt cỡ điện thoại** (Task 9 bước 2–5, một phần). M = `http://localhost:1420` (máy chính), Đ = `http://127.0.0.1:1420/?mode=mobile` trong Browser pane ở 375 × 812, API dev cổng 47617 (cổng 47615 đang bận trên máy dev):

- các agent của từng task đã thử:
  - ghép nối điện thoại bằng cách dán **chuỗi QR** (`qr_payload`) vào ô nhập tay;
  - Tra cứu;
  - Nhập hàng có gộp dòng (`merge`); dòng thêm trên Đ hiện trên phiếu ở M trong khoảng 1 s;
  - Kiểm kho với hộp chọn lô, và Đ chuyển chỉ đọc sau khi M cân bằng;
  - Ảnh: ảnh 3000 × 4500 được thu về 1365 × 2048 trước khi tải lên;
- người điều phối kiểm lại các ô của màn "chọn việc" và tra cứu "Chocopie" có bảng lô ở 375 × 812.

Chưa chạy trên trình duyệt (đã có test tự động tương ứng): QR cửa hàng khác / QR hết hạn (bước 3.3), `thu_kho` không thấy giá rồi `chu` hoàn thành phiếu (bước 4.2, phần quyền), toàn bộ bước 5 (tắt API khi đang mở sheet, "Replay XHR" cùng `request_id`, ẩn / hiện tab, thu hồi và ghép lại), bước 6 (điện thoại thật qua trình duyệt). Mọi việc cần APK nằm ở mục "Danh sách cần JDK" cuối tài liệu.

## Task 1 bước 4 — `tauri android init`

Không có JDK nên **thất bại**; không có gì trong `src-tauri/gen/android` được commit, chỉ có `scripts/android-postinit.mjs` và `scripts/check-android.mjs`. Lỗi nguyên văn (`pnpm tauri android init --ci`, `ANDROID_HOME` / `NDK_HOME` đã đặt, chạy lại ở Task 9 cho kết quả như nhau):

```
failed to ensure Android environment: Java not found in PATH, default Android Studio Java installation not found at C:\Program Files\Android\Android Studio\jbr and JAVA_HOME environment variable not set. Please install Java before proceeding
```

`pnpm tauri info` trên Windows không in mục Android / Java. Phần đáng ghi: tauri 2.12.7, tauri-build 2.7.6, `@tauri-apps/cli` 2.12.6, `tauri-plugin-barcode-scanner` 2.5.3 (Rust và JS), rustc 1.96.1. Build script của `tauri` / `wry` / plugin **không** đòi biến môi trường nào của CLI (`WRY_ANDROID_*`, `TAURI_ANDROID_PACKAGE_NAME_*`) cho `cargo check` / `clippy` / `build --lib`; `check-android.mjs` chỉ đặt `ANDROID_HOME`, `NDK_HOME`, `CC_` / `CXX_` / `AR_aarch64_linux_android`, linker (clang wrapper API 28) và `CARGO_TARGET_DIR`.

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11, N1–N22, P1–P8 và A1–A21 vẫn còn hiệu lực. Các mục A dưới đây **làm rõ hoặc thay đổi** mục A cùng số; mục Q là quyết định mới. Mỗi dòng ghi kèm hậu quả nếu quyết định sai khi cần.

### Làm rõ / thay đổi A1–A21

1. **A1 — Client thuần:** `pos-api`, `pos-print`, `tauri-plugin-single-instance` là phụ thuộc chỉ của desktop; phần server / mDNS / tìm lại máy chính / in nằm trong `src-tauri/src/desktop.rs` (`#[cfg(desktop)]`). Desktop vẫn đủ 13 lệnh Tauri của M4; bản mobile có 6 lệnh chung.
2. **A2 — Nền tảng:**
   - `src-tauri/src/platform.rs`: `Platform` (`desktop | android | ios`, serde snake_case), `CURRENT`, `mode_allowed`, `default_device_name`; `ConnectionInfo.platform`;
   - `lib/native.ts`: `currentPlatform()` (trình duyệt là `browser`), `isClientMode()`, `wantsMobileUi()`, `canScanCamera()`; `canPrint()` / `canDiscover()` chỉ đúng trên desktop.
3. **A3 — Chế độ theo nền tảng:** `set_mode` sai nền tảng trả `MODE_NOT_SUPPORTED`, không ghi gì; `DeviceMode::is_client()` thay các chỗ chỉ xét `counter`. Bản trình duyệt nhận `?mode=mobile` như `?mode=counter`. `ModeSelect` bỏ dòng "Điện thoại — sắp có".
4. **A4 — Phạm vi** đúng như kế hoạch, chặn ở router điện thoại (`src/app/mobileRouter.tsx`, hash router: `/`, `/lookup`, `/purchases(/:id)`, `/stocktakes(/:id)`, `/photos(/:productId)`, `/more`). `Gate` chọn router điện thoại khi `conn.mode === 'mobile'`.
5. **A5 — Camera `windowed: true`:**
   - `lib/scanner/scanner.ts`: `scanOnce` trả `null` khi huỷ; `html.scanning` đếm số lớp phủ đang mở (`holdScanning`), CSS ẩn mọi thứ ngoài `[data-scan-overlay]`;
   - **làm rõ sau review:** vì toast cũng bị ẩn lúc quét, mọi lỗi quét phải hiện **trong** lớp phủ (`components/mobile/FlashCard`, Q6);
   - chống trùng 1,5 s, **thay đổi sau review:** cửa sổ tính từ lúc xử lý xong mã, không phải lúc đọc được (Q5);
   - `CameraScanner` rung / bíp "ok" với mọi mã mới, bên gọi tự báo lỗi; `children` là thẻ kết quả trong lớp phủ; nút Back của Android đóng lớp phủ qua một mục `history`.
   - Chưa kiểm trên máy thật (Task 10).
6. **A6 — ML Kit qua Google Play services:** chưa kiểm (không có APK). Ô nhập tay và máy quét bàn phím luôn có.
7. **A7 — Không BarcodeDetector / getUserMedia:** như kế hoạch; bản trình duyệt chỉ có ô nhập tay + máy quét bàn phím.
8. **A8 — Không mDNS trên Android:** như kế hoạch. `lib/api/events.ts` nối lại ngay khi `visibilitychange` báo trang hiện lại.
9. **A9 — QR ghép nối:**
   - `PairingCodeDto.qr_payload` = `posstudio://pair?v=1&s=<store>&c=<mã>&u=http://<addr>` (tối đa 4 địa chỉ) và `qr_svg`; `lib/scanner/pairQr.ts` (`parsePairQr`, `looksLikePairQr`); ô nhập tay của màn kết nối nhận cả chuỗi QR;
   - `pairDraft` giữ mã trong bộ nhớ cho màn ghép nối; `PairPage` nhận `storeId`;
   - **thay đổi sau review:** điện thoại thử **hết** các địa chỉ trong QR (mỗi địa chỉ chờ tối đa 3 s) trước khi báo lỗi, không dừng ở địa chỉ đầu tiên tới được (Q7).
10. **A10 — `request_id` + `merge`:**
    - migration `0006_applied_requests.sql` (bảng cục bộ), `schema_version` = 6; `pos_core::requests::claim()` với các kind `stocktake.scan`, `purchase.scan`, `purchase.line`;
    - `request_id` là UUID bất kỳ ở dạng có gạch (36 ký tự; `crypto.randomUUID()` dùng được, client dùng `uuid7`). Dùng lại cho kind / chứng từ khác → `VALIDATION_FAILED` field `request_id`;
    - gửi lại thì không ghi gì và trả chứng từ hiện tại. Máy chính kiểm trạng thái chứng từ **trước** khi xét `request_id`, nên gửi lại vào phiếu vừa cân bằng / hoàn thành vẫn bị từ chối 4xx (`replay_on_balanced_stocktake_still_rejected`);
    - `merge: true` gộp vào dòng cùng hàng / đơn vị / lô / HSD / đơn giá và chiết khấu bằng 0 (chiết khấu khác 0 → dòng mới). Không gửi `unit_price` thì so theo giá nhập gần nhất của máy chính;
    - dọn bản ghi quá 7 ngày: lúc khởi động, và **thay đổi sau review:** mỗi ngày trong lúc chạy (Q8);
    - client (`lib/api/retryWrite.ts` `sendWithRetry`): một `request_id` cho mọi lần gửi, chỉ gửi lại khi `NETWORK_ERROR`, sau 1 s rồi 3 s. Hết lượt → `WRITE_UNCERTAIN`, bên gọi tải lại chứng từ. **Thay đổi sau review:** một khi đã có `NETWORK_ERROR`, **mọi** lỗi sau đó cũng là `WRITE_UNCERTAIN` (Q4);
    - desktop vẫn chưa gửi `request_id`.
11. **A11 — Ảnh:** như kế hoạch (2048 px, JPEG 0,85, nền trắng, `imageOrientation: 'from-image'`, `<input capture="environment">`). **Thay đổi sau review:** giải mã thẳng ở cỡ đích khi đọc được kích thước từ đầu file, trả bộ nhớ canvas sau khi xuất (Q9).
12. **A12 — Tra cứu ghép ở client:** `lookupModel.ts` (`fetchBarcode` cache 60 s theo `['barcode', code]`, `fetchProductAndLots` theo `['product', id]` + `['stock-lots', id]`, cùng key với desktop nên tự làm mới theo sự kiện). Mã cân báo "không tra được mã cân". **Thay đổi sau review:** mã lạ / mã cân / lỗi thì bỏ thẻ hàng đang hiện (Q6).
13. **A13 — Router điện thoại riêng:** như kế hoạch. `MobileLayout` (`pt-safe` / `pb-safe`), `MobilePage` có thanh dưới tuỳ chọn; `Modal` thành `BottomSheet` dưới 640 px (`useMediaQuery` / `useIsNarrow`); Toaster ở trên cùng dưới 640 px. `ProductPicker` có `size="lg"`, `scanner` (tắt khi cạnh `ScanBar`), mode `lookup`.
14. **A14 — Bắt buộc HSD khi thêm hàng theo lô trên điện thoại:** như kế hoạch (cả sheet thêm và sheet sửa dòng).
15. **A15 — Hoàn thành phiếu nhập trên điện thoại:** **làm rõ:** nút "Hoàn thành" cần `purchase.complete` **và** `product.view_cost`, vì sheet hoàn thành hiện tổng tiền và ô "Đã trả". Vai trò `thu_kho` dựng sẵn có `product.view_cost` (không có `purchase.edit_cost`). Không cân bằng / tạo / huỷ phiếu kiểm trên điện thoại; danh sách phiếu đang kiểm có dòng "Tạo và cân bằng phiếu trên máy tính".
16. **A16 — Cleartext ở bản release:** `android-postinit.mjs` sẵn sàng nhưng **chưa áp dụng** (chưa có `gen/android`). **Thay đổi sau review:** `pnpm android:dev` / `android:build` chạy `android-postinit.mjs --check` trước, dự án chưa vá thì dừng (Q10).
17. **A17 — `minSdkVersion = 28`** đã ở `tauri.conf.json` (`bundle.android`); script vá kiểm `minSdk` của Gradle khớp số này.
18. **A18 — Tên mặc định "Điện thoại"** (`default_device_name`).
19. **A19 — Đăng nhập mặc định bằng PIN trên điện thoại,** nhớ `pos.lastUsername`.
20. **A20 — `pnpm check:android`:** `cargo check` + `clippy -D warnings` với `--all-targets`; `--build` link `.so` chạy được với NDK, không cần biến môi trường của CLI. Android cũng sinh lại `src-tauri/gen/schemas/*` (chỉ khác xuống dòng): luôn `git checkout -- src-tauri/gen/schemas` trước khi commit.
21. **A21 — `pos-server --dev-cors-origin <origin>`** lặp được (`AppState.dev_cors_origins`). Kèm theo: `--print-pairing-code` in thêm `qr_payload`; route tạo phiếu kiểm / phiếu nhập trả 201.

### Quyết định mới

22. **Q1 — Bộ phận dùng chung của màn điện thoại:**
    - `components/mobile/{CameraScanner, ManualCodeInput, ScanBar, BottomSheet, QtyStepper, FlashCard}`; `ScanBar` có `submitLabel`, `camera` / `onCameraChange` điều khiển từ ngoài, `dedupe` dùng chung giữa các lần mở camera (kiểm kho mở lại camera sau hộp chọn lô);
    - `src/test/fakeScanner.ts` (plugin giả) và `src/test/mobile.tsx` (`loginAs`, `stubApi` nhận cả body `FormData`, `renderMobile`, `clients.qc`).
23. **Q2 — `StocktakeSummaryDto.scope_note`** (thêm ở Task 7): danh sách phiếu đang kiểm trên điện thoại hiện ghi chú phạm vi; hợp đồng đã sinh lại.
24. **Q3 — Màn "chọn việc"** hiện ô theo quyền: Tra cứu (`product.view`), Nhập hàng (`purchase.create`), Kiểm kho (`stocktake.count`), Ảnh (`product.edit`); "Thêm" có Thiết bị này (`compact`) và đăng xuất.
25. **Q4 — Sau `NETWORK_ERROR` không bao giờ báo "chưa lưu":** lỗi ở lần gửi lại (`OFFLINE` của khoá ghi, 401, 503 `SERVER_SHUTTING_DOWN`, 4xx vì phiếu vừa đổi trạng thái, lỗi lạ) không cho biết gì về lần gửi đầu, nên đều thành `WRITE_UNCERTAIN` (kèm `details.cause`). Không dùng `definitelyNotSaved(e, true)` như gợi ý của review, vì hàm đó coi 4xx thường là "chưa ghi", mà máy chính kiểm trạng thái phiếu trước `request_id`. _Nếu sai:_ một lỗi chắc chắn (vd. mã vạch bị xoá giữa hai lần gửi) cũng hiện "chưa rõ", người dùng chỉ phải xem lại số đếm.
26. **Q5 — `Deduper.arm(code)`:** `createDeduper()` trả hàm lọc kèm `arm`; `CameraScanner` gọi `arm(code)` sau khi `onCode` xong (kể cả khi lỗi), kiểm kho gọi `arm` khi mở lại camera sau hộp chọn lô.
27. **Q6 — Lỗi quét nằm trên trang và trong lớp phủ:** Tra cứu và Nhập hàng hiện lỗi bằng `FlashCard` (role `alert`) thay cho toast; Tra cứu bỏ thẻ hàng cũ khi mã lạ / mã cân / lỗi, để không đọc nhầm giá của hàng trước.
28. **Q7 — Thứ tự lỗi khi không địa chỉ nào trong QR dùng được:** khác phiên bản (màn `IncompatiblePage`) > cửa hàng khác > máy chưa thiết lập > không tới được. Lý do: khác phiên bản nhiều khả năng đúng là máy chính và chỉ cần cập nhật.
29. **Q8 — Dọn `applied_requests` định kỳ:** `HubConfig.prune_every` (mặc định 24 h). Tác vụ giữ `Weak` tới DB, dừng khi hub tắt (`EventHub::closed()`), `shutdown_and_wait` chờ nó như tác vụ mDNS.
30. **Q9 — Thu nhỏ ảnh không bung ảnh gốc:**
    - `ResizeDeps` thêm `probeSize`: mặc định đọc 256 KB đầu file (`imageSizeFromHeader`: JPEG kể cả Orientation EXIF 5–8, PNG, WebP VP8 / VP8L / VP8X);
    - biết cỡ và cạnh dài > 2048 → `createImageBitmap(file, { imageOrientation: 'from-image', resizeWidth, resizeHeight, resizeQuality: 'high' })`. Ảnh trả về khác cỡ mong đợi quá 1 px (trình duyệt áp cỡ trước khi xoay EXIF) hoặc lỗi → giải mã cỡ gốc như trước;
    - không đọc được đầu file (HEIC, GIF, …) → giải mã cỡ gốc như trước;
    - biết cỡ, ảnh nhỏ và file ≤ 1,5 MB → trả nguyên file, không giải mã;
    - canvas được đặt 0 × 0 sau `toBlob`.
    - _Nếu sai:_ WebView của Android luôn rơi vào đường dự phòng (giải mã hai lần), chậm hơn chứ không sai ảnh. Kiểm ở Task 10.
31. **Q10 — `android:dev` / `android:build`** = `node scripts/android-postinit.mjs --check && tauri android …`.
32. **Q11 — Đếm mù trong hộp chọn lô:** `LotDialog` nhận `showQty` bắt buộc; trang kiểm kho desktop và điện thoại truyền `can('stocktake.balance')`. Người chỉ có `stocktake.count` thấy số lô / HSD mà không thấy tồn từng lô (quyết định đếm mù của M2: "người chỉ có `stocktake.count` không nhận được tồn hệ thống").
    - **Tra cứu vẫn hiện tồn theo lô** cho ai có `product.view`, như trang Tồn kho / sản phẩm trên desktop: đây là màn tra hàng, không phải phiếu kiểm. _Nếu sai_ (chủ muốn thủ kho đếm mù thật sự): phải chặn ở API (`GET /stock/*` cần quyền riêng) cho cả desktop, không chỉ ẩn ở điện thoại.

## Việc chặn các mốc sau

| Mốc                    | Việc                                                                                                                                                                                                                                    | Lý do                                                        |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| **Trước khi phát APK** | Toàn bộ Task 10 (danh sách dưới đây): sinh `gen/android`, vá bằng `android-postinit.mjs`, build APK, camera, cleartext ở bản release, `capture="environment"`, thu nhỏ ảnh trong WebView thật. Cần người dùng đồng ý cài JDK 17         | Không có JDK trên máy dev                                    |
| **M7**                 | Đường truyền LAN vẫn là HTTP. Có TLS thì tắt lại cleartext trên Android (A16). QR ghép nối hiện trên màn hình 5 phút: ai chụp được có thể ghép một thiết bị (A9)                                                                        | An toàn khi LAN dùng chung                                   |
| **M7**                 | Điện thoại không tự tìm lại máy chính (A8): máy chính đổi IP thì phải "Ghép lại" rồi quét QR mới. Máy dự phòng của M7 cũng phải có cách báo địa chỉ mới cho điện thoại (cần plugin Kotlin cho multicast lock + `verify_server` bằng TS) | Cửa hàng không đặt IP tĩnh                                   |
| **M7**                 | API không chặn theo loại thiết bị (A4): request làm tay từ điện thoại vẫn bán / mở ca được nếu người dùng có quyền. Muốn chặn thì thêm `device_kind` vào `Actor`                                                                        | Spec 2.2 mới chỉ được giữ ở giao diện                        |
| M6, M7                 | Các việc chặn M6 / M7 của M3 và M4 (dải mã nội bộ trùng mã cân, in phiếu chốt ca, `<a download>` trong WebView2, in trên phần cứng thật, Tauri + LAN thật, chặn hai máy chính) vẫn còn                                                  | Xem [2026-11-29-m4-followups.md](2026-11-29-m4-followups.md) |

## Việc nhỏ để sau (không chặn)

- Desktop chưa gửi `request_id` khi quét kiểm kho / nhập hàng (A10): máy quét USB trên dây mạng ít đứt giữa chừng; chỉ cần thêm trường khi muốn.
- `request_id` chỉ giữ 7 ngày: điện thoại offline lâu hơn rồi gửi lại sẽ bị ghi thêm (thực tế không xảy ra vì client gửi lại tối đa 4 s).
- `WRITE_UNCERTAIN` sau một lần `OFFLINE` hiện "chưa rõ đã lưu chưa" thay cho "mất kết nối"; banner mất kết nối vẫn hiện riêng.
- Thứ tự lỗi khi thử nhiều địa chỉ QR (Q7) là ước đoán; mỗi địa chỉ không tới được vẫn mất tới 3 s.
- `imageSizeFromHeader` không đọc chunk `eXIf` của PNG / EXIF trong WebP; nếu trình duyệt xoay theo các khối đó thì rơi vào đường giải mã cỡ gốc (Q9). HEIC luôn giải mã cỡ gốc.
- Ảnh: không tự gửi lại khi lỗi mạng (gửi trùng chỉ thêm một ảnh).
- Tra cứu cần 2 vòng mạng (A12); chưa có endpoint gộp `GET /products/lookup`.
- Toast thành công vẫn bị lớp phủ che: ở Nhập hàng, "Đã thêm …" bật lên đúng lúc camera mở lại ("Quét tiếp") nên người dùng không thấy; dòng mới vẫn có trên phiếu. Kiểm kho không bị vì kết quả nằm trong thẻ của lớp phủ.
- Từ M3 / M4: `pnpm check` chưa gồm prettier, `cargo fmt --check`, `--all-targets` của clippy, `pnpm build` và `pnpm check:android`; bundle JS > 500 kB chưa tách chunk; `pnpm dev` chưa có script sẵn cho `--host 127.0.0.1`.

## Sửa lỗi review M5

Tám commit, sửa 8 điểm review. Mỗi điểm có test hồi quy, trừ điểm 5 (script `package.json`, kiểm tay: `pnpm android:build` dừng với lỗi của `android-postinit --check`, mã thoát 1). Kiểm tra sau khi sửa: như mục "Kiểm tra cuối" ở đầu tài liệu.

| Commit    | Nội dung                                                                  |
| --------- | ------------------------------------------------------------------------- |
| `685aeed` | `fix(mobile)`: sau `NETWORK_ERROR` mọi lỗi là `WRITE_UNCERTAIN`           |
| `845bfc6` | `fix(mobile)`: cửa sổ chống trùng tính từ lúc xử lý xong mã               |
| `ad71828` | `fix(mobile)`: lỗi quét trong lớp phủ camera, Tra cứu bỏ thẻ cũ           |
| `a7c803f` | `fix(mobile)`: thu nhỏ ảnh giải mã ở cỡ đích, trả bộ nhớ canvas           |
| `0ba017a` | `chore(android)`: `android:dev` / `android:build` chạy `postinit --check` |
| `8d56d6a` | `fix(api)`: dọn `applied_requests` mỗi ngày                               |
| `e59dccf` | `fix(connect)`: thử hết địa chỉ trong QR                                  |
| `f13df62` | `fix(stocktake)`: hộp chọn lô đếm mù                                      |

1. **[quan trọng] Lỗi mạng rồi lỗi khác ở lần gửi lại bị báo "chưa lưu"** → người dùng làm lại với `request_id` mới, đếm / gộp hai lần.
   - **Đã sửa** (Q4), rộng hơn gợi ý của review: không chỉ `OFFLINE` / 401 / 503 mà cả 4xx, vì máy chính kiểm trạng thái phiếu trước `request_id`.
   - Test: `retryWrite.test` "đã có NETWORK_ERROR thì lỗi sau (OFFLINE, 401, 503, 4xx) đều là WRITE_UNCERTAIN, không gửi thêm". Hai trang gọi (`MobileStocktakePage`, `ScanLineSheet`) vốn đã xử lý `WRITE_UNCERTAIN` (dừng quét, tải lại phiếu), không phải sửa.
2. **[quan trọng] Cửa sổ chống trùng bắt đầu trước khi POST xong** nên món hàng còn trước camera bị đếm lại khi POST ≥ 1,5 s. **Đã sửa** (Q5). Test: `dedupe.test` (`arm`), `CameraScanner.test` "cửa sổ chống trùng tính từ lúc onCode xong" (đã kiểm là hỏng khi bỏ bản sửa).
3. **[nhỏ] Toast bị ẩn lúc quét; Tra cứu giữ thẻ / giá của hàng trước sau mã lạ.** **Đã sửa** (Q6). Test: `LookupPage.test` (lỗi trên trang bỏ thẻ cũ; camera: lỗi trong lớp phủ, không còn tên / giá hàng trước), `MobilePurchasePage.test` (lỗi trên trang; camera: lỗi trong lớp phủ, camera quét tiếp).
4. **[nhỏ] Ảnh 108 MP bung ra ~430 MB trước khi thu nhỏ; canvas không được trả.** **Đã sửa** (Q9). Test: `imageResize.test` (đọc cỡ JPEG có EXIF II / MM, PNG, WebP; 108 MP giải mã thẳng 2048 × 1536; ảnh dọc 3000 × 4500 → 1365 × 2048; trình duyệt trả cỡ lệch → giải mã lại cỡ gốc; ảnh nhỏ biết cỡ thì không giải mã; canvas được trả).
5. **[nhỏ] `android:build` / `android:dev` không kiểm dự án đã vá.** **Đã sửa** (Q10).
6. **[nhỏ] `applied_requests` chỉ được dọn lúc khởi động.** **Đã sửa** (Q8). Test: `shutdown.rs` `applied_requests_are_pruned_periodically_and_pruner_stops_on_shutdown` (dọn bản ghi cũ, giữ bản ghi mới, tắt server < 1 s).
7. **[nhỏ] Màn kết nối dừng ở địa chỉ đầu tiên tới được** dù đó là máy chưa thiết lập / cửa hàng khác. **Đã sửa** (Q7). Test: `MobileConnectPage.test` "địa chỉ đầu tới được nhưng không đúng … → thử tiếp các địa chỉ còn lại" (kết nối được địa chỉ thứ ba; không địa chỉ nào đúng thì báo "cửa hàng khác" sau khi đã hỏi cả ba).
8. **[có từ trước] Hộp chọn lô lộ tồn từng lô khi đếm mù** (desktop lẫn điện thoại dùng chung `LotDialog`). **Đã sửa** (Q11) cho cả hai; Tra cứu giữ nguyên và ghi quyết định ở Q11. Test: `StocktakePage.test` "hộp chọn lô đếm mù" (thủ kho không thấy, quản lý thấy), `MobileStocktakePage.test` (thủ kho không thấy tồn lô trong hộp).

## Danh sách cần JDK (Task 10, **chưa chạy**)

Chỉ làm khi người dùng đồng ý cài JDK 17 (Temurin / Microsoft OpenJDK) và đặt `JAVA_HOME`. Mỗi lỗi tìm thấy là một commit `fix(android): …`; kết quả ghi bổ sung vào tài liệu này. Ký hiệu: [x] đã làm được không cần JDK, [ ] chưa chạy.

**Bước 1 — Dự án và build**

- [x] Cấu hình và script sẵn sàng: `bundle.android.minSdkVersion = 28`, `capabilities/mobile.json`, `scripts/android-postinit.mjs` (vá + `--check`), `scripts/check-android.mjs`; `pnpm check:android --build` link được `.so` cho `aarch64`.
- [ ] `pnpm tauri android init` (đang thất bại vì thiếu Java, lỗi ở trên), `node scripts/android-postinit.mjs`, `node scripts/android-postinit.mjs --check` thoát 0, `pnpm tauri icon src-tauri/icons/icon.png` (trả lại icon desktop nếu bị đổi, chỉ giữ mipmap trong `gen/android`), commit `src-tauri/gen/android`.
- [ ] `pnpm android:build --debug` (hoặc `pnpm tauri android build --apk --target aarch64 --debug`); ký bản release bằng khoá thử (`apksigner`) nếu cần cài bản release.
- [ ] Thêm target `x86_64` khi dùng emulator (`pnpm check:android` hiện chỉ kiểm `aarch64`, A20).

**Bước 2 — Cài và khởi động** (`adb install`, một máy Android 9 và một máy Android 14 / 15)

- [ ] Mở app → màn kết nối điện thoại, không có lựa chọn Máy chính / Quầy.
- [ ] Không có thanh trạng thái đè lên đầu trang (edge-to-edge của Android 15); nếu bị đè, chỉnh `MainActivity.kt` (gen/android) hoặc đệm CSS (`pt-safe` đã dùng `env(safe-area-inset-*)`, `viewport-fit=cover`).
- [ ] Nút Back của hệ thống: trong trang con về trang trước; ở trang chủ thì thoát app; lớp phủ camera đóng bằng Back.

**Bước 3 — Mạng**

- [ ] Gọi được `http://192.168.x.x:47615` bằng HTTP và WS ở **bản release** (cleartext, A16); origin `http://tauri.localhost` được CORS nhận.
- [ ] Ảnh `img` từ máy chính hiện được (CSP `img-src http:`).
- [ ] Tắt Wi-Fi → banner; bật lại → nối lại. Tắt màn hình 2 phút rồi mở → nối lại ngay (`visibilitychange`, A8).

**Bước 4 — Ghép nối bằng camera**

- [ ] Lần đầu xin quyền camera; từ chối → nút "Mở cài đặt ứng dụng" hoạt động.
- [ ] Quét QR trên màn máy chính → ghép nối → `device.json` nằm trong thư mục dữ liệu app, còn nguyên sau khi tắt / mở app.
- [ ] Mô hình ML Kit qua Google Play services: thử trên máy **chưa có Internet** để biết lần đầu có cần mạng không (A6).
- [x] Ghép nối bằng chuỗi QR dán vào ô nhập tay (trình duyệt cỡ điện thoại).

**Bước 5 — Quét mã**

- [ ] EAN-13, EAN-8, UPC-A, Code128 trên hàng thật; mã nhỏ / mờ; ánh sáng yếu.
- [ ] Từ lúc quét tới khi thẻ hiện < 300 ms qua Wi-Fi.
- [ ] Chế độ `windowed`: camera nằm sau webview trong suốt, lớp phủ (Huỷ, khung ngắm, thẻ kết quả, lỗi `FlashCard`) hiện đúng; sau khi quét / huỷ / lỗi nền trắng trở lại. Lớp phủ không hiện → chuyển `windowed: false` kèm nút Back (A5).
- [ ] Quét liên tục ở kiểm kho: không tính trùng khi camera mở lại và khi POST chậm (Q5); có rung (quyền `VIBRATE` của plugin) và bíp.
- [ ] Máy quét Bluetooth HID ghép với điện thoại chạy như máy quét USB.
- [x] Logic quét liên tục, chống trùng, gửi lại cùng `request_id`, `WRITE_UNCERTAIN`: Vitest với plugin giả.

**Bước 6 — Bốn việc trên máy thật** (như Task 9 bước 4)

- [x] Tra cứu, nhập hàng có gộp dòng, kiểm kho có hộp chọn lô / chỉ đọc sau cân bằng, ảnh (thu nhỏ 3000 × 4500 → 1365 × 2048): trên trình duyệt cỡ điện thoại.
- [ ] "Chụp ảnh" mở camera (`capture="environment"` trong WebView của Tauri). Chỉ mở trình chọn file hoặc không làm gì → chuyển sang `tauri-plugin-dialog` / plugin camera (A11).
- [ ] Ảnh 50 MP / 108 MP tải lên được, đúng chiều; xem `createImageBitmap` với `resizeWidth` / `resizeHeight` của WebView có trả đúng cỡ sau khi xoay EXIF không (đường nhanh của Q9) hay rơi vào đường dự phòng.
- [ ] Bàn phím ảo không che ô số lượng / HSD trong bottom sheet.

**Bước 7 — Thu hồi / phiên bản / tắt máy chính** (như M4 Task 11 bước 4–5)

- [ ] Thu hồi trên máy chính → điện thoại về màn ghép nối kèm "đã bị thu hồi" trong ≤ 1 s; "Ghép lại" → QR mới → ghép lại cùng dòng thiết bị.
- [ ] Máy chính khác phiên bản API → `IncompatiblePage`; tắt máy chính → banner, bật lại → nối lại.

**Bước 8** — ghi kết quả vào tài liệu này và commit `docs: kết quả kiểm thử Android trên máy thật`.
