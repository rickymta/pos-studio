//! Ghi ảnh hoá đơn mẫu có logo `receipt-58.png`, `receipt-80.png`, trang in thử `test-58.png`,
//! `test-80.png` và phiếu chốt ca `shift-close-58.png`, `shift-close-80.png` để xem bằng mắt
//! (chữ tiếng Việt, logo hoà sắc, mã vạch, QR).
//!
//! `cargo run -p pos-print --example render_sample [thư-mục-ra]`; mặc định thư mục ra là
//! `$CARGO_TARGET_DIR` hoặc `target`.

use std::path::PathBuf;

use pos_print::{
    Paper, ReceiptData, ReceiptLine, ShiftCloseData, render, render_shift_close, render_test_page,
};

fn sample() -> ReceiptData {
    let line = |name: &str, unit: &str, qty_milli, unit_price, discount| {
        let gross = qty_milli * unit_price / 1000;
        ReceiptLine {
            name: name.into(),
            unit_name: unit.into(),
            qty_milli,
            unit_price,
            discount,
            line_total: gross - discount,
        }
    };
    let lines = vec![
        line("Nước suối Lavie 500ml", "chai", 2_000, 5_000, 0),
        line(
            "Sữa tươi tiệt trùng Vinamilk ít đường hộp 1 lít",
            "hộp",
            1_000,
            32_000,
            2_000,
        ),
        line("Thịt heo ba rọi (cân)", "kg", 375, 120_000, 0),
        line("Bánh quy bơ Đan Mạch", "hộp", 1_000, 85_000, 0),
        line("Mì Hảo Hảo tôm chua cay", "thùng", 1_000, 115_000, 5_000),
    ];
    let subtotal: i64 = lines.iter().map(|l| l.line_total).sum();
    let discount = 10_000;
    let total = subtotal - discount;
    ReceiptData {
        store_name: "Tạp hoá Bà Tư — Chợ Bến Thành".into(),
        store_address: "12 Nguyễn Trãi, Phường Bến Thành, Quận 1, TP. Hồ Chí Minh".into(),
        store_phone: "0901 234 567".into(),
        code: "HD000123".into(),
        created_at: "2026-11-28T07:05:00.000Z".into(),
        cashier_name: "Nguyễn Thị Hằng".into(),
        customer_name: Some("Anh Đặng Văn Lực".into()),
        customer_phone: Some("0912345678".into()),
        lines,
        subtotal,
        discount,
        total,
        paid_cash: 150_000,
        paid_transfer: 100_000,
        change_amount: 0,
        debt_amount: total - 250_000,
        footer: "Cảm ơn quý khách! Hàng đã mua được đổi trong 3 ngày.\nHẹn gặp lại.".into(),
        show_barcode: true,
        transfer_qr: Some(
            "00020101021238570010A000000727012700069704360113012345678900208QRIBFTTA\
             530370454063000005802VN62120808HD0001236304ABCD"
                .into(),
        ),
        cancelled: false,
        logo: None,
    }
}

/// Logo mẫu 400 × 140: hình tròn tô chuyển sắc (để xem hoà sắc), nền trong suốt.
fn sample_logo() -> String {
    use base64::Engine;
    let img = image::RgbaImage::from_fn(400, 140, |x, y| {
        let (dx, dy) = (x as f32 - 200.0, y as f32 - 70.0);
        if dx * dx + dy * dy < 65.0 * 65.0 {
            let v = (x as f32 / 400.0 * 255.0) as u8;
            image::Rgba([v, v / 2, 255 - v, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .expect("mã hoá PNG");
    base64::engine::general_purpose::STANDARD.encode(png.into_inner())
}

fn sample_shift() -> ShiftCloseData {
    serde_json::from_value(serde_json::json!({
        "shift": {
            "id": "s1", "device_id": "d1", "device_name": "Quầy chính",
            "opened_by": "u1", "opened_by_name": "Nguyễn Thị Hằng",
            "opened_at": "2026-11-28T00:30:00.000Z", "opening_cash": 500_000,
            "closed_by": "u1", "closed_by_name": "Nguyễn Thị Hằng",
            "closed_at": "2026-11-28T10:45:00.000Z",
            "expected_cash": 3_250_000, "counted_cash": 3_230_000, "diff": -20_000,
            "handed_to_store_fund": 2_730_000, "note": "Thiếu 20.000 do thối nhầm",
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
            {"kind": "receipt", "method": "transfer", "category": "sale", "count": 12, "amount": 1_200_000},
            {"kind": "receipt", "method": "cash", "category": "customer_payment", "count": 1, "amount": 50_000},
            {"kind": "payment", "method": "cash", "category": "sale_return", "count": 1, "amount": 100_000},
            {"kind": "payment", "method": "cash", "category": "other_payment", "count": 1, "amount": 50_000}
        ],
        "store_name": "Tạp hoá Bà Tư — Chợ Bến Thành",
        "store_address": "12 Nguyễn Trãi, Phường Bến Thành, Quận 1, TP. Hồ Chí Minh",
        "store_phone": "0901 234 567"
    }))
    .expect("JSON phiếu chốt ca mẫu")
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("target"));
    std::fs::create_dir_all(&out).expect("tạo thư mục ra");
    let r = ReceiptData {
        logo: Some(sample_logo()),
        ..sample()
    };
    let shift = sample_shift();
    for (paper, tag) in [(Paper::Mm58, "58"), (Paper::Mm80, "80")] {
        let receipt = out.join(format!("receipt-{tag}.png"));
        render(&r, paper).save(&receipt).expect("ghi PNG");
        println!("{}", receipt.display());
        let test = out.join(format!("test-{tag}.png"));
        render_test_page(paper).save(&test).expect("ghi PNG");
        println!("{}", test.display());
        let close = out.join(format!("shift-close-{tag}.png"));
        render_shift_close(&shift, paper)
            .save(&close)
            .expect("ghi PNG");
        println!("{}", close.display());
    }
}
