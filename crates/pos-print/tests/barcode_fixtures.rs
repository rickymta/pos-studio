//! Đối chiếu bộ mã hoá vạch TypeScript của tem (`src/lib/barcode`) với `barcoders` qua cùng một
//! file `src/lib/barcode/fixtures.json` (RF6). Test TS (`ean.test.ts`, `code128.test.ts`) so
//! bộ mã hoá TS với chính file này.
//!
//! Thêm mã: sửa `input` / `kind` / `text` trong file rồi chạy
//! `UPDATE_BARCODE_FIXTURES=1 cargo test -p pos-print --test barcode_fixtures` để ghi lại
//! `modules` từ `barcoders`; xem lại diff trước khi commit.

use std::path::PathBuf;

use pos_print::{code128_modules, ean8_modules, ean13_modules};
use serde_json::Value;

fn fixtures_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/lib/barcode/fixtures.json")
}

fn modules_for(kind: &str, text: &str) -> Option<Vec<bool>> {
    match kind {
        "ean13" => ean13_modules(text),
        "ean8" => ean8_modules(text),
        "code128" => code128_modules(text),
        other => panic!("kind lạ {other}"),
    }
}

fn to_bits(modules: &[bool]) -> String {
    modules.iter().map(|&m| if m { '1' } else { '0' }).collect()
}

#[test]
fn ts_barcode_fixtures_match_barcoders() {
    let path = fixtures_path();
    let text = std::fs::read_to_string(&path).expect("đọc fixtures.json");
    let mut doc: Value = serde_json::from_str(&text).expect("fixtures.json hợp lệ");
    let update = std::env::var_os("UPDATE_BARCODE_FIXTURES").is_some();

    let cases = doc["cases"].as_array_mut().expect("cases là mảng");
    assert!(cases.len() >= 20, "cần khoảng 20 mã đối chiếu");
    let mut kinds = std::collections::BTreeSet::new();
    for case in cases.iter_mut() {
        let kind = case["kind"].as_str().expect("kind").to_string();
        let code = case["text"].as_str().expect("text").to_string();
        let modules = modules_for(&kind, &code)
            .unwrap_or_else(|| panic!("barcoders không mã hoá được {code}"));
        let bits = to_bits(&modules);
        match kind.as_str() {
            "ean13" => assert_eq!(bits.len(), 95, "{code}"),
            "ean8" => assert_eq!(bits.len(), 67, "{code}"),
            _ => assert_eq!(bits.len(), 11 * code.len() + 35, "{code}"),
        }
        kinds.insert(kind.clone());
        if update {
            case["modules"] = Value::String(bits);
        } else {
            assert_eq!(
                case["modules"].as_str(),
                Some(bits.as_str()),
                "{kind} {code}"
            );
        }
    }
    assert_eq!(kinds.len(), 3, "có đủ EAN-13, EAN-8, Code128");

    if update {
        let mut out = serde_json::to_string_pretty(&doc).expect("ghi JSON");
        out.push('\n');
        std::fs::write(&path, out).expect("ghi fixtures.json");
    }
}

#[test]
fn ean_rejects_bad_check_digit_and_length() {
    assert!(ean13_modules("5901234123458").is_none());
    assert!(ean13_modules("590123412345").is_none());
    assert!(ean8_modules("96385075").is_none());
    assert!(ean8_modules("9638507").is_none());
    assert!(code128_modules("Bánh").is_none());
    assert!(code128_modules("").is_none());
}
