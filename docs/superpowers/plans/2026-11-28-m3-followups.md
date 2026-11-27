# M3 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m3-ban-hang` (worktree `.claude/worktrees/m3-ban-hang`), chưa merge. Kế hoạch gốc: [2026-11-28-m3-ban-hang.md](2026-11-28-m3-ban-hang.md).

**Kiểm tra cuối** (Task 12) gồm:

- Vitest 186 test (39 file);
- `cargo test --workspace` 340 test (2 test đo hiệu năng bỏ qua mặc định), kèm `lookup_under_50ms` (release, `--ignored`);
- lint, typecheck, prettier, `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`;
- `pnpm build` và `cargo build -p pos-studio`.

**Kiểm thử đầu-cuối trên trình duyệt** theo danh sách ở Task 12 bước 5 do người điều phối chạy riêng; kết quả ghi bổ sung khi có. Phần in thật (bước 13) chưa chạy được vì chưa có máy in nhiệt.

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29, F1–F8, K1–K12 và S1–S20 của kế hoạch M3 vẫn còn hiệu lực. Các mục S dưới đây **làm rõ hoặc thay đổi** mục S cùng số; mục B là quyết định mới. Mỗi dòng ghi kèm hậu quả nếu quyết định sai.

### Làm rõ / thay đổi S1–S20

1. **S1 — `LOT_EXPIRED` chỉ trả khi không còn tồn bán được** và có lô hết hạn bị bỏ qua. Mọi trường hợp thiếu khác là `STOCK_INSUFFICIENT` với `available_milli = SL yêu cầu − phần thiếu`. Field lỗi của dòng có tiền tố `lines[i].`.
   - _Nếu sai:_ client sẽ không tô "hết hạn" khi đơn lấy một phần lô hết hạn; khi đó trả thêm `expired_milli` trong `details`.
2. **S3 — Thanh toán bắt buộc ca mở** (`open_shift_id`). Phiếu thu bán hàng ghi `ref_type = 'invoice'`, `category = 'sale'` vào két ca. Hoàn tiền, huỷ hoá đơn, thu nợ dùng `cash::auto_source`; riêng trả hàng **trừ nợ** ghi `sale_returns.shift_id = NULL` (không đụng két).
3. **S4 — Giữ mã HD:** `invoice_qr` đọc mã của hoá đơn / mã đã giữ trước, chỉ khi chưa có mới gọi `next_code`. Thanh toán dùng `take_reserved_code` (mã đã giữ thắng mã mới).
4. **S7 — Ép `sale.discount` NULL về 0 trừ vai trò chủ.** Migration 0004 giữ nguyên value NULL ở vai trò `owner` vì actor chủ luôn là 100%. Mọi actor không phải `Actor::system` đều có `discount_max_pct = Some(_)`; thiếu quyền hoặc NULL thì `Some(0)`.
   - _Nếu sai:_ nếu sau này cho đổi vai trò chủ thành vai trò thường, phải ép value ở lúc đổi.
5. **S9 — Mã cân:** tem có khối lượng hoặc thành tiền bằng 0 bị từ chối (field `code`). Dòng cân ghi giá trên tem không sửa được đơn giá. Ô "Thử đọc mã cân" ở Cài đặt đọc **ngay trên máy khách** theo cài đặt đang nhập (cùng thuật toán `parse_scale`); nút "Tra trên máy chính" gọi `GET /sales/lookup` theo cài đặt **đã lưu**.
6. **S11 — Cấu hình máy in** có `GET|PUT /api/v1/settings/printer` (`PrinterConfigDto`: `kind` none/network/system, `paper` mm58/mm80, `copies` 1..=3, `auto_print`, `open_drawer`). Ai đăng nhập cũng đọc được cấu hình của thiết bị mình; lưu cần `system.settings`. Trên trình duyệt vẫn lưu được, còn In thử / Mở két / Xem trước bị tắt kèm dòng "Chỉ in được trong ứng dụng cài trên máy".
7. **S12 — `printers` 2.3** gửi job RAW qua spooler Windows: đã dựng và chạy lệnh liệt kê / gửi job trên Windows, **chưa thử với máy in nhiệt thật** (xem bảng việc chặn M7).
8. **S13 — Font đổi sang DejaVu Sans Condensed** (crate `dejavu` trên crates.io) thay cho Be Vietnam Pro, để không phải nhúng file font tải tay. Chỉ ảnh hưởng `pos-print/src/font.rs`.
   - _Nếu sai:_ chữ trên hoá đơn rộng / đậm khác ý; đổi font chỉ cần thay `include_bytes!`.
9. **S14 — Làm mới cache bằng `invalidateSales(qc)`** (`src/lib/api/invalidate.ts`) sau mọi thao tác bán hàng / quỹ / khách (thanh toán, trả, huỷ, thu nợ, mở / chốt ca, phiếu thu chi tay). Query key mới thuộc bán hàng phải thêm vào `SALES_KEYS`.
10. **S15 — Phiếu thu / chi tay** lập ở Sổ quỹ (`cash.entry`), có lựa chọn nguồn "Két ca đang mở của quầy này" (chỉ khi quầy có ca mở) hoặc "Quỹ cửa hàng", nội dung bắt buộc. Màn hình **chưa có ô chọn đối tượng** (khách / NCC) dù API nhận `partner_type` / `partner_id`.
11. **S20 — Chốt ca:** hộp chốt ca **không điền sẵn** tiền đếm được (bắt thu ngân đếm thật); chênh lệch tính ngay khi gõ (đỏ khi thiếu, xanh khi thừa); số nộp quỹ từ 0 tới tiền đếm, có nút "Nộp hết". Máy chính tính lại tiền phải có lúc chốt, nên số hiển thị có thể lệch nếu quầy khác vừa ghi phiếu vào ca.

### Quyết định mới

12. **B1 — Đăng nhập 3 pha** (`login_begin` đọc → `login_verify` chạy argon2 ngoài khoá → `login_finish` kiểm lại khoá / thu hồi). Đổi mật khẩu / PIN băm trong `blocking()` rồi gọi hàm `*_hashed`. Mật khẩu / PIN quá dài trả sai ngay, không chạy argon2. Đóng việc chặn M3 đầu tiên của M1.
13. **B2 — Cột cho phép NULL:** `invoices.cashier_id`, `shifts.opened_by`, `sale_returns.shift_id`; `invoices.shift_id` NOT NULL; `invoice_line_lots.ledger_id` không có FK. `cash_entries.created_by` thêm ở 0004 (phiếu cũ là NULL, sổ quỹ hiện trống cột Người lập).
14. **B3 — Sổ quỹ:** `ref_code` giải mã cho `invoice`, `sale_return`, `customer`, `shift`, `purchase_order`, `purchase_return`. Giao diện link bằng `cashRefLink` = `docLink` + `customer → /customers?id=` + `shift → /shifts?id=`.

- Thiếu `cash.view_all_shifts` thì chỉ xem được sổ của **ca đang mở trên quầy này** (ô Quỹ bị khoá); quầy chưa mở ca thì chỉ còn nút lập phiếu.
- Chọn một ca thì bỏ lọc ngày (ca tự giới hạn thời gian); mặc định lọc hôm nay. Các tổng thu / chi tính trên toàn bộ bộ lọc, số dư quỹ cửa hàng tính mọi thời điểm.

15. **B4 — Ca làm việc:** danh sách ca lọc theo `date(opened_at, 'localtime')`; `invoice_count` chỉ đếm hoá đơn `completed`. Chi tiết ca là ngăn kéo `/shifts?id=` (không có route riêng), có link `/invoices?shift_id=` và bảng phiếu của ca (thiếu quyền thì báo, không lỗi).
16. **B5 — Khách hàng:** tìm theo SĐT so tiền tố `phone_digits` khi gõ từ 3 chữ số, còn lại tìm chuỗi không dấu trong `search_text`. Excel thêm sheet `KhachHang`; dữ liệu mẫu có 20 khách (4 khách có nợ đầu kỳ). Thu nợ nhận `source` tường minh.
17. **B6 — Idempotent:** kiểm tra `id` đã có là bước đầu tiên trong transaction ghi, lần gửi lại không ghi gì. Phiếu trả hàng bán trả 201 khi mới, 200 khi gửi lại. `ids::is_uuid_v7` chỉ nhận dạng chữ thường có gạch nối; `uuid7.ts` sinh đúng dạng đó.
18. **B7 — Thứ tự ghi hoá đơn:** xuất kho trước, rồi ghi hoá đơn + dòng với `cost_value` cuối cùng, rồi `invoice_line_lots` theo thứ tự FEFO (mỗi phần lô có `ledger_id`). Lô không rõ âm được tra ra với tồn bán được âm, nằm cuối danh sách lô và không hiện ở Hạn dùng.
19. **B8 — Lý do lỗi hiện nguyên văn** (`reasonMessage`), ví dụ "huỷ phiếu trả TH… trước", "không đủ tồn để huỷ phiếu trả". Xem phiếu trả cần `sale.return` hoặc `sale.sell`.
20. **B9 — Màn bán hàng** `/pos` toàn màn hình ngoài `Layout`; tab hoá đơn chờ lưu ở `localStorage` (`pos.tabs.v1`). In sau thanh toán qua `printInvoice` (dùng lại cho in lại ở trang hoá đơn): chỉ mở két khi có tiền mặt và bật `open_drawer`, tự in khi bật `auto_print`; ngoài Tauri thì bỏ qua êm.
21. **B10 — Cài đặt Bán hàng** một form, một nút Lưu cho cả bán vượt tồn, mã cân, VietQR, hoá đơn in (`PUT /settings/sales` nhận nguyên DTO). VietQR để trống cả ba ô thì gửi `null` (tắt); chọn ngân hàng trong danh sách 10 ngân hàng (`banks.ts`) điền BIN, BIN lạ hiện "Ngân hàng khác". Tên chủ tài khoản đổi về in hoa không dấu **khi rời ô** (đổi lúc gõ sẽ phá bộ gõ Telex). Cả trang Cài đặt vẫn cần `system.settings`.
22. **B11 — Hiệu năng tra hàng:** `pos-server --seed-demo --force --perf-products <n>` dựng dữ liệu đo. Với 20.000 hàng, p95 tra hàng 127 µs ở core và khoảng 20 ms qua HTTP.

## Việc chặn các mốc sau

| Mốc    | Việc                                                                                                                                                                                                                                                                     | Lý do                                            |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------ |
| **M4** | Chưa có sự kiện WebSocket khi bán / trả / chốt ca (S14). Nhiều quầy cùng lúc thì quầy khác chỉ thấy số mới khi tự làm mới hoặc hết `staleTime` 30 giây (tồn kho, công nợ khách, sổ quỹ)                                                                                  | Bán nhiều quầy cần tồn và nợ gần thời gian thực  |
| **M4** | Device token của máy chính vẫn chỉ nằm trong localStorage của webview (việc chặn từ M1 chưa làm). Nay còn thêm khoá cấu hình máy in `printer.<device_id>` gắn với token đó: mất token là mất cả cấu hình in của quầy                                                     | Không tự khôi phục được khi mất dữ liệu WebView2 |
| **M6** | Dải mã vạch nội bộ `2xx` của spec 10 trùng tiền tố mã cân mặc định 20–29. M3 chỉ giảm rủi ro bằng cách ưu tiên mã vạch thật khi tra; M6 phải chọn dải riêng (vd. thu hẹp tiền tố mã cân về 20–24 và cấp mã nội bộ từ 25–29), kèm kiểm tra khi lưu cài đặt                | Tránh hàng in mã nội bộ bị đọc thành mã cân      |
| **M6** | In phiếu chốt ca và logo trên hoá đơn (S14) chưa làm                                                                                                                                                                                                                     | Thuộc phần Báo cáo                               |
| **M7** | Lưu file (xuất Excel, file mẫu) vẫn dùng `<a download>`; chưa thử trong vỏ Tauri (WebView2)                                                                                                                                                                              | Việc chặn từ M2 chưa làm                         |
| **M7** | In thật chưa thử trên phần cứng: khổ 58 / 80 mm, dấu tiếng Việt, quét lại mã vạch HD, lệnh mở két, spooler RAW với máy in Windows đã cài, đường lỗi `PRINTER_UNREACHABLE` (hoá đơn vẫn lưu). Ảnh xem trước ở Cài đặt chưa có mã QR (hoá đơn mẫu không dựng chuỗi VietQR) | Chưa có máy in nhiệt khi làm M3                  |

## Việc nhỏ để sau (không chặn)

- Phiếu thu / chi tay chưa chọn được đối tượng (khách / NCC) trên màn hình; API đã nhận `partner_type` / `partner_id`.
- Tiền phiếu nhập, trả NCC, trả nợ NCC vẫn vào quỹ cửa hàng (S16), chưa có lựa chọn nguồn.
- Sổ quỹ chưa lọc theo `category` trên màn hình (API đã có tham số).
- Script `pnpm check` chưa gồm prettier, `cargo fmt --check`, `--all-targets` của clippy và `pnpm build`; kiểm tra cuối M3 chạy tay các lệnh này.
- Đối chiếu số dư (`GET /api/v1/stock/verify`) vẫn chưa có màn hình (từ M2).
- `pnpm build` cảnh báo bundle JS lớn hơn 500 kB; chưa tách chunk theo route (không ảnh hưởng ứng dụng desktop chạy file cục bộ).

## Sửa lỗi review M3

Một commit `fix(sales): …` sửa 8 điểm review. Kiểm tra sau khi sửa: `cargo test --workspace` 347 test (2 bỏ qua mặc định), Vitest 193 test (39 file), cùng lint, typecheck, prettier, `cargo fmt --check`, clippy `--all-targets -D warnings`.

**Mã lỗi mới `PRICE_CHANGED`** (409, `CoreError::PriceChanged`, `details`: `expected_total`, `actual_total`; `vi.error.PRICE_CHANGED`). `CheckoutRequest` có thêm `expected_total` (VND). Màn bán hàng luôn gửi trường này; API vẫn để tuỳ chọn cho nơi gọi khác. Tổng khác tổng máy chính tính lại thì báo lỗi và không ghi gì. Gửi lại `id` đã có thì vẫn trả hoá đơn cũ, không so tổng.

1. **Giá đổi khi treo hoá đơn.** Quét lại hàng đã có trong tab thì lấy giá bán mới; đơn giá đã sửa tay vẫn giữ. Khi nhận `PRICE_CHANGED`, màn bán hàng tra lại giá từng dòng, trừ dòng tem cân ghi giá (`GET /sales/lookup?product_id&unit_id`). Dòng đổi giá được tô đỏ "Giá đã đổi: cũ → mới", kèm thông báo; tab mở khoá để thanh toán lại với cùng id tab.
2. **Lô không rõ của hàng theo lô** (`stock_lots.lot_id` NULL) giờ kiểm kho được. `StocktakeAdjust` với `LotRef::None` chỉ nhận khi hàng đã có dòng lô không rõ. Tồn hệ thống của dòng kiểm kho đó là tồn thật của lô (có thể âm), nên đếm 0 sẽ đưa về 0. Các kind không phải bán hàng / kiểm kho vẫn bị từ chối. Màn kiểm kho ghi "Không rõ lô (bán vượt tồn)".
3. **Trần giảm giá.** Giảm theo % chỉ cần `p ≤ trần`. Giảm bằng số tiền được tới `round_half_up(trần × tiền gốc / 100)`. Tổng giảm (dòng + cả đơn) được tới số lớn hơn giữa trần tính trên tổng tiền gốc và tổng trần của từng dòng. Nhờ vậy giảm đúng trần % trên nhiều dòng không bị chặn vì làm tròn. Máy chính (`cap_amount` / `cap_total`) và máy khách (`capAmount` / `withinCap`) dùng cùng quy tắc.
4. **Idempotent cho thu nợ khách và phiếu thu / chi tay.** `POST /customers/{id}/payments` và `POST /cash-entries` nhận `id` UUID v7 tuỳ chọn. Gửi lại `id` đã có thì trả 200 với `replayed: true` và không ghi gì. `id` đã dùng cho phiếu khác loại / khách khác thì lỗi field `id`. `CashEntryDto` có thêm `replayed`. Hộp thoại sinh `id` lúc mở; lỗi mạng / 5xx thì khoá ô và nút đổi thành "Thử lại", gửi lại đúng phiếu cũ.
5. **Khách đã xoá.** Không xoá được khách còn hoá đơn hoặc phiếu trả hàng chưa huỷ (lỗi field `id`). `add_customer_debt` ghi được cả cho khách đã xoá mềm, để huỷ chứng từ cũ không còn lỗi 404.
6. **Tổng sổ quỹ khi lọc "tất cả quỹ"** không còn tính phiếu `fund_transfer` (danh sách vẫn hiện các phiếu này). Lọc riêng `category=fund_transfer` thì vẫn tính.
7. **Số dư quỹ cửa hàng** chỉ trả cho người có `cash.view_all_shifts`; người khác không nhận trường này và giao diện ẩn ô số dư.
8. **Khoá tab bán hàng.** Tab đã từng "chưa rõ kết quả" (`wasUnknown`) vẫn khoá khi "Thử lại" gặp 401/403, kèm lời nhắc đăng nhập lại hoặc đổi sang thu ngân có quyền bán. Lỗi 4xx khác mở khoá như cũ, vì máy chính đã xét id. Người có `sale.cancel` thấy thêm nút "Bỏ hoá đơn này"; nút phải xác nhận, chỉ xoá tab trên quầy và nhắc kiểm tra ở mục Hoá đơn.
