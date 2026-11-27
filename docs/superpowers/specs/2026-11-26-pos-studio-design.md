# POS Studio — Thiết kế bản đầu (Phase 1)

> Trạng thái: bản thiết kế, chưa có mã. Ngày: 2026-11-26.
> Tên "POS Studio" và thư mục `H:\Work\pos-studio` là tên tạm, đặt theo họ các dự án Studio có sẵn.
> Ký hiệu: **[Đã chốt]** là quyết định của chủ dự án; **[Đề xuất]** là quyết định của người thiết kế, sửa được; **[Để builder]** là chi tiết người xây tự quyết.

## 1. Mục đích và lý do

Ứng dụng bán hàng (POS) cho **cửa hàng tạp hoá** có rất nhiều mặt hàng: quản lý ngành hàng, danh mục, nhà cung cấp, nhập kho, tồn kho, giá vốn, hình ảnh sản phẩm, quét mã vạch / QR khi nhập hàng và khi bán.

Mẫu tham khảo: **KiotViet bản bán lẻ** là mẫu chính về nghiệp vụ; iPOS tham khảo thêm ở độ nhanh của màn hình thu ngân (iPOS chủ yếu phục vụ F&B).

Dự án đi theo hai giai đoạn **[Đã chốt]**:

- **Phase 1 (tài liệu này):** ứng dụng client Tauri, dữ liệu lưu SQLite, chạy trên Windows / macOS / Linux, thêm Android cho nhập hàng và kiểm kho. Một cửa hàng, nhiều quầy trong mạng LAN.
- **Phase 2 (ngoài phạm vi):** server Go + PostgreSQL, đồng bộ dữ liệu, bản web.

Mọi quyết định ở Phase 1 phải để Phase 2 **không phải viết lại** nghiệp vụ hay giao diện.

**Đối tượng [Đã chốt]:** bắt đầu nhỏ (dùng thật ở vài cửa hàng do chủ dự án tự cài và hỗ trợ), về sau phát triển thành sản phẩm. Phase 1 không làm bản quyền / kích hoạt, nhưng giữ sẵn đường cho việc đó: mỗi cửa hàng có `store_id` (UUID), có trình cài đặt và kênh cập nhật (mục 5.4).

**Phase 2 [Đã chốt]:** **máy chính tại cửa hàng vẫn giữ lại**, cửa hàng vẫn bán được khi mất Internet; máy chính **đồng bộ hai chiều** với server Go. Vì vậy ngay từ Phase 1 dữ liệu phải chuẩn bị cho việc nhiều nơi cùng ghi (mục 6.1, 14).

## 2. Mục tiêu, không làm, và những điều coi là thất bại

### 2.1 Mục tiêu bản đầu

1. Bán hàng ở nhiều quầy cùng lúc, tồn kho dùng chung và luôn đúng theo thời gian thực.
2. Quản lý hàng hoá đầy đủ cho tạp hoá: ngành hàng → danh mục, nhiều đơn vị tính (đơn vị nhập / đơn vị bán), nhiều mã vạch, hình ảnh, lô và hạn sử dụng, hàng cân.
3. Nhập kho, trả hàng nhà cung cấp, kiểm kho, giá vốn bình quân gia quyền, công nợ nhà cung cấp.
4. Bán hàng nhanh bằng máy quét, nhiều hoá đơn chờ, tiền mặt / chuyển khoản VietQR, in hoá đơn nhiệt, trả hàng, ghi nợ khách.
5. Sổ quỹ, ca làm việc, báo cáo doanh thu / lợi nhuận gộp / tồn kho / hàng bán chạy.
6. Phân quyền chủ và nhân viên.
7. Điện thoại Android quét mã bằng camera để nhập hàng và kiểm kho.
8. Cấu trúc dữ liệu và API sẵn sàng cho đồng bộ ở Phase 2.

### 2.2 Không làm ở bản đầu

- Nhiều chi nhánh (bản đầu = **một cửa hàng, một máy chính**).
- Khuyến mãi theo chương trình (mua X tặng Y, giờ vàng), tích điểm khách hàng.
- Hoá đơn điện tử, kết nối sàn thương mại điện tử.
- Cân nối trực tiếp vào máy tính qua COM/USB **[Đề xuất — chủ dự án chưa phản hồi, giữ mặc định]**.
- Quầy phụ bán tiếp khi máy chính tắt **[Đã chốt: máy chính tắt thì quầy phụ dừng bán]**.
- Đồng bộ dữ liệu, server, bản web, iOS.
- Bán hàng trên Android (Android chỉ nhập hàng, kiểm kho, tra cứu).
- Kế toán đầy đủ (sổ cái, thuế), đa ngôn ngữ (chỉ tiếng Việt, nhưng gom chuỗi một chỗ).

### 2.3 Coi là thất bại dù vẫn "chạy được"

- **Thu ngân chậm hơn KiotViet:** quét mã đến lúc dòng hàng hiện ra quá ~150 ms ở quầy phụ qua LAN; thao tác bán thường ngày phải dùng chuột.
- **Sai tồn kho hoặc giá vốn:** một lần lệch không giải thích được là chủ hết tin số liệu.
- **Mất dữ liệu** khi máy chính hỏng / mất điện.
- **Nhân viên thấy hoặc sửa được thứ chủ đã chặn** (giá vốn, sửa giá, huỷ hoá đơn).
- **Bán trùng** một hoá đơn do mạng chập chờn rồi bấm lại.
- Thiết kế khiến Phase 2 phải đổi cấu trúc dữ liệu hay viết lại giao diện.

## 3. Ràng buộc

- **Công nghệ [Đã chốt]:** Rust + Tauri 2 + React + SQLite.
- **Khung dự án [Đề xuất]:** theo đúng các dự án Studio có sẵn của chủ dự án (curl-studio, mail-studio, dbstudio): Cargo workspace edition 2024, crate lõi không phụ thuộc Tauri, `src-tauri` mỏng, `unsafe_code = "forbid"`, clippy `all = warn`; React 19, TypeScript, Vite, Tailwind 4, Radix, lucide-react, Zustand, TanStack Query, TanStack Virtual, Vitest, pnpm; `rusqlite` bản `bundled`.
- **Nền tảng:** Windows 10/11 là chính; macOS và Linux (Ubuntu LTS) desktop; Android (API theo mức tối thiểu của Tauri 2, khuyến nghị Android 9+).
- **Mạng:** mọi thiết bị cùng một mạng LAN với máy chính. Không cần Internet để bán hàng.
- **Quy mô mục tiêu:** ~20.000 sản phẩm, ~50.000 mã vạch, ~500 hoá đơn/ngày, tối đa ~6 thiết bị đồng thời (4 quầy + 2 điện thoại). Dữ liệu vài năm vẫn mượt.

## 4. Các phương án đã cân nhắc

|                                                           | Mô tả                                                                                                                                                                                    | Được                                                                                                                                         | Mất                                                                                          |
| --------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| **A — Mọi giao diện đi qua HTTP/WebSocket** **[Đã chốt]** | Máy chính chạy server axum bọc lõi nghiệp vụ. Màn hình của chính máy chính (gọi `localhost`), quầy phụ và Android (gọi qua LAN) đều dùng một bộ API. Tauri chỉ lo việc gắn với thiết bị. | Một đường đi, một chỗ kiểm quyền, dễ kiểm thử. API là hợp đồng cho server Go ở Phase 2; bản web dùng lại giao diện React gần như nguyên vẹn. | Máy chính luôn mở cổng mạng; có thể phải cho phép qua tường lửa lần đầu.                     |
| B — Máy chính gọi thẳng lệnh Tauri, quầy phụ qua HTTP     | Chung lõi và bộ xử lý lệnh, hai đường truyền.                                                                                                                                            | Cửa hàng một quầy không cần mở cổng; nhanh hơn chút.                                                                                         | Hai đường gọi + hai đường sự kiện phải giữ khớp; lỗi "máy chính đúng, quầy phụ sai" khó lần. |
| C — Nghiệp vụ ở React, Rust chỉ đọc ghi SQLite            | —                                                                                                                                                                                        | Viết nhanh lúc đầu.                                                                                                                          | Không có chỗ kiểm quyền cho quầy phụ; Phase 2 viết lại nghiệp vụ. **Đã loại.**               |

Các cách chia sẻ dữ liệu nhiều quầy khi chưa có server cũng đã cân nhắc: (1) một máy chính giữ SQLite **[Đã chốt]**; (2) mỗi quầy một SQLite tự đồng bộ ngang hàng — loại vì phải giải quyết xung đột tồn kho, gần như làm Phase 2 sớm; (3) chỉ một quầy — loại vì không đáp ứng nhu cầu; đặt file SQLite trên thư mục chia sẻ — loại vì dễ hỏng dữ liệu.

## 5. Kiến trúc

### 5.1 Sơ đồ

```mermaid
flowchart LR
    subgraph MAIN["Máy chính (desktop)"]
        UI1["React UI"] -->|HTTP/WS localhost| API
        API["pos-api (axum)<br/>auth, quyền, DTO, sự kiện"] --> CORE["pos-core<br/>nghiệp vụ + SQLite"]
        CORE --> DB[(pos.db<br/>WAL)]
        CORE --> IMG[/images/]
        BK["Sao lưu định kỳ"] --> DB
        SH1["src-tauri: in ấn, file, sao lưu"]
    end
    subgraph SUB["Quầy phụ (desktop)"]
        UI2["React UI"] --> SH2["src-tauri: in ấn"]
    end
    subgraph AND["Android"]
        UI3["React UI (giao diện nhỏ)"] --> SH3["src-tauri: camera quét mã"]
    end
    UI2 -->|HTTP/WS qua LAN| API
    UI3 -->|HTTP/WS qua LAN| API
```

### 5.2 Cấu trúc thư mục [Đề xuất]

```
pos-studio/
  Cargo.toml                 # workspace
  crates/
    pos-core/                # nghiệp vụ + lưu trữ SQLite, KHÔNG phụ thuộc Tauri/axum
    pos-api/                 # router axum, auth, DTO, WebSocket, sinh OpenAPI
  src-tauri/                 # vỏ Tauri: chọn chế độ, khởi động server khi là máy chính,
                             # in ấn, camera, chọn file, sao lưu; mDNS
  src/                       # React (một codebase cho desktop và Android)
  contract/                  # openapi.json + kiểu TypeScript sinh tự động
  docs/
```

Nguyên tắc (giống dbstudio):

1. `pos-core` không biết đến HTTP hay Tauri; test bằng SQLite trong bộ nhớ.
2. `pos-api` là nơi **duy nhất** kiểm tra đăng nhập và quyền.
3. `src-tauri` mỏng: không có nghiệp vụ.
4. Giao diện React chỉ nói chuyện với dữ liệu qua `lib/api` (HTTP + WS) và với thiết bị qua `lib/native` (lệnh Tauri). Không gọi SQLite trực tiếp.

### 5.3 Chế độ thiết bị

Một bản cài, ba chế độ, chọn ở lần chạy đầu và đổi được trong Cài đặt (cần quyền chủ):

| Chế độ               | Nền tảng | Chạy server | Màn hình có                                  |
| -------------------- | -------- | ----------- | -------------------------------------------- |
| **Máy chính**        | desktop  | có          | tất cả                                       |
| **Quầy phụ**         | desktop  | không       | tất cả (theo quyền người đăng nhập)          |
| **Thiết bị di động** | Android  | không       | đăng nhập, nhập hàng, kiểm kho, tra cứu hàng |

**Khởi động máy chính:** mở `pos.db` (bật WAL, `foreign_keys=ON`, `busy_timeout`), chạy migration, khởi động axum lắng nghe `0.0.0.0:<cổng>` (mặc định một cổng cố định, đổi được **[Để builder chọn số]**), quảng bá mDNS dịch vụ `_posstudio._tcp`. Giao diện React **đóng gói sẵn trong mỗi bản cài** (không do axum phục vụ); trên máy chính, giao diện đặt địa chỉ API là `http://127.0.0.1:<cổng>`. Lần chạy đầu: tạo cửa hàng (sinh `store_id`), tài khoản chủ.

Ngoài ba chế độ trên, một quầy phụ có thể được bật thêm vai trò **máy dự phòng** (mục 11.2).

**Kết nối quầy phụ / Android:**

1. Tìm máy chính qua mDNS, hoặc nhập IP:cổng bằng tay.
2. Máy chính bấm "Thêm thiết bị" → hiện **mã ghép nối 6 số**, hết hạn sau 5 phút.
3. Thiết bị gửi mã + tên thiết bị + loại thiết bị → nhận **device token** (chuỗi ngẫu nhiên dài, máy chính chỉ lưu hash). Token lưu trên thiết bị.
4. Mọi request sau đó mang device token. Chủ xem danh sách thiết bị và **thu hồi** được; thiết bị bị thu hồi nhận sự kiện và bị đẩy về màn hình ghép nối.

**Mất kết nối:** client theo dõi WebSocket + heartbeat. Mất kết nối → banner "Mất kết nối máy chính", khoá thao tác ghi (bán, nhập, kiểm), tự kết nối lại. Hoá đơn đang soạn dở không mất (xem 7.6).

**Bảo mật đường truyền [Đề xuất]:** Phase 1 dùng HTTP thường trong LAN cùng device token + phiên đăng nhập. Lý do: webview không chấp nhận chứng chỉ tự ký, còn ghim chứng chỉ qua lớp Rust làm phức tạp thêm mọi request. Rủi ro (nghe lén trong LAN) được ghi nhận ở mục 13; HTTPS đến cùng Phase 2.

### 5.4 Cài đặt, cập nhật và tương thích phiên bản [Đề xuất]

- Trình cài đặt từ Tauri bundler: Windows (NSIS/MSI), macOS (dmg), Linux (AppImage/deb), Android (APK cài tay). Ký số khi có chứng chỉ, không bắt buộc ở Phase 1.
- `tauri-plugin-updater` trỏ tới một địa chỉ phát hành cấu hình được (ví dụ GitHub Releases); kiểm tra cập nhật khi có Internet, người dùng bấm để cập nhật. Không có Internet thì cài bản mới bằng tay.
- **Bắt tay phiên bản:** mỗi request / kết nối WS gửi phiên bản ứng dụng và phiên bản API. Máy chính từ chối thiết bị khác **phiên bản API** với thông báo "Cần cập nhật ứng dụng trên thiết bị này lên bản X". Quy trình: cập nhật máy chính trước, rồi các thiết bị khác. Không cố giữ tương thích ngược giữa các phiên bản API ở Phase 1.

### 5.5 Đăng nhập và phân quyền

- **Người dùng:** tên đăng nhập + mật khẩu (băm Argon2). Tuỳ chọn thêm **mã PIN 4–6 số** để đổi ca / đăng nhập nhanh ở quầy **[Đề xuất]**.
- **Phiên:** token ngẫu nhiên, lưu hash trong bảng `sessions`, gắn với thiết bị; hết hạn sau thời gian không dùng (mặc định 12 giờ). Request cần **cả** device token và session token.
- **Vai trò:** dựng sẵn **Chủ cửa hàng** (mọi quyền, không xoá được), **Thu ngân**, **Thủ kho**. Chủ tạo thêm vai trò bằng cách tích chọn quyền.
- **Danh sách quyền [Đề xuất, builder bổ sung khi cần]:**

| Nhóm             | Quyền                                                                                          |
| ---------------- | ---------------------------------------------------------------------------------------------- |
| Hàng hoá         | xem, tạo/sửa, xoá, **xem giá vốn**, **sửa giá bán**, nhập Excel                                |
| Nhập kho         | tạo phiếu nhập, hoàn thành phiếu nhập, trả hàng NCC, sửa giá nhập                              |
| Kiểm kho         | đếm, **cân bằng kho** (áp chênh lệch)                                                          |
| Bán hàng         | bán, **giảm giá** (kèm mức tối đa %), bán khi hết tồn, trả hàng, **huỷ hoá đơn**, ghi nợ khách |
| Khách hàng / NCC | xem, tạo/sửa, thu/trả nợ                                                                       |
| Sổ quỹ / ca      | mở/chốt ca của mình, xem ca của người khác, tạo phiếu thu/chi                                  |
| Báo cáo          | xem báo cáo bán hàng, **xem báo cáo lợi nhuận**                                                |
| Hệ thống         | cài đặt, người dùng & vai trò, thiết bị, sao lưu & khôi phục                                   |

- **Kiểm ở đâu:** `pos-api` kiểm mọi request. DTO trả về **lọc trường** theo quyền: không có quyền "xem giá vốn" thì API không trả giá vốn, không chỉ là giao diện ẩn đi.
- **Nhật ký thao tác nhạy cảm (`audit_log`):** sửa giá bán, giảm giá vượt ngưỡng, huỷ hoá đơn, cân bằng kho, sửa / xoá hàng, đổi quyền, khôi phục sao lưu — ai, lúc nào, trên thiết bị nào, giá trị trước / sau.

## 6. Dữ liệu

### 6.1 Quy ước chung [Đề xuất]

- **Khoá chính:** UUID v7, lưu `TEXT` (dễ đọc, map thẳng sang `uuid` của PostgreSQL).
- **Cột chung** ở mọi bảng nghiệp vụ: `id`, `created_at`, `updated_at` (UTC, ISO-8601 có mili-giây), `deleted_at` (xoá mềm). Chứng từ đã hoàn thành **không bao giờ sửa / xoá**, chỉ huỷ bằng bút toán đảo.
- **Tiền:** `INTEGER` VND, không phần lẻ.
- **Số lượng:** `INTEGER` theo **phần nghìn của đơn vị cơ bản** (`qty_milli`). 1 chai = 1000; 0,35 kg = 350 (đơn vị cơ bản kg). Hàng thường cũng dùng phần nghìn để mọi phép tính dùng chung một kiểu.
- **Hệ số quy đổi:** `factor_milli` = số phần nghìn đơn vị cơ bản trong một đơn vị. Chai = 1000, lốc 6 = 6000, thùng 24 = 24000.
- **Mã chứng từ hiển thị:** tiền tố + số tăng dần, ví dụ `HD000123` (hoá đơn), `PN000045` (phiếu nhập), `TH` (trả hàng bán), `TN` (trả NCC), `KK` (kiểm kho), `PT`/`PC` (phiếu thu/chi). Máy chính cấp số, bảng `doc_sequences`. Phase 2 sẽ cần thêm mã thiết bị vào số — **[Để builder]** chừa chỗ.
- **Chuẩn bị cho nhiều nơi cùng ghi (Phase 2 đồng bộ hai chiều):**
  - Mọi bảng nghiệp vụ có `store_id` và `row_version` — một **đồng hồ logic lai (HLC)** dạng chuỗi so sánh được, sinh ở nơi ghi, kèm `updated_by_device`. Phase 2 dùng để gộp dữ liệu danh mục (sản phẩm, giá, khách…) theo nguyên tắc ghi sau thắng **theo từng trường** **[Đề xuất, chốt ở Phase 2]**.
  - **Chứng từ và sổ phát sinh chỉ thêm, không sửa** → gộp giữa các nơi chỉ là hợp hai tập; số dư dựng lại từ sổ.
  - Bảng `change_log(seq INTEGER PK AUTOINCREMENT, table_name, row_id, op, changed_fields_json, row_version, changed_at, device_id)`, ghi bằng **trigger SQLite** trên mọi bảng nghiệp vụ để không sót. Phase 1 dùng nó cho **máy dự phòng** (11.2); Phase 2 dùng cho đồng bộ server.
- **Migration:** đánh số, chạy khi máy chính khởi động, sao lưu tự động trước khi chạy migration.
- **Tìm kiếm:** cột `search_text` = tên + mã hàng + mã vạch, bỏ dấu, chữ thường, **đổi `đ` → `d`** (FTS5 `unicode61` không tách được `đ`); bảng ảo FTS5 trên cột này, tìm theo tiền tố. Mã vạch tra bằng chỉ mục thường (khớp chính xác).

### 6.2 Các bảng chính

Chỉ liệt kê cột quan trọng; cột chung ở 6.1 ngầm có.

**Hệ thống**

- `settings(key, value_json)` — thông tin cửa hàng, máy in theo thiết bị, VietQR, định dạng mã cân, ngưỡng hạn dùng, cho phép bán khi hết tồn, chặn bán hàng hết hạn, sao lưu…
- `users(username, display_name, password_hash, pin_hash?, role_id, active)`
- `roles(name, is_builtin)`, `role_permissions(role_id, permission, value?)` — `value` dùng cho quyền có tham số (mức giảm giá tối đa).
- `devices(name, kind[main|counter|mobile], token_hash, last_seen_at, revoked_at)`
- `sessions(user_id, device_id, token_hash, expires_at)`
- `audit_log(...)`, `change_log(...)`, `doc_sequences(prefix, next_value)`

**Hàng hoá**

- `industries(name, sort)` — ngành hàng.
- `categories(industry_id, parent_id?, name, sort)` — danh mục, có thể lồng cấp dưới một ngành.
- `suppliers(code, name, phone, address, tax_code?, note, debt_balance)`
- `products(sku, name, search_text, category_id, brand?, base_unit, track_lot, is_weighed, scale_plu?, min_stock_milli, description, active)`
  - `track_lot`: bật theo dõi lô / hạn dùng.
  - `is_weighed`: hàng cân; `scale_plu` là mã hàng in trong tem cân (duy nhất).
- `product_units(product_id, name, factor_milli, sale_price, last_purchase_price, for_purchase, for_sale, is_default_purchase, is_default_sale, sort)`
  - Đơn vị cơ bản cũng là một dòng với `factor_milli = 1000`.
  - Mỗi sản phẩm đúng một đơn vị mặc định nhập và một mặc định bán.
- `product_barcodes(barcode UNIQUE, product_id, unit_id)` — một đơn vị có thể có nhiều mã vạch (nhiều nhà sản xuất / mã cũ).
- `product_images(product_id, file_name, sort)` — ảnh lưu ở thư mục dữ liệu máy chính.

**Kho**

- `lots(product_id, lot_no?, expiry_date, created_at)` — duy nhất theo (product_id, lot_no, expiry_date).
- `stock_ledger(product_id, lot_id?, qty_delta_milli, value_delta, kind, ref_type, ref_id, ref_line_id, user_id, device_id, created_at)` — **nguồn sự thật**. `kind` ∈ `opening, purchase, purchase_return, sale, sale_return, sale_cancel, stocktake_adjust`.
- `stock_lots(product_id, lot_id?, qty_milli)` — số dư theo lô (`lot_id` NULL = hàng không theo lô, hoặc phần "không rõ lô").
- `product_cost(product_id, qty_milli, value, last_unit_cost)` — tổng tồn và tổng giá trị để tính giá vốn bình quân (xem 7.1).
- Hai bảng số dư được cập nhật **trong cùng giao dịch** với `stock_ledger`; có lệnh kiểm tra / dựng lại số dư từ sổ.

**Nhập / trả / kiểm**

- `purchase_orders(code, supplier_id, status[draft|completed|cancelled], subtotal, discount, total, paid, debt, note, created_by, completed_at)`
- `purchase_order_lines(order_id, product_id, unit_id, qty_milli, unit_price, discount, line_total, lot_no?, expiry_date?)` — `qty_milli` tính theo **đơn vị của dòng**.
- `purchase_returns` + `purchase_return_lines(…, lot_id?)`
- `stocktakes(code, status[counting|balanced|cancelled], scope_note, created_by, balanced_at)`
- `stocktake_lines(stocktake_id, product_id, lot_id?, counted_qty_milli, counted_at, system_qty_at_count_milli)` — xem 7.5.

**Bán hàng**

- `customers(code, name, phone, address, note, debt_balance)`
- `invoices(code, customer_id?, shift_id, device_id, cashier_id, subtotal, discount, total, paid_cash, paid_transfer, change_amount, debt_amount, status[completed|cancelled], note, created_at)`
- `invoice_lines(invoice_id, product_id, unit_id, qty_milli, unit_price, discount, line_total, cost_value)` — `cost_value` = giá vốn của dòng, chốt lúc bán.
- `invoice_line_lots(line_id, lot_id?, qty_milli_base)` — lô đã trừ cho dòng.
- `sale_returns(code, invoice_id, customer_id?, total, refund_cash, refund_debt, …)` + `sale_return_lines(…)`

**Tiền**

- `shifts(device_id, opened_by, closed_by?, opened_at, opening_cash, closed_at?, expected_cash, counted_cash, diff, handed_to_store_fund, note)` — ca theo két của quầy (7.6)
- `cash_entries(code, kind[receipt|payment], method[cash|transfer], amount, category, ref_type?, ref_id?, partner_type?, partner_id?, shift_id?, note)` — sổ quỹ; `shift_id` NULL = quỹ cửa hàng. Bán hàng, nhập hàng, thu nợ, trả nợ tự sinh dòng; thu / chi khác nhập tay.
- `customer_debt_ledger(customer_id, delta, ref_type, ref_id)`, `supplier_debt_ledger(supplier_id, delta, ref_type, ref_id)` — số dư cache ở `customers.debt_balance` / `suppliers.debt_balance`, cập nhật cùng giao dịch.

## 7. Quy tắc nghiệp vụ

### 7.1 Giá vốn bình quân gia quyền [Đã chốt phương pháp; cách lưu là Đề xuất]

Lưu **tổng tồn** (`qty_milli`) và **tổng giá trị** (`value`) mỗi sản phẩm, không lưu giá vốn đơn vị dạng số lẻ → không trôi số do làm tròn.

- **Nhập hàng:** `qty += q`, `value += giá trị dòng sau chiết khấu` (chiết khấu cả phiếu phân bổ theo tỉ lệ giá trị dòng; phần dư làm tròn dồn vào dòng cuối).
- **Bán hàng (tồn > 0 và đủ):** `cost = round(value × q / qty)`, `value -= cost`, `qty -= q`. Ghi `cost` vào `invoice_lines.cost_value`.
- **Giá vốn đơn vị để hiển thị** = `value / qty` (theo đơn vị cơ bản), nhân `factor` để ra theo thùng/lốc.
- `last_unit_cost` cập nhật mỗi khi tồn > 0, dùng khi tồn ≤ 0.
- **Bán khi hết tồn** (cài đặt, mặc định **cho phép kèm cảnh báo** **[Đề xuất]**, có quyền riêng): phần thiếu tính giá vốn theo `last_unit_cost`, tồn được phép âm. Khi nhập hàng về lúc tồn âm: phần bù âm lấy theo giá nhập mới, phần còn lại vào `value`. **[Để builder]** viết công thức chính xác và test các ca biên, nhưng phải giữ bất biến: `value` không âm khi `qty` ≥ 0, và tổng `cost_value` + `value` cuối = tổng giá trị nhập.
- **Trả hàng NCC:** trừ tồn theo giá vốn bình quân hiện tại (giá vốn đơn vị không đổi); công nợ / tiền NCC giảm theo **giá trả** trên phiếu.
- **Khách trả hàng:** nhập lại kho với giá vốn **đúng bằng phần `cost_value` của dòng gốc** theo tỉ lệ số lượng trả.
- **Kiểm kho:** chênh lệch dương / âm áp theo giá vốn bình quân hiện tại.
- **Huỷ hoá đơn / phiếu nhập:** sinh bút toán đảo đúng các dòng sổ gốc. Điều kiện huỷ **[Đề xuất]**:
  - Hoá đơn đã có phiếu trả hàng → phải huỷ phiếu trả trước.
  - Phiếu nhập: chỉ huỷ được khi tồn hiện tại (theo từng lô với hàng theo lô) còn đủ để trừ lại số đã nhập, và phiếu chưa có phiếu trả NCC tham chiếu; nếu không đủ, báo rõ lý do, chủ xử lý bằng trả hàng NCC hoặc kiểm kho.
  - Không giới hạn thời gian; cần quyền huỷ và ghi `audit_log`.

### 7.2 Đơn vị tính [Đã chốt]

- Mỗi sản phẩm có **một đơn vị cơ bản** (nhỏ nhất: chai, lọ, hộp, gói, gam/kg…). Tồn kho và giá vốn luôn theo đơn vị cơ bản.
- **Không giới hạn số đơn vị quy đổi** (lốc, thùng, kiện…). Mỗi đơn vị có mã vạch riêng, giá bán riêng, giá nhập gần nhất, cờ **dùng để nhập** / **dùng để bán**, và chọn được đơn vị **mặc định nhập** / **mặc định bán**.
- Quét mã vạch của đơn vị nào → dòng nhận đúng đơn vị đó (quét mã thùng = 1 thùng). Gõ tìm theo tên → dùng đơn vị mặc định của màn hình (nhập hoặc bán).
- Mỗi dòng trên phiếu nhập / hoá đơn có ô chọn đơn vị (chỉ các đơn vị có cờ phù hợp); đổi đơn vị thì đơn giá đổi theo giá của đơn vị đó.
- Không có thao tác "mở thùng". Hiển thị tồn dạng dễ đọc theo đơn vị lớn nhất có cờ bán/nhập: "9 thùng 18 chai".
- Giá nhập gần nhất của đơn vị cập nhật khi hoàn thành phiếu nhập; giá bán **không** tự đổi theo giá nhập.

### 7.3 Lô và hạn sử dụng [Đã chốt]

- Bật theo từng sản phẩm (`track_lot`).
- **Nhập hàng:** dòng của sản phẩm theo lô bắt buộc **hạn sử dụng**, số lô không bắt buộc. Cùng sản phẩm hai hạn dùng khác nhau = hai dòng.
- **Bán: tự trừ lô hết hạn sớm nhất trước (FEFO)**, thu ngân không chọn lô. Một dòng có thể trừ nhiều lô (`invoice_line_lots`).
- Hàng đã hết hạn: theo cài đặt **chặn bán** hoặc **chỉ cảnh báo** (mặc định chặn **[Đề xuất]**). Lô hết hạn bị bỏ qua khi FEFO nếu chặn bán.
- Không đủ tồn trong các lô và cho phép bán khi hết tồn → phần thiếu ghi vào lô "không rõ" (`lot_id` NULL).
- **Cảnh báo:** danh sách sắp hết hạn (ngưỡng mặc định 30 ngày, chỉnh được) và đã hết hạn; hiện ở trang tổng quan.
- **Kiểm kho, trả NCC** làm theo từng lô. **Khách trả hàng** nhập lại đúng các lô đã trừ.
- Giá vốn **không** tách theo lô (7.1).

### 7.4 Hàng cân [Đã chốt; loại cân là Đề xuất]

- Sản phẩm `is_weighed`, đơn vị cơ bản thường là kg; số lượng lẻ đến phần nghìn (gam).
- **Tem mã vạch từ cân điện tử:** EAN-13 tiền tố cấu hình được (mặc định 20–29). Cài đặt định dạng: độ dài mã hàng (PLU), loại giá trị (**trọng lượng** hoặc **thành tiền**), độ dài và số chữ số thập phân. Kiểm tra số kiểm tra EAN-13.
  - Loại trọng lượng: số lượng = giá trị đọc được.
  - Loại thành tiền: số lượng = thành tiền ÷ đơn giá; thành tiền dòng giữ đúng số trên tem.
  - Quét ra mã cân nhưng không thấy PLU → báo lỗi rõ, cho tìm hàng tay.
- **Cân thường:** chọn hàng rồi gõ số ký.
- Nhập hàng cân dùng chung cơ chế đơn vị tính (ví dụ bao 25 kg).

### 7.5 Nhập hàng, trả NCC, kiểm kho

- **Phiếu nhập:** lưu nháp, nhiều thiết bị (kể cả Android) cùng thêm dòng vào một phiếu nháp. Hoàn thành → ghi sổ kho, cập nhật giá vốn, giá nhập gần nhất, công nợ NCC (`debt = total - paid`), sinh phiếu chi nếu có trả tiền. Phiếu đã hoàn thành chỉ huỷ (có quyền), không sửa.
- **Trả NCC:** chọn NCC (tuỳ chọn tham chiếu phiếu nhập), chọn lô với hàng theo lô; giảm công nợ hoặc thu tiền.
- **Kiểm kho:** tạo phiếu (có thể giới hạn theo danh mục), một hay nhiều thiết bị quét — mỗi lần quét **cộng dồn** số đếm vào dòng (sản phẩm, lô); sửa tay được. Hàng không có trong phiếu không bị đụng tới.
  - **Cửa hàng vẫn bán trong lúc kiểm [Đề xuất]:** mỗi dòng ghi `counted_at` (lần đếm gần nhất) và tồn hệ thống tại thời điểm đó. Khi **cân bằng kho** (quyền riêng), chênh lệch của dòng = số đếm − tồn hệ thống **tại lúc đếm** (tính từ sổ phát sinh), rồi áp chênh lệch đó vào tồn hiện tại. Nhờ vậy hàng bán ra giữa lúc đếm và lúc cân bằng không bị tính thành lệch kho.

### 7.6 Bán hàng

- **Hoá đơn chờ:** nhiều tab trên mỗi quầy. Tab đang soạn **lưu cục bộ trên thiết bị** (bền qua tắt ứng dụng), chưa đụng tồn kho **[Đề xuất]**. Khi thanh toán, server kiểm tra lại giá, tồn, quyền.
- **Chống bán trùng:** client sinh UUID v7 cho hoá đơn ngay khi mở tab; request thanh toán mang id này. Server gặp id đã tồn tại thì trả lại hoá đơn cũ, không tạo mới (idempotent).
- **Giảm giá:** theo dòng hoặc cả đơn, theo % hoặc số tiền, giới hạn bởi quyền.
- **Thanh toán:** tiền mặt (tính tiền thối, gợi ý mệnh giá), chuyển khoản, kết hợp; phần còn thiếu ghi **nợ khách** (bắt buộc chọn khách, cần quyền).
- **VietQR:** cài đặt ngân hàng (BIN), số tài khoản, tên. Tạo chuỗi QR theo chuẩn VietQR/EMVCo có số tiền và nội dung = mã hoá đơn, hiện trên màn hình thu ngân. Thu ngân **tự xác nhận** đã nhận tiền (không tích hợp API ngân hàng ở bản đầu).
- **Trả hàng:** tìm hoá đơn gốc (quét mã trên hoá đơn in, hoặc tìm), chọn dòng & số lượng trả (không vượt đã mua trừ đã trả), hoàn tiền hoặc trừ nợ.
- **Huỷ hoá đơn:** quyền riêng, ghi `audit_log`, đảo sổ kho / quỹ / nợ.
- **Ca theo két tiền của quầy [Đã chốt]:**
  - Mỗi quầy (thiết bị) có tối đa một ca đang mở. Ca mở bằng tiền đầu ca; **nhiều thu ngân thay nhau bán trong cùng một ca** (đăng nhập nhanh bằng PIN), mỗi hoá đơn vẫn ghi người bán.
  - Chốt ca: nhập tiền đếm được, hệ thống tính tiền mặt dự kiến (đầu ca + thu tiền mặt − chi tiền mặt từ két) và chênh lệch; tuỳ chọn **nộp tiền về quỹ cửa hàng**; in phiếu chốt ca. Bảng `shifts` đổi `user_id` thành `opened_by` / `closed_by`.
  - **Tiền ngoài quầy [Đề xuất]:** có một **quỹ cửa hàng** (két chính / tiền của chủ). Phiếu thu / chi làm ở nơi không có ca mở (trả tiền NCC ở máy chính, thu nợ khách tại kho…) ghi vào quỹ cửa hàng (`shift_id` NULL). Khi tạo phiếu ở quầy có ca mở, người dùng chọn nguồn: két quầy hay quỹ cửa hàng.

### 7.7 Khách hàng, công nợ, sổ quỹ

- Khách: mã, tên, SĐT (tìm nhanh theo SĐT ở quầy), địa chỉ, ghi chú, công nợ hiện tại, lịch sử mua & nợ.
- Thu nợ khách / trả nợ NCC: phiếu thu / chi gắn đối tác, giảm số dư nợ.
- Sổ quỹ tách tiền mặt và chuyển khoản; lọc theo ngày, ca, loại.

### 7.8 Báo cáo

Theo khoảng ngày, lọc theo ca / nhân viên / quầy / danh mục:

- **Doanh thu:** tổng bán, trả hàng, giảm giá, doanh thu thuần, theo phương thức thanh toán.
- **Lợi nhuận gộp** (quyền riêng): doanh thu thuần − giá vốn (`cost_value`, trừ phần trả lại).
- **Hàng bán chạy:** theo số lượng và doanh thu.
- **Tồn kho:** số lượng, giá trị tồn (quyền giá vốn), hàng dưới mức tối thiểu, hàng sắp / đã hết hạn.
- **Công nợ:** khách và NCC.
- **Chốt ca.**
- Xuất Excel cho mọi báo cáo.

### 7.9 Hình ảnh

- Tải lên từ desktop (chọn file) hoặc chụp bằng camera Android; nhiều ảnh mỗi sản phẩm, một ảnh đại diện.
- Server thu nhỏ về tối đa 1024 px và tạo ảnh thumbnail 256 px, lưu WebP hoặc JPEG trong `images/` cạnh `pos.db`.
- Phục vụ qua `GET /api/v1/images/{id}` **không cần đăng nhập** (ảnh sản phẩm không nhạy cảm, và thẻ `<img>` không gắn được header) **[Đề xuất]**.
- Ảnh nằm trong bản sao lưu.

### 7.10 Nhập / xuất Excel

- Tải file mẫu `.xlsx`. Dữ liệu ban đầu nhập được khi bắt đầu dùng **[Đề xuất]**:
  - danh mục hàng (sản phẩm, đơn vị, mã vạch, giá, danh mục);
  - **tồn đầu kỳ** kèm giá vốn, tách theo lô / hạn dùng với hàng theo lô (ghi sổ `opening`);
  - khách hàng và nhà cung cấp kèm **công nợ đầu kỳ**.
- Nhập thẳng file xuất của KiotViet: không làm ở Phase 1, để khi thành sản phẩm.
- Bước **xem trước** liệt kê lỗi theo dòng; khớp theo mã hàng (`sku`): có thì cập nhật, chưa có thì tạo mới; chạy trong một giao dịch.
- Xuất danh sách hàng và báo cáo ra `.xlsx`.
- **Thứ tự làm [Đã chốt 2026-11-26]:** nhập Excel làm trọn một lần ở M2, sau khi đã có bảng kho, lô và công nợ NCC. Phần khách hàng kèm công nợ đầu kỳ thêm vào cùng cơ chế ở M3, khi có bảng khách hàng.

### 7.11 Dữ liệu mẫu [Đã chốt 2026-11-26: file Excel mẫu + nút nạp]

- **Một cơ chế duy nhất:** dữ liệu mẫu là một file `.xlsx` theo đúng mẫu nhập Excel ở 7.10, và được nạp bằng chính bộ nhập Excel đó. File này vừa là dữ liệu demo, vừa là ví dụ điền mẫu cho người dùng.
- **Nguồn dữ liệu:** lưu trong repo ở dạng đọc được (ví dụ CSV hoặc JSON theo từng sheet). Một script sinh ra file `.xlsx`, và file này được nhúng sẵn vào bản build **[Đề xuất]**.
- **Nội dung tối thiểu:**
  - khoảng 6 ngành hàng, 25 danh mục, 8 nhà cung cấp, 200 sản phẩm tạp hoá phổ biến;
  - đủ các trường hợp: nhiều đơn vị quy đổi (lon / lốc / thùng), hàng theo lô có hạn dùng (sữa, bánh; có lô sắp hết hạn và lô đã hết hạn để thấy cảnh báo), hàng cân có PLU (gạo, thịt), hàng có tồn dưới mức tối thiểu;
  - tồn đầu kỳ kèm giá vốn, và một vài NCC có công nợ đầu kỳ;
  - mã vạch là EAN-13 hợp lệ (đúng số kiểm tra), không trùng tiền tố mã cân 20–29.
- **Nút "Nạp dữ liệu mẫu"** trong Cài đặt:
  - chỉ chủ cửa hàng dùng được;
  - chỉ bật khi cửa hàng **chưa có sản phẩm nào**, để không trộn dữ liệu demo vào dữ liệu thật;
  - hỏi xác nhận trước khi nạp, nạp xong hiện bảng tóm tắt;
  - **không** tạo tài khoản người dùng.
- **Lệnh dev `pnpm seed`:** tạo một thư mục dữ liệu dev mới, gồm cửa hàng "Tạp hoá Mẫu", tài khoản chủ và hai nhân viên demo (thu ngân, thủ kho) với mật khẩu dev, rồi nạp file mẫu. Lệnh từ chối chạy nếu thư mục đã có dữ liệu, trừ khi truyền `--force`. Dùng cho phát triển và chụp ảnh màn hình.

## 8. API

- REST JSON dưới `/api/v1`, WebSocket `/api/v1/events`.
- **Hợp đồng máy đọc được:** sinh `contract/openapi.json` từ code Rust (ví dụ `utoipa`) và kiểu TypeScript cho frontend (ví dụ `ts-rs`/`specta`) — **[Để builder chọn thư viện]**, nhưng hợp đồng phải được commit và kiểm tra trong CI, vì **server Go ở Phase 2 sẽ hiện thực đúng hợp đồng này**.
- **Lỗi:** `{ code, message, details? }` với `code` ổn định (`STOCK_INSUFFICIENT`, `PERMISSION_DENIED`, `LOT_EXPIRED`, `DUPLICATE_BARCODE`…), `message` tiếng Việt để hiện thẳng.
- **Danh sách** có phân trang con trỏ, tìm, lọc, sắp xếp.
- **Ghi:** các thao tác tạo chứng từ nhận id do client sinh (idempotent).
- **Sự kiện WS:** `product.changed`, `price.changed`, `stock.changed` (kèm danh sách product_id), `purchase.changed`, `stocktake.changed`, `settings.changed`, `device.revoked`, `session.revoked`, `server.shutdown`. Client dùng sự kiện để làm mới cache TanStack Query; không đẩy cả dữ liệu.
- **Tra mã vạch** có endpoint riêng tối ưu: mã vạch → (sản phẩm, đơn vị, giá, tồn, ảnh thumbnail) trong một lần gọi; xử lý cả mã cân.
- CORS cho phép origin của webview Tauri trên mọi nền tảng.

## 9. Giao diện

### 9.1 Chung

- Tiếng Việt; số tiền `1.234.000đ`, ngày `dd/MM/yyyy`; chuỗi gom một chỗ.
- Desktop tối thiểu 1366×768, tối ưu 1920×1080. Có chế độ sáng / tối **[Đề xuất]**.
- Danh sách dài dùng virtual scroll.
- **Máy quét USB** (giả lập bàn phím): bộ nghe toàn cục nhận chuỗi phím rất nhanh kết thúc bằng Enter là "quét mã", kể cả khi con trỏ không ở ô tìm kiếm, trên màn hình bán hàng, nhập hàng, kiểm kho.
- Mẫu giao diện tham khảo bố cục KiotViet bán lẻ; thiết kế hình ảnh cụ thể **[Để builder]**, nhưng màn hình bán hàng phải thoả mục 2.3.

### 9.2 Desktop

- **Bán hàng** (toàn màn hình, ưu tiên bàn phím): ô tìm / quét luôn sẵn; tab hoá đơn chờ; bảng dòng hàng (sửa số lượng, đơn vị, giá theo quyền, giảm giá); khung khách hàng; khung thanh toán. Phím tắt: F2 tìm hàng, F3 tìm khách, F4 giảm giá đơn, F9 thanh toán, Ctrl+T hoá đơn mới, Ctrl+1…9 đổi tab, Esc huỷ thao tác **[Đề xuất, có thể đổi]**.
- **Tổng quan:** doanh thu hôm nay, hàng sắp hết, sắp hết hạn, ca đang mở.
- **Hàng hoá:** danh sách + bộ lọc (ngành, danh mục, còn/hết hàng, theo lô); form sản phẩm có các thẻ: thông tin, đơn vị & mã vạch & giá, ảnh, tồn theo lô, lịch sử kho (thẻ kho).
- **Ngành hàng & danh mục**, **Nhà cung cấp**, **Khách hàng**.
- **Nhập hàng**, **Trả hàng NCC**, **Kiểm kho**, **Tồn kho & hạn dùng**.
- **Hoá đơn** (tra cứu, in lại, trả hàng, huỷ), **Sổ quỹ**, **Ca làm việc**, **Báo cáo**.
- **Cài đặt:** cửa hàng (tên, địa chỉ, SĐT, logo trên hoá đơn), máy in của thiết bị này, mẫu hoá đơn, VietQR, mã cân, hạn dùng, bán khi hết tồn, người dùng & vai trò, thiết bị, sao lưu & khôi phục, chế độ thiết bị.

### 9.3 Android

- Đăng nhập (PIN), chọn việc:
  - **Nhập hàng:** chọn / tạo phiếu nhập nháp → quét liên tục bằng camera → mỗi lần quét hiện thẻ: tên, ảnh, đơn vị (theo mã quét), số lượng, giá nhập (theo quyền), hạn dùng / số lô nếu theo lô → thêm vào phiếu. Hoàn thành phiếu cần quyền.
  - **Kiểm kho:** chọn phiếu kiểm → quét → cộng dồn số đếm (sửa được); hàng theo lô chọn lô hoặc nhập hạn dùng.
  - **Tra cứu:** quét → tên, ảnh, giá bán các đơn vị, tồn theo lô.
  - **Chụp ảnh sản phẩm.**
- Quét bằng camera qua plugin chính thức `tauri-plugin-barcode-scanner` (EAN-8/13, UPC, Code128, QR) **[Đề xuất]**; có rung / âm báo khi quét được, chống quét trùng liên tiếp.

## 10. In ấn

- In xảy ra **trên thiết bị có máy in** (mỗi quầy một máy in), qua lệnh Tauri; nội dung lấy từ API.
- **Hoá đơn nhiệt 58/80 mm, in im lặng** (không hiện hộp thoại). Do nhiều máy in nhiệt giá rẻ không có bảng mã tiếng Việt, **dựng hoá đơn thành ảnh** (font tiếng Việt nhúng sẵn) rồi gửi lệnh ESC/POS raster **[Đề xuất]**. Kết nối tối thiểu: máy in mạng (TCP 9100) và máy in đã cài trong Windows (gửi dữ liệu thô qua spooler). macOS / Linux qua CUPS raw. **[Để builder]** chọn crate cho từng đường; giữ `unsafe_code = "forbid"` ở crate của dự án.
- Tuỳ chọn mở két tiền qua lệnh ESC/POS khi thanh toán tiền mặt.
- **Mẫu hoá đơn:** logo, tên / địa chỉ / SĐT cửa hàng, mã hoá đơn (kèm mã vạch để trả hàng), thu ngân, dòng hàng (tên, SL, đơn vị, đơn giá, thành tiền), giảm giá, tổng, đã trả, tiền thối, nợ, QR chuyển khoản tuỳ chọn, lời chào cuối.
- **Tem mã vạch:** chọn sản phẩm / đơn vị + số tem → tạo trang in (khổ tem cấu hình: 1, 2, 3 tem / hàng, kích thước) → in qua **hộp thoại in của hệ điều hành** **[Đề xuất]**. Hàng chưa có mã thì sinh mã nội bộ (EAN-13 tiền tố 2xx không trùng mã cân) **[Để builder]**.
- In phiếu nhập, phiếu chốt ca: khổ nhiệt hoặc A4 qua hộp thoại.

## 11. Sao lưu và an toàn dữ liệu

Yêu cầu **[Đã chốt]:** ổ cứng máy chính hỏng hẳn thì **gần như không mất dữ liệu**. Vì vậy ngoài sao lưu định kỳ có thêm **máy dự phòng** chạy bản sao liên tục. Đây là một phần việc riêng trong kế hoạch.

### 11.1 Sao lưu định kỳ

- **Tự sao lưu** khi chốt ca và hằng ngày (giờ cấu hình), dùng SQLite online backup API, kèm thư mục ảnh; giữ N bản gần nhất (mặc định 30) ở thư mục cấu hình được (ổ khác, USB).
- **Sao lưu tay** và **khôi phục** trong Cài đặt (quyền chủ): khôi phục sẽ ngắt mọi thiết bị, thay dữ liệu, khởi động lại server; luôn sao lưu bản hiện tại trước khi khôi phục.
- SQLite chế độ WAL, `synchronous=FULL` cho an toàn khi mất điện **[Đề xuất]**.
- Kiểm tra toàn vẹn (`PRAGMA integrity_check` + đối chiếu số dư với sổ kho) chạy được từ Cài đặt.

### 11.2 Máy dự phòng (bản sao liên tục) [Đề xuất cách làm]

- Chủ chọn **một quầy phụ desktop** làm máy dự phòng. Máy này giữ một file SQLite bản sao đầy đủ + thư mục ảnh, vẫn bán hàng bình thường như quầy phụ (bán vẫn đi qua máy chính).
- **Cơ chế:** máy dự phòng kéo liên tục `change_log` từ máy chính theo `seq` (qua WebSocket, có xác nhận), lấy trạng thái hiện tại của các dòng thay đổi và ghi vào bản sao theo đúng thứ tự, cùng ảnh mới. Bản sao không cho ghi trực tiếp. Độ trễ mục tiêu: vài giây.
- Bán hàng **không chờ** máy dự phòng xác nhận (máy dự phòng tắt thì máy chính vẫn bán); máy chính hiển thị trạng thái và độ trễ bản sao, cảnh báo khi bản sao chậm quá ngưỡng hoặc mất kết nối quá lâu.
- **Nâng làm máy chính:** khi máy chính hỏng, chủ bấm "Nâng làm máy chính" trên máy dự phòng (quyền chủ, xác nhận hai bước). Máy dự phòng chuyển sang chế độ máy chính với bản sao; vì bảng `devices` / `users` cũng được sao, các quầy khác tìm lại qua mDNS hoặc nhập IP mới mà **không cần ghép nối lại**. Máy chính cũ nếu sống lại phải được cài lại làm quầy phụ (không cho hai máy chính cùng chạy: máy chính khởi động kiểm tra mDNS, thấy máy chính khác cùng `store_id` thì dừng và báo).
- Cơ chế này cũng là bản tập dượt cho đồng bộ Phase 2 (dùng chung `change_log`).

## 12. Kiểm thử

- **`pos-core` (nhiều nhất):** giá vốn bình quân (cả tồn âm, trả hàng, huỷ), FEFO, quy đổi đơn vị, phân tích mã cân, chuỗi VietQR, công nợ, mã chứng từ, idempotent — SQLite trong bộ nhớ.
- **`pos-api`:** kiểm quyền từng endpoint (đặc biệt lọc giá vốn), ghép nối thiết bị, thu hồi, sự kiện WS.
- **Frontend (Vitest):** nhận diện máy quét bàn phím, định dạng tiền / số lượng, tính tiền thối, logic giỏ hàng.
- **Kiểm thử tay theo danh sách:** máy quét USB, máy in nhiệt, quầy phụ qua LAN, Android quét camera, mất kết nối / kết nối lại, mất điện máy chính.
- **Hiệu năng:** dữ liệu mẫu 20.000 sản phẩm; tra mã vạch < 50 ms ở server; quét → hiện dòng < 150 ms ở quầy phụ.

## 13. Rủi ro đã biết

| Rủi ro                                                      | Giảm thiểu                                                                                           |
| ----------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| Máy chính hỏng / tắt → cả cửa hàng dừng bán                 | Đã chấp nhận ở Phase 1; máy dự phòng nâng lên thay trong vài phút; sao lưu tự động; khuyến nghị UPS. |
| Hai máy cùng tự nhận là máy chính sau khi nâng máy dự phòng | Kiểm tra trùng `store_id` qua mDNS khi khởi động; máy chính cũ phải cài lại làm quầy phụ.            |
| HTTP thường trong LAN có thể bị nghe lén                    | Device token + phiên; chỉ mạng nội bộ; HTTPS ở Phase 2.                                              |
| Tường lửa Windows chặn cổng                                 | Hướng dẫn ở lần chạy đầu; trình cài đặt thêm luật tường lửa nếu được.                                |
| Máy in nhiệt rất đa dạng                                    | In dạng ảnh raster; danh sách máy in đã thử.                                                         |
| Camera Android đọc mã vạch nhỏ / mờ chậm                    | Thử trên máy tầm trung; luôn có ô nhập mã tay.                                                       |
| mDNS bị router chặn                                         | Luôn có nhập IP tay; hiện IP:cổng trên máy chính.                                                    |

## 14. Sẵn sàng cho Phase 2

Phase 1 phải để lại:

- ID UUID v7, `store_id`, `updated_at`, `deleted_at`, `row_version` (HLC), `change_log` có danh sách trường thay đổi trên mọi bảng nghiệp vụ.
- Chứng từ và sổ phát sinh chỉ thêm, không sửa (gộp = hợp tập).
- Tồn kho là sổ phát sinh; số dư dựng lại được từ sổ.
- Hợp đồng API (OpenAPI) là nguồn chuẩn; frontend chỉ phụ thuộc hợp đồng, đổi `baseUrl` là chạy với server khác.
- `device_id` trên mọi chứng từ và dòng sổ.
- Mã chứng từ chừa chỗ cho phân biệt nơi sinh.

## 15. Phần để lại cho người xây

- Thư viện cụ thể: mDNS, sinh OpenAPI / kiểu TS, Argon2, xử lý ảnh, đọc / ghi Excel, in ESC/POS và raw printing từng nền tảng, router frontend.
- Số cổng mặc định, tên dịch vụ mDNS cuối cùng.
- Thiết kế hình ảnh chi tiết các màn hình (theo bố cục 9.x).
- Công thức chi tiết giá vốn khi tồn âm (giữ các bất biến ở 7.1).
- Định dạng mã nội bộ cho hàng không có mã vạch.
- Thứ tự xây dựng (sẽ có trong kế hoạch triển khai).
