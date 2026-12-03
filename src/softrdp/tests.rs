//! Behaviour tests for the software RDP, driven through `SoftRdp` with hand-built command lists.
//!
//! Set `SOFTRDP_DUMP_DIR` to write the frames of these tests as PNG files for a visual check.

use super::mem::Rdram;
use super::{Frame, GfxInfo, SoftRdp};

const LIST_ADDR: u32 = 0x2000;
const FB_ADDR: u32 = 0x10_0000;

/// A machine with RDRAM, DMEM and the four DPC registers, wired to an `SoftRdp`.
struct Harness {
    rdram: Vec<u8>,
    dmem: Vec<u8>,
    /// DPC_START, DPC_END, DPC_CURRENT, DPC_STATUS (in the order the pointers are set up).
    regs: Box<[u32; 4]>,
    rdp: SoftRdp,
}

impl Harness {
    fn new() -> Self {
        let mut rdram = vec![0u8; 4 << 20];
        let mut dmem = vec![0u8; 0x1000];
        let mut regs = Box::new([0u32; 4]);
        let regs_ptr = regs.as_mut_ptr();
        // SAFETY: the registers live in a Box that the harness owns, so the pointers stay valid.
        let info = unsafe {
            GfxInfo {
                rdram: rdram.as_mut_ptr(),
                rdram_size: rdram.len() as u32,
                dmem: dmem.as_mut_ptr(),
                dpc_start: regs_ptr,
                dpc_end: regs_ptr.add(1),
                dpc_current: regs_ptr.add(2),
                dpc_status: regs_ptr.add(3),
                pal: false,
            }
        };
        Self {
            rdram,
            dmem,
            regs,
            rdp: SoftRdp::new(info),
        }
    }

    fn ram(&mut self) -> Rdram<'_> {
        Rdram::new(&mut self.rdram)
    }

    /// Writes `words` at `addr` and submits them as a list in RDRAM.
    fn submit(&mut self, addr: u32, words: &[u32], now: u64) -> u64 {
        {
            let mut ram = self.ram();
            for (i, w) in words.iter().enumerate() {
                ram.set_word(addr + 4 * i as u32, *w);
            }
        }
        self.regs[0] = addr;
        self.regs[2] = addr;
        self.regs[1] = addr + 4 * words.len() as u32;
        self.rdp.process_commands(now)
    }

    /// Same as `submit`, but reads the list from DMEM (XBUS).
    fn submit_xbus(&mut self, words: &[u32], now: u64) -> u64 {
        for (i, w) in words.iter().enumerate() {
            self.dmem[4 * i..4 * i + 4].copy_from_slice(&w.to_be_bytes());
        }
        self.regs[3] |= 1; // DPC_STATUS_XBUS_DMEM_DMA
        self.regs[0] = 0;
        self.regs[2] = 0;
        self.regs[1] = 4 * words.len() as u32;
        let interrupt = self.rdp.process_commands(now);
        self.regs[3] &= !1;
        interrupt
    }

    fn pixel16(&mut self, x: u32, y: u32) -> u16 {
        self.ram().half(FB_ADDR + (y * 320 + x) * 2)
    }
}

/// Command words for a SET_COLOR_IMAGE of a 16-bit, 320-wide buffer at `FB_ADDR`.
fn set_color_image_16() -> [u32; 2] {
    [(0x3F << 24) | (2 << 19) | 319, FB_ADDR]
}

/// Command words for a fill rectangle over the inclusive pixel box (x0, y0)..=(x1, y1).
fn fill_rect(x0: u32, y0: u32, x1: u32, y1: u32) -> [u32; 2] {
    [
        (0x36 << 24) | ((x1 * 4) << 12) | (y1 * 4),
        ((x0 * 4) << 12) | (y0 * 4),
    ]
}

/// SET_SCISSOR over the whole 320x240 buffer, in the 10.2 format.
fn scissor_words() -> [u32; 2] {
    let w1 = 0x2D << 24;
    let w2 = (320 * 4) << 12 | (240 * 4);
    [w1, w2]
}

fn set_fill_color(color: u32) -> [u32; 2] {
    [0x37 << 24, color]
}

fn set_other_modes_fill() -> [u32; 2] {
    [(0x2F << 24) | (3 << 20), 0]
}

fn sync_full() -> [u32; 2] {
    [0x29 << 24, 0]
}

/// Writes a frame as PNG into `SOFTRDP_DUMP_DIR`, if set.
fn dump(name: &str, frame: &Frame) {
    let Ok(dir) = std::env::var("SOFTRDP_DUMP_DIR") else {
        return;
    };
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        path,
        png(frame.width as usize, frame.height as usize, &frame.pixels),
    )
    .unwrap();
}

/// Minimal PNG (stored deflate blocks). Same encoder as `gui::tests`, which keeps it private.
fn png(width: usize, height: usize, pixels: &[u32]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut table = [0u32; 256];
        for (n, slot) in table.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        !data.iter().fold(!0u32, |c, &b| {
            table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8)
        })
    }
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let p = pixels[y * width + x];
            raw.extend_from_slice(&[(p >> 24) as u8, (p >> 16) as u8, (p >> 8) as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[test]
fn fill_list_draws_pixels_and_raises_the_sync_interrupt() {
    let mut h = Harness::new();
    let mut words = Vec::new();
    words.extend_from_slice(&set_color_image_16());
    words.extend_from_slice(&set_other_modes_fill());
    words.extend_from_slice(&scissor_words());
    words.extend_from_slice(&set_fill_color(0xF801_F801));
    words.extend_from_slice(&fill_rect(0, 0, 319, 239));
    words.extend_from_slice(&sync_full());
    let interrupt = h.submit(LIST_ADDR, &words, 1000);

    assert!(interrupt > 0, "SyncFull must schedule the DP interrupt");
    assert_eq!(h.regs[2], h.regs[1], "DPC_CURRENT reaches DPC_END");
    assert_eq!(h.pixel16(0, 0), 0xF801);
    assert_eq!(h.pixel16(319, 239), 0xF801);
}

#[test]
fn list_without_a_full_sync_does_not_interrupt() {
    let mut h = Harness::new();
    let mut words = Vec::new();
    words.extend_from_slice(&set_color_image_16());
    words.extend_from_slice(&set_other_modes_fill());
    words.extend_from_slice(&scissor_words());
    words.extend_from_slice(&set_fill_color(0x07C1_07C1));
    words.extend_from_slice(&fill_rect(4, 4, 7, 7));
    assert_eq!(h.submit(LIST_ADDR, &words, 0), 0);
    assert_eq!(h.pixel16(5, 5), 0x07C1);
}

#[test]
fn command_straddling_dpc_end_waits_for_the_rest() {
    let mut h = Harness::new();
    // A flat triangle is 4 doublewords. Submit only the first 2 words of it.
    let words = [(0x08 << 24) | 16, 0, 0, 0, 0, 0, 0, 0];
    let first = h.submit(LIST_ADDR, &words[..4], 0);
    assert_eq!(first, 0);
    assert_eq!(h.regs[2], h.regs[1], "partial list parks CURRENT at END");
    assert_eq!(h.regs[0], h.regs[1], "and START too, as the core expects");

    // The rest of the triangle arrives in a later batch.
    h.regs[0] = LIST_ADDR + 16;
    h.regs[2] = LIST_ADDR + 16;
    {
        let mut ram = h.ram();
        for (i, w) in words[4..].iter().enumerate() {
            ram.set_word(LIST_ADDR + 16 + 4 * i as u32, *w);
        }
    }
    h.regs[1] = LIST_ADDR + 32;
    h.rdp.process_commands(0);
    assert_eq!(h.regs[2], h.regs[1]);
}

#[test]
fn xbus_list_is_read_big_endian_from_dmem() {
    let mut h = Harness::new();
    let mut words = Vec::new();
    words.extend_from_slice(&set_color_image_16());
    words.extend_from_slice(&set_other_modes_fill());
    words.extend_from_slice(&scissor_words());
    words.extend_from_slice(&set_fill_color(0xAAAA_AAAA));
    words.extend_from_slice(&fill_rect(10, 10, 10, 10));
    h.submit_xbus(&words, 0);
    assert_eq!(h.pixel16(10, 10), 0xAAAA);
}

#[test]
fn vi_scanout_turns_a_16_bit_framebuffer_into_rgba() {
    let mut h = Harness::new();
    let mut words = Vec::new();
    words.extend_from_slice(&set_color_image_16());
    words.extend_from_slice(&set_other_modes_fill());
    words.extend_from_slice(&scissor_words());
    words.extend_from_slice(&set_fill_color(0xF801_F801));
    words.extend_from_slice(&fill_rect(0, 0, 319, 239));
    words.extend_from_slice(&sync_full());
    h.submit(LIST_ADDR, &words, 0);

    h.rdp.set_vi_register(0, 2); // 16-bit
    h.rdp.set_vi_register(1, FB_ADDR);
    h.rdp.set_vi_register(2, 320);
    h.rdp.set_vi_register(9, (0x6C << 16) | 0x2EC);
    h.rdp.set_vi_register(12, 0x200);
    h.rdp.render_frame();
    let frame = h.rdp.frame().clone();
    dump("vi_red_fill", &frame);
    assert_eq!((frame.width, frame.height), (320, 240));
    assert_eq!(frame.pixels[0], 0xFF00_00FF);
    assert_eq!(frame.pixels[(239 * 320 + 319) as usize], 0xFF00_00FF);

    // Blanked output is black.
    h.rdp.set_vi_register(0, 0);
    h.rdp.render_frame();
    assert_eq!(h.rdp.frame().pixels[0], 0x0000_00FF);
}

#[test]
fn savestate_round_trips_and_ignores_short_buffers() {
    let mut h = Harness::new();
    let mut words = Vec::new();
    words.extend_from_slice(&set_color_image_16());
    words.extend_from_slice(&set_fill_color(0x1234_5678));
    words.extend_from_slice(&sync_full());
    h.submit(LIST_ADDR, &words, 500);
    h.rdp.set_vi_register(1, 0xABCDE);

    let mut saved = vec![0u8; h.rdp.state_size()];
    h.rdp.save_state(&mut saved);

    let mut other = Harness::new();
    other.rdp.load_state(&saved);
    let mut again = vec![0u8; other.rdp.state_size()];
    other.rdp.save_state(&mut again);
    assert!(saved == again, "a loaded state saves back byte for byte");

    // Too short: nothing changes.
    let before = again.clone();
    other.rdp.load_state(&saved[..10]);
    other.rdp.save_state(&mut again);
    assert!(before == again);
}

/// 32-bit colour buffer at `FB_ADDR`, 320 wide.
fn color_image_32() -> [u32; 2] {
    [(0x3F << 24) | (3 << 19) | 319, FB_ADDR]
}

fn pixel32(h: &mut Harness, x: u32, y: u32) -> u32 {
    h.ram().word(FB_ADDR + (y * 320 + x) * 4)
}

/// Other modes for 1-cycle drawing with the given low word (Z compare and update bits).
fn other_modes_1cycle(low: u32) -> [u32; 2] {
    [0x2F << 24, low]
}

/// Combiner that outputs the primitive colour unchanged (RGB and alpha).
fn combine_prim() -> [u32; 2] {
    // RGB: (PRIM - 0) * PRIM_ALPHA + 0. Alpha: (0 - 0) * 0 + PRIM_ALPHA (alpha D takes PRIM).
    [(0x3C << 24) | (3 << 20) | (10 << 15), 3 << 9]
}

/// Combiner that outputs PRIM exactly (rgb and alpha), through the D inputs.
fn combine_prim_d() -> [u32; 2] {
    [0x3C << 24, (3 << 15) | (3 << 9)]
}

fn set_prim(color: u32) -> [u32; 2] {
    [0x3A << 24, color]
}

/// Flat triangle words (8 words) covering x in [2, 12) and y in [2, 10), with opcode `op`.
fn rect_triangle(op: u32) -> Vec<u32> {
    vec![
        (op << 24) | 40, // yl = 10 px
        (8 << 16) | 8,   // ym = yh = 2 px
        2 << 16,         // xl = 2 px
        0,               // dxldy
        12 << 16,        // xh = 12 px
        0,               // dxhdy
        2 << 16,         // xm = 2 px
        0,               // dxmdy
    ]
}

fn cat(parts: &[&[u32]]) -> Vec<u32> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

#[test]
fn flat_triangle_fills_inside_its_edges_only() {
    let mut h = Harness::new();
    let tri = rect_triangle(0x08);
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x1122_33FF),
        &combine_prim(),
        &tri,
        &sync_full(),
    ]);
    assert!(h.submit(LIST_ADDR, &list, 0) > 0);
    assert_eq!(pixel32(&mut h, 2, 2), 0x1122_33FF);
    assert_eq!(pixel32(&mut h, 11, 9), 0x1122_33FF);
    assert_eq!(pixel32(&mut h, 1, 5), 0);
    assert_eq!(pixel32(&mut h, 12, 5), 0);
    assert_eq!(pixel32(&mut h, 5, 10), 0);
}

#[test]
fn shaded_triangle_interpolates_the_vertex_colour() {
    let mut h = Harness::new();
    // Shade block: R=200, G=100 in word 0, B=50, A=255 in word 1. Gradients are zero.
    let shade = [
        (200 << 16) | 100,
        (50 << 16) | 255,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let tri = rect_triangle(0x0C);
    let combine = [
        (0x3C << 24) | (4 << 20) | (11 << 15) | (4 << 12) | (4 << 9),
        (7 << 15) | (7 << 9),
    ];
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &combine,
        &tri,
        &shade,
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(pixel32(&mut h, 5, 5), 0xC8_64_32_FF);
}

#[test]
fn textured_triangle_samples_the_tile() {
    let mut h = Harness::new();
    // RGBA16 tile 0 at TMEM 0, 4x4 texels, row pitch of one 64-bit word.
    let set_tile = [(0x35 << 24) | (2 << 19) | (1 << 9), 0];
    let set_size = [0x32 << 24, (3 << 2) << 12 | (3 << 2)];
    h.rdp.state.tmem[0] = 0xF8; // texel (0, 0) = opaque red
    h.rdp.state.tmem[1] = 0x01;
    let tri = rect_triangle(0x0A);
    // Texture block: S = 0, T = 0, W = 1.0 (unused without perspective).
    let mut tex = [0u32; 16];
    tex[1] = 0x0001_0000;
    // Cycle 0: colour = TEX0 colour, alpha = TEX0 alpha.
    let combine = [
        (0x3C << 24) | (1 << 20) | (8 << 15) | (1 << 12) | (1 << 9),
        0,
    ];
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_tile,
        &set_size,
        &combine,
        &tri,
        &tex,
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(pixel32(&mut h, 4, 4), 0xFF00_00FF);
}

#[test]
fn z_buffer_keeps_the_nearest_triangle() {
    let mut h = Harness::new();
    const Z_ADDR: u32 = 0x30_0000;
    {
        let mut ram = h.ram();
        for i in 0..(320 * 240) {
            // 0x3FFF is the far plane in the stored 14-bit encoding.
            ram.set_half(Z_ADDR + i * 2, 0x3FFF);
        }
    }
    let z_image = [0x3E << 24, Z_ADDR];
    let base = cat(&[
        &color_image_32(),
        &z_image,
        &other_modes_1cycle((1 << 4) | (1 << 5)),
        &scissor_words(),
        &combine_prim(),
    ]);
    // Z block: z18 << 14 in the first word, no slope. Opcode 0x09 is a flat Z triangle.
    let ztri = |z18: u32| {
        let mut t = rect_triangle(0x09);
        t.extend_from_slice(&[z18 << 14, 0, 0, 0]);
        t
    };

    let far = cat(&[&base, &set_prim(0xFF00_00FF), &ztri(0x2000), &sync_full()]);
    h.submit(LIST_ADDR, &far, 0);
    assert_eq!(pixel32(&mut h, 5, 5), 0xFF00_00FF);

    let near = cat(&[&base, &set_prim(0x00FF_00FF), &ztri(0x1000), &sync_full()]);
    h.submit(LIST_ADDR, &near, 0);
    assert_eq!(pixel32(&mut h, 5, 5), 0x00FF_00FF, "nearer triangle wins");

    let behind = cat(&[&base, &set_prim(0x0000_FFFF), &ztri(0x3000), &sync_full()]);
    h.submit(LIST_ADDR, &behind, 0);
    assert_eq!(
        pixel32(&mut h, 5, 5),
        0x00FF_00FF,
        "farther triangle is rejected"
    );
}

#[test]
fn copy_mode_texture_rectangle_copies_raw_texels() {
    let mut h = Harness::new();
    let set_tile = [(0x35 << 24) | (2 << 19) | (1 << 9), 0];
    let set_size = [0x32 << 24, (3 << 2) << 12 | (3 << 2)];
    h.rdp.state.tmem[0] = 0x12;
    h.rdp.state.tmem[1] = 0x34;
    // Copy mode (cycle type 2) with a 16-bit colour buffer.
    let list = cat(&[
        &set_color_image_16(),
        &[(0x2F << 24) | (2 << 20), 0],
        &scissor_words(),
        &set_tile,
        &set_size,
        // TEXTURE_RECTANGLE over x 0..=3, y 0..=3, S = T = 0, no slope.
        &[(0x24 << 24) | (16 << 12) | 16, 0, 0, 0],
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(h.pixel16(0, 0), 0x1234);
    assert_eq!(h.pixel16(3, 3), 0x1234);
}

/// The whole 320x240, 32-bit colour buffer as a frame, for PNG dumps.
fn fb_frame(h: &mut Harness) -> Frame {
    let mut pixels = Vec::with_capacity(320 * 240);
    for y in 0..240 {
        for x in 0..320 {
            pixels.push(pixel32(h, x, y));
        }
    }
    Frame {
        width: 320,
        height: 240,
        pixels,
    }
}

#[test]
fn shaded_gradient_rises_left_to_right_and_dumps_a_scene() {
    let mut h = Harness::new();
    // Red starts at 40 on the left edge and rises 4 per pixel; green and blue are flat.
    let shade = [
        (40 << 16) | 100,
        (50 << 16) | 255,
        4 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let combine = [
        (0x3C << 24) | (4 << 20) | (11 << 15) | (4 << 12) | (4 << 9),
        (7 << 15) | (7 << 9),
    ];
    // A second, flat, Z-less triangle lower down the screen, to see two primitives in one dump.
    let mut low = rect_triangle(0x08);
    // Spans y 16..26 (subpixel 64..104), flat top.
    low[1] = (64 << 16) | 64;
    low[0] = (0x08 << 24) | 104;
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &combine,
        &rect_triangle(0x0C),
        &shade,
        &set_prim(0x2060_A0FF),
        &combine_prim(),
        &low,
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    let left = pixel32(&mut h, 2, 5) >> 24;
    let right = pixel32(&mut h, 11, 5) >> 24;
    assert!(
        right > left,
        "red rises across the triangle: {left} -> {right}"
    );
    assert_eq!(pixel32(&mut h, 5, 20), 0x2060_A0FF, "flat triangle below");
    dump("shaded_gradient_scene", &fb_frame(&mut h));
}

#[test]
fn ym_above_yh_walks_only_the_middle_edge() {
    // Lower edge drifts 1 px per row if it were walked; with YM above YH it must not be.
    let mut h = Harness::new();
    let mut tri = rect_triangle(0x08);
    tri[1] = 8; // ym = 0 (above yh = 8)
    tri[3] = 0x1_0000; // dxldy = 1 px per row
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0xFFFF_FFFF),
        &combine_prim(),
        &tri,
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(pixel32(&mut h, 2, 5), 0xFFFF_FFFF);
    assert_eq!(pixel32(&mut h, 5, 5), 0xFFFF_FFFF);
    assert_eq!(pixel32(&mut h, 11, 5), 0xFFFF_FFFF);
    assert_eq!(pixel32(&mut h, 12, 5), 0);
}

#[test]
fn blender_runs_only_with_force_blend() {
    let mut h = Harness::new();
    let blue = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x0000_FFFF),
        &combine_prim_d(),
        &rect_triangle(0x08),
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &blue, 0);

    // Image read enabled but no force blend: the half-transparent red replaces the blue.
    let red = cat(&[
        &other_modes_1cycle(1 << 6),
        &set_prim(0xFF00_0080),
        &rect_triangle(0x08),
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &red, 0);
    assert_eq!(pixel32(&mut h, 5, 5), 0xFF00_0080);

    // Force blend: (red * 128 + blue * 127) / 255 for red and blue.
    h.submit(LIST_ADDR, &blue, 0);
    let forced = cat(&[
        &// Blend: P = pixel, A = pixel alpha, M = memory (m2a = 1), B = 1 - A.
        other_modes_1cycle((1 << 6) | (1 << 14) | (1 << 22)),
        &set_prim(0xFF00_0080),
        &rect_triangle(0x08),
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &forced, 0);
    let p = pixel32(&mut h, 5, 5);
    assert_eq!(p >> 24, 128, "red channel");
    assert_eq!((p >> 8) & 0xFF, 127, "blue channel");
}

#[test]
fn fill_stops_at_the_colour_image_width() {
    // A 320-wide buffer with a scissor 640 wide: the fill must not wrap into the next row.
    let mut h = Harness::new();
    let list = cat(&[
        &color_image_32(),
        &set_other_modes_fill(),
        &[(0x2D << 24), ((640 * 4) << 12) | (240 * 4)],
        &set_fill_color(0xFFFF_FFFF),
        &fill_rect(0, 0, 399, 0),
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(pixel32(&mut h, 319, 0), 0xFFFF_FFFF);
    assert_eq!(pixel32(&mut h, 0, 1), 0, "no wrap into the next row");
}

#[test]
fn triangle_stops_at_the_colour_image_width() {
    let mut h = Harness::new();
    let mut tri = rect_triangle(0x08);
    tri[4] = 400 << 16; // xh = 400 px, past the 320-pixel buffer
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0xFFFF_FFFF),
        &combine_prim(),
        &tri,
        &sync_full(),
    ]);
    h.submit(LIST_ADDR, &list, 0);
    assert_eq!(pixel32(&mut h, 319, 2), 0xFFFF_FFFF);
    assert_eq!(pixel32(&mut h, 0, 3), 0, "no wrap into the next row");
}

/// A flat rectangle-shaped triangle between two x positions given in 16.16 pixels.
fn tri_between(left: u32, right: u32) -> Vec<u32> {
    vec![(0x08 << 24) | 40, (8 << 16) | 8, left, 0, right, 0, left, 0]
}

/// Draws `tri` in the primitive colour and returns whether pixel (`x`, 5) was written.
fn covers(tri: &[u32], x: u32) -> bool {
    let mut h = Harness::new();
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x1122_33FF),
        &combine_prim(),
        tri,
        &sync_full(),
    ]);
    assert!(h.submit(LIST_ADDR, &list, 0) > 0);
    pixel32(&mut h, x, 5) == 0x1122_33FF
}

#[test]
fn coverage_draws_a_pixel_when_any_sample_is_inside() {
    // The 8 samples across pixel 2 sit at 2 + (2n + 1) / 16, the last one at 2.9375.
    // An edge at 2.90 leaves it inside, although the pixel centre (2.5) is outside.
    assert!(covers(&tri_between(0x2_E666, 12 << 16), 2));
    // An edge at 2.97 is past every sample of the pixel.
    assert!(!covers(&tri_between(0x2_F851, 12 << 16), 2));
    // Same on the right edge: pixel 11 is hit by an edge at 11.10 (first sample at 11.0625).
    assert!(covers(&tri_between(2 << 16, 0xB_199A), 11));
    assert!(!covers(&tri_between(2 << 16, 0xB_0666), 11));
}

#[test]
fn coverage_ignores_a_sliver_narrower_than_the_sample_spacing() {
    // 0.05 px wide at x = 2.0: no sample (first at 2.0625) falls inside it.
    assert!(!covers(&tri_between(2 << 16, 0x2_0CCC), 2));
}

#[test]
fn skipped_drawing_writes_no_pixels_but_state_commands_still_apply() {
    let mut h = Harness::new();
    // Frame 1 is skipped: the primitive colour is set, then a triangle is "drawn".
    h.rdp.set_skip_draw(true);
    let setup = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x1122_33FF),
        &combine_prim(),
    ]);
    let skipped = cat(&[&setup, &rect_triangle(0x08), &sync_full()]);
    assert!(h.submit(LIST_ADDR, &skipped, 0) > 0);
    assert_eq!(
        pixel32(&mut h, 5, 5),
        0,
        "nothing is written while skipping"
    );

    // Frame 2 draws again, with no SET_PRIM_COLOR of its own: the colour from the skipped frame
    // must still be in effect.
    h.rdp.set_skip_draw(false);
    let drawn = cat(&[&rect_triangle(0x08), &sync_full()]);
    assert!(h.submit(LIST_ADDR, &drawn, 100_000) > 0);
    assert_eq!(pixel32(&mut h, 5, 5), 0x1122_33FF);
}

#[test]
fn skipped_frames_still_take_their_time_and_raise_the_sync_interrupt() {
    let mut drawn = Harness::new();
    let mut skipped = Harness::new();
    skipped.rdp.set_skip_draw(true);
    let list = cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x1122_33FF),
        &combine_prim(),
        &rect_triangle(0x08),
        &sync_full(),
    ]);
    let a = drawn.submit(LIST_ADDR, &list, 0);
    let b = skipped.submit(LIST_ADDR, &list, 0);
    assert!(b > 0, "the sync interrupt still fires");
    assert_eq!(
        a, b,
        "the busy time does not depend on whether pixels were written"
    );
}

/// The drawing thread and its barrier are shared by the whole process, so the tests that start
/// one take this lock.
static THREAD_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn threaded_list() -> Vec<u32> {
    cat(&[
        &color_image_32(),
        &other_modes_1cycle(0),
        &scissor_words(),
        &set_prim(0x1122_33FF),
        &combine_prim(),
        &rect_triangle(0x08),
        &sync_full(),
    ])
}

#[test]
fn drawing_on_a_second_thread_gives_the_same_pixels_and_timing() {
    let _guard = THREAD_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let list = threaded_list();
    let mut direct = Harness::new();
    let direct_interrupt = direct.submit(LIST_ADDR, &list, 0);

    let mut threaded = Harness::new();
    assert!(threaded.rdp.enable_thread());
    let threaded_interrupt = threaded.submit(LIST_ADDR, &list, 0);
    crate::softrdp::thread::wait_idle();

    assert_eq!(
        direct_interrupt, threaded_interrupt,
        "the busy time does not depend on the thread"
    );
    for (x, y) in [(2, 2), (11, 9), (1, 5), (12, 5), (5, 10), (6, 6)] {
        assert_eq!(
            pixel32(&mut threaded, x, y),
            pixel32(&mut direct, x, y),
            "pixel ({x}, {y})"
        );
    }
    assert_eq!(pixel32(&mut threaded, 6, 6), 0x1122_33FF);
}

#[test]
fn an_access_to_drawn_memory_waits_for_the_drawing() {
    let _guard = THREAD_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    assert!(h.rdp.enable_thread());
    // Many triangles, so the worker is still busy when the list returns.
    let mut parts: Vec<Vec<u32>> = vec![
        color_image_32().to_vec(),
        other_modes_1cycle(0).to_vec(),
        scissor_words().to_vec(),
        set_prim(0x1122_33FF).to_vec(),
        combine_prim().to_vec(),
    ];
    for _ in 0..400 {
        parts.push(rect_triangle(0x08));
    }
    parts.push(sync_full().to_vec());
    let refs: Vec<&[u32]> = parts.iter().map(Vec::as_slice).collect();
    let list = cat(&refs);
    assert!(h.submit(LIST_ADDR, &list, 0) > 0);
    // Asking for the colour image must wait, with no explicit wait_idle.
    crate::softrdp::thread::before_access(FB_ADDR, 0x1000);
    assert_eq!(pixel32(&mut h, 6, 6), 0x1122_33FF);
}

#[test]
fn a_second_threaded_rdp_does_not_start_while_one_runs() {
    let _guard = THREAD_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut first = Harness::new();
    assert!(first.rdp.enable_thread());
    let mut second = Harness::new();
    assert!(
        !second.rdp.enable_thread(),
        "the barrier is shared, so there can be only one"
    );
}

#[test]
fn skipped_frames_stay_skipped_on_the_worker() {
    let _guard = THREAD_TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Harness::new();
    assert!(h.rdp.enable_thread());
    h.rdp.set_skip_draw(true);
    assert!(h.submit(LIST_ADDR, &threaded_list(), 0) > 0);
    crate::softrdp::thread::wait_idle();
    assert_eq!(pixel32(&mut h, 6, 6), 0, "nothing is drawn while skipping");
    h.rdp.set_skip_draw(false);
    let again = cat(&[&rect_triangle(0x08), &sync_full()]);
    assert!(h.submit(LIST_ADDR, &again, 100_000) > 0);
    crate::softrdp::thread::wait_idle();
    assert_eq!(
        pixel32(&mut h, 6, 6),
        0x1122_33FF,
        "state set during the skipped frame still applies"
    );
}
