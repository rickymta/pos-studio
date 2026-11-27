//! Mã hoá ESC/POS: ảnh raster `GS v 0`, cắt giấy, mở ngăn kéo.

use image::GrayImage;

/// `ESC p 0 25 250`: xung mở ngăn kéo nối chân 2 (50 ms bật, 500 ms tắt).
pub const DRAWER_KICK: [u8; 5] = [0x1B, 0x70, 0x00, 0x19, 0xFA];

/// `ESC @`: khởi tạo máy in.
const INIT: [u8; 2] = [0x1B, 0x40];
/// `ESC d 4`: đẩy giấy 4 dòng để phần cuối qua khỏi dao cắt.
const FEED: [u8; 3] = [0x1B, 0x64, 0x04];
/// `GS V 66 0`: đẩy giấy tới dao rồi cắt.
const CUT: [u8; 4] = [0x1D, 0x56, 0x42, 0x00];
/// Số dòng ảnh mỗi lệnh `GS v 0` (máy in rẻ hay giới hạn bộ đệm của một lệnh).
const BAND_ROWS: u32 = 128;

/// Ảnh → `ESC @`, mỗi dải 128 dòng một lệnh `GS v 0` (`1D 76 30 00 xL xH yL yH` + dữ liệu; bit
/// 1 = chấm đen, pixel < 128 là đen), `ESC d 4`, rồi `GS V 66 0`.
pub fn escpos_raster(img: &GrayImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let row_bytes = w.div_ceil(8);
    let mut out = Vec::with_capacity((row_bytes * h) as usize + 64);
    out.extend_from_slice(&INIT);
    let mut y0 = 0;
    while y0 < h {
        let rows = BAND_ROWS.min(h - y0);
        out.extend_from_slice(&[
            0x1D,
            0x76,
            0x30,
            0x00,
            (row_bytes & 0xFF) as u8,
            (row_bytes >> 8) as u8,
            (rows & 0xFF) as u8,
            (rows >> 8) as u8,
        ]);
        for y in y0..y0 + rows {
            for bx in 0..row_bytes {
                let mut byte = 0u8;
                for bit in 0..8 {
                    let x = bx * 8 + bit;
                    if x < w && img.get_pixel(x, y).0[0] < 128 {
                        byte |= 0x80 >> bit;
                    }
                }
                out.push(byte);
            }
        }
        y0 += rows;
    }
    out.extend_from_slice(&FEED);
    out.extend_from_slice(&CUT);
    out
}

/// Một lệnh in gồm `copies` bản (kẹp vào 1..=3) của ảnh, bản nào cũng tự cắt giấy.
/// `open_drawer` thì chèn [`DRAWER_KICK`] ngay sau `ESC @` của bản đầu (chỉ bản đầu).
pub fn print_job(img: &GrayImage, copies: u8, open_drawer: bool) -> Vec<u8> {
    let one = escpos_raster(img);
    let copies = copies.clamp(1, 3);
    let mut out = Vec::with_capacity(one.len() * usize::from(copies) + DRAWER_KICK.len());
    for i in 0..copies {
        if i == 0 && open_drawer {
            out.extend_from_slice(&one[..INIT.len()]);
            out.extend_from_slice(&DRAWER_KICK);
            out.extend_from_slice(&one[INIT.len()..]);
        } else {
            out.extend_from_slice(&one);
        }
    }
    out
}

/// Lệnh chỉ mở ngăn kéo: `ESC @` + [`DRAWER_KICK`].
pub fn drawer_job() -> Vec<u8> {
    let mut out = INIT.to_vec();
    out.extend_from_slice(&DRAWER_KICK);
    out
}
