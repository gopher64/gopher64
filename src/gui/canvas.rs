//! A small software 2D canvas.
//!
//! Pixels are `0xRRGGBBAA` (R in the top byte), the layout `OSScreen` takes, so a finished canvas
//! can be pushed to the console as is. Everything is integer math: the menus have to stay cheap
//! on a 1.24 GHz CPU without SIMD.

use super::font::Fonts;

pub type Color = u32;

/// Builds a color from 8-bit channels.
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | a as u32
}

/// The same color with a new alpha.
pub const fn with_alpha(color: Color, alpha: u8) -> Color {
    (color & 0xFFFF_FF00) | alpha as u32
}

/// Linear blend of two colors, `t` in `0..=255` (0 = `a`, 255 = `b`). Alpha is taken from `a`.
pub fn mix(a: Color, b: Color, t: u32) -> Color {
    let ch = |shift: u32| {
        let x = (a >> shift) & 0xFF;
        let y = (b >> shift) & 0xFF;
        (x * (255 - t) + y * t) / 255
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | (a & 0xFF)
}

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0x0000_00FF; width * height],
        }
    }

    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color);
    }

    /// Paints `src` over the pixel at `index`, honoring the source alpha.
    #[inline]
    fn blend(&mut self, index: usize, src: Color, coverage: u32) {
        let alpha = ((src & 0xFF) * coverage) / 255;
        if alpha == 0 {
            return;
        }
        if alpha >= 255 {
            self.pixels[index] = src | 0xFF;
            return;
        }
        let dst = self.pixels[index];
        let ch = |shift: u32| {
            let s = (src >> shift) & 0xFF;
            let d = (dst >> shift) & 0xFF;
            (s * alpha + d * (255 - alpha)) / 255
        };
        self.pixels[index] = (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | 0xFF;
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w).max(0) as usize).min(self.width);
        let y1 = ((y + h).max(0) as usize).min(self.height);
        for yy in y0..y1 {
            let row = yy * self.width;
            if color & 0xFF == 0xFF {
                self.pixels[row + x0..row + x1].fill(color);
            } else {
                for xx in x0..x1 {
                    self.blend(row + xx, color, 255);
                }
            }
        }
    }

    /// Vertical gradient over the whole canvas rows `y..y + h`.
    pub fn gradient_v(&mut self, y: i32, h: i32, top: Color, bottom: Color) {
        for row in 0..h {
            let t = if h > 1 {
                (row * 255 / (h - 1)) as u32
            } else {
                0
            };
            self.fill_rect(0, y + row, self.width as i32, 1, mix(top, bottom, t));
        }
    }

    /// Coverage (0..=255) of a rounded rectangle at pixel (px, py) relative to its corner.
    fn round_coverage(w: i32, h: i32, r: i32, px: i32, py: i32) -> u32 {
        // distance into the corner circle, only needed inside the four corner squares
        let cx = if px < r {
            r - px
        } else if px >= w - r {
            px - (w - r - 1)
        } else {
            0
        };
        let cy = if py < r {
            r - py
        } else if py >= h - r {
            py - (h - r - 1)
        } else {
            0
        };
        if cx == 0 || cy == 0 {
            return 255;
        }
        // squared distance in 1/16 pixel units to get a one pixel wide soft edge
        let d2 = (cx * cx + cy * cy) as i64;
        let r2 = (r * r) as i64;
        let outer = ((r + 1) * (r + 1)) as i64;
        if d2 <= r2 {
            255
        } else if d2 >= outer {
            0
        } else {
            (255 * (outer - d2) / (outer - r2)) as u32
        }
    }

    pub fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: Color) {
        let r = r.min(w / 2).min(h / 2).max(0);
        for py in 0..h {
            let yy = y + py;
            if yy < 0 || yy >= self.height as i32 {
                continue;
            }
            for px in 0..w {
                let xx = x + px;
                if xx < 0 || xx >= self.width as i32 {
                    continue;
                }
                let coverage = Self::round_coverage(w, h, r, px, py);
                self.blend(yy as usize * self.width + xx as usize, color, coverage);
            }
        }
    }

    /// Outline of a rounded rectangle, `thick` pixels wide, drawn inside the bounds.
    #[allow(clippy::too_many_arguments)] // drawing primitives take a rectangle plus style
    pub fn stroke_round_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        thick: i32,
        color: Color,
    ) {
        let r = r.min(w / 2).min(h / 2).max(0);
        for py in 0..h {
            let yy = y + py;
            if yy < 0 || yy >= self.height as i32 {
                continue;
            }
            for px in 0..w {
                let xx = x + px;
                if xx < 0 || xx >= self.width as i32 {
                    continue;
                }
                let outer = Self::round_coverage(w, h, r, px, py);
                let inner = if px >= thick && py >= thick && px < w - thick && py < h - thick {
                    Self::round_coverage(
                        w - 2 * thick,
                        h - 2 * thick,
                        (r - thick).max(0),
                        px - thick,
                        py - thick,
                    )
                } else {
                    0
                };
                let coverage = outer.saturating_sub(inner);
                if coverage > 0 {
                    self.blend(yy as usize * self.width + xx as usize, color, coverage);
                }
            }
        }
    }

    /// Soft glow around a rounded rectangle: a few expanding translucent outlines.
    #[allow(clippy::too_many_arguments)] // drawing primitives take a rectangle plus style
    pub fn glow(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: Color, spread: i32) {
        for i in (1..=spread).rev() {
            let alpha = (60 * (spread - i + 1) / spread) as u8;
            self.stroke_round_rect(
                x - i,
                y - i,
                w + 2 * i,
                h + 2 * i,
                r + i,
                1,
                with_alpha(color, alpha),
            );
        }
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, color: Color) {
        self.fill_round_rect(cx - r, cy - r, 2 * r, 2 * r, r, color);
    }

    /// Darkens every pixel (`amount` 0..=255, 255 = black).
    pub fn dim(&mut self, amount: u32) {
        for p in self.pixels.iter_mut() {
            let ch = |shift: u32| (((*p >> shift) & 0xFF) * (255 - amount)) / 255;
            *p = (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | 0xFF;
        }
    }

    /// Draws `text` with its top-left at (x, y). Returns the advance width in pixels.
    #[allow(clippy::too_many_arguments)] // drawing primitives take a rectangle plus style
    pub fn text(
        &mut self,
        fonts: &mut Fonts,
        face: super::font::Face,
        px: u16,
        x: i32,
        y: i32,
        color: Color,
        text: &str,
    ) -> i32 {
        let ascent = fonts.ascent(face, px);
        let mut pen = x as f32;
        for ch in text.chars() {
            let glyph = fonts.glyph(face, ch, px);
            let gx = pen as i32 + glyph.xmin;
            let gy = y + ascent - glyph.ymin - glyph.height as i32;
            for row in 0..glyph.height {
                let yy = gy + row as i32;
                if yy < 0 || yy >= self.height as i32 {
                    continue;
                }
                for col in 0..glyph.width {
                    let xx = gx + col as i32;
                    if xx < 0 || xx >= self.width as i32 {
                        continue;
                    }
                    let cov = glyph.coverage[row * glyph.width + col] as u32;
                    if cov != 0 {
                        self.blend(yy as usize * self.width + xx as usize, color, cov);
                    }
                }
            }
            pen += glyph.advance;
        }
        pen as i32 - x
    }

    /// Width of `text` in pixels.
    pub fn text_width(fonts: &mut Fonts, face: super::font::Face, px: u16, text: &str) -> i32 {
        let mut width = 0.0;
        for ch in text.chars() {
            width += fonts.glyph(face, ch, px).advance;
        }
        width as i32
    }

    /// Nearest-neighbor copy of a `0xRRGGBBAA` image centered and scaled to fit inside the canvas.
    pub fn blit_fit(&mut self, src: &[u32], src_w: usize, src_h: usize) {
        if src_w == 0 || src_h == 0 {
            return;
        }
        let scale_x = self.width * 256 / src_w;
        let scale_y = self.height * 256 / src_h;
        let scale = scale_x.min(scale_y);
        let out_w = src_w * scale / 256;
        let out_h = src_h * scale / 256;
        let x0 = (self.width - out_w) / 2;
        let y0 = (self.height - out_h) / 2;
        for y in 0..out_h {
            let sy = y * 256 / scale;
            for x in 0..out_w {
                let sx = x * 256 / scale;
                self.pixels[(y0 + y) * self.width + x0 + x] = src[sy * src_w + sx] | 0xFF;
            }
        }
    }
}
