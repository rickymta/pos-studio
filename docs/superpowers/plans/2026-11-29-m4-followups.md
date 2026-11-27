# M4 — Quyết định đã đưa ra và việc còn tồn

Nhánh `feature/m4-nhieu-quay` (worktree `.claude/worktrees/m4-nhieu-quay`), chưa merge. Kế hoạch gốc: [2026-11-28-m4-nhieu-quay.md](2026-11-28-m4-nhieu-quay.md).

**Kiểm tra cuối** (Task 11 bước 1, sau khi sửa lỗi review) gồm:

- Vitest 265 test (50 file);
- `cargo test --workspace` 423 test (3 test bỏ qua mặc định), kèm `lookup_under_50ms` (release, `--ignored`) và `cargo test -p pos-api --test discovery -- --ignored` (quảng bá → tìm thấy qua mDNS trên máy dev Windows: đạt);
- lint, typecheck, `prettier --check --end-of-line auto .`, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -D warnings`;
- `pnpm build` (vẫn cảnh báo bundle > 500 kB) và `cargo build -p pos-studio`;
- `pnpm gen:contract` không tạo diff.

**Kiểm thử đầu-cuối trên trình duyệt** do người điều phối chạy (Task 11 bước 2–5, một phần):

- ghép nối quầy bằng mã 6 số;
- đổi tên hàng trên máy chính → quầy thấy ngay;
- quầy bán được hoá đơn `HD000001`;
- tắt API → banner đỏ và màn bán hàng khoá ghi; bật lại → tự nối lại;
- thu hồi → quầy về màn ghép nối kèm dòng "đã bị thu hồi".

Mẹo dev: muốn chạy hai quầy trong **một** trình duyệt thì dùng hai origin `http://localhost:1420` và `http://127.0.0.1:1420` (localStorage tách theo origin). Vite phải lắng nghe `127.0.0.1` (`pnpm dev --host 127.0.0.1`), nếu không origin thứ hai không mở được.

Chưa chạy: nhập sai mã 5 lần trên màn hình, luồng `PRICE_CHANGED` giữa hai quầy, khoá tài khoản đang đăng nhập ở quầy, ghi đè `pos.devApiVersion`, máy chính "khác cửa hàng" ở cổng 47616, kết thúc cứng `pos-server` (banner trong ≤ 25 s). Toàn bộ bước 6 (Tauri / LAN thật: `device.json`, xoá `EBWebView`, tìm qua mDNS giữa hai máy, đổi IP, đóng / mở lại máy chính, chặn multicast) chưa chạy vì cần hai máy thật.

## Quyết định đã đưa ra trong lúc triển khai

Các quyết định R1–R29, F1–F8, K1–K12, S1–S20, B1–B11 và N1–N22 của kế hoạch M4 vẫn còn hiệu lực. Các mục N dưới đây **làm rõ hoặc thay đổi** mục N cùng số; mục P là quyết định mới. Mỗi dòng ghi kèm hậu quả nếu quyết định sai.

### Làm rõ / thay đổi N1–N22

1. **N1 — Đếm lần nhập sai mã:**
   - `auth::devices::pair` đếm lần sai trên kết nối autocommit, trước `db.write`, nên lần sai được giữ lại dù request lỗi;
   - route `POST /devices/pair` đếm và ghi trong **một** closure `state.db`, để hai request đoán mã song song không đếm lẫn nhau;
   - trước khi thiết lập cửa hàng, `pair` trả `SETUP_REQUIRED`;
   - lấy mã không cần giao diện: `pos-server --print-pairing-code` (không dùng chung với `--seed-demo`).
2. **N2 — Ghép lại** giữ `device_id`, bỏ `revoked_at`, xoá phiên và các mã ghép lại cũ. Ghép lại vào thiết bị đã biến mất trả `NOT_FOUND`.
   - **Thay đổi sau review:** "Ghép lại" một thiết bị **chưa thu hồi** phải xác nhận trước, vì máy đang dùng tên đó bị ngắt ngay.
   - Máy cũ nhận `DEVICE_UNKNOWN` ở request kế tiếp (P1). Khi đó nó tự về màn ghép nối, không còn kẹt ở màn đăng nhập.
3. **N3 — Token do Rust giữ:**
   - `src-tauri/src/credentials.rs` ghi `<app_data_dir>/device.json` gồm `{device_token, device_id, store_id}`;
   - `ServerHandle::ensure_main_token(saved)` cấp lại token cho **cùng** `device_id` khi token mất hoặc sai (`pos_core::auth::devices::main_device_for_token`). `get_connection` là lệnh async và chạy bước này mỗi lần gọi;
   - giao diện nạp `ConnectionInfo.device_token` vào phiên (`loadConnection`) và gọi `saveDeviceCredentials` sau khi thiết lập cửa hàng và sau khi ghép nối.
4. **N4 — Thu hồi** xoá phiên và các mã ghép lại, giữ nguyên ca đang mở.
5. **N5 — Sự kiện từ `change_log`:**
   - `Db` gom sự kiện vào hộp thư: `take_events`, `take_overflowed`, tối đa `MAX_OUTBOX = 1000`. Tràn hộp thư thì phát `resync`;
   - `AppState::db` lấy sự kiện ra ngay trong lúc giữ khoá và phát sau khi nhả khoá. Việc này chạy cả khi closure lỗi sau một lần ghi đã commit;
   - một sự kiện mang tối đa 200 id (`MAX_EVENT_IDS`). Quá số đó, hoặc có id không tra được, thì đặt `truncated`;
   - `origin_device_id` lấy từ actor đã ghi.
   - **Ngoại lệ sau review:** hiện diện không có trong `change_log`, nên hub tự phát sự kiện (P3).
6. **N6 — Có 16 `EventKind`** (`pos_core::events::EventKind::ALL`), cùng các tin điều khiển. Có test quét `sqlite_master`: mọi bảng đồng bộ đều có kind hoặc nằm trong `IGNORED_TABLES`.
7. **N7 — Mã đóng WS:**

   | Mã   | Ý nghĩa                                                                                                                      |
   | ---- | ---------------------------------------------------------------------------------------------------------------------------- |
   | 4400 | không gửi `hello` trong 5 s, hoặc `hello` hỏng                                                                               |
   | 4401 | phiên sai / hết hạn / thuộc thiết bị khác, kèm `session.revoked`                                                             |
   | 4403 | thiết bị bị thu hồi, kèm `device.revoked`                                                                                    |
   | 4404 | **mới (review):** token thiết bị không khớp thiết bị nào, không có tin kèm. Trước đây là 4401 trơn, client coi như hết phiên |
   | 4409 | `API_VERSION_MISMATCH`, `details` gồm `server` và `server_app_version`                                                       |
   | 1001 | máy chính tắt, kèm `server.shutdown`                                                                                         |

   `api_version` được kiểm trước `hello`; thiếu tham số này cũng coi là lệch phiên bản. Route WS có danh sách ngoại lệ `WEBSOCKET` trong `headers.rs`.

8. **N8 — Nhịp tim:** `heartbeat` 10 s, Ping 15 s, 2 Ping không có Pong thì bỏ kết nối; client coi là mất sau 25 s im lặng (`SILENCE_MS`).
9. **N9 — Kết nối lại:** **thay đổi sau review:** `resync` phát cả ở lần `ready` **đầu tiên** nếu trước đó đã nối hỏng ít nhất một lần. Trước đây các query lỗi / cũ trong lúc chờ không được làm mới.
10. **N10 — Khoá ghi**, hai thay đổi sau review:
    - `POST /auth/login` và `POST /auth/logout` không bị khoá: người dùng phải đăng xuất / đổi ca được khi kênh sự kiện rớt. Đổi mật khẩu vẫn bị khoá;
    - `Gate` chỉ thay giao diện bằng màn "không kết nối được" khi **chưa từng** đọc được `/health` (`data === undefined`). Lần hỏi lại chạy nền mà lỗi (đổi cửa sổ, làm mới cache) giữ nguyên màn hình và hoá đơn đang soạn, để banner + khoá ghi lo phần còn lại.
11. **N11 — mDNS:**
    - dùng `mdns-sd 0.22` và `if-addrs 0.15`, feature `discovery`;
    - bật bằng `ServerConfig.advertise`: vỏ Tauri đặt `true`, test để `false`, dòng lệnh dùng `pos-server --mdns`;
    - `PairingCodeDto.addresses` lấy từ `lan_addresses(port)`.
    - Đã kiểm chứng `mdns-sd` chạy cạnh dịch vụ mDNS của Windows trên một máy (test `--ignored`). Hai máy thật chưa thử.
12. **N12 — Tự tìm lại máy chính:** **thay đổi sau review:** thấy cùng `store_id` thôi chưa đủ. `store_id` là công khai (TXT mDNS, `/health`), nên máy nào cũng quảng bá được "cùng cửa hàng".
    - Vỏ chỉ lưu địa chỉ mới khi máy ở đó **chứng minh biết token của thiết bị** mà quầy không phải gửi token (P2).
    - Không chứng minh được thì giữ địa chỉ cũ, và quầy vẫn báo mất kết nối.
13. **N13 — Bắt tay phiên bản:**
    - `X-Pos-App-Version` chỉ được ghi vào `device_presence` lúc WS `hello` và lúc đăng nhập, không ghi ở mọi request;
    - `IncompatiblePage` dùng `serverApp` từ `details.server_app_version`.
14. **N14 — `/health`** không có `store_id` trước khi thiết lập cửa hàng. `/auth/me` có thêm `device {id, name, kind}`.
15. **N15 — Quầy trên trình duyệt:** ngoài hai profile trình duyệt, chạy được hai origin `localhost` / `127.0.0.1` trong cùng một profile (xem mẹo dev ở trên).
16. **N16 — Lối thoát ở màn đăng nhập:** **thay đổi sau review:** màn đăng nhập của quầy phụ có thêm "Đổi máy chính / ghép nối lại".
    - Nút phải xác nhận. Nó chỉ xoá token của thiết bị này (giữ địa chỉ máy chính) rồi về màn ghép nối; ở đó có "Đổi máy chính".
    - Màn "không kết nối được" vẫn chỉ có "Thử lại" và "Tìm lại máy chính".
    - _Nếu sai:_ thu ngân lỡ tay bỏ ghép nối thì phải nhờ chủ tạo mã mới. Dòng thiết bị trên máy chính vẫn còn, nên chủ "Ghép lại" vào đúng dòng đó.
17. **N18 — Tắt server:**
    - `Db::close()` / `is_closed()`; `AppState::db` trả 503 `SERVER_SHUTTING_DOWN` khi đang tắt (kiểm lại sau khi lấy khoá);
    - thứ tự: đặt `closing` → `hub.shutdown` + `wait_idle` → graceful → hết hạn thì `abort` → đóng DB;
    - bước chờ khoá DB **không có trần cứng**, chỉ ghi log `SERVER_STOP_TIMEOUT`.
18. **N19 — Online:** `DeviceDto.online` lấy từ hub. **Thay đổi sau review:** trạng thái online / offline đổi thì hub phát `device.changed` (P3), nên trang Thiết bị tự cập nhật.
19. **N20 — Phát hiện sớm hơn:** ngoài `DEVICE_REVOKED`, màn đăng nhập giờ nhận cả `DEVICE_UNKNOWN` (P1) rồi về màn ghép nối.
20. **N21 / N22** làm như kế hoạch:
    - "Quên máy chính" ở mục "Thiết bị này" xoá `pos.tabs.v1` sau khi xác nhận;
    - `EventsBridge` gộp key trong 150 ms (`FLUSH_MS`);
    - sau 3 lần nối hỏng liên tiếp (`REDISCOVER_AFTER`), quầy Tauri gọi `rediscover_server` một lần.

### Quyết định mới

21. **P1 — `DEVICE_UNKNOWN` (401)** là mã lỗi chỉ có ở tầng API, không thêm `CoreError`.
    - Đăng nhập trả mã này khi không tìm thấy thiết bị theo token. Trước đây `UNAUTHENTICATED` của bước tìm thiết bị lẫn với lỗi phiên.
    - Route có phiên (`Auth`) chỉ tra thêm `device_for_token` **trên đường lỗi**, nên đường nóng không thêm truy vấn.
    - Client xử lý:
      - quầy phụ: xoá token (vỏ + phiên, `markDeviceUnknown`), về màn ghép nối kèm lời giải thích;
      - máy chính: chỉ bỏ phiên và đọc lại kết nối, vì vỏ tự cấp lại token máy chính (N3).
    - _Nếu sai:_ một client cũ không biết mã này coi nó như lỗi thường (vẫn kẹt như trước), không hỏng thêm.
22. **P2 — `POST /api/v1/devices/prove {device_id, nonce}`** chỉ cần header phiên bản.
    - Máy chính trả `proof = HMAC-SHA256(key = token_hash, "pos-studio/device-proof/v1\n{device_id}\n{nonce}\n{Host}")`. `token_hash` là SHA-256 hex của token mà DB đã lưu, nên quầy tự tính được khoá.
    - Bằng chứng thật chỉ trả khi thiết bị còn hoạt động **và** `Host` là IP của chính máy chính (loopback hoặc IP một giao diện mạng) với đúng cổng. Như vậy máy giả mạo không chuyển tiếp được câu hỏi: nó phải đặt `Host` của máy thật, mà bằng chứng đó không khớp địa chỉ quầy đang gọi.
    - Mọi trường hợp khác vẫn trả 200 với khoá giả, suy từ bí mật ngẫu nhiên của tiến trình (`AppState.proof_secret`). Nhờ vậy câu trả lời không cho biết `device_id` có tồn tại.
    - Mỗi lần gọi chỉ có một truy vấn theo khoá chính và một HMAC; không giới hạn tần suất.
    - Phía quầy là `pos_api::proof::verify_server`: client HTTP/1.1 tối giản trên `tokio` (chỉ `http://`, `Connection: close`), so sánh bằng chứng trong thời gian hằng. Tokio thêm feature `io-util`.
    - _Nếu sai:_ máy dự phòng ở M7 có bản sao DB sẽ chứng minh được. Đó là đúng ý (cùng cửa hàng thật), nhưng M7 vẫn phải chặn hai máy chính chạy cùng lúc.
23. **P3 — Hiện diện qua hub:** `device.changed {ids:[thiết bị], origin_device_id: thiết bị}` phát khi:
    - thiết bị có kết nối đã xác thực đầu tiên. Tin này không gửi cho chính kết nối đó (`Wire.except`), nên tin đầu tiên sau `ready` vẫn là `heartbeat`;
    - hoặc thiết bị đóng kết nối cuối cùng (không phát khi hub đang tắt).

    Hub không gộp các tin này và không chạy kiểm lại phiên. Client làm mới `devices` và `me`.

24. **P4 — Phiên nhớ tên thiết bị:**
    - `markDeviceRevoked`, `markDeviceUnknown` và `releaseDevice` (lối thoát ở màn đăng nhập) giữ `lastDeviceName`. Màn ghép nối dùng tên này làm mặc định thay cho tên máy / "Quầy trên trình duyệt";
    - `clearDevice` (quên máy chính) xoá tên;
    - trường mới được lưu: `deviceUnknown`, `lastDeviceName`.
25. **P5 — Hộp "Thêm thiết bị":**
    - việc cấp mã và huỷ mã đi qua một hàng đợi tuần tự, vì máy chính chỉ giữ mã mới nhất. Hai request cấp mã chạy song song (StrictMode, bấm "Tạo mã mới" liên tiếp) có thể để lại mã khác mã đang hiện;
    - đóng hộp, hay gỡ hộp khi đổi trang, thì huỷ mã đã xin, kể cả khi máy chính chưa trả mã. Mã đã dùng để ghép thì không huỷ;
    - trong lúc hộp mở, danh sách thiết bị được hỏi lại mỗi 3 s, phòng khi kênh sự kiện rớt.
26. **P6 — Prettier toàn repo:**
    - `.prettierignore` bỏ qua `contract/openapi.json`, `pnpm-lock.yaml`, `src-tauri/gen/` (file sinh tự động: sinh lại sẽ ghi đè);
    - tài liệu cũ và `tauri.conf.json` đã được định dạng (chỉ đổi khoảng trắng);
    - `pnpm gen:contract` tự chạy prettier cho `src/lib/api/schema.d.ts`, nên sinh lại không tạo diff.
27. **P7 — Migration `0005_devices.sql`:**
    - `pairing_codes` là bảng cục bộ;
    - `device_presence` thêm `last_ip` và `app_version`;
    - `devices.paired_at` là NULL với máy chính tạo lúc thiết lập; các truy vấn đọc dùng `COALESCE(paired_at, created_at)`;
    - phiên bản schema là 5.
28. **P8 — Lệnh Tauri mới:** `save_device_credentials`, `clear_device_credentials`, `forget_server` (chỉ quầy phụ, khác thì `NOT_COUNTER`), `discover_servers` (500..10 000 ms), `rediscover_server`, `device_hostname`. CSP thêm `ws:` và `wss:`.

## Việc chặn các mốc sau

| Mốc    | Việc                                                                                                                                                                                                                                                                          | Lý do                                                        |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| **M5** | API đã cho ghép nối `kind = mobile`, nhưng chưa có giao diện điện thoại, chỗ giữ token trên Android (`credentials.rs` mới chạy trên desktop) hay mDNS trên Android. Tự tìm lại máy chính (N12, P2) mới chỉ có ở vỏ desktop                                                    | Điện thoại cần ghép nối và nối lại như quầy phụ              |
| **M5** | Màn quầy phụ (ghép nối, mất kết nối, khoá ghi) chưa có bố cục cho màn hình nhỏ                                                                                                                                                                                                | Spec 9.3                                                     |
| **M7** | Bước 6 của Task 11 (Tauri + LAN thật) chưa chạy: tường lửa Windows (TCP cổng API, UDP 5353), mất `EBWebView` / `device.json`, tìm qua mDNS giữa hai máy, DHCP đổi IP (gồm `verify_server` qua mạng thật), đóng / mở lại máy chính liền (`PORT_IN_USE`), router chặn multicast | Cần hai máy thật                                             |
| **M7** | Máy dự phòng có bản sao DB sẽ qua được `devices/prove` và quầy có thể nhảy sang (N12). M7 phải chặn hai máy chính chạy cùng lúc (spec 11.2). Nếu chạy máy chính dạng dịch vụ thì cần thêm `pos-server --reissue-main-token` (N3)                                              | Không để quầy ghi vào hai DB                                 |
| **M7** | Đường truyền trong LAN vẫn là HTTP thường. `devices/prove` chỉ chặn việc **tự chuyển** sang máy quảng bá giả; kẻ nghe lén đường truyền trong LAN vẫn thấy token. Cần quyết định có TLS (chứng chỉ tự ký + ghim lúc ghép nối) hay không                                        | An toàn khi LAN dùng chung (Wi-Fi khách)                     |
| M6, M7 | Các việc chặn M6 / M7 của M3 (dải mã nội bộ trùng mã cân, in phiếu chốt ca, `<a download>` trong WebView2, in trên phần cứng thật) vẫn còn                                                                                                                                    | Xem [2026-11-28-m3-followups.md](2026-11-28-m3-followups.md) |

## Việc nhỏ để sau (không chặn)

- Máy cũ bị "Ghép lại" đè: WS nhận 4401 trước (phiên đã bị xoá), về màn đăng nhập, rồi mới biết `DEVICE_UNKNOWN` ở lần đăng nhập kế tiếp và về màn ghép nối. Hub không lưu hash token thiết bị của kết nối nên chưa đóng thẳng 4404.
- Đường nhập địa chỉ tay ở `FindServerPage` không hỏi `devices/prove`. Lúc đó quầy chưa có token (màn này chỉ hiện sau "Quên máy chính" / lần đầu), và màn "khác cửa hàng" vẫn chặn theo `store_id`.
- `devices/prove` chỉ nhận `Host` là IP. Quầy gọi máy chính bằng tên miền, qua NAT hay chuyển cổng thì không tự chuyển địa chỉ được, phải nhập tay.
- `device.changed` của hiện diện làm mới cả `['me']` ở mọi client mỗi khi một thiết bị nối / rớt; nhiều quầy thì nên tách kind riêng (vd. `presence.changed`) chỉ làm mới `devices`.
- Lối thoát ở màn đăng nhập (N16) chỉ xoá token ở thiết bị; dòng thiết bị trên máy chính vẫn hoạt động cho tới khi chủ thu hồi / ghép lại.
- `pnpm dev` chưa có script sẵn cho `--host 127.0.0.1` (hai origin trên một trình duyệt).
- Từ M3: `pnpm check` chưa gồm prettier, `cargo fmt --check`, `--all-targets` của clippy và `pnpm build`; bundle JS > 500 kB chưa tách chunk; `GET /stock/verify` chưa có màn hình.

## Sửa lỗi review M4

Sáu commit, sửa 8 điểm review (review độc lập + kiểm thử trình duyệt của người điều phối). Mỗi điểm có test hồi quy. Kiểm tra sau khi sửa: như mục "Kiểm tra cuối" ở đầu tài liệu.

| Commit    | Nội dung                                                                                        |
| --------- | ----------------------------------------------------------------------------------------------- |
| `e0a313f` | `fix(api)`: `DEVICE_UNKNOWN` / WS 4404                                                          |
| `22145ba` | `fix(ui)`: thoát màn đăng nhập, Gate, `resync`, không khoá ghi phần đăng nhập, nhớ tên thiết bị |
| `6afbb29` | `fix(devices)`: xác nhận "Ghép lại", cấp / huỷ mã tuần tự                                       |
| `40bb6c8` | `fix(api)`: hiện diện phát `device.changed`                                                     |
| `2e0fab6` | `fix(shell)`: `devices/prove` trước khi tự chuyển địa chỉ                                       |
| `c6eed87` | `chore`: prettier toàn repo                                                                     |

1. **[quan trọng] Quầy kẹt ở màn đăng nhập khi máy chính không còn nhận ra token** (bị "Ghép lại" sang máy khác, hoặc DB máy chính đã thay).
   - **Đã sửa** bằng P1, kèm lối thoát "Đổi máy chính / ghép nối lại" ở màn đăng nhập quầy phụ (N16) và hộp xác nhận khi "Ghép lại" thiết bị chưa thu hồi (N2).
   - Test:
     - API: `token_replaced_by_repair_gets_device_unknown`, `login_header_requirements`, 4404 trong `bad_hello_closes_with_codes`;
     - client: `client.test`, `events.test`, `EventsBridge.test` (4404 ở quầy / máy chính);
     - màn hình: `Gate.test` (đăng nhập nhận `DEVICE_UNKNOWN`, lối thoát), `PairPage.test`, `DevicesPage.test`.
2. **[quan trọng] Gate thay cả giao diện bằng màn lỗi khi lần hỏi lại `/health` chạy nền thất bại.** **Đã sửa** (N10): chỉ chặn khi chưa có dữ liệu. Test trong `Gate.test` đã được kiểm là hỏng khi bỏ bản sửa.
3. **[quan trọng, bảo mật] Tự tìm lại máy chính nhảy sang bất kỳ máy nào quảng bá cùng `store_id`.**
   - **Đã sửa** bằng P2. Băm token là SHA-256 thuần, nên quầy tự tính được khoá HMAC và không cần hỏi người dùng.
   - Áp dụng cho đường tự động `rediscover_server`, gồm cả nút "Tìm lại máy chính" vì nút này cũng gọi `rediscover_server`.
   - Đường nhập tay không áp dụng, lý do ở mục "Việc nhỏ".
   - Test: `hmac_sha256_matches_rfc_4231`, `device_proof_binds_every_input`, `proof::tests::*`, `prove_returns_real_proof_only_for_active_device_and_own_host` (có trường hợp chuyển tiếp với `Host` lạ), `verify_server_against_real_server`, `rediscover_candidates_only_same_store_and_new_urls`.
4. **[nhỏ] Không `resync` ở lần `ready` đầu tiên sau các lần nối hỏng.** **Đã sửa** (N9). Test trong `events.test`.
5. **[nhỏ] Hộp "Thêm thiết bị" để lại mã sống khi đóng sớm; StrictMode gửi đúp có thể hiện mã không phải mã đang lưu.** **Đã sửa** (P5). Test trong `DevicesPage.test`: đóng trước khi máy chính trả mã thì thứ tự trên máy chính là `POST` rồi `DELETE`.
6. **[nhỏ] Khoá ghi chặn cả đăng nhập / đăng xuất.** **Đã sửa** (N10). Test trong `client.test`.
7. **[kiểm thử trình duyệt] Trang Thiết bị không cập nhật "Đang kết nối".** **Đã sửa** (P3). Test: `presence_changes_emit_device_changed`; `revoke_pushes_device_revoked_and_closes_ws` được cập nhật theo.
8. **[kiểm thử trình duyệt] Sau khi bị thu hồi, tên ở màn ghép nối về "Quầy trên trình duyệt".** **Đã sửa** (P4). Test trong `session.test` và `PairPage.test`.

**Prettier toàn repo** (13 file bị báo, không file nào do M4 sửa): xử lý theo P6. Không định dạng tay file sinh tự động.
