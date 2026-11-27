# M2 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m2-kho`, đã merge vào `main` ở commit `a3d2a1f`. Kế hoạch gốc: [2026-11-27-m2-kho-excel.md](2026-11-27-m2-kho-excel.md).

**Kiểm tra cuối** gồm:

- Vitest 108 test;
- `cargo test --workspace` 236 test;
- lint, typecheck, prettier.

**Kiểm thử đầu-cuối trên trình duyệt** (dữ liệu `pnpm seed`), đã chạy:

- nhập 1,5 thùng;
- trả NCC;
- kiểm kho lệch −2 rồi cân bằng;
- xuất rồi nhập lại 219 hàng;
- đăng nhập `thu_kho` để kiểm đếm mù;
- gõ tay mã vạch thùng khi kiểm kho.

Toàn nhánh đã qua rà soát cuối, sửa một đợt (7 lỗi) rồi rà lại.

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29 và F1–F8 của M1 vẫn còn hiệu lực. Mỗi dòng dưới đây ghi kèm hậu quả nếu quyết định sai.

1. **K1 — "Chia hết" khi quy đổi đơn vị** nghĩa là `qty_milli * factor_milli` chia hết cho 1000, tức số lượng cơ bản là số nguyên phần nghìn.
   - Theo nghĩa này 0,35 lốc (factor 6000) ra 2,1 chai là **hợp lệ**. Kế hoạch ghi đây là lỗi, nhưng phép tính ra số phần nghìn nguyên. Giao diện làm theo backend.
   - _Nếu sai:_ thêm luật "đơn vị đếm được phải ra số nguyên đơn vị cơ bản" (cờ ở `product_units`).
2. **K2 — `purchase_orders.supplier_id` cho phép NULL** với phiếu nháp. Bắt buộc có NCC khi hoàn thành phiếu còn nợ.
3. **K3 — Chiết khấu phiếu nhập** cần `purchase.edit_cost`. Phần chia cho từng dòng không âm. Huỷ phiếu đảo đúng các dòng sổ gốc, kể cả `cost_adjust`.
4. **K4 — Giá trả NCC là tuỳ chọn.** Nếu thiếu giá thì lấy giá dòng phiếu nhập gốc (cùng hàng, cùng đơn vị), không có thì lấy `last_purchase_price` của đơn vị. Người không có `product.view_cost` không thấy và không gửi giá; hộp xác nhận nói rõ cách lấy giá.
   - _Nếu sai:_ thủ kho trả hàng sẽ theo giá mà họ không nhìn thấy. Khi đó chuyển việc định giá sang chủ duyệt.
5. **K5 — Huỷ phiếu trả** giữ nguyên `last_purchase_price`, không khôi phục giá cũ.
6. **K6 — Nhập Excel:**
   - Phân tích xlsx làm ngoài khoá DB.
   - Ghi NCC cần `partner.edit`.
   - Danh mục ghi theo đường dẫn `Cha > Con` để xuất rồi nhập lại không bị mơ hồ khi hai danh mục con trùng tên.
7. **K7 — Dữ liệu mẫu** nạp qua đúng `import::commit`. Chỉ chủ cửa hàng nạp được, và chỉ khi cửa hàng chưa có hàng hoá.
   - Hạn dùng là tương đối so với ngày nạp (−5 và +10 ngày).
   - Mã vạch là EAN-13 hợp lệ, không bắt đầu bằng 2 (2x dành cho mã cân nội bộ ở M3).
8. **K8 — `pnpm seed`:**
   - Ghi token thiết bị máy chính ra `.devdata/device-token.txt`. `vite.config.ts` đưa token vào `VITE_DEV_DEVICE_TOKEN`, và `main.tsx` chỉ áp dụng khi đó là token mới.
   - Seed lỗi giữa chừng thì xoá dữ liệu dở dang.
   - Chỉ dùng khi dev trên trình duyệt; trong Tauri không đọc file này.
9. **K9 — ProductPicker:** chuỗi 8–14 chữ số kèm Enter được tra như mã vạch, để quét hay gõ tay đều ra đúng đơn vị (thùng/lốc). Nếu không có mã vạch khớp thì chọn hàng đầu danh sách.
10. **K10 — Làm mới cache:** mọi thao tác đổi tồn, công nợ hay chứng từ kho đều gọi `invalidateInventory(qc)` trong `src/lib/api/invalidate.ts`. Thêm query key mới cho dữ liệu kho thì phải thêm vào danh sách ở đó.
11. **K11 — Tab Hạn dùng** hiển thị số lượng theo đơn vị lớn kèm lẻ như tab Tồn kho. API `/stock/expiring` trả thêm `base_unit` và `display_units`.
12. **K12 — Phiếu trả NCC** có trang danh sách (`/purchase-returns`) và trang chi tiết có nút huỷ. Thẻ kho và lịch sử công nợ NCC đều có link tới phiếu trả.

## Việc chặn các mốc sau

| Mốc    | Việc                                                                                                                                                                                                                                   | Lý do                         |
| ------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- |
| **M3** | `MovementKind` chưa có loại bán (`Sale`) hay trả hàng của khách. Xuất bán phải thêm loại mới và đi qua `inventory::ledger::post`, chọn lô theo FEFO                                                                                    | Giữ bất biến kho đã test ở M2 |
| **M3** | `cash_entries` chỉ được ghi từ chứng từ khác qua `cash::record`, chưa có API công khai và chưa gắn ca/két. M3 cần gắn bút toán vào ca, đồng thời giữ được các bút toán PC/PT cũ (không có ca)                                          | Sổ quỹ M2 không gắn với két   |
| **M7** | Lưu file (xuất Excel, file mẫu) đang dùng `<a download>` với blob URL. Trên trình duyệt đã chạy được; trong vỏ Tauri (WebView2) chưa thử. Nếu WebView2 không lưu được thì chuyển sang `tauri-plugin-dialog` kèm ghi file qua lệnh Rust | Chưa chạy bản Tauri trong M2  |

## Việc nhỏ để sau (không chặn)

- Đối chiếu số dư với sổ kho (`GET /api/v1/stock/verify`) mới có API, chưa có màn hình. Đưa vào màn kiểm tra toàn vẹn ở M7.
