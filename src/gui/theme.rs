//! Colors and metrics of the N64 green theme.
//!
//! Dark green surfaces with a bright "jungle green" accent (the translucent green N64 shell) and the
//! four logo colors for the button glyphs. Text pairs were checked for at least 4.5:1 contrast:
//! TEXT on PANEL is about 12:1, TEXT_DIM on PANEL about 6.6:1, ON_PRIMARY on PRIMARY about 8.7:1.

use super::canvas::{Color, rgba};

pub const BG_TOP: Color = rgba(0x05, 0x10, 0x09, 0xFF);
pub const BG_BOTTOM: Color = rgba(0x0D, 0x27, 0x17, 0xFF);
pub const PANEL: Color = rgba(0x10, 0x28, 0x1A, 0xFF);
pub const PANEL_RAISED: Color = rgba(0x16, 0x36, 0x23, 0xFF);
pub const BORDER: Color = rgba(0x25, 0x5C, 0x3A, 0xFF);

pub const PRIMARY: Color = rgba(0x2E, 0xCC, 0x71, 0xFF);
pub const PRIMARY_DARK: Color = rgba(0x1B, 0x8F, 0x4E, 0xFF);
pub const ON_PRIMARY: Color = rgba(0x04, 0x13, 0x0A, 0xFF);

pub const TEXT: Color = rgba(0xE8, 0xF5, 0xEC, 0xFF);
pub const TEXT_DIM: Color = rgba(0x8F, 0xB0, 0x9C, 0xFF);

pub const N64_RED: Color = rgba(0xE5, 0x48, 0x4D, 0xFF);
pub const N64_BLUE: Color = rgba(0x3B, 0x82, 0xF6, 0xFF);
pub const N64_YELLOW: Color = rgba(0xF2, 0xC9, 0x4C, 0xFF);

/// Design size. The TV shows it 1:1 and the GamePad scales it by 2/3.
pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 720;

pub const MARGIN: i32 = 64;
pub const HEADER_H: i32 = 112;
pub const FOOTER_H: i32 = 84;
pub const RADIUS: i32 = 14;

pub const SIZE_TITLE: u16 = 52;
pub const SIZE_H2: u16 = 34;
pub const SIZE_BODY: u16 = 28;
pub const SIZE_SMALL: u16 = 22;

/// WCAG contrast ratio between two colors (1.0 to 21.0).
pub fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |c: Color| {
        let channel = |shift: u32| {
            let v = ((c >> shift) & 0xFF) as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8)
    };
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}
