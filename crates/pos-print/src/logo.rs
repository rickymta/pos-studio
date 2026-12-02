//! Logo cửa hàng trên hoá đơn: PNG (base64) → ảnh 1-bit đã hoà sắc Floyd–Steinberg.

use std::io::Cursor;

use base64::Engine;
use image::imageops::FilterType;
use image::{GrayImage, ImageFormat, ImageReader, Limits, Luma};

/// Base64 dài hơn mức này thì bỏ qua (logo lưu ở máy chính ≤ 64 KB).
const MAX_BASE64: usize = 512 * 1024;
/// Cạnh tối đa của PNG được giải mã.
const MAX_DIMENSION: u32 = 4096;
/// Chiều cao tối đa của logo khi in (chấm, ~25 mm).
const MAX_HEIGHT: u32 = 200;

/// Logo đã thu về rộng ≤ `max_w` và cao ≤ 200 chấm (giữ tỉ lệ, không phóng to), phủ nền trắng
/// lên phần trong suốt, hoà sắc ra hai mức 0 / 255. Base64 / PNG hỏng → `None`: hoá đơn vẫn in,
/// chỉ không có logo.
pub(crate) fn logo_bitmap(png_base64: &str, max_w: u32) -> Option<GrayImage> {
    let b64 = png_base64.trim();
    if b64.is_empty() || b64.len() > MAX_BASE64 || max_w == 0 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let gray = GrayImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let lum = (299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000;
        let a = u32::from(a);
        Luma([((lum * a + 255 * (255 - a) + 127) / 255) as u8])
    });

    let scale = (f64::from(max_w) / f64::from(w))
        .min(f64::from(MAX_HEIGHT) / f64::from(h))
        .min(1.0);
    let nw = ((f64::from(w) * scale).round() as u32).clamp(1, max_w);
    let nh = ((f64::from(h) * scale).round() as u32).clamp(1, MAX_HEIGHT);
    let fitted = if (nw, nh) == (w, h) {
        gray
    } else {
        image::imageops::resize(&gray, nw, nh, FilterType::Triangle)
    };
    Some(dither(&fitted))
}

/// Hoà sắc Floyd–Steinberg (quét trái sang phải), ngưỡng 128: kết quả chỉ có 0 và 255.
pub(crate) fn dither(img: &GrayImage) -> GrayImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut err: Vec<f32> = img.pixels().map(|p| f32::from(p.0[0])).collect();
    let mut out = GrayImage::new(img.width(), img.height());
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let old = err[i];
            let new = if old < 128.0 { 0.0 } else { 255.0 };
            out.put_pixel(x as u32, y as u32, Luma([new as u8]));
            let e = old - new;
            if x + 1 < w {
                err[i + 1] += e * 7.0 / 16.0;
            }
            if y + 1 < h {
                if x > 0 {
                    err[i + w - 1] += e * 3.0 / 16.0;
                }
                err[i + w] += e * 5.0 / 16.0;
                if x + 1 < w {
                    err[i + w + 1] += e * 1.0 / 16.0;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_b64(img: &image::DynamicImage) -> String {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        base64::engine::general_purpose::STANDARD.encode(out.into_inner())
    }

    #[test]
    fn dither_mid_gray_is_about_half_black() {
        let img = GrayImage::from_pixel(40, 40, Luma([128]));
        let d = dither(&img);
        assert!(d.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255));
        let black = d.pixels().filter(|p| p.0[0] == 0).count();
        assert!((700..=900).contains(&black), "{black}");
        // Trắng / đen tuyệt đối giữ nguyên.
        assert!(
            dither(&GrayImage::from_pixel(5, 5, Luma([255])))
                .pixels()
                .all(|p| p.0[0] == 255)
        );
        assert!(
            dither(&GrayImage::from_pixel(5, 5, Luma([0])))
                .pixels()
                .all(|p| p.0[0] == 0)
        );
    }

    #[test]
    fn logo_fits_width_and_height_and_rejects_garbage() {
        let img = image::DynamicImage::ImageLuma8(GrayImage::from_pixel(576, 200, Luma([0])));
        let b = logo_bitmap(&png_b64(&img), 460).unwrap();
        assert_eq!(b.width(), 460);
        assert_eq!(b.height(), 160);
        let tall = image::DynamicImage::ImageLuma8(GrayImage::from_pixel(100, 400, Luma([0])));
        let b = logo_bitmap(&png_b64(&tall), 460).unwrap();
        assert_eq!((b.width(), b.height()), (50, 200));
        // Trong suốt → trắng.
        let clear = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            10,
            10,
            image::Rgba([0, 0, 0, 0]),
        ));
        let b = logo_bitmap(&png_b64(&clear), 460).unwrap();
        assert!(b.pixels().all(|p| p.0[0] == 255));

        assert!(logo_bitmap("", 460).is_none());
        assert!(logo_bitmap("không phải base64!!", 460).is_none());
        assert!(
            logo_bitmap("aGVsbG8=", 460).is_none(),
            "base64 hợp lệ nhưng không phải PNG"
        );
    }
}
