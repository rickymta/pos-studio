# M6 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m6-bao-cao` (worktree `.claude/worktrees/m6-bao-cao`), chưa merge. Kế hoạch gốc: [2026-11-30-m6-bao-cao.md](2026-11-30-m6-bao-cao.md).

## M6 đã giao

| Commit    | Nội dung                                                                                                      |
| --------- | ------------------------------------------------------------------------------------------------------------- |
| `fc3d0bc` | Nền báo cáo (khoảng ngày giờ máy, nhóm ngày / tuần / tháng), doanh thu và lợi nhuận, chỉ mục `0007`           |
| `0bfefe7` | Hàng bán chạy, xuất nhập tồn tính ngược từ số dư, dữ liệu bán hàng mẫu, đo hiệu năng một năm                  |
| `3835899` | Công nợ khách / NCC theo kỳ, báo cáo ca, tóm tắt chốt ca, Tổng quan theo quyền, kết nối đọc riêng (`ReadDb`)  |
| `31132d9` | API báo cáo qua kết nối đọc riêng, `GET /shifts/{id}/summary`                                                 |
| `2a62ae8` | Dữ liệu bán hàng mẫu lùi tồn đầu kỳ / nợ đầu kỳ về trước ngày bán đầu tiên                                    |
| `8ea5c60` | Xuất Excel mọi báo cáo                                                                                        |
| `3124069` | Mã vạch nội bộ EAN-13 tiền tố `29` (rời mã cân 20–28), dữ liệu tem                                            |
| `c509952` | In tem mã vạch (EAN-13 / EAN-8 / Code128 thuần TS khớp `barcoders`), mẫu khổ cuộn và A4, in qua hộp thoại HĐH |
| `95f7393` | Trang Tổng quan theo quyền, biểu đồ SVG tự vẽ, làm mới theo sự kiện, trang mặc định `/overview`               |
| `f2b50f2` | Trang Báo cáo (doanh thu, lợi nhuận, hàng bán chạy, xuất nhập tồn, công nợ, ca) kèm xuất Excel                |
| `40a3aac` | Phiếu chốt ca nhiệt và A4, logo trên hoá đơn (hoà sắc), in phiếu nhập A4                                      |

Các việc chặn M6 của M3 đã đóng: dải mã nội bộ trùng mã cân (U5), in phiếu chốt ca và logo trên hoá đơn (U8). Việc nhỏ M1 "route mặc định luôn là `/products`" đóng bằng `/overview` (T22).

**Kiểm tra cuối** (Task 11, sau khi sửa lỗi review) gồm:

- Vitest 409 test (83 file);
- `cargo test --workspace -j 2` 514 test (4 test bỏ qua mặc định: `lookup_under_50ms_with_20000_products`, `reports_perf_one_year`, `search_perf_20k`, `advertise_then_browse_finds_store` cần multicast thật). Hai test đo hiệu năng báo cáo / tra cứu không chạy lại ở Task 11; số đo dưới đây là lần đo release gần nhất trên nhánh;
- lint, typecheck, `prettier --check --end-of-line auto .`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -D warnings`;
- `pnpm check:android` (cargo check + clippy `-D warnings`, `aarch64-linux-android`): đạt;
- `pnpm build` (vẫn cảnh báo bundle > 500 kB);
- `pnpm gen:contract` không tạo diff.

**Hiệu năng** (`cargo test -p pos-core --release --test reports -- --ignored reports_perf_one_year --nocapture`; `perf_xlsx(20_000)` + `perf_sales` 365 ngày × 500 hoá đơn × 4 dòng = 730.000 dòng hoá đơn, DB file WAL, p95):

| Báo cáo                               | Đo được                    | Mục tiêu (RF4) |
| ------------------------------------- | -------------------------- | -------------- |
| Tổng quan (hôm nay + 30 ngày)         | 34,5 ms                    | < 50 ms        |
| Doanh thu 31 ngày, nhóm ngày          | 57 ms                      | < 200 ms       |
| Doanh thu 365 ngày                    | 1,18 s (nhóm tháng 619 ms) | < 1.500 ms     |
| Hàng bán chạy 31 ngày, top 50         | 100 ms                     | < 250 ms       |
| Xuất nhập tồn 31 ngày, trang đầu+tổng | 223 ms                     | < 500 ms       |

Báo cáo chạy trên kết nối đọc riêng (T10) nên báo cáo năm không giữ khoá ghi của quầy bán.

**Test chập chờn đã biết:** `ProductPicker.test.tsx` "gõ tay mã vạch có onScan" đôi khi quá thời gian khi chạy cả bộ lúc máy bận; chạy riêng thì qua. Trên máy dev này `cargo test --workspace` với số luồng mặc định có thể lỗi `os error 1455` (hết paging file khi link nhiều test cùng lúc): chạy với `-j 2`.

**Kiểm thử đầu-cuối trên trình duyệt** (Task 11 bước 2–5: số liệu Tổng quan / Báo cáo so với các trang khác, quyền theo vai trò, mã nội bộ và tem, chốt ca "In A4" xem trước) **chưa chạy** ở Task 11; các phần này có test tự động tương ứng (Vitest cho trang, test API cho quyền và số liệu). Nên chạy trước khi merge theo đúng các bước của kế hoạch.

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11, N1–N22, P1–P8, A1–A21, Q1–Q11 và T1–T24 (kế hoạch M6) vẫn còn hiệu lực. Các mục T dưới đây **làm rõ hoặc thay đổi** mục T cùng số; mục U là quyết định mới.

### Làm rõ / thay đổi T1–T24

1. **T1 / T5 — Khoảng ngày và nhóm:** `reports/range.rs`: `ReportClock` (`local_now` / `fixed`), `DateRange::parse` (rỗng = hôm nay; lỗi `VALIDATION_FAILED` field `from` / `to`; tối đa 1.096 ngày), `bounds` (pub), `Group` (nhóm ngày tối đa 186 ngày, quá thì lỗi field `group`). **Thay đổi:** các kỳ được tính trong Rust (bỏ `period_sql` / modifier SQL). Giao diện tự đổi sang nhóm tuần khi khoảng > 186 ngày (URL tay / link cũ).
2. **T2 / T9 — Cách tính:** báo cáo doanh thu đọc dòng theo luồng vào Rust rồi cộng (GROUP BY trong SQL chậm hơn nhiều trên 730k dòng). Dòng hoá đơn không lọc theo `deleted_at` (hoá đơn không xoá mềm dòng).
3. **T3 / T7 — Xuất nhập tồn:** cần `product.view`, giá trị cần `product.view_cost`; huỷ chứng từ tính vào **ngày huỷ** ở cột của chứng từ gốc; phân trang bằng cursor `(sku, id)`; dòng Tổng tính trên mọi dòng, không chỉ trang đang xem.
4. **T6 — Quyền:** chi phí / lợi nhuận / giá trị **vắng mặt** trong JSON khi thiếu quyền (không phải 0). Hàng bán chạy sắp theo lợi nhuận cần `report.profit`. Công nợ NCC cần `partner.view` **và** `product.view_cost`, công nợ khách chỉ `partner.view`; đối tác đã xoá chỉ hiện khi còn số khác 0, tên kèm " (đã xoá)". Báo cáo ca cần `cash.view_all_shifts`, mới nhất trước. Tóm tắt chốt ca của két khác → 403.
5. **T6 — Tham số `limit`:** JSON `limit <= 0` là mặc định 50 (âm cũng vậy), tối đa 500; `limit=0` nghĩa "tất cả" **chỉ** cho Excel.
6. **T8 — Tổng quan:** mỗi phần là `None` khi thiếu quyền, không bao giờ lỗi; `last_30_days` chỉ có số hoá đơn / doanh thu / trả / thuần (không giá vốn, không tiền hàng).
7. **T10 — `ReadDb`:** `db::ReadDb` (chỉ đọc, `query_only`, `close` / `is_closed`); `AppState.reader`, `with_reader`, `read()` (khoá riêng, DB trong bộ nhớ thì dùng kết nối chính; 503 khi đang tắt; không phát sự kiện). `pos_core::db` re-export `rusqlite::Connection`. Migration `0007` có thêm hai chỉ mục một phần `stock_lots_in_stock_idx`, `products_min_stock_idx` (vẫn chỉ chỉ mục).
8. **T11 — Excel:** `reports/xlsx.rs` (bộ ghi chung; `Sheet` có `tables: Vec<Table>`, định dạng ô chọn theo giá trị). Route `GET /api/v1/reports/{sales,products,stock-movement,debts,shifts}.xlsx`, cùng tham số / quyền với JSON; tên file `{loại}_{from}_{to}.xlsx` (công nợ: `cong-no-khach` / `cong-no-ncc`), `Cache-Control: no-store`. CORS cho đọc `Content-Disposition`; giao diện lưu bằng `downloadFile` / `filenameFromDisposition` (`<a download>`).
9. **T13 — Làm mới:** `PASSIVE_KEYS = ['report']`, `invalidateKey()` chỉ đánh dấu cũ (`refetchType: 'none'`). Truy vấn báo cáo `staleTime: Infinity`, trang hiện "Có số liệu mới — Làm mới". **Làm rõ sau review:** nối lại / `resync` (`invalidateAll`) cũng giữ quy tắc này; `catalog.changed`, `user.changed`, `device.changed` cũng đánh dấu báo cáo cũ (báo cáo hiện tên danh mục / thu ngân / quầy).
10. **T15 — Mã nội bộ:** `SalesSettings.internal_prefix` (mặc định `"29"`), mã cân mặc định 20–28; trùng nhau thì lỗi field `scale.prefixes`. `catalog/barcodes.rs`: `next_internal`, `assign_internal` (≤ 500 đơn vị, trả danh sách bỏ qua kèm lý do), `label_items`. Route: `POST /api/v1/barcodes/internal/next` → `{barcode}`; `POST /api/v1/barcodes/internal` `{unit_ids}` → `{assigned, skipped}`; `POST /api/v1/labels/items` → `LabelItemDto[]` (theo thứ tự yêu cầu, bỏ id lạ). `UnitsEditor` có nút "Tạo mã nội bộ".
11. **T16 — Mã vạch TS:** `src/lib/barcode/{ean.ts, code128.ts, symbol.ts, fixtures.json}`; `pos-print` `barcode.rs` xuất hàm EAN và `tests/barcode_fixtures.rs` đối chiếu cùng file. EAN-13 cần ≥ 42,4 mm kể cả vùng lặng ở 2 chấm / module; hẹp hơn thì tem cảnh báo.
12. **T17 — In qua hộp thoại HĐH:** `components/print/PrintRoot.tsx` `printDocument({pageCss, render})` (React root riêng trên `body`; xong khi lệnh in trả về; dọn khi `afterprint` hoặc sau 60 s). `native.ts` `printPage()` / `canPrintPage()`; lệnh Tauri `print_page` (chỉ desktop). `@media print` ẩn mọi thứ trừ `#print-root`. `A4_PAGE_CSS` dùng chung cho phiếu chốt ca A4 và phiếu nhập A4.
13. **T18 / T19 — Tem:** `labelLayout.ts`, `templates.ts` (`roll-40x30`, `roll-2x35x22`, `roll-3x35x22`, `a4-65`, `custom`), `labelStore.ts` (`pos.labels.v1`), `LabelSheet.tsx`, trang `/labels` (`?purchase=`, `?unit=`).
14. **T20 — Tóm tắt chốt ca:** `cash::shifts::summary` (không giá vốn; không tính khoản chuyển nộp quỹ khi bàn giao), `GET /api/v1/shifts/{id}/summary` kèm `store_name` / `address` / `phone`. `pos-print` `shift_close.rs` (`print_shift_close`, xem trước); lệnh Tauri `print_shift_close` / `shift_close_preview`. Hộp chốt ca vẫn mở sau khi chốt để in phiếu (nhiệt / A4 / xem trước). **Làm rõ sau review:** khi ca còn mở, hộp chốt ca nhận bản ca mới nhất (bán thêm trong lúc mở hộp vẫn cập nhật tiền phải có / chênh lệch).
15. **T21 — Logo:** `PUT` / `DELETE /api/v1/store/logo` (xám trên nền trắng, ≤ 576 × 200, ≤ 64 KB PNG; cần `system.settings`, **kiểm quyền trước khi đọc thân yêu cầu** sau review); `logo.rs` hoà sắc Floyd–Steinberg theo khổ giấy; bật / tắt `show_logo` nằm trong cài đặt hoá đơn của Cài đặt bán hàng.
16. **T22 — Tổng quan:** `format.ts` `formatVndShort` (**sau review:** làm tròn trước rồi mới chọn đơn vị, 999.999 → `1 tr`), `components/charts/{ticks.ts (niceTicks 1 / 2 / 2,5 / 5), BarChart.tsx, HBarChart.tsx}`, `reportModel.ts`. `router.tsx` xuất `appRoutes`; trong Layout mảng quyền rỗng = mọi người. Trang Tồn kho đọc `?below_min=1`, `?tab=expiry`.
17. **T24 — Dữ liệu dev:** `import/backdate.rs` (`Doc`, `backdate` chỉ lùi về trước, gọi theo thứ tự thời gian), `testing::backdate_doc`, `testing::vn`. `demo_sales`: checkout / trả / huỷ / ca / nhập hàng thật rồi lùi ngày; nhập bổ sung mỗi 7 ngày; ca hôm nay để mở; dùng ngày thật. **Thay đổi:** lô nhập Excel ban đầu (`Doc::Import`, tồn đầu và nợ đầu kỳ) được lùi về 18:00 hôm trước ngày bán đầu tiên, nên xuất nhập tồn / công nợ của các ngày đã qua không âm. `perf_sales`: chèn thẳng (bỏ trigger rồi dựng lại; sổ kho không khớp, chỉ đo tốc độ; lỗi `SetupRequired` nếu chưa có máy chính). `Db::skip_pending_events`. `pos-server --demo-sales <1..=365>` (cần `--seed-demo`), `--perf-sales-days <1..=730>` (cần `--perf-products`), không dùng chung.

### Quyết định mới

18. **U1 — Nhãn kỳ:** `03/11`, `02/11–08/11`, `11/2026`. **Sau review:** khi các kỳ trải qua hơn một năm dương lịch thì nhãn ngày / tuần có năm (`31/12/2025`, `29/12/2025–04/01/2026`), cả ở Tổng quan 30 ngày.
19. **U2 — Tham số trang Báo cáo trên URL:** `reportUi.tsx` / `reportQuery.ts` / `reportStyles.ts` / `components/dateRange.ts`. Đổi tab bỏ tham số riêng của tab cũ; **sau review:** ô tìm `q` luôn bị bỏ khi đổi tab (cùng tên nhưng nghĩa khác: hàng / danh mục / đối tác), bộ lọc cùng nghĩa (`category_id`, `device_id`) được giữ. Danh sách thu ngân / quầy để lọc lấy từ chính dữ liệu báo cáo. Trang NCC đọc `?q=` (link từ công nợ NCC).
20. **U3 — `api.upload` nhận method** (`POST` | `PUT`) cho logo.
21. **U4 — Toast có nút hành động:** in phiếu chốt ca nhiệt mà chưa cấu hình máy in / không in được thì toast lỗi có nút "In A4".
22. **U5 — Tiền tố mã nội bộ `29`, mã cân 20–28** (xung đột spec 10 / 7.4, xem kế hoạch). Cài đặt đã lưu có `29` trong mã cân không tự sửa; lưu lại sẽ báo lỗi cho tới khi bỏ.
23. **U6 — Ca đang mở ở Tổng quan cho người chỉ có `cash.shift`** (sau review): ca của két này **và** ca chính người đó mở ở két khác, như `can_see`.
24. **U7 — Phiếu chốt ca nhiệt:** khoản trừ bằng 0 in `0`, không in `-0` (như phiếu A4).
25. **U8 — Logo trên hoá đơn:** `ReceiptDto.logo` mang base64 mỗi lần in khi `show_logo` bật và cửa hàng có logo.

## Việc chặn các mốc sau

| Mốc             | Việc                                                                                                                                                                                                                                       | Lý do                                                        |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------ |
| **Trước merge** | Kiểm thử đầu-cuối Task 11 bước 2–5 trên trình duyệt (chưa chạy, xem trên)                                                                                                                                                                  | Mới có test tự động                                          |
| **M7**          | In trên phần cứng thật (danh sách cuối tài liệu): hoá đơn có logo, phiếu chốt ca, tem cuộn / A4 qua hộp thoại HĐH, phiếu A4, lưu Excel bằng `<a download>` trong WebView2. Nếu WebView2 không lưu blob: chuyển `tauri-plugin-dialog` (T11) | Chưa có phần cứng / chưa chạy `pnpm tauri dev`               |
| **M7**          | Màn kiểm tra toàn vẹn chưa có giao diện cho `GET /stock/verify` (T7: xuất nhập tồn tính ngược từ số dư, sổ lệch thì báo cáo lệch đúng phần đó)                                                                                             | Phát hiện lệch sổ / số dư                                    |
| **M7**          | Khôi phục sao lưu thay file DB phải mở lại `ReadDb` (T10)                                                                                                                                                                                  | Kết nối đọc giữ file cũ                                      |
| M7              | Các việc chặn M7 của M2–M5 (Tauri + LAN thật, chặn hai máy chính, TLS / cleartext Android, điện thoại tự tìm lại máy chính, chặn theo loại thiết bị, toàn bộ việc cần JDK) vẫn còn                                                         | Xem [2026-11-29-m5-followups.md](2026-11-29-m5-followups.md) |

## Việc nhỏ để sau (không chặn)

- `native.ts` `shiftClosePreview` (lệnh Tauri `shift_close_preview`) chưa có chỗ gọi: "Xem trước" phiếu chốt ca dùng bản A4 (`ShiftCloseSheet`). Hoặc dùng cho xem trước ảnh phiếu nhiệt, hoặc bỏ.
- Chưa có test cho `show_logo = false` (hoá đơn không kèm logo dù cửa hàng có logo), cả phía Rust (`ReceiptDto.logo`) lẫn `PrinterSettingsSection` (in thử).
- Không có báo cáo nhập hàng theo NCC / theo thời gian (spec 7.8 không có); chỉ có công nợ NCC.
- Báo cáo năm nhóm ngày bị chặn ở 186 ngày (T5); doanh thu 365 ngày 1,18 s vẫn trong mục tiêu nhưng nếu máy cửa hàng yếu thì cần bảng tổng theo ngày (T9).
- Test `ProductPicker.test.tsx` "gõ tay mã vạch có onScan" chập chờn khi máy bận (xem trên).
- `cargo test --workspace` cần `-j 2` trên máy dev này (`os error 1455`); CI không bị.
- Từ M3–M5: `pnpm check` chưa gồm prettier, `cargo fmt --check`, `--all-targets` của clippy, `pnpm build` và `pnpm check:android`; bundle JS > 500 kB chưa tách chunk.

## Sửa lỗi review M6

Review độc lập phạm vi `be92f10..40a3aac`, 8 điểm. Mỗi điểm có test hồi quy.

| Commit    | Nội dung                                                                                                            |
| --------- | ------------------------------------------------------------------------------------------------------------------- |
| `6f143f7` | `fix(reports)`: đổi tab bỏ `q`; nối lại chỉ đánh dấu báo cáo cũ; sự kiện đổi tên đánh dấu báo cáo; `formatVndShort` |
| `0041d70` | `fix(cash)`: hộp chốt ca dùng bản ca mới nhất khi ca còn mở                                                         |
| `96ef481` | `fix(print)`: phiếu chốt ca nhiệt không in `-0`                                                                     |
| `074da9b` | `fix(api)`: kiểm quyền logo trước khi đọc thân; nhãn kỳ có năm; ca đang mở ở Tổng quan theo `can_see`               |

1. **Đổi tab Báo cáo mang ô tìm `q` sang tab khác nghĩa** (Xuất nhập tồn "coca" → Công nợ lọc "coca"). **Đã sửa** (U2). Test: `ReportsPage.test` "đổi tab bỏ ô tìm `q` …, giữ bộ lọc chung".
2. **Nối lại / `resync` tải lại ngay mọi báo cáo đang mở**, bỏ qua T13. **Đã sửa:** `invalidateAll` làm mới mọi key trừ `PASSIVE_KEYS`, key bị động chỉ đánh dấu cũ (banner "Có số liệu mới"). Test: `invalidate.test` (báo cáo không gọi lại, query thường gọi lại), `EventsBridge.test` (resync).
3. **Hộp chốt ca giữ bản ca chụp lúc mở**, bán thêm trong lúc mở hộp thì tiền phải có / chênh lệch cũ. **Đã sửa** (T20): truyền ca mới nhất khi còn mở (cùng id), ca đã chốt thì giữ bản chụp để hộp không mất. Test: `ShiftPage.test` "hộp chốt ca đang mở: bán thêm (sự kiện) → …".
4. **Phiếu chốt ca nhiệt in `-0`** cho tiền chi khi bằng 0. **Đã sửa** (U7) cho mọi khoản trừ (giảm giá, trả hàng, hoàn tiền, chi trong ca). Test: `shift_close::tests::signed_amounts` (`neg`).
5. **`formatVndShort(999_999)` ra `1.000 N`.** **Đã sửa** (T22). Test: `format.test`.
6. **`PUT /store/logo` đọc cả file trước khi kiểm quyền.** **Đã sửa** (T21). Test: `store_api.rs` (thân sai của thu ngân vẫn 403, không phải 400).
7. **Nhãn kỳ không có năm** khi khoảng qua năm mới. **Đã sửa** (U1). Test: `reports_api.rs` `sales_report_over_http_matches_core` (khoảng 29/12/2025–04/01/2026).
8. **Đổi tên danh mục / người dùng / thiết bị không đánh dấu báo cáo cũ; ca đang mở ở Tổng quan thiếu ca người dùng mở ở két khác.** **Đã sửa** cả hai (T13, U6). Test: `eventMap.test`, `reports.rs` `overview_sections_follow_permissions` (thu ngân đăng nhập ở két chính thấy cả ca mình mở ở Quầy 2).

## Danh sách in thật (**chưa chạy**)

Chạy trong app Tauri (`pnpm tauri dev`), ngoài Browser pane. Mỗi lỗi tìm thấy là một commit `fix(print): …`; kết quả ghi bổ sung vào tài liệu này. Ký hiệu: [x] đã có kiểm tra tự động / xem trước, [ ] chưa chạy trên phần cứng.

**Máy in nhiệt (58 mm và 80 mm)**

- [x] Ảnh hoá đơn / phiếu chốt ca dựng đúng (`tests/render.rs`, test `logo.rs`).
- [ ] Hoá đơn có logo: logo rõ, không bị vệt / quá đậm sau hoà sắc; tắt `show_logo` → không in logo.
- [ ] Phiếu chốt ca từ hộp chốt ca (ngay sau khi chốt) và từ ngăn kéo ca: số khớp màn hình, chênh lệch có dấu, ca chưa chốt có "TẠM TÍNH", không có `-0`.

**Tem mã vạch qua hộp thoại HĐH** (máy in tem cài driver Windows)

- [x] Chuỗi module khớp `barcoders` (`ts_barcode_fixtures_match_barcoders`, `ean.test`, `code128.test`); "Xem trước" ba mẫu.
- [ ] `roll-40x30` và `roll-2x35x22`: cỡ giấy khớp `@page`, không trôi sang tem sau sau 20 tem.
- [ ] `a4-65` trên máy in văn phòng, giấy decal: lề khớp.
- [ ] Quét lại EAN-13 (mã nội bộ `29…`), EAN-8, Code128 bằng máy quét USB → màn bán hàng ra đúng hàng, không báo mã cân.
- [ ] Hộp thoại in mở được trên desktop qua `print_page` (WebView2); đóng hộp thoại không làm treo / mất vùng in.

**A4 qua hộp thoại HĐH**

- [ ] Phiếu chốt ca A4: một trang, số khớp phiếu nhiệt.
- [ ] Phiếu nhập A4: có giá khi có `product.view_cost`, không có giá khi thiếu; nhiều dòng sang trang thứ hai không mất dòng.

**Lưu Excel trong WebView2**

- [x] Trình duyệt: 5 file tải về đúng tên (`ReportsPage.test`, `downloadFile`).
- [ ] `<a download>` với blob trong WebView2 (`pnpm tauri dev`): file được lưu và mở được bằng Excel / LibreOffice, tên file đúng (việc chặn M7 từ M2). Không lưu được → chuyển `tauri-plugin-dialog` (T11).
