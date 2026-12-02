//! Scales a game frame into a screen buffer with nearest-neighbour sampling.
//!
//! This is the code that runs for every pixel of the TV on every frame, so it does one division
//! per column and per row instead of per pixel (the Wii U CPU divides slowly). It lives here, not
//! in the display code, so the host tests can check it.

/// Draws `src` (`sw` x `sh` pixels) into `dst`, scaled to the rectangle `rect` = (x, y, width,
/// height). Every other pixel of the `dst_w` x `dst_h` area is `background`. `pitch` is the
/// number of words per row of `dst`. `convert` turns a source pixel into the stored word.
#[allow(clippy::too_many_arguments)]
pub fn scale_into(
    dst: &mut [u32],
    pitch: usize,
    dst_w: usize,
    dst_h: usize,
    src: &[u32],
    sw: usize,
    sh: usize,
    rect: (usize, usize, usize, usize),
    background: u32,
    convert: impl Fn(u32) -> u32,
) {
    let (x0, y0, out_w, out_h) = rect;
    let black = convert(background);
    let cols: Vec<u32> = (0..out_w).map(|x| (x * sw / out_w) as u32).collect();
    for y in 0..dst_h {
        let row = &mut dst[y * pitch..y * pitch + dst_w];
        if y >= y0 && y < y0 + out_h {
            let line = &src[((y - y0) * sh / out_h) * sw..][..sw];
            row[..x0].fill(black);
            for (out, col) in row[x0..x0 + out_w].iter_mut().zip(&cols) {
                *out = convert(line[*col as usize]);
            }
            row[x0 + out_w..].fill(black);
        } else {
            row.fill(black);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: u32 = 0x0000_00FF;

    #[test]
    fn scales_by_repeating_and_pads_with_the_background() {
        // A 2x2 picture into a 6x4 area, drawn in the 4x4 rectangle that starts at x = 1.
        let src = [0xA, 0xB, 0xC, 0xD];
        let mut dst = vec![0u32; 6 * 4];
        scale_into(&mut dst, 6, 6, 4, &src, 2, 2, (1, 0, 4, 4), BG, |p| p);
        let row = |y: usize| &dst[y * 6..y * 6 + 6];
        assert_eq!(row(0), [BG, 0xA, 0xA, 0xB, 0xB, BG]);
        assert_eq!(row(1), [BG, 0xA, 0xA, 0xB, 0xB, BG]);
        assert_eq!(row(2), [BG, 0xC, 0xC, 0xD, 0xD, BG]);
        assert_eq!(row(3), [BG, 0xC, 0xC, 0xD, 0xD, BG]);
    }

    #[test]
    fn fills_rows_outside_the_rectangle_and_honours_the_pitch() {
        // The buffer rows are 8 words apart but only 5 are shown; the rest stays untouched.
        let src = [7u32; 4];
        let mut dst = vec![0xDEAD_BEEF; 8 * 4];
        scale_into(&mut dst, 8, 5, 4, &src, 2, 2, (0, 1, 5, 2), BG, |p| p);
        assert_eq!(&dst[0..5], [BG; 5]);
        assert_eq!(&dst[8..13], [7; 5]);
        assert_eq!(&dst[16..21], [7; 5]);
        assert_eq!(&dst[24..29], [BG; 5]);
        assert_eq!(&dst[5..8], [0xDEAD_BEEF; 3]);
    }

    #[test]
    fn applies_the_pixel_conversion_to_the_picture_and_the_background() {
        let src = [0x1122_3344];
        let mut dst = vec![0u32; 3];
        scale_into(
            &mut dst,
            3,
            3,
            1,
            &src,
            1,
            1,
            (1, 0, 1, 1),
            BG,
            u32::swap_bytes,
        );
        assert_eq!(dst, [BG.swap_bytes(), 0x4433_2211, BG.swap_bytes()]);
    }

    #[test]
    fn matches_the_per_pixel_formula_for_an_odd_scale() {
        // 5x3 into 13x7: each output pixel takes source (x * 5 / 13, y * 3 / 7).
        let src: Vec<u32> = (0..15).collect();
        let mut dst = vec![0u32; 13 * 7];
        scale_into(&mut dst, 13, 13, 7, &src, 5, 3, (0, 0, 13, 7), BG, |p| p);
        for y in 0..7 {
            for x in 0..13 {
                assert_eq!(dst[y * 13 + x], src[(y * 3 / 7) * 5 + x * 5 / 13]);
            }
        }
    }
}
