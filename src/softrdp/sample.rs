//! Texel fetch: tile decoding, TLUT lookup, colour conversion and the clamp/mirror/mask rules.
//! Everything reads TMEM only, so this module never touches RDRAM.

use super::state::{State, TMEM_SIZE};

/// A tile as the RDP latches it: SET_TILE plus SET_TILE_SIZE, decoded.
#[derive(Clone, Copy)]
pub struct Tile {
    pub fmt: u32,
    pub size: u32,
    /// Row pitch in 64-bit TMEM words.
    pub line: usize,
    /// TMEM start in bytes.
    pub tmem: usize,
    pub palette: u32,
    pub clamp_s: bool,
    pub mirror_s: bool,
    pub clamp_t: bool,
    pub mirror_t: bool,
    pub mask_s: u32,
    pub mask_t: u32,
    /// SET_TILE shifts of the S and T coordinates (see `apply_shift`).
    pub shift_s: u32,
    pub shift_t: u32,
    /// Top-left texel of the tile region.
    pub sl: i32,
    pub tl: i32,
    /// Size of the tile region in texels, the clamp range.
    pub width: i32,
    pub height: i32,
}

impl Tile {
    pub fn decode(st: &State, idx: usize) -> Self {
        let [w1, w2] = st.tiles[idx];
        let [s1, s2] = st.tile_sizes[idx];
        let sl = ((s1 >> 12) & 0xFFF) as i32 >> 2;
        let tl = (s1 & 0xFFF) as i32 >> 2;
        let sh = ((s2 >> 12) & 0xFFF) as i32 >> 2;
        let th = (s2 & 0xFFF) as i32 >> 2;
        let cms = (w2 >> 8) & 3;
        let cmt = (w2 >> 18) & 3;
        Self {
            fmt: (w1 >> 21) & 7,
            size: (w1 >> 19) & 3,
            line: ((w1 >> 9) & 0x1FF) as usize,
            tmem: ((w1 & 0x1FF) as usize) * 8,
            palette: (w2 >> 20) & 0xF,
            clamp_s: cms & 2 != 0,
            mirror_s: cms & 1 != 0,
            clamp_t: cmt & 2 != 0,
            mirror_t: cmt & 1 != 0,
            mask_s: (w2 >> 4) & 0xF,
            mask_t: (w2 >> 14) & 0xF,
            shift_s: w2 & 0xF,
            shift_t: (w2 >> 10) & 0xF,
            sl,
            tl,
            width: (sh - sl + 1).max(1),
            height: (th - tl + 1).max(1),
        }
    }
}

/// The tile's coordinate shift: 0 leaves it alone, 1 to 10 shift right by that many bits, and 11
/// to 15 shift left by 16 minus the value. Games use it to scale the coordinates their triangles
/// carry into texel units.
#[inline]
fn apply_shift(v: i64, shift: u32) -> i64 {
    match shift {
        0 => v,
        1..=10 => v >> shift,
        _ => v << (16 - shift),
    }
}

/// Clamp, mirror or mask one texel coordinate into the tile region (`v` is relative to `sl`/`tl`).
#[inline]
fn wrap(v: i32, len: i32, clamp: bool, mirror: bool, mask: u32) -> i32 {
    if clamp {
        return v.clamp(0, len - 1);
    }
    if mask == 0 {
        return v;
    }
    let m = 1i32 << mask;
    let mut k = v & (m - 1);
    if mirror && (v & m) != 0 {
        k = (m - 1) - k;
    }
    k
}

/// RGBA 5551 to 8-bit RGBA.
#[inline]
pub fn rgba5551(v: u16) -> [i32; 4] {
    let e = |c: u16| {
        let c = i32::from(c & 31);
        (c << 3) | (c >> 2)
    };
    [
        e(v >> 11),
        e(v >> 6),
        e(v >> 1),
        if v & 1 != 0 { 255 } else { 0 },
    ]
}

#[inline]
fn ia16(v: u16) -> [i32; 4] {
    let i = i32::from(v >> 8);
    let a = i32::from(v & 0xFF);
    [i, i, i, a]
}

/// Colour from a TLUT entry, RGBA 5551 or IA 16 depending on the TLUT_TYPE mode bit.
#[inline]
fn tlut_color(st: &State, entry: usize) -> [i32; 4] {
    let at = 0x800 + (entry & 0xFF) * 8;
    let v = u16::from_be_bytes([
        st.tmem[at & (TMEM_SIZE - 1)],
        st.tmem[(at + 1) & (TMEM_SIZE - 1)],
    ]);
    if st.other_modes[0] & (1 << 14) != 0 {
        ia16(v)
    } else {
        rgba5551(v)
    }
}

/// One texel at (`i`, `j`) relative to the tile region, already wrapped.
fn texel(st: &State, t: &Tile, i: i32, j: i32) -> [i32; 4] {
    let i = i.max(0) as usize;
    let j = j.max(0) as usize;
    let row = t.tmem + j * t.line * 8;
    let byte = |off: usize| st.tmem[(off) & (TMEM_SIZE - 1)];
    let half = |off: usize| u16::from_be_bytes([byte(off), byte(off + 1)]);
    match (t.fmt, t.size) {
        // RGBA16
        (0, 2) => rgba5551(half(row + i * 2)),
        // RGBA32: red and green in the lower half of TMEM, blue and alpha in the upper half.
        (0, 3) => {
            // Each row takes `line` qwords in each half, so `line * 4` texels of two bytes.
            let g = j * t.line * 4 + i;
            let rg_at = ((t.tmem / 2) + g * 2) & (TMEM_SIZE / 2 - 1);
            let ba_at = TMEM_SIZE / 2 + rg_at;
            let rg = half(rg_at);
            let ba = half(ba_at);
            [
                i32::from(rg >> 8),
                i32::from(rg & 0xFF),
                i32::from(ba >> 8),
                i32::from(ba & 0xFF),
            ]
        }
        // CI4 and CI8: palette index into the TLUT.
        (2, 0) => {
            let b = byte(row + i / 2);
            let nib = if i & 1 == 0 { b >> 4 } else { b & 0xF };
            tlut_color(st, (t.palette as usize) * 16 + nib as usize)
        }
        (2, 1) => tlut_color(st, byte(row + i) as usize),
        // IA4, IA8, IA16
        (3, 0) => {
            let b = byte(row + i / 2);
            let n = if i & 1 == 0 { b >> 4 } else { b & 0xF };
            let inten = i32::from(n >> 1) * 255 / 7;
            let alpha = if n & 1 != 0 { 255 } else { 0 };
            [inten, inten, inten, alpha]
        }
        (3, 1) => {
            let b = byte(row + i);
            let inten = i32::from(b >> 4) * 17;
            let alpha = i32::from(b & 0xF) * 17;
            [inten, inten, inten, alpha]
        }
        (3, 2) => ia16(half(row + i * 2)),
        // I4, I8 (intensity is also alpha)
        (4, 0) => {
            let b = byte(row + i / 2);
            let n = if i & 1 == 0 { b >> 4 } else { b & 0xF };
            let v = i32::from(n) * 17;
            [v, v, v, v]
        }
        (4, 1) => {
            let v = i32::from(byte(row + i));
            [v, v, v, v]
        }
        _ => [0, 0, 0, 0],
    }
}

/// The raw 16-bit TMEM texel at (`s`, `t`) in texel units, for copy mode (no conversion).
pub fn copy_texel(st: &State, tile: &Tile, s: i32, t: i32) -> u16 {
    let i = wrap(
        s - tile.sl,
        tile.width,
        tile.clamp_s,
        tile.mirror_s,
        tile.mask_s,
    )
    .max(0) as usize;
    let j = wrap(
        t - tile.tl,
        tile.height,
        tile.clamp_t,
        tile.mirror_t,
        tile.mask_t,
    )
    .max(0) as usize;
    let at = tile.tmem + j * tile.line * 8 + i * 2;
    u16::from_be_bytes([
        st.tmem[at & (TMEM_SIZE - 1)],
        st.tmem[(at + 1) & (TMEM_SIZE - 1)],
    ])
}

/// Samples the tile at texel coordinates `s`, `t` (16.16 fixed point, texel units).
///
/// With `bilerp` the four neighbours are blended; otherwise the nearest texel is returned.
pub fn sample(st: &State, tile: &Tile, s: i64, t: i64, bilerp: bool) -> [i32; 4] {
    let s = apply_shift(s, tile.shift_s);
    let t = apply_shift(t, tile.shift_t);
    let fetch = |si: i64, ti: i64| {
        let i = wrap(
            (si as i32) - tile.sl,
            tile.width,
            tile.clamp_s,
            tile.mirror_s,
            tile.mask_s,
        );
        let j = wrap(
            (ti as i32) - tile.tl,
            tile.height,
            tile.clamp_t,
            tile.mirror_t,
            tile.mask_t,
        );
        let i = if tile.clamp_s {
            i
        } else {
            i.min(tile.width - 1).max(0)
        };
        let j = if tile.clamp_t {
            j
        } else {
            j.min(tile.height - 1).max(0)
        };
        texel(st, tile, i, j)
    };
    if !bilerp {
        return fetch(s >> 16, t >> 16);
    }
    let sa = s - 0x8000;
    let ta = t - 0x8000;
    let (si, ti) = (sa >> 16, ta >> 16);
    let fs = ((sa >> 10) & 63) as i32;
    let ft = ((ta >> 10) & 63) as i32;
    let c00 = fetch(si, ti);
    let c10 = fetch(si + 1, ti);
    let c01 = fetch(si, ti + 1);
    let c11 = fetch(si + 1, ti + 1);
    let mut out = [0i32; 4];
    for k in 0..4 {
        let top = c00[k] * (64 - fs) + c10[k] * fs;
        let bottom = c01[k] * (64 - fs) + c11[k] * fs;
        out[k] = (top * (64 - ft) + bottom * ft) >> 12;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci8_reads_through_the_palette() {
        let mut st = State::default();
        // Tile 0 at TMEM 0, 8-bit colour-indexed; palette entry 3 is opaque red.
        st.tiles[0] = [(2 << 21) | (1 << 19), 0];
        st.tile_sizes[0] = [0, (3 << 2) << 12];
        st.tmem[0x800 + 3 * 8..0x800 + 3 * 8 + 2].copy_from_slice(&0xF801u16.to_be_bytes());
        st.tmem[1] = 3;
        let tile = Tile::decode(&st, 0);
        let c = sample(&st, &tile, 1 << 16, 0, false);
        assert_eq!(c, [255, 0, 0, 255]);
    }

    #[test]
    fn clamp_and_mask_wrap_texture_coordinates() {
        assert_eq!(wrap(9, 4, true, false, 0), 3);
        assert_eq!(wrap(5, 8, false, false, 2), 1);
        // Mirror: 4 is in the second repeat of a 4-texel mask, so it reflects to 3.
        assert_eq!(wrap(4, 8, false, true, 2), 3);
    }

    /// An 8 texel, 8-bit intensity row: texel i holds 10 * (i + 1).
    fn intensity_row() -> State {
        let mut st = State::default();
        st.tiles[0] = [(4 << 21) | (1 << 19) | (1 << 9), 0];
        st.tile_sizes[0] = [0, (7 << 2) << 12];
        for i in 0..8 {
            st.tmem[i] = 10 * (i as u8 + 1);
        }
        st
    }

    #[test]
    fn the_tile_shift_scales_the_texture_coordinate() {
        // SET_TILE shift_s is the low four bits of the second word. 0 is no shift, 1 to 10 shift
        // right by that many bits, and 11 to 15 shift left by 16 minus the value.
        let sample_at = |shift: u32, s: i64| {
            let mut st = intensity_row();
            st.tiles[0][1] = shift;
            let tile = Tile::decode(&st, 0);
            sample(&st, &tile, s, 0, false)[0]
        };
        assert_eq!(sample_at(0, 4 << 16), 50, "no shift");
        assert_eq!(sample_at(2, 4 << 16), 20, "right by 2: 4 becomes 1");
        assert_eq!(sample_at(14, 1 << 16), 50, "left by 2: 1 becomes 4");
        assert_eq!(
            sample_at(11, 1 << 16),
            80,
            "left by 5 reaches texel 7 after clamping"
        );
    }

    #[test]
    fn the_tile_shift_applies_to_t_with_its_own_field() {
        let mut st = State::default();
        st.tiles[0] = [(4 << 21) | (1 << 19) | (1 << 9), 14 << 10]; // shift_t = 14: left by 2
        st.tile_sizes[0] = [0, (7 << 2) << 12 | (7 << 2)];
        for row in 0..8usize {
            st.tmem[row * 8] = 10 * (row as u8 + 1);
        }
        let tile = Tile::decode(&st, 0);
        assert_eq!(sample(&st, &tile, 0, 1 << 16, false)[0], 50);
    }
}
