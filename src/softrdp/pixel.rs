//! Per-pixel work: colour combiner, blender, Z compare and update, and the framebuffer
//! format conversions. Colours are `[r, g, b, a]` in 0..=255.

use super::mem::Rdram;
use super::state::State;

/// Inputs the combiner selects from, for one pixel.
#[derive(Clone, Copy, Default)]
pub struct Inputs {
    pub shade: [i32; 4],
    pub tex0: [i32; 4],
    pub tex1: [i32; 4],
    pub prim: [i32; 4],
    pub env: [i32; 4],
    pub lod_frac: i32,
    pub prim_lod: i32,
}

fn rgb_source(sel: u32, comb: [i32; 4], i: &Inputs) -> [i32; 4] {
    match sel {
        0 => comb,
        1 => i.tex0,
        2 => i.tex1,
        3 => i.prim,
        4 => i.shade,
        5 => i.env,
        6 => [255; 4],
        _ => [0; 4],
    }
}

/// Alpha value picked by the A/B/D alpha selectors (also the RGB C selectors, which broadcast it).
fn alpha_source(sel: u32, comb: [i32; 4], i: &Inputs) -> i32 {
    match sel {
        0 => comb[3],
        1 => i.tex0[3],
        2 => i.tex1[3],
        3 => i.prim[3],
        4 => i.shade[3],
        5 => i.env[3],
        6 => 255,
        _ => 0,
    }
}

/// RGB C selector, the multiplier. Codes 0 to 5 pick a colour channel by channel, 7 to 12 broadcast
/// the alpha of a source, 13 and 14 are the LOD fractions. KEY_SCALE (6) and K5 (15) are not modelled.
fn rgb_c_source(sel: u32, comb: [i32; 4], i: &Inputs) -> [i32; 4] {
    match sel {
        0..=5 => rgb_source(sel, comb, i),
        7 => [comb[3]; 4],
        8 => [i.tex0[3]; 4],
        9 => [i.tex1[3]; 4],
        10 => [i.prim[3]; 4],
        11 => [i.shade[3]; 4],
        12 => [i.env[3]; 4],
        13 => [i.lod_frac; 4],
        14 => [i.prim_lod; 4],
        _ => [0; 4],
    }
}

/// Alpha C selector: LOD fraction, the alpha of a source, or the primitive LOD fraction.
fn alpha_c_source(sel: u32, comb: [i32; 4], i: &Inputs) -> i32 {
    match sel {
        0 => i.lod_frac,
        1..=5 => alpha_source(sel, comb, i),
        6 => i.prim_lod,
        _ => 0,
    }
}

#[inline]
fn mix(a: i32, b: i32, c: i32, d: i32) -> i32 {
    // The multiplier is 0..=255 on the wire but means 0..=256, so full intensity is exact.
    let c = c + (c >> 7);
    ((((a - b) * c) + 128) >> 8).saturating_add(d).clamp(0, 255)
}

/// The four selector words of one combiner cycle, decoded from SET_COMBINE.
#[derive(Clone, Copy)]
pub struct Cycle {
    rgb: [u32; 4],
    rgb_c: u32,
    alpha: [u32; 4],
    alpha_c: u32,
}

pub fn decode_combine(w: [u32; 2]) -> [Cycle; 2] {
    let (w0, w1) = (w[0], w[1]);
    let c0 = Cycle {
        rgb: [(w0 >> 20) & 0xF, (w1 >> 28) & 0xF, (w1 >> 15) & 7, 0],
        rgb_c: (w0 >> 15) & 0x1F,
        alpha: [(w0 >> 12) & 7, (w1 >> 12) & 7, (w1 >> 9) & 7, 0],
        alpha_c: (w0 >> 9) & 7,
    };
    let c1 = Cycle {
        rgb: [(w0 >> 5) & 0xF, (w1 >> 24) & 0xF, (w1 >> 6) & 7, 0],
        rgb_c: w0 & 0x1F,
        alpha: [(w1 >> 21) & 7, (w1 >> 3) & 7, w1 & 7, 0],
        alpha_c: (w1 >> 18) & 7,
    };
    [c0, c1]
}

/// Runs the colour combiner for `cycles` (1 or 2) and returns the last cycle's colour.
pub fn combine(st: &State, inputs: &Inputs, cycles: usize) -> [i32; 4] {
    combine_with(&decode_combine(st.combine), inputs, cycles)
}

/// Same as `combine`, with the selectors already decoded. A primitive decodes them once, not for
/// every pixel.
pub fn combine_with(sel: &[Cycle; 2], inputs: &Inputs, cycles: usize) -> [i32; 4] {
    let mut comb = [0i32; 4];
    for cycle in sel.iter().take(cycles) {
        // Cycle 1 can read cycle 0's output as "combined"; cycle 0 reads zero.
        let [ra, rb, rd, _] = cycle.rgb;
        let rc = rgb_c_source(cycle.rgb_c, comb, inputs);
        let aa = alpha_source(cycle.alpha[0], comb, inputs);
        let ab = alpha_source(cycle.alpha[1], comb, inputs);
        let ad = alpha_source(cycle.alpha[2], comb, inputs);
        let ac = alpha_c_source(cycle.alpha_c, comb, inputs);
        let a = rgb_source(ra, comb, inputs);
        let b = rgb_b(rb, comb, inputs);
        let d = rgb_source(rd, comb, inputs);
        let mut out = [0i32; 4];
        for ch in 0..3 {
            out[ch] = mix(a[ch], b[ch], rc[ch], d[ch]);
        }
        out[3] = mix(aa, ab, ac, ad);
        comb = out;
    }
    comb
}

/// The RGB B selector differs from A only in its last two codes, which are zero.
fn rgb_b(sel: u32, comb: [i32; 4], i: &Inputs) -> [i32; 4] {
    if sel == 6 || sel == 7 {
        [0; 4]
    } else {
        rgb_source(sel, comb, i)
    }
}

/// Blender selectors for one cycle (from SET_OTHER_MODES, low word).
fn blend_selectors(st: &State, cycle: usize) -> [u32; 4] {
    let w = st.other_modes[1];
    if cycle == 0 {
        [(w >> 30) & 3, (w >> 26) & 3, (w >> 22) & 3, (w >> 18) & 3]
    } else {
        [(w >> 28) & 3, (w >> 24) & 3, (w >> 20) & 3, (w >> 16) & 3]
    }
}

/// Blends `pixel` with the framebuffer colour `mem` as the RDP blender does (no coverage).
pub fn blend(st: &State, pixel: [i32; 4], mem: [i32; 4], cycle: usize, fog: [i32; 4]) -> [i32; 4] {
    let [m1a, m1b, m2a, m2b] = blend_selectors(st, cycle);
    let shade_a = pixel[3];
    let p = match m1a {
        0 => pixel,
        1 => mem,
        2 => rgba(st.blend_color),
        _ => fog,
    };
    let a = match m1b {
        0 => pixel[3],
        1 => fog[3],
        2 => shade_a,
        _ => 0,
    };
    let m = match m2a {
        0 => pixel,
        1 => mem,
        2 => rgba(st.blend_color),
        _ => fog,
    };
    let b = match m2b {
        0 => 255 - a,
        1 => mem[3],
        2 => 255,
        _ => 0,
    };
    let den = a + b;
    let mut out = [0i32; 4];
    for ch in 0..4 {
        out[ch] = if den > 0 {
            ((p[ch] * a + m[ch] * b) / den).clamp(0, 255)
        } else {
            p[ch]
        };
    }
    out
}

/// Colour of a 32-bit packed RGBA word (R in the top byte).
#[inline]
pub fn rgba(v: u32) -> [i32; 4] {
    [
        (v >> 24) as i32,
        ((v >> 16) & 0xFF) as i32,
        ((v >> 8) & 0xFF) as i32,
        (v & 0xFF) as i32,
    ]
}

/// Framebuffer description for the current colour image.
#[derive(Clone, Copy)]
pub struct Target {
    pub base: u32,
    pub width: u32,
    /// 0 = 4 bit, 1 = 8 bit, 2 = 16 bit, 3 = 32 bit.
    pub size: u32,
    pub z_base: u32,
}

impl Target {
    pub fn new(st: &State) -> Self {
        Self {
            base: st.color_image[1] & 0xFF_FFFF,
            width: (st.color_image[0] & 0x3FF) + 1,
            size: (st.color_image[0] >> 19) & 3,
            z_base: st.z_image & 0xFF_FFFF,
        }
    }

    #[inline]
    fn index(&self, x: i32, y: i32) -> u32 {
        (y as u32).wrapping_mul(self.width).wrapping_add(x as u32)
    }

    /// Colour of the pixel as stored in the framebuffer (converted to 8-bit RGBA).
    pub fn read(&self, ram: &Rdram, x: i32, y: i32) -> [i32; 4] {
        let idx = self.index(x, y);
        match self.size {
            2 => super::sample::rgba5551(ram.half(self.base.wrapping_add(idx * 2))),
            3 => rgba(ram.word(self.base.wrapping_add(idx * 4))),
            1 => {
                let v = i32::from(ram.byte(self.base.wrapping_add(idx)));
                [v, v, v, 255]
            }
            _ => [0; 4],
        }
    }

    pub fn write(&self, ram: &mut Rdram, x: i32, y: i32, c: [i32; 4]) {
        let idx = self.index(x, y);
        let [r, g, b, a] = [c[0] as u32, c[1] as u32, c[2] as u32, c[3] as u32];
        match self.size {
            2 => {
                let v = ((r >> 3) << 11) | ((g >> 3) << 6) | ((b >> 3) << 1) | u32::from(a >= 128);
                ram.set_half(self.base.wrapping_add(idx * 2), v as u16);
            }
            3 => ram.set_word(
                self.base.wrapping_add(idx * 4),
                (r << 24) | (g << 16) | (b << 8) | a,
            ),
            1 => ram.set_byte(self.base.wrapping_add(idx), r as u8),
            _ => {}
        }
    }

    /// Writes a raw 16-bit value (copy mode). Other formats are left alone.
    pub fn write_raw16(&self, ram: &mut Rdram, x: i32, y: i32, raw: u16) {
        if self.size == 2 {
            ram.set_half(self.base.wrapping_add(self.index(x, y) * 2), raw);
        }
    }

    pub fn z_read(&self, ram: &Rdram, x: i32, y: i32) -> u16 {
        ram.half(self.z_base.wrapping_add(self.index(x, y) * 2))
    }

    pub fn z_write(&self, ram: &mut Rdram, x: i32, y: i32, z: u16) {
        ram.set_half(self.z_base.wrapping_add(self.index(x, y) * 2), z);
    }
}

/// Decodes a stored 16-bit Z to an 18-bit depth.
pub fn z_decompress(z: u16) -> i32 {
    let z = i32::from(z);
    let exponent = z >> 11;
    let mantissa = z & 0x7FF;
    let shift = (6 - exponent).max(0);
    let base = 0x40000 - (0x40000 >> exponent);
    (mantissa << shift) + base
}

/// Encodes an 18-bit depth as the stored 16-bit Z.
pub fn z_compress(z: i32) -> u16 {
    let inv = (0x3FFFF - z).max(1);
    let msb = 31 - (inv as u32).leading_zeros() as i32;
    let exponent = (17 - msb).clamp(0, 7);
    let shift = (6 - exponent).max(0);
    let mantissa = (z >> shift) & 0x7FF;
    ((exponent << 11) + mantissa) as u16
}

/// Depth test without coverage. `mz` is the stored depth, `z` the new one (both 18 bits).
pub fn z_pass(st: &State, z: i32, mz: i32) -> bool {
    let max = mz == 0x3FFFF;
    match (st.other_modes[1] >> 10) & 3 {
        // Transparent: strictly in front.
        2 => z < mz || max,
        // Decal: within a small band of the stored surface.
        3 => !max && (z - mz).abs() <= 4,
        // Opaque and interpenetrating: in front or equal.
        _ => z <= mz || max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_encoding_round_trips_to_the_same_bucket() {
        for z in [0, 1, 0x100, 0x1234, 0x20000, 0x3FFF0, 0x3FFFF] {
            let back = z_decompress(z_compress(z));
            assert!(
                (back - z).abs() <= (z >> 9).max(64),
                "z {z:#x} -> {back:#x}"
            );
        }
        // The clear value used by games decodes to the far plane.
        assert_eq!(z_decompress(0x3FFF), 0x3_FFFF);
    }

    #[test]
    fn combine_passes_shade_through() {
        // Cycle 0, RGB: A = shade, B = combined (zero), C = shade alpha (255), D = zero.
        // Alpha: A = ONE, B = zero, C = shade alpha, D = zero.
        let st = State {
            combine: [
                (4 << 20) | (11 << 15) | (6 << 12) | (4 << 9),
                (7 << 15) | (7 << 9),
            ],
            ..State::default()
        };
        let inputs = Inputs {
            shade: [10, 20, 30, 255],
            ..Inputs::default()
        };
        let out = combine(&st, &inputs, 1);
        assert_eq!(&out[..3], &[10, 20, 30]);
    }

    #[test]
    fn combine_multiplies_texel_by_shade_per_channel() {
        // The common lit texture: (TEXEL0 - 0) * SHADE + 0. The multiplier is the shade COLOUR
        // (C select 4), channel by channel, not its alpha.
        let st = State {
            combine: [
                (1 << 20) | (4 << 15) | (6 << 12) | (4 << 9),
                (7 << 15) | (7 << 9),
            ],
            ..State::default()
        };
        let inputs = Inputs {
            tex0: [200, 100, 255, 255],
            shade: [128, 255, 0, 255],
            ..Inputs::default()
        };
        let out = combine(&st, &inputs, 1);
        assert_eq!(&out[..3], &[101, 100, 0]);
    }

    #[test]
    fn combine_alpha_selectors_in_the_colour_multiplier() {
        // C select 8 is TEXEL0 alpha: (PRIM - 0) * TEXEL0_ALPHA gives PRIM scaled by about one half.
        let st = State {
            combine: [
                (3 << 20) | (8 << 15) | (6 << 12) | (4 << 9),
                (7 << 15) | (7 << 9),
            ],
            ..State::default()
        };
        let inputs = Inputs {
            tex0: [0, 0, 0, 128],
            prim: [200, 100, 50, 255],
            ..Inputs::default()
        };
        let out = combine(&st, &inputs, 1);
        assert_eq!(&out[..3], &[101, 50, 25]);
    }

    #[test]
    fn blend_uses_the_pixel_when_alpha_is_full() {
        let mut st = State::default();
        // Cycle 0: P = pixel, A = pixel alpha, M = memory, B = 1 - A.
        st.other_modes[1] = 0;
        let pixel = [200, 0, 0, 255];
        let mem = [0, 0, 200, 255];
        assert_eq!(blend(&st, pixel, mem, 0, [0; 4]), [200, 0, 0, 255]);
    }
}
