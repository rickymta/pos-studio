//! Kiểm cấu hình phát hành (M7, Task 10): phiên bản khớp nhau, trình cài NSIS `perMachine` có hook
//! tường lửa, không tạo gói updater ở bản dựng thường, file mẫu bản phát hành chỉ có chỗ giữ, và
//! không có khoá bí mật nào trong repo (RF7).

use std::path::{Path, PathBuf};

use serde_json::Value;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> PathBuf {
    manifest_dir()
        .parent()
        .expect("src-tauri nằm trong repo")
        .to_path_buf()
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("không đọc được {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} không hợp lệ: {e}", path.display()))
}

fn tauri_conf() -> Value {
    read_json(&manifest_dir().join("tauri.conf.json"))
}

#[test]
fn conf_versions_match() {
    let conf = tauri_conf();
    let package = read_json(&repo_root().join("package.json"));
    let cargo = env!("CARGO_PKG_VERSION");
    assert_eq!(conf["version"], cargo, "tauri.conf.json khác Cargo.toml");
    assert_eq!(package["version"], cargo, "package.json khác Cargo.toml");
}

#[test]
fn conf_bundle_is_nsis_per_machine_with_hooks() {
    let conf = tauri_conf();
    let bundle = &conf["bundle"];
    let targets: Vec<&str> = bundle["targets"]
        .as_array()
        .expect("bundle.targets là danh sách (không phải \"all\")")
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(targets.contains(&"nsis"), "{targets:?}");
    assert!(!targets.contains(&"msi"), "MSI cần WiX tải về (V14)");
    assert!(!targets.contains(&"all"));
    let windows = &bundle["windows"];
    assert_eq!(windows["webviewInstallMode"]["type"], "embedBootstrapper");
    assert_eq!(windows["nsis"]["installMode"], "perMachine");
    let hooks = windows["nsis"]["installerHooks"]
        .as_str()
        .expect("có installerHooks");
    assert!(
        manifest_dir().join(hooks).is_file(),
        "không thấy file hook {hooks}"
    );
}

#[test]
fn conf_does_not_create_updater_artifacts() {
    let conf = tauri_conf();
    assert_eq!(conf["bundle"]["createUpdaterArtifacts"], false);
    // Plugin updater bắt buộc có khối cấu hình (thiếu thì lỗi khi khởi động); khoá thật chỉ đến từ
    // biến môi trường lúc build (V15), nên ở đây khoá rỗng và không có địa chỉ.
    let updater = &conf["plugins"]["updater"];
    if !updater.is_null() {
        assert_eq!(updater["pubkey"], "");
        assert!(
            updater["endpoints"].as_array().is_none_or(|e| e.is_empty()),
            "{updater}"
        );
    }
}

#[test]
fn release_example_parses_and_has_placeholders_only() {
    let example = read_json(&manifest_dir().join("tauri.release.conf.example.json"));
    assert_eq!(example["bundle"]["createUpdaterArtifacts"], true);
    let updater = &example["plugins"]["updater"];
    assert_eq!(updater["pubkey"], "REPLACE_WITH_PUBLIC_KEY");
    let endpoints = updater["endpoints"].as_array().expect("có endpoints");
    assert!(!endpoints.is_empty());
    for e in endpoints {
        let e = e.as_str().unwrap();
        assert!(e.starts_with("https://"), "{e}");
        assert!(e.contains("REPLACE_WITH_HOST"), "{e}");
    }
    // Bản thật (có khoá công khai và địa chỉ thật) không được commit.
    let ignore = std::fs::read_to_string(repo_root().join(".gitignore")).unwrap();
    assert!(
        ignore
            .lines()
            .any(|l| l.trim() == "src-tauri/tauri.release.conf.json"),
        ".gitignore thiếu src-tauri/tauri.release.conf.json"
    );
    assert!(ignore.lines().any(|l| l.trim() == "*.key"));
}

#[test]
fn hooks_add_and_remove_firewall_rule() {
    let hooks = std::fs::read_to_string(manifest_dir().join("windows/hooks.nsh")).unwrap();
    let macro_body = |name: &str| -> String {
        let start = hooks
            .find(&format!("!macro {name}"))
            .unwrap_or_else(|| panic!("thiếu !macro {name}"));
        let rest = &hooks[start..];
        let end = rest.find("!macroend").expect("có !macroend");
        rest[..end].to_string()
    };
    let post = macro_body("NSIS_HOOK_POSTINSTALL");
    assert!(post.contains("advfirewall firewall add rule"), "{post}");
    assert!(post.contains("$INSTDIR\\${MAINBINARYNAME}.exe"), "{post}");
    assert!(post.contains("dir=in") && post.contains("action=allow"));
    // Luật cũ cùng tên bị xoá trước (cài lại / cập nhật không nhân đôi luật).
    let delete = post.find("delete rule").expect("xoá luật cũ");
    let add = post.find("add rule").unwrap();
    assert!(delete < add);
    let pre_un = macro_body("NSIS_HOOK_PREUNINSTALL");
    assert!(
        pre_un.contains("advfirewall firewall delete rule"),
        "{pre_un}"
    );
}

/// Dấu hiệu file khoá bí mật minisign (`pnpm tauri signer generate`): dòng đầu của khoá, ở dạng
/// thường và dạng base64 (CLI của Tauri in / ghi cả khoá dưới dạng base64). Ghép lúc chạy để
/// chính file này không khớp; kế hoạch M7 nhắc tới cụm "… secret key" nên phải có cả tiền tố.
fn secret_markers() -> [String; 2] {
    [
        ["untrusted comment: rsign encrypted", "secret key"].join(" "),
        [
            "dW50cnVzdGVkIGNvbW1lbnQ6IHJza",
            "WduIGVuY3J5cHRlZCBzZWNyZXQga2V5",
        ]
        .concat(),
    ]
}

fn env_assignment() -> String {
    ["TAURI_SIGNING", "PRIVATE_KEY="].join("_")
}

/// `TAURI_SIGNING_PRIVATE_KEY=<giá trị thật>` (không phải rỗng, biến hay chỗ giữ `<...>`).
fn assigns_private_key(text: &str) -> bool {
    let needle = env_assignment();
    text.match_indices(&needle).any(|(i, _)| {
        let value = text[i + needle.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c| c == '"' || c == '\'');
        !(value.is_empty()
            || value.starts_with('<')
            || value.starts_with('$')
            || value.starts_with('%'))
    })
}

fn scan(dir: &Path, hits: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if matches!(
                name.as_str(),
                "target" | "node_modules" | ".gradle" | "build"
            ) {
                continue;
            }
            scan(&path, hits);
            continue;
        }
        if name.ends_with(".key") {
            hits.push(format!("{}: file khoá", path.display()));
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        if secret_markers().iter().any(|m| text.contains(m.as_str())) {
            hits.push(format!("{}: khoá ký minisign", path.display()));
        }
        if assigns_private_key(&text) {
            hits.push(format!("{}: gán khoá ký", path.display()));
        }
    }
}

#[test]
fn no_private_key_in_repo() {
    let root = repo_root();
    let mut hits = Vec::new();
    for dir in ["src-tauri", "docs", "scripts"] {
        scan(&root.join(dir), &mut hits);
    }
    assert!(hits.is_empty(), "có khoá bí mật trong repo: {hits:#?}");
}

#[test]
fn private_key_detection_works() {
    assert!(assigns_private_key(&format!(
        "{}dW50cnVzdGVk",
        env_assignment()
    )));
    assert!(assigns_private_key(&format!(
        "set {}\"abc\"",
        env_assignment()
    )));
    assert!(!assigns_private_key(&format!(
        "{}<khoá của bạn>",
        env_assignment()
    )));
    assert!(!assigns_private_key(&format!("{}$KEY", env_assignment())));
    assert!(!assigns_private_key(&format!("{} ", env_assignment())));
    assert!(!assigns_private_key("TAURI_SIGNING_PRIVATE_KEY = ..."));
}
