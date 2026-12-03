//! Command list decoding: DPC_CURRENT..DPC_END, command lengths, register latching and the
//! busy-time model that schedules the DP interrupt. Ported from `parallel-rdp/interface.cpp`
//! so that interrupts fire at the same CPU cycles on every host.

use super::mem::{Dmem, Rdram};
use super::raster;
use super::state::State;
use super::texture;
use super::thread::Ranges;

/// Command length in doublewords for a 6-bit opcode: triangles carry their coefficient blocks,
/// texture rectangles carry a second doubleword, everything else is one doubleword.
pub fn cmd_len(op: usize) -> usize {
    match op {
        0x08..=0x0F => [4, 6, 12, 14, 12, 14, 20, 22][op - 0x08],
        0x24 | 0x25 => 2,
        _ => 1,
    }
}

// RDP clocks (62.5 MHz) are converted to CPU cycles (93.75 MHz) by `rdp_add_busy`.
const PRIMITIVE_SETUP_CLOCKS: u64 = 16;
const SCANLINE_CLOCKS: u64 = 16;
const SYNC_CLOCKS: u64 = 50;

/// Scissor box in whole pixels, decoded from SET_SCISSOR the way the RDP latches it.
#[derive(Clone, Copy, Default)]
pub struct Scissor {
    pub xh: i32,
    pub yh: i32,
    pub xl: i32,
    pub yl: i32,
    /// Last pixel column and row of the exclusive edges (fill and copy use `xl` inclusively).
    pub x_last: i32,
    pub y_last: i32,
    pub field: bool,
    pub keep_odd: bool,
}

impl Scissor {
    pub fn from_words(w: [u32; 2]) -> Self {
        let (w1, w2) = (w[0], w[1]);
        Self {
            xh: ((w1 >> 12) & 0xFFF) as i32 >> 2,
            yh: (w1 & 0xFFF) as i32 >> 2,
            xl: ((w2 >> 12) & 0xFFF) as i32 >> 2,
            yl: (w2 & 0xFFF) as i32 >> 2,
            x_last: ((((w2 >> 12) & 0xFFF) as i32) - 1) >> 2,
            y_last: (((w2 & 0xFFF) as i32) - 1) >> 2,
            field: (w2 >> 25) & 1 != 0,
            keep_odd: (w2 >> 24) & 1 != 0,
        }
    }
}

/// Where the commands of a list go.
pub enum Sink<'a> {
    /// Run them here, drawing as they go.
    Direct,
    /// Do the timing and register work here and collect the commands for a drawing thread,
    /// with the RDRAM ranges they may touch.
    Queue {
        words: &'a mut Vec<u32>,
        ranges: &'a mut Ranges,
    },
}

/// What `process` did, for the caller to apply to DPC_START/DPC_CURRENT.
pub struct Outcome {
    /// CPU cycles from `now` to the DP interrupt, 0 when no full sync ran.
    pub interrupt: u64,
    /// A command straddles DPC_END: START and CURRENT both move to END and the rest is kept.
    pub incomplete: bool,
}

/// Decodes the cycle type field of the other-modes word (0 = 1 cycle, 1 = 2 cycle, 2 = copy, 3 = fill).
#[inline]
pub fn cycle_type(st: &State) -> u32 {
    (st.other_modes[0] >> 20) & 3
}

/// Runs the commands between `current` and `end` (DPC_CURRENT and DPC_END, low bits ignored).
///
/// Returns `None` when there was nothing to do (end not ahead of current), in which case the
/// caller leaves the registers alone. `buf` is scratch space reused between calls.
pub fn process(
    st: &mut State,
    ram: &mut Rdram,
    dmem: Option<&Dmem>,
    current: u32,
    end: u32,
    now: u64,
    buf: &mut Vec<u32>,
) -> Option<Outcome> {
    process_into(st, ram, dmem, current, end, now, buf, &mut Sink::Direct)
}

/// Like `process`, with the choice of where the commands go.
#[allow(clippy::too_many_arguments)]
pub fn process_into(
    st: &mut State,
    ram: &mut Rdram,
    dmem: Option<&Dmem>,
    current: u32,
    end: u32,
    now: u64,
    buf: &mut Vec<u32>,
    sink: &mut Sink,
) -> Option<Outcome> {
    let cur = current & 0x00FF_FFF8;
    let end = end & 0x00FF_FFF8;
    let len = end.wrapping_sub(cur) as i32;
    if len <= 0 {
        return None;
    }
    let dwords = (len as u32) >> 3;
    if dwords > 0x4000 {
        return None;
    }
    // The RDP starts on this batch once it has finished any earlier work.
    if st.busy_until < now {
        st.busy_until = now;
    }

    buf.clear();
    buf.extend_from_slice(&st.partial[..st.partial_len]);
    let mut offset = cur;
    match dmem {
        Some(dmem) => {
            for _ in 0..dwords {
                let o = offset & 0xFF8;
                buf.push(dmem.word(o));
                buf.push(dmem.word(o + 4));
                offset = offset.wrapping_add(8);
            }
        }
        None => {
            if end > 0x7FF_FFFF || cur > 0x7FF_FFFF {
                return None;
            }
            for _ in 0..dwords {
                buf.push(ram.word(offset));
                buf.push(ram.word(offset + 4));
                offset = offset.wrapping_add(8);
            }
        }
    }

    let total = buf.len() / 2;
    let mut interrupt = 0u64;
    let mut index = 0usize;
    let mut incomplete = false;
    while index < total {
        let w1 = buf[2 * index];
        let op = ((w1 >> 24) & 63) as usize;
        let n = cmd_len(op);
        if total - index < n {
            incomplete = true;
            break;
        }
        let words = &buf[2 * index..2 * index + 2 * n];
        account_busy(st, op as u32, words);
        if op == 0x29 {
            // SyncFull: the interrupt fires once the queued work is done.
            interrupt = st.busy_until - now;
        }
        match sink {
            Sink::Direct => execute(st, ram, op as u32, words),
            Sink::Queue { words: out, ranges } => {
                if !apply_regs(st, op as u32, words) {
                    add_ranges(st, op as u32, words, ranges);
                }
                out.extend_from_slice(words);
            }
        }
        index += n;
    }

    if incomplete {
        let leftover = &buf[2 * index..];
        st.partial[..leftover.len()].copy_from_slice(leftover);
        st.partial_len = leftover.len();
    } else {
        st.partial_len = 0;
    }
    Some(Outcome {
        interrupt,
        incomplete,
    })
}

/// Latches a register command (SET_*) and returns true. Returns false, doing nothing, for the
/// commands that draw or load, which the caller runs with `execute`.
fn apply_regs(st: &mut State, op: u32, w: &[u32]) -> bool {
    let (w1, w2) = (w[0], w[1]);
    match op {
        0x2A => st.key_gb = w2,
        0x2B => st.key_r = w2,
        0x2C => st.convert = w1,
        0x2D => st.scissor = [w1, w2],
        0x2E => st.prim_depth = w2,
        0x2F => st.other_modes = [w1, w2],
        0x32 => st.tile_sizes[((w2 >> 24) & 7) as usize] = [w1, w2],
        0x35 => st.tiles[((w2 >> 24) & 7) as usize] = [w1, w2],
        0x37 => st.fill_color = w2,
        0x38 => st.fog_color = w2,
        0x39 => st.blend_color = w2,
        0x3A => st.prim_color = w2,
        0x3B => st.env_color = w2,
        0x3C => st.combine = [w1, w2],
        0x3D => st.texture_image = [w1, w2],
        0x3E => st.z_image = w2 & 0xFF_FFFF,
        0x3F => st.color_image = [w1, w2],
        _ => return false,
    }
    true
}

/// Runs one decoded command. `words` holds exactly the command's words.
pub fn execute(st: &mut State, ram: &mut Rdram, op: u32, w: &[u32]) {
    if apply_regs(st, op, w) {
        return;
    }
    let (w1, w2) = (w[0], w[1]);
    match op {
        0x08..=0x0F => raster::triangle(st, ram, op, w),
        0x24 | 0x25 => raster::texture_rectangle(st, ram, w, op == 0x25),
        0x30 => texture::load_tlut(st, ram, w1, w2),
        0x33 => texture::load_block(st, ram, w1, w2),
        0x34 => texture::load_tile(st, ram, w1, w2),
        0x36 => raster::fill_rectangle(st, ram, w1, w2),
        _ => {}
    }
}

/// Adds to `ranges` the RDRAM `execute` may read or write for this command. Too wide is fine, too
/// narrow is not: it decides when the emulated machine has to wait for the drawing thread.
fn add_ranges(st: &State, op: u32, w: &[u32], ranges: &mut Ranges) {
    let sc = Scissor::from_words(st.scissor);
    match op {
        // Drawing writes the colour image, and reads and writes the Z image, on the rows the
        // primitive covers inside the scissor.
        0x08..=0x0F | 0x24 | 0x25 | 0x36 if !st.skip_draw => {
            let (yh, yl) = match op {
                0x08..=0x0F => (sext14(w[1]) >> 2, sext14(w[0]) >> 2),
                _ => ((w[1] & 0xFFF) as i32 >> 2, (w[0] & 0xFFF) as i32 >> 2),
            };
            // One row of slack at the bottom: fills and copies include their last row.
            let top = yh.max(sc.yh).max(0) as u32;
            let bottom = (yl + 1).min(sc.yl + 1).max(0) as u32;
            if bottom > top {
                let width = (st.color_image[0] & 0x3FF) + 1;
                let bpp = [1, 1, 2, 4][fb_size(st) as usize];
                let base = st.color_image[1] & 0xFF_FFFF;
                ranges.add(base + top * width * bpp, base + bottom * width * bpp);
                if st.z_image != 0 {
                    ranges.add(
                        st.z_image + top * width * 2,
                        st.z_image + bottom * width * 2,
                    );
                }
            }
        }
        // Loads read the texture image.
        0x30 => {
            let sl = ((w[0] >> 12) & 0xFFF) >> 2;
            let sh = ((w[1] >> 12) & 0xFFF) >> 2;
            let base = st.texture_image[1] & 0xFF_FFFF;
            ranges.add(base + sl * 2, base + (sh + 1) * 2 + 8);
        }
        0x33 | 0x34 => {
            let bits = 4u32 << ((st.texture_image[0] >> 19) & 3);
            let base = st.texture_image[1] & 0xFF_FFFF;
            if op == 0x33 {
                let (sl, sh) = ((w[0] >> 12) & 0xFFF, (w[1] >> 12) & 0xFFF);
                ranges.add(
                    base + sl * bits / 8,
                    base + ((sh + 1) * bits).div_ceil(8) + 8,
                );
            } else {
                let (sl, tl) = (((w[0] >> 12) & 0xFFF) >> 2, (w[0] & 0xFFF) >> 2);
                let th = (w[1] & 0xFFF) >> 2;
                let row_bytes = ((st.texture_image[0] & 0x3FF) + 1) * bits / 8;
                ranges.add(
                    base + tl * row_bytes + sl * bits / 8,
                    base + (th + 1) * row_bytes + 8,
                );
            }
        }
        _ => {}
    }
}

// ---- busy-time model ----------------------------------------------------------------------
// Rough, but it has to match parallel-rdp: a game can wait on the DP interrupt.

/// RDP clocks to CPU cycles, 3/2 as in parallel-rdp.
fn add_busy(st: &mut State, clocks: u64) {
    st.busy_until += clocks * 3 / 2;
}

fn fb_size(st: &State) -> u32 {
    (st.color_image[0] >> 19) & 3
}

fn pixel_clocks(st: &State, pixels: u64) -> u64 {
    match cycle_type(st) {
        0 => pixels,
        1 => pixels * 2,
        _ => {
            let bits = 4u64 << fb_size(st);
            (pixels * bits).div_ceil(64)
        }
    }
}

/// Scanlines in [top, bottom) that are rasterised (field mode draws every other line).
fn scissor_rows(sc: &Scissor, top: i32, bottom: i32) -> u64 {
    if bottom <= top {
        return 0;
    }
    if !sc.field {
        return (bottom - top) as u64;
    }
    let p = i32::from(sc.keep_odd);
    let below = |y: i32| (y - p + 1) >> 1;
    (below(bottom) - below(top)) as u64
}

fn clipped_area(sc: &Scissor, xh: i32, yh: i32, xl: i32, yl: i32) -> u64 {
    let xh = (xh >> 2).max(sc.xh);
    let yh = (yh >> 2).max(sc.yh);
    let xl = (xl >> 2).min(sc.xl);
    let yl = (yl >> 2).min(sc.yl);
    if xl <= xh {
        return 0;
    }
    (xl - xh) as u64 * scissor_rows(sc, yh, yl)
}

fn rectangle_pixels(st: &State, w1: u32, w2: u32) -> u64 {
    let sc = Scissor::from_words(st.scissor);
    let mut xl = ((w1 >> 12) & 0xFFF) as i32;
    let mut yl = (w1 & 0xFFF) as i32;
    let xh = ((w2 >> 12) & 0xFFF) as i32;
    let yh = (w2 & 0xFFF) as i32;
    if cycle_type(st) >= 2 {
        xl += 4;
        yl += 4;
    }
    clipped_area(&sc, xh, yh, xl, yl)
}

fn rectangle_rows(st: &State, w1: u32, w2: u32) -> u64 {
    let sc = Scissor::from_words(st.scissor);
    let mut yl = (w1 & 0xFFF) as i32;
    let yh = (w2 & 0xFFF) as i32;
    if cycle_type(st) >= 2 {
        yl += 4;
    }
    scissor_rows(&sc, (yh >> 2).max(sc.yh), (yl >> 2).min(sc.yl))
}

fn sext14(v: u32) -> i32 {
    ((v << 18) as i32) >> 18
}

/// Area of a triangle (in pixels), from its edge coefficients.
fn triangle_pixels(st: &State, w: &[u32]) -> u64 {
    let sc = Scissor::from_words(st.scissor);
    let yl = sext14(w[0]);
    let ym = sext14(w[1] >> 16);
    let yh = sext14(w[1]);
    let xl = w[2] as i32 as i64;
    let xh = w[4] as i32 as i64;
    let dxhdy = w[5] as i32 as i64;
    let major_x_at_ym = xh + dxhdy * i64::from(ym - yh) / 4;
    let mut width = (major_x_at_ym - xl).abs() >> 16;
    width = width.min(i64::from((sc.xl - sc.xh).max(0)));
    let top = (yh >> 2).max(sc.yh);
    let bottom = (yl >> 2).min(sc.yl);
    (width as u64) * scissor_rows(&sc, top, bottom) / 2
}

fn account_busy(st: &mut State, op: u32, w: &[u32]) {
    let (w1, w2) = (w[0], w[1]);
    match op {
        0x26..=0x29 => add_busy(st, SYNC_CLOCKS),
        0x08..=0x0F => {
            let px = triangle_pixels(st, w);
            add_busy(st, PRIMITIVE_SETUP_CLOCKS + pixel_clocks(st, px));
        }
        0x24 | 0x25 => {
            let px = rectangle_pixels(st, w1, w2);
            let rows = rectangle_rows(st, w1, w2);
            add_busy(
                st,
                PRIMITIVE_SETUP_CLOCKS + pixel_clocks(st, px) + rows * SCANLINE_CLOCKS,
            );
        }
        0x36 => {
            let px = rectangle_pixels(st, w1, w2);
            add_busy(st, PRIMITIVE_SETUP_CLOCKS + pixel_clocks(st, px));
        }
        0x30 => {
            let sl = ((w1 >> 12) & 0xFFF) >> 2;
            let sh = ((w2 >> 12) & 0xFFF) >> 2;
            let entries = if sh >= sl { u64::from(sh - sl + 1) } else { 0 };
            add_busy(st, PRIMITIVE_SETUP_CLOCKS + SCANLINE_CLOCKS + entries);
        }
        0x33 | 0x34 => {
            let sl = (w1 >> 12) & 0xFFF;
            let tl = w1 & 0xFFF;
            let sh = (w2 >> 12) & 0xFFF;
            let th = w2 & 0xFFF;
            let (texels, rows) = if op == 0x33 {
                let texels = if sh >= sl { u64::from(sh - sl) + 1 } else { 0 };
                (texels, 1)
            } else {
                let cols = if sh >= sl {
                    u64::from((sh - sl) >> 2) + 1
                } else {
                    0
                };
                let rows = if th >= tl {
                    u64::from((th - tl) >> 2) + 1
                } else {
                    0
                };
                (cols * rows, rows)
            };
            let bits = 4u64 << ((st.texture_image[0] >> 19) & 3);
            add_busy(
                st,
                PRIMITIVE_SETUP_CLOCKS + (texels * bits).div_ceil(64) + rows * SCANLINE_CLOCKS,
            );
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scissor_decodes_exclusive_and_inclusive_edges() {
        // xh=4, yh=8 (pixels 1, 2), xl=0x40 (pixel 16), yl=0x20 (pixel 8)
        let sc = Scissor::from_words([(4 << 12) | 8, (0x40 << 12) | 0x20]);
        assert_eq!((sc.xh, sc.yh, sc.xl, sc.yl), (1, 2, 16, 8));
        assert_eq!((sc.x_last, sc.y_last), (15, 7));
    }

    #[test]
    fn command_lengths_match_the_triangle_table() {
        assert_eq!(cmd_len(0x08), 4);
        assert_eq!(cmd_len(0x0F), 22);
        assert_eq!(cmd_len(0x24), 2);
        assert_eq!(cmd_len(0x36), 1);
    }
}
