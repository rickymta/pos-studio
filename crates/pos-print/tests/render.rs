use std::io::Read;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use image::GrayImage;
use pos_print::{
    DRAWER_KICK, Paper, PrintError, PrinterKind, PrinterSetup, ReceiptData, ReceiptLine,
    ShiftCloseData, Target, escpos_raster, font_has_glyph, print_job, render, render_shift_close,
    render_test_page, render_text_line, send,
};

fn line(name: &str) -> ReceiptLine {
    ReceiptLine {
        name: name.into(),
        unit_name: "chai".into(),
        qty_milli: 2_000,
        unit_price: 15_000,
        discount: 0,
        line_total: 30_000,
    }
}

fn receipt(lines: usize) -> ReceiptData {
    ReceiptData {
        store_name: "Tạp hoá Bà Tư".into(),
        store_address: "12 Nguyễn Trãi, Quận 1".into(),
        store_phone: "0901234567".into(),
        code: "HD000001".into(),
        created_at: "2026-11-28T07:05:00.000Z".into(),
        cashier_name: "Thu ngân".into(),
        customer_name: None,
        customer_phone: None,
        lines: (0..lines)
            .map(|i| line(&format!("Nước suối {i}")))
            .collect(),
        subtotal: 30_000 * lines as i64,
        discount: 0,
        total: 30_000 * lines as i64,
        paid_cash: 30_000 * lines as i64,
        paid_transfer: 0,
        change_amount: 0,
        debt_amount: 0,
        footer: String::new(),
        show_barcode: true,
        transfer_qr: None,
        cancelled: false,
        logo: None,
    }
}

fn is_binary(img: &GrayImage) -> bool {
    img.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255)
}

fn black_count(img: &GrayImage) -> usize {
    img.pixels().filter(|p| p.0[0] == 0).count()
}

#[test]
fn render_width_matches_paper() {
    assert_eq!(render(&receipt(2), Paper::Mm58).width(), 384);
    assert_eq!(render(&receipt(2), Paper::Mm80).width(), 576);
    for paper in [Paper::Mm58, Paper::Mm80] {
        assert!(render(&receipt(10), paper).height() > render(&receipt(2), paper).height());
    }
    // Tên hàng dài xuống dòng thay vì tràn lề.
    let mut long = receipt(1);
    long.lines[0].name = "Nước giải khát có ga hương chanh dây ".repeat(4);
    assert!(render(&long, Paper::Mm58).height() > render(&receipt(1), Paper::Mm58).height());
}

#[test]
fn render_is_binary_and_has_vietnamese_glyphs() {
    let mut r = receipt(3);
    r.customer_name = Some("Chị Hằng".into());
    r.cancelled = true;
    r.transfer_qr = Some("00020101021238570010A000000727".into());
    for paper in [Paper::Mm58, Paper::Mm80] {
        let img = render(&r, paper);
        assert!(is_binary(&img));
        assert!(black_count(&img) > 0);
    }

    let viet = render_text_line("Ợ đ", 32.0, false);
    let notdef = render_text_line("\u{FFFF} \u{FFFF}", 32.0, false);
    assert!(is_binary(&viet));
    assert!(black_count(&viet) > 0);
    assert_ne!(viet, notdef, "chữ tiếng Việt không được vẽ thành ô .notdef");
}

/// Mọi ký tự của câu tiếng Việt đủ dấu (thường và hoa) có glyph thật trong cả hai font.
#[test]
fn vietnamese_pangram_has_glyphs() {
    let lower = "thuở ấy, chàng trai cưỡi ngựa vượt đèo, ghé quán nhỏ uống chén rượu ấm. \
                 ắằẳẵặ ấầẩẫậ ếềểễệ ốồổỗộ ớờởỡợ ứừửữự ýỳỷỹỵ áàảãạ éèẻẽẹ íìỉĩị óòỏõọ \
                 úùủũụ đ ơ ư â ê ô ă";
    let upper = lower.to_uppercase();
    for text in [lower, upper.as_str()] {
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            assert!(font_has_glyph(c, false), "thiếu glyph thường cho {c:?}");
            assert!(font_has_glyph(c, true), "thiếu glyph đậm cho {c:?}");
        }
    }
    for c in "ẮẰẲẴẶẤẦẨẪẬĐƠƯỠỮỰỸ".chars() {
        assert!(font_has_glyph(c, false) && font_has_glyph(c, true), "{c:?}");
    }
    assert!(!font_has_glyph('\u{FFFF}', false));
}

#[test]
fn nfc_and_nfd_render_identically() {
    let nfc = "Hoà";
    let nfd = "Hoa\u{0300}";
    assert_ne!(nfc, nfd);
    assert_eq!(
        render_text_line(nfc, 26.0, false),
        render_text_line(nfd, 26.0, false)
    );
    let mut a = receipt(1);
    a.store_name = nfc.into();
    let mut b = receipt(1);
    b.store_name = nfd.into();
    assert_eq!(render(&a, Paper::Mm58), render(&b, Paper::Mm58));
}

#[test]
fn escpos_raster_header_bands_and_cut() {
    let mut img = GrayImage::from_pixel(384, 300, image::Luma([255]));
    img.put_pixel(0, 0, image::Luma([0]));
    img.put_pixel(9, 0, image::Luma([0]));
    let bytes = escpos_raster(&img);
    assert_eq!(&bytes[..2], &[0x1B, 0x40]);
    assert_eq!(&bytes[bytes.len() - 4..], &[0x1D, 0x56, 0x42, 0x00]);

    let mut pos = 2;
    let mut heights = Vec::new();
    while bytes[pos..].starts_with(&[0x1D, 0x76, 0x30, 0x00]) {
        let h = &bytes[pos + 4..pos + 8];
        assert_eq!((h[0], h[1]), (48, 0), "xL xH = 384 / 8");
        let rows = usize::from(h[2]) | (usize::from(h[3]) << 8);
        if heights.is_empty() {
            // Dòng đầu: pixel 0 → bit cao của byte 0; pixel 9 → bit 0x40 của byte 1.
            assert_eq!(bytes[pos + 8], 0x80);
            assert_eq!(bytes[pos + 9], 0x40);
            assert!(bytes[pos + 10..pos + 8 + 48].iter().all(|b| *b == 0));
        }
        heights.push(rows);
        pos += 8 + 48 * rows;
    }
    assert_eq!(heights, vec![128, 128, 44]);
    // Sau dữ liệu ảnh: đẩy giấy 4 dòng rồi cắt.
    assert_eq!(&bytes[pos..], &[0x1B, 0x64, 0x04, 0x1D, 0x56, 0x42, 0x00]);
}

#[test]
fn print_job_copies_and_drawer_only_first() {
    let img = GrayImage::from_pixel(384, 10, image::Luma([255]));
    let one = escpos_raster(&img);
    let job = print_job(&img, 2, true);
    assert_eq!(job.len(), one.len() * 2 + DRAWER_KICK.len());
    assert_eq!(&job[2..7], &DRAWER_KICK);
    assert_eq!(&job[one.len() + DRAWER_KICK.len()..], &one[..]);
    assert_eq!(
        job.windows(5).filter(|w| *w == DRAWER_KICK).count(),
        1,
        "ngăn kéo chỉ mở ở bản đầu"
    );
    assert_eq!(print_job(&img, 0, false), one, "copies kẹp về ít nhất 1");
    assert_eq!(print_job(&img, 9, false).len(), one.len() * 3);
}

#[test]
fn barcode_and_qr_increase_height() {
    for paper in [Paper::Mm58, Paper::Mm80] {
        let mut r = receipt(2);
        r.show_barcode = false;
        let without = render(&r, paper).height();
        r.show_barcode = true;
        let with = render(&r, paper).height();
        assert!(with > without + 60, "{paper:?}: {with} vs {without}");

        let no_qr = render(&r, paper).height();
        r.transfer_qr = Some(
            "00020101021238570010A00000072701270006970436011301234567890208QRIBFTTA\
             5303704540530000005802VN62120808HD0000016304ABCD"
                .into(),
        );
        let qr = render(&r, paper).height();
        assert!(qr > no_qr + 100, "{paper:?}: {qr} vs {no_qr}");
    }
    let t58 = render_test_page(Paper::Mm58);
    assert_eq!(t58.width(), 384);
    assert!(is_binary(&t58));
}

/// PNG base64: chữ nhật xám chuyển sắc 500 × 150 trên nền trong suốt.
fn logo_png() -> String {
    use base64::Engine;
    let img = image::RgbaImage::from_fn(500, 150, |x, y| {
        if (20..480).contains(&x) && (20..130).contains(&y) {
            let v = (x * 255 / 500) as u8;
            image::Rgba([v, v, v, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    base64::engine::general_purpose::STANDARD.encode(png.into_inner())
}

#[test]
fn receipt_with_logo_is_taller_and_binary() {
    for paper in [Paper::Mm58, Paper::Mm80] {
        let plain = render(&receipt(2), paper);
        let mut r = receipt(2);
        r.logo = Some(logo_png());
        let img = render(&r, paper);
        assert_eq!(img.width(), paper.dots());
        assert!(is_binary(&img));
        // Logo rộng ≤ 0,8 khổ giấy → 500 × 150 thu về 307 × 92 (58 mm) hoặc 460 × 138 (80 mm).
        let logo_h = match paper {
            Paper::Mm58 => 92,
            Paper::Mm80 => 138,
        };
        assert_eq!(img.height(), plain.height() + logo_h + 6, "{paper:?}");
        // Hoà sắc: vùng chuyển sắc có cả đen lẫn trắng, nhiều chấm đen hơn bản không logo.
        assert!(black_count(&img) > black_count(&plain) + 1000);
        // Phần trên (vùng logo) có chấm đen, không tràn lề trái / phải 0,1 khổ.
        let top = image::imageops::crop_imm(&img, 0, 8, img.width(), logo_h).to_image();
        assert!(black_count(&top) > 0);
        let edge = paper.dots() / 10 - 1;
        assert!(
            top.enumerate_pixels()
                .all(|(x, _, p)| { p.0[0] == 255 || (x >= edge && x < paper.dots() - edge) })
        );

        // Logo hỏng → giống hệt không logo, không panic.
        for broken in ["", "@@@không phải base64", "aGVsbG8gd29ybGQ="] {
            r.logo = Some(broken.into());
            assert_eq!(render(&r, paper), plain, "{broken:?}");
        }
    }
    // JSON cũ không có trường logo vẫn đọc được.
    let mut v = serde_json::to_value(receipt(1)).unwrap();
    v.as_object_mut().unwrap().remove("logo");
    let back: ReceiptData = serde_json::from_value(v).unwrap();
    assert_eq!(back.logo, None);
}

fn shift_close(closed: bool, diff: i64) -> ShiftCloseData {
    serde_json::from_value(serde_json::json!({
        "shift": {
            "id": "s1", "device_id": "d1", "device_name": "Quầy chính",
            "opened_by": "u1", "opened_by_name": "Nguyễn Thị Hằng",
            "opened_at": "2026-11-28T00:30:00.000Z", "opening_cash": 500_000,
            "closed_by": if closed { serde_json::json!("u1") } else { serde_json::Value::Null },
            "closed_by_name": if closed { serde_json::json!("Nguyễn Thị Hằng") } else { serde_json::Value::Null },
            "closed_at": if closed { serde_json::json!("2026-11-28T10:45:00.000Z") } else { serde_json::Value::Null },
            "expected_cash": if closed { serde_json::json!(3_250_000) } else { serde_json::Value::Null },
            "counted_cash": if closed { serde_json::json!(3_250_000 + diff) } else { serde_json::Value::Null },
            "diff": if closed { serde_json::json!(diff) } else { serde_json::Value::Null },
            "handed_to_store_fund": 0, "note": "Ghi chú: thiếu tiền lẻ",
            "totals": {
                "cash_receipts": 2_900_000, "cash_payments": 150_000,
                "transfer_receipts": 1_200_000, "transfer_payments": 0,
                "invoice_count": 42, "expected_cash": 3_250_000
            }
        },
        "sales": {
            "invoice_count": 42, "gross": 4_350_000, "discount": 50_000, "sales": 4_300_000,
            "return_count": 1, "returns": 100_000, "net": 4_200_000
        },
        "payments": {
            "cash": 2_850_000, "transfer": 1_200_000, "debt": 250_000,
            "refund_cash": 100_000, "refund_transfer": 0, "refund_debt": 0
        },
        "cash_lines": [
            {"kind": "receipt", "method": "cash", "category": "sale", "count": 30, "amount": 2_850_000},
            {"kind": "payment", "method": "cash", "category": "danh_muc_moi", "count": 1, "amount": 50_000}
        ],
        "store_name": "Tạp hoá Bà Tư",
        "store_address": "12 Nguyễn Trãi, Quận 1",
        "store_phone": "0901234567"
    }))
    .unwrap()
}

#[test]
fn shift_close_renders_both_papers() {
    for paper in [Paper::Mm58, Paper::Mm80] {
        let closed = render_shift_close(&shift_close(true, -20_000), paper);
        assert_eq!(closed.width(), paper.dots());
        assert!(is_binary(&closed));
        assert!(closed.height() > 600, "{paper:?}: {}", closed.height());
        // Ca chưa chốt: thêm "TẠM TÍNH", bớt các dòng đếm / chênh lệch / nộp quỹ / giờ chốt.
        let open = render_shift_close(&shift_close(false, 0), paper);
        assert!(is_binary(&open));
        assert_ne!(open, closed);
        // Chênh lệch âm in dấu trừ: khác ảnh chênh lệch dương cùng độ lớn.
        let plus = render_shift_close(&shift_close(true, 20_000), paper);
        assert_eq!(plus.height(), closed.height());
        assert_ne!(plus, closed);
        let b64 = pos_print::shift_close_preview(&shift_close(true, 0), paper).unwrap();
        assert!(b64.starts_with("iVBORw0KGgo"));
    }
    // Mọi chữ tiếng Việt của phiếu có glyph.
    let texts = [
        pos_print::labels::SHIFT_TITLE,
        pos_print::labels::SHIFT_PROVISIONAL,
        pos_print::labels::SHIFT_DRAWER,
        pos_print::labels::SHIFT_HANDOVER,
        pos_print::labels::cash_category_label("sale_return_cancel"),
        pos_print::labels::cash_category_label("supplier_payment"),
    ];
    for t in texts {
        for c in t.chars().filter(|c| !c.is_whitespace()) {
            assert!(font_has_glyph(c, true) && font_has_glyph(c, false), "{c:?}");
        }
    }
    assert_eq!(
        pos_print::labels::cash_category_label("danh_muc_moi"),
        "danh_muc_moi"
    );
    assert_eq!(
        pos_print::labels::cash_category_label("other_receipt"),
        "Thu khác"
    );
    // Không có máy in → PRINTER_NOT_FOUND.
    let none = PrinterSetup {
        kind: PrinterKind::None,
        address: String::new(),
        system_name: String::new(),
        paper: Paper::Mm80,
        copies: 1,
    };
    assert_eq!(
        pos_print::print_shift_close(&shift_close(true, 0), &none)
            .unwrap_err()
            .code(),
        "PRINTER_NOT_FOUND"
    );
}

#[test]
fn tcp_target_receives_all_bytes_and_reports_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let reader = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        s.read_to_end(&mut got).unwrap();
        got
    });
    let payload: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    send(&Target::Network(addr.to_string()), &payload).unwrap();
    assert_eq!(reader.join().unwrap(), payload);

    // Cổng đã đóng: báo PRINTER_UNREACHABLE, không treo quá thời gian chờ.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_addr = closed.local_addr().unwrap();
    drop(closed);
    let start = Instant::now();
    let err = send(&Target::Network(closed_addr.to_string()), b"x").unwrap_err();
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    assert!(matches!(err, PrintError::Unreachable(_)), "{err:?}");
    assert_eq!(err.code(), "PRINTER_UNREACHABLE");

    assert_eq!(
        send(&Target::Network(String::new()), b"x")
            .unwrap_err()
            .code(),
        "PRINTER_UNREACHABLE"
    );
    assert_eq!(
        send(&Target::System(" ".into()), b"x").unwrap_err().code(),
        "PRINTER_NOT_FOUND"
    );
    assert_eq!(PrintError::Failed(String::new()).code(), "PRINT_FAILED");
}

#[test]
fn printer_setup_reads_config_json_and_needs_a_printer() {
    let setup: PrinterSetup = serde_json::from_value(serde_json::json!({
        "kind": "network",
        "address": "192.168.1.50:9100",
        "system_name": "",
        "paper": "mm58",
        "auto_print": true,
        "open_drawer": false,
        "copies": 2
    }))
    .unwrap();
    assert_eq!(setup.kind, PrinterKind::Network);
    assert_eq!(setup.paper, Paper::Mm58);
    assert_eq!(setup.copies, 2);
    assert_eq!(
        setup.target().unwrap(),
        Target::Network("192.168.1.50:9100".into())
    );
    let none = PrinterSetup {
        kind: PrinterKind::None,
        ..setup
    };
    assert_eq!(
        pos_print::print_receipt(&receipt(1), &none, false)
            .unwrap_err()
            .code(),
        "PRINTER_NOT_FOUND"
    );
}

#[test]
fn print_receipt_over_tcp_and_preview_png() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let reader = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        s.read_to_end(&mut got).unwrap();
        got
    });
    let setup = PrinterSetup {
        kind: PrinterKind::Network,
        address: addr.to_string(),
        system_name: String::new(),
        paper: Paper::Mm80,
        copies: 1,
    };
    pos_print::print_receipt(&receipt(2), &setup, true).unwrap();
    let got = reader.join().unwrap();
    assert_eq!(got, print_job(&render(&receipt(2), Paper::Mm80), 1, true));

    let b64 = pos_print::receipt_preview(&receipt(1), Paper::Mm58).unwrap();
    assert!(b64.starts_with("iVBORw0KGgo"), "PNG base64");
}
