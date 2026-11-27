//! Ghi ảnh hoá đơn mẫu `receipt-58.png`, `receipt-80.png` và trang in thử `test-58.png`,
//! `test-80.png` để xem bằng mắt (chữ tiếng Việt, mã vạch, QR).
//!
//! `cargo run -p pos-print --example render_sample [thư-mục-ra]`; mặc định thư mục ra là
//! `$CARGO_TARGET_DIR` hoặc `target`.

use std::path::PathBuf;

use pos_print::{Paper, ReceiptData, ReceiptLine, render, render_test_page};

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
    }
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("target"));
    std::fs::create_dir_all(&out).expect("tạo thư mục ra");
    let r = sample();
    for (paper, tag) in [(Paper::Mm58, "58"), (Paper::Mm80, "80")] {
        let receipt = out.join(format!("receipt-{tag}.png"));
        render(&r, paper).save(&receipt).expect("ghi PNG");
        println!("{}", receipt.display());
        let test = out.join(format!("test-{tag}.png"));
        render_test_page(paper).save(&test).expect("ghi PNG");
        println!("{}", test.display());
    }
}
