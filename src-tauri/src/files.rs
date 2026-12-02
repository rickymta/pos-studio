//! Hộp thoại chọn thư mục / file và lưu file (V16, chỉ desktop): giao diện không phụ thuộc
//! `<a download>` của WebView2. Tên file gợi ý do giao diện gửi được làm sạch trước khi đưa vào
//! hộp thoại lưu (không có đường dẫn, ký tự cấm của Windows, tên thiết bị dành riêng).

use std::path::PathBuf;

use tauri::ipc::{InvokeBody, Request};
use tauri_plugin_dialog::DialogExt;

/// Tên gợi ý khi tên gửi lên rỗng / chỉ còn ký tự bị bỏ.
pub const FALLBACK_NAME: &str = "xuat-file";
/// Độ dài tối đa (ký tự) của tên file gợi ý.
pub const MAX_NAME_CHARS: usize = 120;
/// Header mang tên file (URI-encoded) của `save_file`.
pub const FILE_NAME_HEADER: &str = "x-file-name";

const SAVE_FAILED: &str = "SAVE_FAILED";
const INVALID_BODY: &str = "INVALID_BODY";

/// Tên thiết bị dành riêng của Windows (không dùng được làm tên file, kể cả có đuôi).
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Làm sạch tên file gợi ý: chỉ lấy phần sau dấu `/` / `\` cuối, bỏ `\ / : * ? " < > |`, ký tự
/// điều khiển và `..`, bỏ dấu chấm / khoảng trắng ở đầu và cuối, cắt còn 120 ký tự (giữ đuôi
/// file khi được), tên dành riêng của Windows thêm `_`; rỗng → `xuat-file`. Giữ chữ tiếng Việt.
pub fn sanitize_file_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let mut name = cleaned;
    while name.contains("..") {
        name = name.replace("..", ".");
    }
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return FALLBACK_NAME.to_string();
    }
    let mut name = truncate_keep_ext(name, MAX_NAME_CHARS);
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        name.insert(0, '_');
    }
    name
}

/// Cắt còn `max` ký tự, giữ đuôi (`.xlsx`) nếu đuôi ngắn.
fn truncate_keep_ext(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        return name.to_string();
    }
    let ext = name
        .rfind('.')
        .map(|i| &name[i..])
        .filter(|e| e.chars().count() <= 10)
        .unwrap_or("");
    let keep = max - ext.chars().count();
    let stem: String = name.chars().take(keep).collect();
    let stem = stem.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    format!("{stem}{ext}")
}

/// Giải mã `%XX` (UTF-8) của header tên file; chuỗi hỏng → dùng nguyên văn.
pub fn decode_uri_component(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_string())
}

fn path_string(p: tauri_plugin_dialog::FilePath) -> Option<String> {
    p.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}

/// Chọn một thư mục (thư mục sao lưu); huỷ → `None`.
#[tauri::command]
pub async fn pick_folder(app: tauri::AppHandle, title: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title(title)
            .blocking_pick_folder()
            .and_then(path_string)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Chọn một gói sao lưu `*.posbak`; huỷ → `None`.
#[tauri::command]
pub async fn pick_backup_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Chọn bản sao lưu")
            .add_filter("Bản sao lưu POS Studio", &["posbak"])
            .blocking_pick_file()
            .and_then(path_string)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Lưu file (Excel báo cáo, ...): thân request là byte thô, header `x-file-name` (URI-encoded)
/// là tên gợi ý (đã làm sạch) → hộp thoại lưu → ghi file. Huỷ → `None`; trả đường dẫn đã lưu.
#[tauri::command]
pub async fn save_file(
    app: tauri::AppHandle,
    request: Request<'_>,
) -> Result<Option<String>, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(INVALID_BODY.to_string());
    };
    let bytes = bytes.clone();
    let raw_name = request
        .headers()
        .get(FILE_NAME_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(decode_uri_component)
        .unwrap_or_default();
    let name = sanitize_file_name(&raw_name);
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file().set_file_name(name.clone());
        if let Some(ext) = name.rsplit_once('.').map(|(_, e)| e.to_string())
            && !ext.is_empty()
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
        {
            dialog = dialog.add_filter(ext.to_uppercase(), &[ext.as_str()]);
        }
        let Some(path) = dialog.blocking_save_file() else {
            return Ok(None);
        };
        let path: PathBuf = path.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, &bytes).map_err(|e| {
            eprintln!("[pos-studio] không lưu được {}: {e}", path.display());
            SAVE_FAILED.to_string()
        })?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_file_name_sanitized() {
        assert_eq!(sanitize_file_name("..\\..\\x.xlsx"), "x.xlsx");
        assert_eq!(sanitize_file_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_file_name("báo cáo:1.xlsx"), "báo cáo1.xlsx");
        assert_eq!(sanitize_file_name(""), FALLBACK_NAME);
        assert_eq!(sanitize_file_name("..."), FALLBACK_NAME);
        assert_eq!(sanitize_file_name("a/"), FALLBACK_NAME);
        assert_eq!(sanitize_file_name("x\u{0}y\n.csv"), "xy.csv");
        assert_eq!(sanitize_file_name("a*b?c\"d<e>f|g.xlsx"), "abcdefg.xlsx");
        assert_eq!(sanitize_file_name(" .an.. toàn. "), "an. toàn");
        assert_eq!(sanitize_file_name("CON.xlsx"), "_CON.xlsx");
        assert_eq!(sanitize_file_name("nul"), "_nul");
        // Dài: còn 120 ký tự, giữ đuôi.
        let long = format!("{}.xlsx", "ệ".repeat(200));
        let s = sanitize_file_name(&long);
        assert_eq!(s.chars().count(), MAX_NAME_CHARS);
        assert!(s.ends_with(".xlsx"));
        assert!(s.starts_with("ệệ"));
    }

    #[test]
    fn decode_uri_component_utf8() {
        assert_eq!(
            decode_uri_component("b%C3%A1o%20c%C3%A1o.xlsx"),
            "báo cáo.xlsx"
        );
        assert_eq!(decode_uri_component("100%"), "100%");
        assert_eq!(decode_uri_component("%zz"), "%zz");
        assert_eq!(decode_uri_component("%FF"), "%FF");
    }
}
