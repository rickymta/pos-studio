//! Khung vẽ 1-bit cao dần theo nội dung (chữ, đường kẻ, ma trận mã vạch / QR).

use image::{GrayImage, Luma};

use crate::font::{self, Style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Center,
}

/// Ảnh trắng rộng `width` chấm; mỗi lần thêm nội dung thì cao thêm.
pub(crate) struct Canvas {
    width: u32,
    margin: u32,
    height: u32,
    /// Một byte mỗi pixel: 0 = đen, 255 = trắng.
    buf: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, margin: u32) -> Canvas {
        Canvas {
            width,
            margin,
            height: 0,
            buf: Vec::new(),
        }
    }

    fn left(&self) -> f32 {
        self.margin as f32
    }

    fn right(&self) -> f32 {
        (self.width - self.margin) as f32
    }

    pub fn inner_width(&self) -> f32 {
        self.right() - self.left()
    }

    /// Thêm `h` dòng trắng, trả toạ độ y của dòng đầu.
    fn grow(&mut self, h: u32) -> u32 {
        let top = self.height;
        self.height += h;
        self.buf
            .resize((self.width as usize) * (self.height as usize), 255);
        top
    }

    fn set_black(&mut self, x: i64, y: i64) {
        if (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y) {
            self.buf[(y as usize) * (self.width as usize) + (x as usize)] = 0;
        }
    }

    pub fn gap(&mut self, h: u32) {
        self.grow(h);
    }

    fn draw_line(&mut self, style: Style, x: f32, s: &str) {
        let top = self.grow(style.line_height()) as f32;
        let mut px = Vec::new();
        font::draw(style, x, top, s, |x, y| px.push((x, y)));
        for (x, y) in px {
            self.set_black(x, y);
        }
    }

    fn x_for(&self, style: Style, s: &str, align: Align) -> f32 {
        let w = font::text_width(style, s);
        match align {
            Align::Left => self.left(),
            Align::Center => self.left() + ((self.inner_width() - w) / 2.0).max(0.0),
        }
    }

    /// Đoạn chữ xuống dòng theo bề rộng, mỗi dòng căn theo `align`.
    pub fn text(&mut self, style: Style, s: &str, align: Align) {
        let s = font::prepare(s);
        for line in font::wrap(style, &s, self.inner_width()) {
            let x = self.x_for(style, &line, align);
            self.draw_line(style, x, &line);
        }
    }

    /// Chữ trái và chữ phải trên cùng một dòng. Chữ trái dài thì xuống dòng trong phần còn lại;
    /// chữ phải nằm ở dòng cuối của chữ trái. `left_x` là lề trái (tính từ lề trang).
    pub fn pair(&mut self, style: Style, left_x: f32, left: &str, right: &str) {
        let (left, right) = (font::prepare(left), font::prepare(right));
        let rw = font::text_width(style, &right);
        let gap = style.px * 0.6;
        let avail = (self.inner_width() - left_x - rw - gap).max(style.px * 4.0);
        let lines = font::wrap(style, &left, avail);
        let last = lines.len() - 1;
        for (i, line) in lines.iter().enumerate() {
            let top = self.grow(style.line_height()) as f32;
            let mut px = Vec::new();
            font::draw(style, self.left() + left_x, top, line, |x, y| {
                px.push((x, y))
            });
            if i == last {
                font::draw(style, self.right() - rw, top, &right, |x, y| {
                    px.push((x, y))
                });
            }
            for (x, y) in px {
                self.set_black(x, y);
            }
        }
    }

    /// Đường kẻ đứt nét ngang trang, cao `h` chấm (nét 2 chấm ở giữa).
    pub fn rule(&mut self, h: u32) {
        let top = self.grow(h);
        let y = i64::from(top + h / 2);
        let (l, r) = (self.margin, self.width - self.margin);
        for x in l..r {
            if (x - l) % 8 < 5 {
                self.set_black(i64::from(x), y);
                self.set_black(i64::from(x), y - 1);
            }
        }
    }

    /// Ma trận ô vuông `cols` cột (hàng nối tiếp trong `dark`), mỗi ô `module` × `row_h` chấm,
    /// căn giữa trang.
    pub fn matrix(&mut self, cols: usize, dark: &[bool], module: u32, row_h: u32) {
        if cols == 0 {
            return;
        }
        let rows = dark.len() / cols;
        let w = cols as u32 * module;
        let x0 = self.margin + (self.width - 2 * self.margin).saturating_sub(w) / 2;
        let top = self.grow(rows as u32 * row_h);
        for (i, &d) in dark.iter().enumerate() {
            if !d {
                continue;
            }
            let (c, r) = ((i % cols) as u32, (i / cols) as u32);
            for dy in 0..row_h {
                for dx in 0..module {
                    self.set_black(
                        i64::from(x0 + c * module + dx),
                        i64::from(top + r * row_h + dy),
                    );
                }
            }
        }
    }

    /// Ảnh 1-bit (pixel 0 = đen) căn giữa trang; ảnh rộng hơn trang thì phần thừa bị cắt.
    pub fn image(&mut self, img: &GrayImage) {
        let w = img.width();
        let x0 = self.margin + (self.width - 2 * self.margin).saturating_sub(w) / 2;
        let top = self.grow(img.height());
        for (x, y, p) in img.enumerate_pixels() {
            if p.0[0] == 0 {
                self.set_black(i64::from(x0 + x), i64::from(top + y));
            }
        }
    }

    pub fn finish(mut self) -> GrayImage {
        if self.height == 0 {
            self.grow(1);
        }
        let width = self.width;
        GrayImage::from_raw(width, self.height, self.buf)
            .unwrap_or_else(|| GrayImage::from_pixel(width, 1, Luma([255])))
    }
}
