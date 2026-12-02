//! Rectangles and triangles written into RDRAM.
//!
//! Triangles walk their three edges one scanline at a time. Each attribute is a plane
//! (`base + dx * dX + dy * dY`) anchored at the top vertex, which is how the RDP stores them.
//! Pixels are sampled at pixel centres, with no coverage: an edge pixel is either in or out.

use super::cmd::Scissor;
use super::mem::Rdram;
use super::pixel::{self, Inputs, Target};
use super::sample::{self, Tile};
use super::state::State;

/// 16.16 fixed point one.
const ONE: i64 = 65536;
/// Half the spacing of the 8 coverage samples across a pixel, in 16.16 pixels.
const SAMPLE: i64 = ONE / 16;

/// `base + (dx * dX + dy * dY) / 65536` with `dX`, `dY` the offsets from the anchor in 16.16 pixels.
#[derive(Clone, Copy, Default)]
struct Plane {
    base: i64,
    dx: i64,
    dy: i64,
}

impl Plane {
    #[inline]
    fn at(&self, dxp: i64, dyp: i64) -> i64 {
        self.base + ((self.dx * dxp + self.dy * dyp) >> 16)
    }
}

/// Sign-extends a 14-bit subpixel Y.
#[inline]
fn sext14(v: u32) -> i32 {
    ((v << 18) as i32) >> 18
}

/// The RGBA planes of a shade block (16 words starting at `w[k]`).
fn shade_planes(w: &[u32]) -> [Plane; 4] {
    // Same bit layout as parallel-rdp `decode_rgba_setup`.
    let plane = |base: u32, dx: u32, dy: u32| Plane {
        base: i64::from(base as i32),
        dx: i64::from(dx as i32),
        dy: i64::from(dy as i32),
    };
    [
        plane(
            (w[0] & 0xFFFF_0000) | ((w[4] >> 16) & 0xFFFF),
            (w[2] & 0xFFFF_0000) | ((w[6] >> 16) & 0xFFFF),
            (w[10] & 0xFFFF_0000) | ((w[14] >> 16) & 0xFFFF),
        ),
        plane(
            (w[0] << 16) | (w[4] & 0xFFFF),
            (w[2] << 16) | (w[6] & 0xFFFF),
            (w[10] << 16) | (w[14] & 0xFFFF),
        ),
        plane(
            (w[1] & 0xFFFF_0000) | ((w[5] >> 16) & 0xFFFF),
            (w[3] & 0xFFFF_0000) | ((w[7] >> 16) & 0xFFFF),
            (w[11] & 0xFFFF_0000) | ((w[15] >> 16) & 0xFFFF),
        ),
        plane(
            (w[1] << 16) | (w[5] & 0xFFFF),
            (w[3] << 16) | (w[7] & 0xFFFF),
            (w[11] << 16) | (w[15] & 0xFFFF),
        ),
    ]
}

/// The S, T and W planes of a texture block (16 words).
fn tex_planes(w: &[u32]) -> [Plane; 3] {
    // The command carries S and T as s10.5 texels with 16 more fraction bits (texel * 2^21) and W
    // with 1.0 at 0x7FFF0000. The pixel code works in 16.16 texels and 16.16 W, so scale them here.
    let plane = |shift: u32, base: u32, dx: u32, dy: u32| Plane {
        base: i64::from(base as i32) >> shift,
        dx: i64::from(dx as i32) >> shift,
        dy: i64::from(dy as i32) >> shift,
    };
    [
        plane(
            5,
            (w[0] & 0xFFFF_0000) | ((w[4] >> 16) & 0xFFFF),
            (w[2] & 0xFFFF_0000) | ((w[6] >> 16) & 0xFFFF),
            (w[10] & 0xFFFF_0000) | ((w[14] >> 16) & 0xFFFF),
        ),
        plane(
            5,
            (w[0] << 16) | (w[4] & 0xFFFF),
            (w[2] << 16) | (w[6] & 0xFFFF),
            (w[10] << 16) | (w[14] & 0xFFFF),
        ),
        plane(
            15,
            (w[1] & 0xFFFF_0000) | ((w[5] >> 16) & 0xFFFF),
            (w[3] & 0xFFFF_0000) | ((w[7] >> 16) & 0xFFFF),
            (w[11] & 0xFFFF_0000) | ((w[15] >> 16) & 0xFFFF),
        ),
    ]
}

/// Everything the per-pixel code needs for one primitive.
struct Prim {
    shade: Option<[Plane; 4]>,
    tex: Option<[Plane; 3]>,
    z: Option<Plane>,
    persp: bool,
    tiles: [Tile; 2],
    cycles: usize,
    bilerp: [bool; 2],
    target: Target,
    z_compare: bool,
    z_update: bool,
    alpha_compare: bool,
    /// The blender runs only when forced (AA coverage blending is not modelled).
    blend: bool,
    fog: [i32; 4],
    /// Combiner selectors, prim and env colours: fixed for the whole primitive.
    combiner: [pixel::Cycle; 2],
    prim_color: [i32; 4],
    env_color: [i32; 4],
}

impl Prim {
    fn new(
        st: &State,
        tile: usize,
        shade: Option<[Plane; 4]>,
        tex: Option<[Plane; 3]>,
        z: Option<Plane>,
    ) -> Self {
        let m1 = st.other_modes[0];
        let m2 = st.other_modes[1];
        let cycles = if (m1 >> 20) & 3 == 1 { 2 } else { 1 };
        Self {
            shade,
            tex,
            z,
            persp: m1 & (1 << 19) != 0,
            tiles: [Tile::decode(st, tile), Tile::decode(st, (tile + 1) & 7)],
            cycles,
            bilerp: [m1 & (1 << 11) != 0, m1 & (1 << 10) != 0],
            target: Target::new(st),
            z_compare: m2 & (1 << 4) != 0,
            z_update: m2 & (1 << 5) != 0,
            alpha_compare: m2 & 1 != 0,
            blend: m2 & (1 << 14) != 0,
            fog: pixel::rgba(st.fog_color),
            combiner: pixel::decode_combine(st.combine),
            prim_color: pixel::rgba(st.prim_color),
            env_color: pixel::rgba(st.env_color),
        }
    }
}

#[inline]
fn channel(v: i64) -> i32 {
    ((v >> 16) as i32).clamp(0, 255)
}

/// Attribute values at one pixel, in the planes' 16.16 fixed point (`z` before its shift).
#[derive(Clone, Copy, Default)]
struct Vals {
    z: i64,
    shade: [i64; 4],
    s: i64,
    t: i64,
    w: i64,
}

impl Vals {
    #[inline]
    fn add(&mut self, d: &Vals) {
        self.z += d.z;
        for k in 0..4 {
            self.shade[k] += d.shade[k];
        }
        self.s += d.s;
        self.t += d.t;
        self.w += d.w;
    }
}

impl Prim {
    /// Attribute values at offset (`dxp`, `dyp`) from the anchor.
    fn eval(&self, dxp: i64, dyp: i64) -> Vals {
        let mut v = Vals::default();
        if let Some(z) = &self.z {
            v.z = z.at(dxp, dyp);
        }
        if let Some(sh) = &self.shade {
            for k in 0..4 {
                v.shade[k] = sh[k].at(dxp, dyp);
            }
        }
        if let Some(tx) = &self.tex {
            v.s = tx[0].at(dxp, dyp);
            v.t = tx[1].at(dxp, dyp);
            v.w = tx[2].at(dxp, dyp);
        }
        v
    }

    /// How much every attribute changes from one pixel to the next in x.
    fn step_x(&self) -> Vals {
        let mut d = Vals::default();
        if let Some(z) = &self.z {
            d.z = z.dx;
        }
        if let Some(sh) = &self.shade {
            for k in 0..4 {
                d.shade[k] = sh[k].dx;
            }
        }
        if let Some(tx) = &self.tex {
            d.s = tx[0].dx;
            d.t = tx[1].dx;
            d.w = tx[2].dx;
        }
        d
    }
}

/// Shades and writes one pixel from its attribute values.
fn draw_pixel(st: &State, ram: &mut Rdram, p: &Prim, x: i32, y: i32, v: &Vals) {
    let z = p.z.map(|_| ((v.z >> 14) as i32).clamp(0, 0x3_FFFF));
    if let (Some(z), true) = (z, p.z_compare) {
        let stored = pixel::z_decompress(p.target.z_read(ram, x, y));
        if !pixel::z_pass(st, z, stored) {
            return;
        }
    }

    let mut inputs = Inputs {
        prim: p.prim_color,
        env: p.env_color,
        ..Inputs::default()
    };
    if p.shade.is_some() {
        inputs.shade = [
            channel(v.shade[0]),
            channel(v.shade[1]),
            channel(v.shade[2]),
            channel(v.shade[3]),
        ];
    }
    if p.tex.is_some() {
        let (s16, t16) = if p.persp {
            let w = if v.w == 0 { ONE } else { v.w };
            ((v.s << 16) / w, (v.t << 16) / w)
        } else {
            (v.s, v.t)
        };
        inputs.tex0 = sample::sample(st, &p.tiles[0], s16, t16, p.bilerp[0]);
        if p.cycles == 2 {
            inputs.tex1 = sample::sample(st, &p.tiles[1], s16, t16, p.bilerp[1]);
        }
    }

    let color = pixel::combine_with(&p.combiner, &inputs, p.cycles);
    if p.alpha_compare && color[3] < inputs.env[3] {
        return;
    }
    let out = if p.blend {
        let mem = p.target.read(ram, x, y);
        pixel::blend(st, color, mem, p.cycles - 1, p.fog)
    } else {
        color
    };
    p.target.write(ram, x, y, out);
    if let (Some(z), true) = (z, p.z_update) {
        p.target.z_write(ram, x, y, pixel::z_compress(z));
    }
}

/// Edge and anchor values of one triangle, in the units the command stores them.
#[derive(Clone, Copy)]
struct Edges {
    yh: i32,
    ym: i32,
    yl: i32,
    xh: i64,
    dxhdy: i64,
    xm: i64,
    dxmdy: i64,
    xl: i64,
    dxldy: i64,
}

/// The eight triangle commands (0x08..=0x0F). `op` bit 0 is Z, bit 1 texture, bit 2 shade.
pub fn triangle(st: &mut State, ram: &mut Rdram, op: u32, w: &[u32]) {
    if st.skip_draw {
        return;
    }
    let sc = Scissor::from_words(st.scissor);
    let flip = w[0] & 0x80_0000 != 0;
    let tile = ((w[0] >> 16) & 7) as usize;
    let edges = Edges {
        yl: sext14(w[0]),
        // parallel-rdp: a YM above the first sub-scanline is never reached, so the lower edge
        // is never walked and the middle edge (XM) runs the whole triangle.
        ym: match sext14(w[1] >> 16) {
            ym if ym < (sext14(w[1]) & !3) => 0x7_FFFF,
            ym => ym,
        },
        yh: sext14(w[1]),
        xl: i64::from(w[2] as i32),
        dxldy: i64::from(w[3] as i32),
        xh: i64::from(w[4] as i32),
        dxhdy: i64::from(w[5] as i32),
        xm: i64::from(w[6] as i32),
        dxmdy: i64::from(w[7] as i32),
    };
    let mut at = 8;
    let shade = (op & 4 != 0).then(|| {
        let p = shade_planes(&w[at..at + 16]);
        at += 16;
        p
    });
    let tex = (op & 2 != 0).then(|| {
        let p = tex_planes(&w[at..at + 16]);
        at += 16;
        p
    });
    let z = (op & 1 != 0).then(|| Plane {
        base: i64::from(w[at] as i32),
        dx: i64::from(w[at + 1] as i32),
        dy: i64::from(w[at + 3] as i32),
    });
    let prim = Prim::new(st, tile, shade, tex, z);
    walk_triangle(st, ram, &prim, flip, &edges, &sc);
}

/// Visits the pixels of a triangle one scanline at a time, inside the scissor. Every plane is
/// anchored at the top vertex (XH at YH), so a pixel's offset is taken from that point.
fn walk_triangle(st: &State, ram: &mut Rdram, p: &Prim, flip: bool, edges: &Edges, sc: &Scissor) {
    let xh0 = edges.xh;
    let yh16 = i64::from(edges.yh) * 16384;
    let ym16 = i64::from(edges.ym) * 16384;
    let yl16 = i64::from(edges.yl) * 16384;
    let y_first = (edges.yh >> 2).max(sc.yh);
    let y_last = ((edges.yl - 1) >> 2).min(sc.y_last);
    for y in y_first..=y_last {
        if sc.field && (y & 1) != i32::from(sc.keep_odd) {
            continue;
        }
        // Coverage like the RDP: 4 sub-scanlines per pixel row, 8 sample positions across a pixel.
        // A pixel is drawn if any sample falls inside, so two triangles sharing an edge leave no
        // gap, while a sliver narrower than a sample spacing still draws nothing.
        let mut first = i64::MAX;
        let mut last = i64::MIN;
        for k in 0..4 {
            let ys = i64::from(y) * ONE + (2 * k + 1) * ONE / 8;
            if ys < yh16 || ys >= yl16 {
                continue;
            }
            let dyh = ys - yh16;
            let xh_s = edges.xh + ((edges.dxhdy * dyh) >> 16);
            let xm_s = edges.xm + ((edges.dxmdy * dyh) >> 16);
            let xl_s = if ys < ym16 {
                xm_s
            } else {
                edges.xl + ((edges.dxldy * (ys - ym16)) >> 16)
            };
            let (left, right) = if flip { (xh_s, xl_s) } else { (xl_s, xh_s) };
            // Sample n sits at (2n + 1) / 16 of a pixel.
            let n0 = -((SAMPLE - left).div_euclid(2 * SAMPLE));
            let n1 = -((SAMPLE - right).div_euclid(2 * SAMPLE)) - 1;
            if n1 >= n0 {
                first = first.min(n0.div_euclid(8));
                last = last.max(n1.div_euclid(8));
            }
        }
        if first > last {
            continue;
        }
        let dyh = i64::from(y) * ONE + ONE / 2 - yh16;
        let x0 = first.max(i64::from(sc.xh));
        let x1 = last
            .min(i64::from(sc.x_last))
            .min(i64::from(p.target.width) - 1);
        // Evaluate the attributes once at the first pixel, then step them in x.
        let mut v = p.eval(x0 * ONE + ONE / 2 - xh0, dyh);
        let step = p.step_x();
        for px in x0..=x1 {
            draw_pixel(st, ram, p, px as i32, y, &v);
            v.add(&step);
        }
    }
}

/// TEXTURE_RECTANGLE and its flipped form. `w` holds the four words of the command.
///
/// In copy mode the texels are copied as they are and `dsdx` counts 4 pixels per step.
pub fn texture_rectangle(st: &mut State, ram: &mut Rdram, w: &[u32], flip: bool) {
    if st.skip_draw {
        return;
    }
    let sc = Scissor::from_words(st.scissor);
    let (w1, w2) = (w[0], w[1]);
    let copy = (st.other_modes[0] >> 20) & 3 == 2;
    let fill = (st.other_modes[0] >> 20) & 3 == 3;
    let inclusive = copy || fill;
    let xl = ((w1 >> 12) & 0xFFF) as i32;
    let mut yl = (w1 & 0xFFF) as i32;
    let xh = ((w2 >> 12) & 0xFFF) as i32;
    let yh = (w2 & 0xFFF) as i32;
    let tile = ((w2 >> 24) & 7) as usize;
    if inclusive {
        yl |= 3;
    }
    let s0 = i64::from(((w[2] >> 16) as i16) as i32) << 11;
    let t0 = i64::from(((w[2] & 0xFFFF) as i16) as i32) << 11;
    let dsdx = i64::from(((w[3] >> 16) as i16) as i32) << 6;
    let dtdy = i64::from(((w[3] & 0xFFFF) as i16) as i32) << 6;

    // Pixel box: inclusive lower-right edge in copy and fill modes, exclusive otherwise.
    let x0 = (xh >> 2).max(sc.xh);
    let last_col = (st.color_image[0] & 0x3FF) as i32;
    let x1 = if inclusive {
        (xl >> 2).min(sc.xl)
    } else {
        ((xl >> 2) - 1).min(sc.x_last)
    }
    .min(last_col);
    let y0 = (yh >> 2).max(sc.yh);
    let y1 = if inclusive {
        (yl >> 2).min(sc.y_last)
    } else {
        ((yl >> 2) - 1).min(sc.y_last)
    };
    if x1 < x0 || y1 < y0 {
        return;
    }

    if copy {
        let tiles = Tile::decode(st, tile);
        let target = Target::new(st);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (dxp, dyp) = (i64::from(x - (xh >> 2)), i64::from(y - (yh >> 2)));
                let (s, t) = if flip {
                    (s0 + dsdx * dyp / 4, t0 + dtdy * dxp)
                } else {
                    (s0 + dsdx * dxp / 4, t0 + dtdy * dyp)
                };
                let raw = sample::copy_texel(st, &tiles, (s >> 16) as i32, (t >> 16) as i32);
                target.write_raw16(ram, x, y, raw);
            }
        }
        return;
    }

    // Shade is not used; the texture planes are anchored at the top-left corner.
    let s_plane = if flip {
        Plane {
            base: s0,
            dx: 0,
            dy: dsdx,
        }
    } else {
        Plane {
            base: s0,
            dx: dsdx,
            dy: 0,
        }
    };
    let t_plane = if flip {
        Plane {
            base: t0,
            dx: dtdy,
            dy: 0,
        }
    } else {
        Plane {
            base: t0,
            dx: 0,
            dy: dtdy,
        }
    };
    let w_plane = Plane {
        base: ONE,
        dx: 0,
        dy: 0,
    };
    let prim = Prim::new(st, tile, None, Some([s_plane, t_plane, w_plane]), None);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dxp = i64::from(x) * ONE + ONE / 2 - i64::from(xh) * 16384;
            let dyp = i64::from(y) * ONE + ONE / 2 - i64::from(yh) * 16384;
            let v = prim.eval(dxp, dyp);
            draw_pixel(st, ram, &prim, x, y, &v);
        }
    }
}

/// FILL_RECTANGLE. In fill mode both scissor edges are inclusive on the right and bottom, the
/// same as parallel-rdp (`mark_primitive`).
pub fn fill_rectangle(st: &State, ram: &mut Rdram, w1: u32, w2: u32) {
    if st.skip_draw {
        return;
    }
    let sc = Scissor::from_words(st.scissor);
    let xl = ((w1 >> 12) & 0xFFF) as i32 >> 2;
    let yl = (w1 & 0xFFF) as i32 >> 2;
    let xh = ((w2 >> 12) & 0xFFF) as i32 >> 2;
    let yh = (w2 & 0xFFF) as i32 >> 2;
    let x0 = xh.max(sc.xh);
    let x1 = xl.min(sc.xl).min((st.color_image[0] & 0x3FF) as i32);
    let y0 = yh.max(sc.yh);
    let y1 = yl.min(sc.y_last);
    if x1 < x0 || y1 < y0 {
        return;
    }

    let size = (st.color_image[0] >> 19) & 3;
    let width = (st.color_image[0] & 0x3FF) + 1;
    let base = st.color_image[1] & 0xFF_FFFF;
    let color = st.fill_color;
    let bytes_per_pixel = [1, 1, 2, 4][size as usize];
    for y in y0..=y1 {
        let row = base.wrapping_add(y as u32 * width * bytes_per_pixel);
        match size {
            // 4-bit colour buffers are not valid for fill mode.
            0 => {}
            1 => {
                for x in x0..=x1 {
                    let shift = 8 * (3 - (x as u32 & 3));
                    ram.set_byte(row.wrapping_add(x as u32), (color >> shift) as u8);
                }
            }
            2 => {
                let mut x = x0;
                while x <= x1 {
                    let addr = row.wrapping_add(x as u32 * 2);
                    // Even pixel takes the upper half of the fill colour, odd the lower half.
                    if x & 1 == 0 && x < x1 {
                        ram.set_word(addr, color);
                        x += 2;
                    } else {
                        let half = if x & 1 == 0 {
                            color >> 16
                        } else {
                            color & 0xFFFF
                        };
                        ram.set_half(addr, half as u16);
                        x += 1;
                    }
                }
            }
            _ => {
                for x in x0..=x1 {
                    ram.set_word(row.wrapping_add(x as u32 * 4), color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 320-pixel wide 16-bit colour buffer at 0x1000, full scissor, fill colour 0xF801F801 (red).
    fn setup(size: u32) -> (State, Vec<u8>) {
        let st = State {
            color_image: [(size << 19) | 319, 0x1000],
            scissor: [0, (320 << 14) | (240 << 2)],
            other_modes: [3 << 20, 0],
            fill_color: 0xF801_F801,
            ..State::default()
        };
        (st, vec![0u8; 0x10_0000])
    }

    /// FILL_RECTANGLE words for the inclusive pixel box (xh, yh)..=(xl, yl), 10.2 fixed point.
    fn rect(xl: u32, yl: u32, xh: u32, yh: u32) -> (u32, u32) {
        (((xl * 4) << 12) | (yl * 4), ((xh * 4) << 12) | (yh * 4))
    }

    #[test]
    fn fill_rect_16bit_is_inclusive_and_interleaves_halves() {
        let (st, mut mem) = setup(2);
        let mut ram = Rdram::new(&mut mem);
        // x 1..=2, y 1..=1.
        let (w1, w2) = rect(2, 1, 1, 1);
        fill_rectangle(&st, &mut ram, w1, w2);
        assert_eq!(ram.half(0x1000 + 320 * 2 + 2), 0xF801);
        assert_eq!(ram.half(0x1000 + 320 * 2 + 4), 0xF801);
        assert_eq!(ram.half(0x1000 + 320 * 2), 0x0000);
        assert_eq!(ram.half(0x1000 + 320 * 2 + 6), 0x0000);
    }

    #[test]
    fn fill_rect_32bit_writes_whole_pixels() {
        let (mut st, mut mem) = setup(3);
        st.fill_color = 0x11_22_33_FF;
        let mut ram = Rdram::new(&mut mem);
        // x 0..=2 on row 0.
        let (w1, w2) = rect(2, 0, 0, 0);
        fill_rectangle(&st, &mut ram, w1, w2);
        assert_eq!(ram.word(0x1000), 0x1122_33FF);
        assert_eq!(ram.word(0x1000 + 4), 0x1122_33FF);
        assert_eq!(ram.word(0x1000 + 8), 0x1122_33FF);
        assert_eq!(ram.word(0x1000 + 12), 0);
    }

    #[test]
    fn fill_rect_is_clipped_by_the_scissor() {
        let (mut st, mut mem) = setup(2);
        // Scissor YL = 4 quarter pixels (exclusive), so only row 0 is inside.
        st.scissor = [0, (320 << 14) | 4];
        let mut ram = Rdram::new(&mut mem);
        let (w1, w2) = rect(8, 8, 0, 0);
        fill_rectangle(&st, &mut ram, w1, w2);
        assert_eq!(ram.half(0x1000), 0xF801);
        assert_eq!(ram.half(0x1000 + 320 * 2), 0);
    }

    #[test]
    fn triangle_texture_planes_are_scaled_to_texels_and_a_unit_w() {
        // The command holds S and T as s10.5 texels with 16 more fraction bits, and W with 1.0 at
        // 0x7FFF0000. S = 3.5 texels is 3.5 * 32 = 112 in the integer half, T = 2 texels is 64.
        let mut w = [0u32; 16];
        w[0] = (112 << 16) | 64; // S and T, integer halves
        w[1] = 0x7FFF_0000; // W
        w[2] = 32 << 16; // DSDX: one texel per pixel
        w[10] = 32 << 16; // DSDY: one texel per row
        let [s, t, wp] = tex_planes(&w);
        assert_eq!(s.base, (7 * ONE) / 2, "S is 3.5 texels in 16.16");
        assert_eq!(t.base, 2 * ONE, "T is 2 texels in 16.16");
        assert_eq!(s.dx, ONE, "one texel per pixel");
        assert_eq!(s.dy, ONE);
        // W = 1.0 comes out within two units of ONE (0x7FFF0000 is one unit short of 2^31).
        assert!((wp.base - ONE).abs() <= 2, "W is {}", wp.base);
    }
}
