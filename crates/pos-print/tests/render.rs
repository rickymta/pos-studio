use std::io::Read;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use image::GrayImage;
use pos_print::{
    DRAWER_KICK, Paper, PrintError, PrinterKind, PrinterSetup, ReceiptData, ReceiptLine, Target,
    escpos_raster, font_has_glyph, print_job, render, render_test_page, render_text_line, send,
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
