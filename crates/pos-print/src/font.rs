//! Font nhúng (DejaVu Sans Condensed từ crate `dejavu`) và vẽ chữ 1-bit.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use image::{GrayImage, Luma};
use unicode_normalization::UnicodeNormalization;

/// Pixel có độ phủ từ ngưỡng này trở lên thì in đen.
const COVERAGE_THRESHOLD: f32 = 0.5;

struct Fonts {
    regular: FontRef<'static>,
    bold: FontRef<'static>,
}

fn fonts() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| Fonts {
        regular: FontRef::try_from_slice(dejavu::sans_condensed::regular())
            .expect("font DejaVu Sans Condensed nhúng sẵn phải đọc được"),
        bold: FontRef::try_from_slice(dejavu::sans_condensed::bold())
            .expect("font DejaVu Sans Condensed Bold nhúng sẵn phải đọc được"),
    })
}

/// Cỡ và độ đậm của một dòng chữ.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Style {
    pub px: f32,
    pub bold: bool,
}

impl Style {
    fn font(self) -> &'static FontRef<'static> {
        if self.bold {
            &fonts().bold
        } else {
            &fonts().regular
        }
    }

    /// Chiều cao một dòng (ascent − descent + line gap), làm tròn lên.
    pub fn line_height(self) -> u32 {
        let f = self.font().as_scaled(PxScale::from(self.px));
        (f.ascent() - f.descent() + f.line_gap()).ceil() as u32
    }
}

/// Chuẩn hoá chữ trước khi đo / vẽ: NFC (để "Hoà" dạng NFD và NFC vẽ ra như nhau) và đổi ký tự
/// điều khiển (tab, xuống dòng…) thành dấu cách.
pub(crate) fn prepare(s: &str) -> String {
    s.nfc()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Bề rộng (chấm) của chuỗi đã [`prepare`].
pub(crate) fn text_width(style: Style, s: &str) -> f32 {
    let f = style.font().as_scaled(PxScale::from(style.px));
    let mut w = 0.0;
    let mut prev = None;
    for c in s.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            w += f.kern(p, id);
        }
        w += f.h_advance(id);
        prev = Some(id);
    }
    w
}

/// Vẽ chuỗi đã [`prepare`] với góc trên trái `(x, top)`; `set` nhận toạ độ từng pixel đen.
pub(crate) fn draw(style: Style, x: f32, top: f32, s: &str, mut set: impl FnMut(i64, i64)) {
    let font = style.font();
    let scale = PxScale::from(style.px);
    let f = font.as_scaled(scale);
    let baseline = top + f.ascent();
    let mut caret = x;
    let mut prev = None;
    for c in s.chars() {
        let id = f.glyph_id(c);
        if let Some(p) = prev {
            caret += f.kern(p, id);
        }
        let glyph = id.with_scale_and_position(scale, point(caret, baseline));
        caret += f.h_advance(id);
        prev = Some(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let b = outline.px_bounds();
            let (bx, by) = (b.min.x as i64, b.min.y as i64);
            outline.draw(|gx, gy, cov| {
                if cov >= COVERAGE_THRESHOLD {
                    set(bx + i64::from(gx), by + i64::from(gy));
                }
            });
        }
    }
}

/// Chia chuỗi đã [`prepare`] thành các dòng rộng không quá `max_w` chấm: ngắt ở dấu cách, từ
/// dài hơn một dòng thì cắt theo ký tự. Chuỗi rỗng ra một dòng rỗng.
pub(crate) fn wrap(style: Style, s: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let candidate = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if text_width(style, &candidate) <= max_w {
            cur = candidate;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if text_width(style, word) <= max_w {
            cur = word.to_string();
            continue;
        }
        for c in word.chars() {
            let mut next = cur.clone();
            next.push(c);
            if !cur.is_empty() && text_width(style, &next) > max_w {
                lines.push(std::mem::take(&mut cur));
                cur.push(c);
            } else {
                cur = next;
            }
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Font có glyph thật (không phải `.notdef`) cho ký tự `c`.
pub fn font_has_glyph(c: char, bold: bool) -> bool {
    let font = if bold {
        &fonts().bold
    } else {
        &fonts().regular
    };
    font.glyph_id(c).0 != 0
}

/// Vẽ một dòng chữ (đã chuẩn hoá NFC) thành ảnh 1-bit vừa khít bề rộng chữ, cao một dòng.
/// Dùng để kiểm tra font; hoá đơn dùng [`crate::render`].
pub fn render_text_line(text: &str, px: f32, bold: bool) -> GrayImage {
    let style = Style { px, bold };
    let s = prepare(text);
    let w = text_width(style, &s).ceil().max(1.0) as u32 + 2;
    let h = style.line_height().max(1);
    let mut img = GrayImage::from_pixel(w, h, Luma([255]));
    draw(style, 1.0, 0.0, &s, |x, y| {
        if (0..i64::from(w)).contains(&x) && (0..i64::from(h)).contains(&y) {
            img.put_pixel(x as u32, y as u32, Luma([0]));
        }
    });
    img
}
