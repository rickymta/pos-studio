# Phát hành POS Studio

Hướng dẫn dựng bản cài Windows (NSIS), bật tự cập nhật và cập nhật ở cửa hàng. Quyết định liên quan:
V13 (HTTP trong LAN), V14 (trình cài), V15 (updater) trong
[kế hoạch M7](superpowers/plans/2026-12-02-m7-an-toan-phat-hanh.md).

> **Không bao giờ commit khoá bí mật.** `*.key`, `*.key.pub` và `src-tauri/tauri.release.conf.json`
> nằm trong `.gitignore`; test `no_private_key_in_repo` (trong `src-tauri/src/conf_tests.rs`) quét
> `src-tauri/`, `docs/`, `scripts/`.

## Tóm tắt cấu hình trong repo

- `src-tauri/tauri.conf.json`: `bundle.targets` = `nsis`, `dmg`, `appimage`, `deb` (không MSI vì cần WiX
  tải lúc build); trình cài `perMachine` (cần quyền quản trị để thêm luật tường lửa); WebView2
  `embedBootstrapper`; `createUpdaterArtifacts: false`; khối `plugins.updater` có khoá rỗng (plugin bắt
  buộc có khối này, nếu không ứng dụng không mở được).
- `src-tauri/windows/hooks.nsh`: sau khi cài thêm luật tường lửa `POS Studio` cho chương trình (mọi
  profile, phủ cổng API TCP và mDNS UDP 5353), xoá luật cũ cùng tên trước; trước khi gỡ cài đặt xoá luật.
  Dữ liệu (`%APPDATA%\vn.posstudio.app`) không bị xoá khi gỡ.
- Updater (`src-tauri/src/updater.rs`): **tắt** khi bản dựng không có khoá công khai hoặc địa chỉ phát
  hành. Khi tắt, Cài đặt → Sao lưu & an toàn → Cập nhật báo "cài bản mới bằng tay".
  - Khoá công khai cố định lúc build: biến môi trường `POS_UPDATER_PUBKEY`.
  - Địa chỉ `latest.json` lúc build: `POS_UPDATER_ENDPOINT` (bắt buộc `https://`).
  - Đổi địa chỉ lúc chạy (không cần dựng lại): tạo `%APPDATA%\vn.posstudio.app\update.json` với
    `{"endpoint": "https://…/latest.json"}`. File này **không** đổi được khoá.

## Các bước phát hành

1. **Sinh khoá ký updater** (một lần, trên máy của người phát hành):

   ```powershell
   pnpm tauri signer generate -w "$env:USERPROFILE\.tauri\pos-studio.key"
   ```

   Giữ file khoá bí mật và mật khẩu **ngoài repo**, sao lưu ở hai nơi (mất khoá thì các máy đã cài
   không nhận bản cập nhật mới nữa, phải cài tay). Khoá công khai (`pos-studio.key.pub`) không bí mật.

2. **Đặt biến môi trường** trong phiên PowerShell dựng bản:

   ```powershell
   $env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$env:USERPROFILE\.tauri\pos-studio.key" -Raw
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = Read-Host -AsSecureString | ConvertFrom-SecureString -AsPlainText
   $env:POS_UPDATER_PUBKEY = Get-Content "$env:USERPROFILE\.tauri\pos-studio.key.pub" -Raw
   $env:POS_UPDATER_ENDPOINT = "https://<nơi phát hành>/pos-studio/latest.json"
   ```

3. **Nâng phiên bản** ở cả ba nơi (test `conf_versions_match` bắt khớp):
   `Cargo.toml` (`[workspace.package] version`), `package.json`, `src-tauri/tauri.conf.json`.

4. **Cấu hình bản phát hành:** chép `src-tauri/tauri.release.conf.example.json` thành
   `src-tauri/tauri.release.conf.json` (đã bị `.gitignore`), thay `REPLACE_WITH_PUBLIC_KEY` bằng nội
   dung khoá công khai và `REPLACE_WITH_HOST` bằng nơi phát hành.

5. **Dựng:**

   ```powershell
   pnpm tauri build --config src-tauri/tauri.release.conf.json
   ```

   Lần đầu Tauri CLI tải NSIS về. Kết quả ở `.claude/target/release/bundle/nsis/` (hoặc
   `target/release/bundle/nsis/` nếu không đặt `CARGO_TARGET_DIR`): `POS Studio_<ver>_x64-setup.exe`
   và chữ ký `….exe.sig`.

6. **Dựng `latest.json`** và tải cùng bản cài lên nơi phát hành:

   ```json
   {
     "version": "0.2.0",
     "notes": "Sửa lỗi in hoá đơn; thêm báo cáo …",
     "pub_date": "2027-01-15T08:00:00Z",
     "platforms": {
       "windows-x86_64": {
         "signature": "<nội dung file .exe.sig>",
         "url": "https://<nơi phát hành>/pos-studio/POS.Studio_0.2.0_x64-setup.exe"
       }
     }
   }
   ```

7. **Ký số Windows** khi có chứng chỉ: điền `bundle.windows.certificateThumbprint` (chứng chỉ trong
   kho của Windows) hoặc `bundle.windows.signCommand` trong `tauri.release.conf.json`. Không ký thì
   SmartScreen cảnh báo "Unknown publisher" khi cài (bấm "More info" → "Run anyway").

8. **Thứ tự cập nhật ở cửa hàng** (spec 5.4): **máy chính trước**, rồi các quầy phụ / máy dự phòng,
   cuối cùng là điện thoại. Máy chính tự sao lưu (`pre_update`) và tắt server trước khi cài; trong lúc
   đó các quầy mất kết nối vài phút. Quầy cập nhật trước máy chính sẽ thấy màn "Phiên bản không tương
   thích" cho tới khi máy chính được cập nhật.

9. **Cài lần đầu ở cửa hàng:**
   - Chạy bản cài bằng tài khoản quản trị (trình cài hỏi UAC); luật tường lửa do trình cài thêm.
   - Khi Windows hỏi loại mạng, chọn **Private** cho mạng LAN của cửa hàng.
   - Khuyến nghị dùng LAN riêng cho máy bán hàng (không chung Wi-Fi khách): dữ liệu giữa các máy đi
     qua HTTP trong LAN (V13), bảo vệ bằng token thiết bị + phiên đăng nhập.
   - Cài máy chính trước, thiết lập cửa hàng, rồi cài và ghép nối các quầy phụ.

## Kiểm tra trước khi phát hành

- `cargo test -p pos-studio` (cấu hình, khoá, updater), `cargo test --workspace`, `pnpm vitest run`.
- Cài thử trên Windows sạch: luật tường lửa có (`netsh advfirewall firewall show rule name="POS Studio"`),
  quầy khác trong LAN nối được, gỡ cài đặt xoá luật, dữ liệu còn.
- Cập nhật thử từ bản cũ lên bản mới với khoá và nơi phát hành thật: máy chính có gói `pre_update`
  trong thư mục sao lưu.
