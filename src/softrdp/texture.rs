//! TMEM loads (LOAD_TLUT, LOAD_BLOCK, LOAD_TILE) and the tile register decoding they need.
//!
//! TMEM is 4 KiB of bytes in N64 order. The palette lives in the upper 2 KiB. Each 16-bit
//! palette entry is stored in its own 8-byte slot, replicated four times, so index `i` is the
//! halfword at `tmem + i * 8`. RGBA32 texels are split: red/green in the lower 2 KiB and
//! blue/alpha in the upper 2 KiB.

use super::mem::Rdram;
use super::state::{State, TMEM_SIZE};

/// Tile index from a load or SET_TILE word (bits 26..24 of the second word).
#[inline]
pub fn tile_index(w2: u32) -> usize {
    ((w2 >> 24) & 7) as usize
}

/// TMEM start address in bytes of a tile (SET_TILE stores it in 8-byte units).
#[inline]
pub fn tile_tmem_bytes(st: &State, tile: usize) -> usize {
    ((st.tiles[tile][0] & 0x1FF) as usize) * 8
}

/// Bits per texel of the current texture image (4, 8, 16 or 32).
#[inline]
fn texture_bits(st: &State) -> u32 {
    4 << ((st.texture_image[0] >> 19) & 3)
}

/// Writes the 8 bytes of a qword (read as N64 bytes from RDRAM at `addr`) into TMEM.
#[inline]
fn qword_bytes(ram: &Rdram, addr: u32) -> [u8; 8] {
    let hi = ram.word(addr).to_be_bytes();
    let lo = ram.word(addr.wrapping_add(4)).to_be_bytes();
    [hi[0], hi[1], hi[2], hi[3], lo[0], lo[1], lo[2], lo[3]]
}

/// LOAD_TLUT: copies `sh - sl + 1` 16-bit entries from the texture image into the palette.
pub fn load_tlut(st: &mut State, ram: &mut Rdram, w1: u32, w2: u32) {
    let sl = ((w1 >> 12) & 0xFFF) >> 2;
    let sh = ((w2 >> 12) & 0xFFF) >> 2;
    if sh < sl {
        return;
    }
    let base = tile_tmem_bytes(st, tile_index(w2));
    let src = st.texture_image[1] & 0xFF_FFFF;
    for i in 0..=(sh - sl) {
        let entry = ram.half(src.wrapping_add((sl + i) * 2));
        let slot = (base + (i as usize) * 8) & (TMEM_SIZE - 1);
        let bytes = entry.to_be_bytes();
        for k in 0..4 {
            let p = (slot + k * 2) & (TMEM_SIZE - 1);
            st.tmem[p] = bytes[0];
            st.tmem[(p + 1) & (TMEM_SIZE - 1)] = bytes[1];
        }
    }
}

/// LOAD_BLOCK: one contiguous transfer. Odd 8-byte lines have their 32-bit halves swapped, and
/// RGBA32 is split between the two TMEM halves.
pub fn load_block(st: &mut State, ram: &mut Rdram, w1: u32, w2: u32) {
    let sl = (w1 >> 12) & 0xFFF;
    let sh = (w2 >> 12) & 0xFFF;
    let dxt = w2 & 0xFFF;
    if sh < sl {
        return;
    }
    let bits = texture_bits(st);
    let texels = sh - sl + 1;
    let bytes = (texels as usize * bits as usize).div_ceil(8);
    let qwords = bytes.div_ceil(8);
    let tile = tile_index(w2);
    let base = tile_tmem_bytes(st, tile);
    let mut src = (st.texture_image[1] & 0xFF_FFFF).wrapping_add(sl * bits / 8);
    let split = bits == 32;
    let mut acc: u32 = 0;
    for q in 0..qwords {
        let mut data = qword_bytes(ram, src);
        // Odd lines (counted with DXT) swap their two 32-bit words.
        if (acc >> 11) & 1 != 0 {
            data = [
                data[4], data[5], data[6], data[7], data[0], data[1], data[2], data[3],
            ];
        }
        let dst = base + q * 8;
        if split {
            // Two RGBA32 texels per qword: RG goes to the low half, BA to the high half.
            for t in 0..2 {
                let off = (base / 2 + (q * 2 + t) * 2) & (TMEM_SIZE / 2 - 1);
                let (rg, ba) = (off, TMEM_SIZE / 2 + off);
                let o = t * 4;
                st.tmem[rg] = data[o];
                st.tmem[(rg + 1) & (TMEM_SIZE - 1)] = data[o + 1];
                st.tmem[ba] = data[o + 2];
                st.tmem[(ba + 1) & (TMEM_SIZE - 1)] = data[o + 3];
            }
        } else {
            for (k, b) in data.iter().enumerate() {
                st.tmem[(dst + k) & (TMEM_SIZE - 1)] = *b;
            }
        }
        src = src.wrapping_add(8);
        acc = acc.wrapping_add(dxt);
    }
}

/// LOAD_TILE: rows of `sh - sl + 1` texels, `line` qwords apart in TMEM. The four corners are in
/// 10.2 fixed point, like LOAD_TLUT's. RGBA32 texels are split between the two TMEM halves, as
/// LOAD_BLOCK does it.
pub fn load_tile(st: &mut State, ram: &mut Rdram, w1: u32, w2: u32) {
    let sl = ((w1 >> 12) & 0xFFF) >> 2;
    let tl = (w1 & 0xFFF) >> 2;
    let sh = ((w2 >> 12) & 0xFFF) >> 2;
    let th = (w2 & 0xFFF) >> 2;
    if sh < sl || th < tl {
        return;
    }
    let bits = texture_bits(st);
    let tile = tile_index(w2);
    let base = tile_tmem_bytes(st, tile);
    let line = ((st.tiles[tile][0] >> 9) & 0x1FF) as usize;
    let line_bytes = line * 8;
    let tex_width = (st.texture_image[0] & 0x3FF) + 1;
    let row_bytes = tex_width * bits / 8;
    let texels = sh - sl + 1;
    let copy_bytes = (texels as usize * bits as usize).div_ceil(8);
    let src_base = st.texture_image[1] & 0xFF_FFFF;
    let start = src_base
        .wrapping_add(tl.wrapping_mul(row_bytes))
        .wrapping_add(sl * bits / 8);
    for row in 0..=(th - tl) {
        let row_src = start.wrapping_add(row * row_bytes);
        if bits == 32 {
            for i in 0..texels {
                let at = row_src.wrapping_add(i * 4);
                // The row pitch in each half is `line` qwords, which is `line * 4` texels.
                let n = row as usize * line * 4 + i as usize;
                let off = (base / 2 + n * 2) & (TMEM_SIZE / 2 - 1);
                let ba = TMEM_SIZE / 2 + off;
                st.tmem[off] = ram.byte(at);
                st.tmem[(off + 1) & (TMEM_SIZE - 1)] = ram.byte(at.wrapping_add(1));
                st.tmem[ba] = ram.byte(at.wrapping_add(2));
                st.tmem[(ba + 1) & (TMEM_SIZE - 1)] = ram.byte(at.wrapping_add(3));
            }
            continue;
        }
        let row_dst = base + row as usize * line_bytes;
        for i in 0..copy_bytes {
            let b = ram.byte(row_src.wrapping_add(i as u32));
            st.tmem[(row_dst + i) & (TMEM_SIZE - 1)] = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::softrdp::mem::Rdram;

    #[test]
    fn tlut_entries_are_replicated_in_upper_tmem() {
        let mut st = State::default();
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        // Palette source at 0x100: entries 0x1234, 0xABCD.
        ram.set_half(0x100, 0x1234);
        ram.set_half(0x102, 0xABCD);
        st.texture_image = [0, 0x100];
        st.tiles[7][0] = 0x100; // tmem address 0x100 * 8 = 0x800
        // LOAD_TLUT: sl = 0, sh = 1 << 2 (two entries), tile 7.
        load_tlut(&mut st, &mut ram, 0, (4 << 12) | (7 << 24));
        assert_eq!(&st.tmem[0x800..0x802], &[0x12, 0x34]);
        assert_eq!(&st.tmem[0x806..0x808], &[0x12, 0x34]);
        assert_eq!(&st.tmem[0x808..0x80A], &[0xAB, 0xCD]);
    }

    #[test]
    fn load_block_swaps_odd_lines() {
        let mut st = State::default();
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        ram.set_word(0, 0x0001_0203);
        ram.set_word(4, 0x0405_0607);
        ram.set_word(8, 0x1011_1213);
        ram.set_word(12, 0x1415_1617);
        st.texture_image = [2 << 19, 0]; // 16-bit texels, width 1
        // SH = 7 gives eight 16-bit texels, two qwords. DXT = 0x800 puts the second on an odd line.
        load_block(&mut st, &mut ram, 0, (7 << 12) | 0x800);
        assert_eq!(
            &st.tmem[0..8],
            &[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07]
        );
        assert_eq!(
            &st.tmem[8..16],
            &[0x14, 0x15, 0x16, 0x17, 0x10, 0x11, 0x12, 0x13]
        );
    }

    /// An 8x4 RGBA32 image in RDRAM at 0x100: R = 10 + x, G = 20 + y, B = 30 + x + y, A = 200 - x.
    fn rgba32_image(ram: &mut Rdram) {
        for y in 0..4u32 {
            for x in 0..8u32 {
                let at = 0x100 + (y * 8 + x) * 4;
                ram.set_word(
                    at,
                    u32::from_be_bytes([
                        10 + x as u8,
                        20 + y as u8,
                        30 + (x + y) as u8,
                        200 - x as u8,
                    ]),
                );
            }
        }
    }

    /// Tile 0 as an 8x4 RGBA32 tile at TMEM 0. `line` is 2: eight texels take 16 bytes in each half.
    fn rgba32_tile(st: &mut State) {
        st.tiles[0] = [(3 << 19) | (2 << 9), 0];
        st.tile_sizes[0] = [0, ((7 << 2) << 12) | (3 << 2)];
        st.texture_image = [(3 << 19) | 7, 0x100]; // 32-bit texels, width 8
    }

    fn assert_rgba32_texels(st: &State) {
        let tile = crate::softrdp::sample::Tile::decode(st, 0);
        for y in 0..4i64 {
            for x in 0..8i64 {
                let got = crate::softrdp::sample::sample(st, &tile, x << 16, y << 16, false);
                let want = [
                    10 + x as i32,
                    20 + y as i32,
                    30 + (x + y) as i32,
                    200 - x as i32,
                ];
                assert_eq!(got, want, "texel ({x}, {y})");
            }
        }
    }

    #[test]
    fn load_tile_keeps_rgba32_texels_in_place() {
        let mut st = State::default();
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        rgba32_image(&mut ram);
        rgba32_tile(&mut st);
        // LOAD_TILE of the whole image: coordinates are 10.2 fixed point, so 7 texels is 7 << 2.
        load_tile(&mut st, &mut ram, 0, ((7 << 2) << 12) | (3 << 2));
        assert_rgba32_texels(&st);
    }

    #[test]
    fn load_block_and_load_tile_agree_for_rgba32() {
        let mut st = State::default();
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        rgba32_image(&mut ram);
        rgba32_tile(&mut st);
        // 32 texels in one block. DXT 0 keeps every line unswapped.
        load_block(&mut st, &mut ram, 0, 31 << 12);
        assert_rgba32_texels(&st);
    }

    #[test]
    fn load_tile_takes_a_sub_rectangle_in_texels_not_quarter_texels() {
        let mut st = State::default();
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        // A 16-bit image, 8 texels wide at 0x100: texel (x, y) holds the halfword 0x1000 + y * 16 + x.
        for y in 0..4u32 {
            for x in 0..8u32 {
                ram.set_half(0x100 + (y * 8 + x) * 2, (0x1000 + y * 16 + x) as u16);
            }
        }
        st.texture_image = [(2 << 19) | 7, 0x100];
        st.tiles[0] = [2 << 9, 0]; // line of two qwords (8 texels of 16 bits), TMEM 0
        // Texels 2..=5 of rows 1..=2: SL = 2 << 2, TL = 1 << 2, SH = 5 << 2, TH = 2 << 2.
        load_tile(
            &mut st,
            &mut ram,
            ((2 << 2) << 12) | (1 << 2),
            ((5 << 2) << 12) | (2 << 2),
        );
        let half = |at: usize| u16::from_be_bytes([st.tmem[at], st.tmem[at + 1]]);
        assert_eq!(half(0), 0x1000 + 16 + 2);
        assert_eq!(half(6), 0x1000 + 16 + 5);
        assert_eq!(half(16), 0x1000 + 32 + 2);
        assert_eq!(half(22), 0x1000 + 32 + 5);
        // Nothing outside the rectangle is written: the line after the second row is empty.
        assert_eq!(half(32), 0);
    }
}
