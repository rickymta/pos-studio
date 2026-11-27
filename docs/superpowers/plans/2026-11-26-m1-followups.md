# M1 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m1-nen-mong`. Kế hoạch gốc: [2026-11-26-m1-nen-mong-hang-hoa.md](2026-11-26-m1-nen-mong-hang-hoa.md).

Kiểm tra cuối: `pnpm check` thoát với mã 0 (gồm 60 test Vitest và các bộ `cargo test` của pos-core, pos-api, pos-studio; clippy không cảnh báo). Toàn nhánh đã qua rà soát cuối, sau đó sửa một đợt và rà lại.

## Việc chặn các mốc sau (phải làm)

| Mốc                        | Việc                                                                                                                                                                                      | Lý do                                                                                                                                     |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| **M3**                     | Không chạy argon2 khi đang giữ mutex DB: lấy hash trong lúc giữ khoá, kiểm tra hash sau khi nhả khoá (`session.rs` login; `users.rs` hash mật khẩu/PIN)                                   | Một thiết bị đã ghép nối có thể đổi tên đăng nhập liên tục để giữ khoá DB, làm chậm cả quầy                                               |
| **M3**                     | `lookup_barcode` đang trả cả sản phẩm ngừng kinh doanh và đơn vị không bán; màn bán hàng phải từ chối các trường hợp này                                                                  | Tránh bán hàng đã ngừng                                                                                                                   |
| **M3**                     | Vai trò cũ có `sale.discount` với value NULL (chỉ có trong DB dev cũ) đang được hiểu là giảm giá không giới hạn; cần migration ép về một mức cụ thể                                       | Từ F3 trở đi không tạo được vai trò như vậy nữa, chỉ còn dữ liệu cũ                                                                       |
| **M4**                     | Device token của máy chính hiện chỉ nằm trong localStorage của webview. Cần để Rust giữ token (lưu ở `app_data_dir`, đọc qua lệnh Tauri) hoặc cho cấp lại token qua loopback              | Mất dữ liệu WebView2 (chép sang máy khác, reset profile) thì chủ không đăng nhập được trên chính máy chính, và không có cách tự khôi phục |
| **M4**                     | Viết test cho thiết bị bị thu hồi khi gọi `authenticate`, và cho phiên dùng khác thiết bị                                                                                                 | Viết cùng lúc với tính năng thu hồi thiết bị                                                                                              |
| **M4**                     | Khi tắt server mà hết thời gian chờ, tác vụ kết nối axum có thể vẫn giữ DB mở, khiến lần khởi động lại báo `SERVER_START_FAILED`; `validate_server_url` đang chấp nhận `http://[::1]junk` |                                                                                                                                           |
| **Trước bản cài đầu tiên** | Rà lại độ đầy đủ của OpenAPI (thiếu các response 409/401/429 trên một số route)                                                                                                           | Server Go ở Phase 2 sẽ làm theo hợp đồng này                                                                                              |

## Quyết định đã đưa ra trong lúc triển khai (người thực thi tự quyết)

Mỗi dòng ghi kèm hậu quả nếu quyết định sai.

1. **R1** — `Db::write_setup` để `pub` (ẩn khỏi tài liệu) để test ghi được trước khi setup. _Nếu sai:_ lộ thêm một API nhỏ, dễ thu hẹp lại.
2. **R2** — `store_id` lưu trong `settings`, key `store_id`. _Nếu sai:_ sửa một dòng migration.
3. **R3** — Khai báo đủ 30 quyền ngay từ Task 1. _Nếu sai:_ không ảnh hưởng gì.
4. **R4/R15/R17** — Các bảng cục bộ, không đồng bộ: `sessions`, `change_log`, `schema_migrations`, `doc_sequences`, `device_presence`, `login_attempts`, cùng các bảng FTS. _Nếu sai:_ cách đánh số chứng từ phải thiết kế lại ở Phase 2.
5. **R5** — Feature `testing` bật qua self dev-dependency. _Nếu sai:_ không ảnh hưởng gì.
6. **R6** — Dữ liệu mẫu cho test: `chu` / `thu_ngan` / `thu_kho`, mật khẩu `matkhau123`. _Nếu sai:_ chỉ ảnh hưởng test.
7. **R7/R12** — Không có cột `is_primary`; ảnh đại diện là ảnh xếp đầu theo `sort`. _Nếu sai:_ không ảnh hưởng gì.
8. **R8** — Icon tạm lấy từ curl-studio. _Nếu sai:_ thay icon sau.
9. **R10** — Trigger `change_log` chỉ gắn vào bảng có đủ `id` + `row_version` + `updated_by_device`. _Nếu sai:_ không ảnh hưởng gì.
10. **R13** — Vai trò chủ có `discount_max_pct = 100`. Phiên trượt hạn bằng cách cập nhật `expires_at`. Hàm tạo token tách ra `auth/token.rs`.
11. **R14** — Thêm cột `roles.code` (owner/cashier/warehouse). Không đổi được tên vai trò chủ; đổi được tên thu ngân và thủ kho.
12. **R16** — Được sửa thẳng `0001_init.sql` cho tới khi M1 phát hành. _Nếu sai:_ DB dev hiện có phải tạo lại.
13. **R17** — Sai 5 lần thì khoá 5 phút, tính theo cặp (thiết bị, tên đăng nhập), trả lỗi `LOGIN_LOCKED` (HTTP 429). Mật khẩu tối đa 128 ký tự, PIN tối đa 6. _Nếu sai:_ chỉnh lại ngưỡng.
14. **R18 + F1** — Người không phải chủ chỉ được cấp quyền, gán vai trò, và đặt lại mật khẩu/PIN hay khoá tài khoản cho người dùng nằm trong phạm vi quyền của chính mình. Mọi thao tác chạm tới chủ đều chỉ chủ làm được. _Nếu sai:_ quản lý ca thấy bị bó tay; khi đó cần nới quy tắc.
15. **R19** — `LOGIN_LOCKED` trả 429 kèm header `Retry-After`. `POST /setup` chỉ cần header phiên bản.
16. **R20** — Phân trang tìm hàng: khi có từ khoá thì dùng offset, khi không có thì dùng keyset. _Nếu sai:_ có thể lặp hoặc sót dòng khi dữ liệu thay đổi giữa hai trang.
17. **R21 + F2** — Không có quyền `product.edit_price` thì không được làm bất cứ thao tác nào làm đổi tiền khách trả: sửa giá, thêm/xoá đơn vị đang bán, bật cờ bán, đổi đơn vị bán mặc định, đổi hệ số quy đổi của đơn vị đang bán, chuyển mã vạch giữa các đơn vị. Thêm mã vạch mới vẫn được. _Nếu sai:_ thủ kho thấy bị chặn nhiều hơn mong đợi.
18. **R22** — `last_purchase_price` là `Option` (kế hoạch ghi `i64`); ghi giá nhập cần quyền `product.view_cost`, kiểm tra ngay ở lõi.
19. **R23** — Ảnh tối đa 40 MP, cạnh dài tối đa 10.000 px. Giải mã ảnh làm ngoài khoá DB.
20. **R24** — Tham số query được khai báo đúng là `in: query` trong OpenAPI.
21. **R25** — Tắt server có chờ (`shutdown_and_wait`); lệnh `set_mode` chạy async.
22. **R26** — Script chạy API khi dev là `pnpm dev:api`, vì `pnpm server` trùng lệnh có sẵn của pnpm.
23. **R27** — Tìm kiếm **không** tìm theo tên danh mục; muốn lọc theo danh mục thì dùng bộ lọc. _Nếu sai:_ thêm tên danh mục vào `search_text` bằng một migration.
24. **R28** — Trên sản phẩm đã có, được nhập giá bán cho một đơn vị mới chỉ dùng để nhập; giá này không có tác dụng khi chưa bật cờ bán.
25. **F3** — Quyền `sale.discount` bắt buộc kèm mức tối đa 0–100 (lỗi báo ở field `permissions`).
26. **F4** — Mở một DB có schema mới hơn ứng dụng thì báo `SCHEMA_TOO_NEW`.
27. **F5** — Node của HLC lấy 8 ký tự cuối của device id.
28. **F6** — `POST /setup` chỉ nhận từ loopback; máy khác trong LAN gọi sẽ bị 403 với `setup.local_only`.
29. **F7** — Gọi fsync file ảnh trước khi đổi tên.
30. **F8** — `authenticate` chỉ ghi DB tối đa mỗi 60 giây một lần, trong một transaction.

## Việc nhỏ để sau (đã phân loại, không chặn)

- **Test còn thiếu:**
  - Quyền âm cho NCC và danh mục.
  - Phân trang khi kết hợp từ khoá với con trỏ.
  - FTS cập nhật lại khi đổi tên sản phẩm.
  - Ảnh PNG/WebP bị cắt cụt.
  - Vòng đời server Tauri.
  - Bộ quét mã vạch: tháo listener khi unmount, gõ nhanh mà không có Enter.
- **API:**
  - 405 và các lỗi rejection mặc định của axum chưa trả JSON.
  - `get_store_info` nuốt lỗi DB.
  - Danh sách người dùng và vai trò bị truy vấn N+1.
- **Ảnh:**
  - Ảnh của sản phẩm đã xoá vẫn được phục vụ.
  - Thiếu header `nosniff`.
  - Chưa có bước dọn file mồ côi.
  - Chưa fsync thư mục cha sau khi đổi tên file.
- **Frontend:**
  - Lỗi định dạng: `formatVnd(-0.4)` ra `-0đ`, NaN chưa xử lý.
  - Body 200 không phải JSON làm ném `SyntaxError`.
  - Query kết nối dùng `QueryClient` mặc định (retry 3 lần).
  - Route mặc định luôn là `/products` dù người dùng không có quyền xem.
  - Thông báo trùng mã vạch có thể mất.
  - Lỗi từ server không được xoá sau khi sửa ô.
  - Trang Người dùng chưa cảnh báo khi người dùng tự khoá chính mình.
- **Tauri:**
  - Chưa chặn cổng 0.
  - Lỗi cũ còn hiện ở nhánh Keep.
  - File cấu hình hỏng bị bỏ qua mà không báo.
  - CSP đang mở `http:` và `https:`.
- **Lõi:**
  - Tái tạo trigger chưa nằm trong transaction.
  - `store_id` được parse bằng `trim_matches` thay vì JSON.
  - Bộ đếm HLC sẽ tràn nếu quá 99.999 lần ghi trong 1 ms (thực tế không xảy ra).
