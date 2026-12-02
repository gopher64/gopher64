//! Fonts and a glyph cache.
//!
//! Chakra Petch (SIL Open Font License, see assets/fonts/OFL.txt) is embedded in the binary and
//! rasterized with `fontdue`, a pure Rust crate that needs no OS font service.

use fontdue::{Font, FontSettings};
use std::collections::HashMap;

const REGULAR: &[u8] = include_bytes!("../../assets/fonts/ChakraPetch-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/ChakraPetch-SemiBold.ttf");

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    SemiBold,
}

pub struct Glyph {
    pub width: usize,
    pub height: usize,
    pub xmin: i32,
    pub ymin: i32,
    pub advance: f32,
    pub coverage: Vec<u8>,
}

pub struct Fonts {
    regular: Font,
    semibold: Font,
    cache: HashMap<(Face, char, u16), Glyph>,
}

impl Fonts {
    pub fn new() -> Self {
        Self {
            regular: Font::from_bytes(REGULAR, FontSettings::default()).expect("embedded font"),
            semibold: Font::from_bytes(SEMIBOLD, FontSettings::default()).expect("embedded font"),
            cache: HashMap::new(),
        }
    }

    fn font(&self, face: Face) -> &Font {
        match face {
            Face::Regular => &self.regular,
            Face::SemiBold => &self.semibold,
        }
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&self, face: Face, px: u16) -> i32 {
        self.font(face)
            .horizontal_line_metrics(px as f32)
            .map_or(px as i32, |m| m.ascent.round() as i32)
    }

    /// The rasterized glyph for `ch`, cached by face and size.
    pub fn glyph(&mut self, face: Face, ch: char, px: u16) -> &Glyph {
        let key = (face, ch, px);
        if !self.cache.contains_key(&key) {
            let (metrics, coverage) = self.font(face).rasterize(ch, px as f32);
            self.cache.insert(
                key,
                Glyph {
                    width: metrics.width,
                    height: metrics.height,
                    xmin: metrics.xmin,
                    ymin: metrics.ymin,
                    advance: metrics.advance_width,
                    coverage,
                },
            );
        }
        &self.cache[&key]
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}
