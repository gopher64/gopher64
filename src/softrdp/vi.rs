//! VI scanout: turns the framebuffer at VI_ORIGIN into a 0xRRGGBBAA image.
//!
//! Follows the window and scale rules of parallel-rdp (`video_interface.cpp`): the output height
//! comes from V_START/V_END, each output line samples the source row `(y_start + n * y_add) >> 10`
//! (Y_SCALE), and the width comes from H_START and X_SCALE. Only 16-bit (RGBA 5551) and 32-bit
//! (RGBA 8888) buffers are read. Gamma, dither and the anti-aliasing filter are skipped.

use super::Frame;
use super::mem::Rdram;

const VI_STATUS: usize = 0;
const VI_ORIGIN: usize = 1;
const VI_WIDTH: usize = 2;
const VI_H_START: usize = 9;
const VI_V_START: usize = 10;
const VI_X_SCALE: usize = 12;
const VI_Y_SCALE: usize = 13;

/// Offsets of the visible window from the start of the line and the frame (NTSC).
const H_OFFSET: i32 = 108;
const V_OFFSET: i32 = 34;
const H_MAX: i32 = 640;
const V_END_MAX: i32 = V_OFFSET + 480;

const BLACK: u32 = 0x0000_00FF;

/// Fills `frame` from the registers in `vi` and the framebuffer in `ram`.
pub fn render(vi: &[u32; 14], ram: &Rdram, pal: bool, frame: &mut Frame) {
    let (width, height) = output_size(vi, pal);
    frame.width = width;
    frame.height = height;
    frame.pixels.clear();
    frame.pixels.resize((width * height) as usize, BLACK);

    let kind = vi[VI_STATUS] & 3;
    if kind < 2 {
        // Blanked: the TV shows black.
        return;
    }
    let origin = vi[VI_ORIGIN] & 0xFF_FFFF;
    let stride = vi[VI_WIDTH] & 0xFFF;
    if stride == 0 {
        return;
    }
    let bpp = if kind == 3 { 4 } else { 2 };
    let y_scale = vi[VI_Y_SCALE];
    let y_start = (y_scale >> 16) & 0xFFF;
    let y_add = y_scale & 0xFFF;
    for y in 0..height {
        let line = (y_start + y * y_add) >> 10;
        let row = origin.wrapping_add(line * stride * bpp);
        let dst = &mut frame.pixels[(y * width) as usize..((y + 1) * width) as usize];
        for (x, out) in dst.iter_mut().enumerate() {
            let x = x as u32;
            if x >= stride {
                break;
            }
            *out = if kind == 3 {
                ram.word(row.wrapping_add(x * 4)) | 0xFF
            } else {
                rgb5551(ram.half(row.wrapping_add(x * 2)))
            };
        }
    }
}

/// Output size: width is the visible window scaled by X_SCALE (2.10 fixed point), height is the
/// number of lines between V_START and V_END.
fn output_size(vi: &[u32; 14], pal: bool) -> (u32, u32) {
    let default_height = if pal { 288 } else { 240 };
    let h = vi[VI_H_START];
    let hs = (((h >> 16) & 0x3FF) as i32 - H_OFFSET).max(0);
    let he = ((h & 0x3FF) as i32 - H_OFFSET).min(H_MAX);
    let x_add = (vi[VI_X_SCALE] & 0xFFF) as i32;
    let width = if he > hs && x_add > 0 {
        (((he - hs) * x_add) >> 10).clamp(1, H_MAX) as u32
    } else {
        320
    };

    let v = vi[VI_V_START];
    let vs = ((v >> 16) & 0x3FF) as i32;
    let ve = ((v & 0x3FF) as i32).min(V_END_MAX);
    let lines = (ve - vs) >> 1;
    let height = if lines > 0 {
        lines as u32
    } else {
        default_height
    };
    (width, height.min(V_END_MAX as u32))
}

/// RGBA 5551 to 0xRRGGBBAA, expanding each 5-bit channel to 8 bits.
#[inline]
fn rgb5551(v: u16) -> u32 {
    let expand = |c: u32| (c << 3) | (c >> 2);
    let r = expand(u32::from(v >> 11) & 31);
    let g = expand(u32::from(v >> 6) & 31);
    let b = expand(u32::from(v >> 1) & 31);
    (r << 24) | (g << 16) | (b << 8) | 0xFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb5551_expands_channels() {
        assert_eq!(rgb5551(0xFFFF), 0xFF_FF_FF_FF);
        assert_eq!(rgb5551(0xF801), 0xFF_00_00_FF);
        assert_eq!(rgb5551(0x0000), 0x00_00_00_FF);
    }

    #[test]
    fn output_size_follows_the_window_and_scale() {
        let mut vi = [0u32; 14];
        // Banjo style: H window 108..748 at X scale 0.5 gives 320 columns.
        vi[VI_H_START] = (108 << 16) | 748;
        vi[VI_X_SCALE] = 0x200;
        // Lines 34..514 (480 half-lines) give 240 output lines.
        vi[VI_V_START] = (34 << 16) | 514;
        assert_eq!(output_size(&vi, false), (320, 240));
    }

    #[test]
    fn source_rows_follow_y_scale() {
        // Y scale of 2.0 (y_add = 0x800): output row 1 reads source row 2.
        let mut mem = vec![0u8; 0x10_0000];
        let mut ram = Rdram::new(&mut mem);
        // Two-pixel rows, 4 bytes apart: row 0 green, row 1 red, row 2 blue.
        ram.set_half(0x1000, 0x07C1);
        ram.set_half(0x1004, 0xF801);
        ram.set_half(0x1008, 0x003F);
        let mut vi = [0u32; 14];
        vi[VI_STATUS] = 2;
        vi[VI_ORIGIN] = 0x1000;
        vi[VI_WIDTH] = 2;
        vi[VI_H_START] = (108 << 16) | (108 + 2);
        vi[VI_X_SCALE] = 0x400;
        vi[VI_V_START] = (34 << 16) | (34 + 4);
        vi[VI_Y_SCALE] = 0x800;
        let mut frame = Frame::default();
        render(&vi, &ram, false, &mut frame);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.pixels[frame.width as usize], rgb5551(0x003F));
    }
}
