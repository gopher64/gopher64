//! Frame output for the TV and the GamePad through `OSScreen`.
//!
//! `OSScreen` hands out plain linear 32-bit framebuffers, so no GPU command stream or shader is
//! needed: the software RDP renders on the CPU and the result is copied here.

use crate::gui::{canvas::Canvas, settings::Scaling};
use crate::softrdp::Frame;
use cafe_sys::coreinit::{
    cache,
    screen::{self, Screen},
};
use std::alloc::{Layout, alloc_zeroed};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const TV_WIDTH: usize = 1280;
pub const TV_HEIGHT: usize = 720;

/// One `0xRRGGBBAA` pixel.
pub type Color = u32;

pub const BLACK: Color = 0x0000_00FF;

/// One `OSScreen` buffer: the base address and its two frames (the buffer is double buffered).
#[derive(Clone, Copy)]
struct Surface {
    base: *mut u32,
    /// Words in one frame.
    half: usize,
    /// Words per row.
    pitch: usize,
}

// The pointers are only used by the thread that presents frames.
unsafe impl Send for Surface {}

static SURFACES: Mutex<[Option<Surface>; 2]> = Mutex::new([None, None]);

fn slot(which: Screen) -> usize {
    match which {
        Screen::Tv => 0,
        Screen::Drc => 1,
    }
}

/// A frame that can be written directly: where it starts, its pitch and how to turn an
/// `0xRRGGBBAA` pixel into the stored word.
struct DirectFrame {
    dest: *mut u32,
    pitch: usize,
    /// For each stored byte, which source byte (0 = R, 1 = G, 2 = B, 3 = A) it holds.
    order: [u8; 4],
}

impl DirectFrame {
    #[inline]
    fn pixel(&self, rgba: u32) -> u32 {
        // The console stores RGBA in the order the frame already has, which is the usual case.
        if self.order == [0, 1, 2, 3] {
            return rgba;
        }
        let src = [
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            rgba as u8,
        ];
        u32::from_be_bytes([
            src[self.order[0] as usize],
            src[self.order[1] as usize],
            src[self.order[2] as usize],
            src[self.order[3] as usize],
        ])
    }
}

/// Checks how `OSScreenPutPixelEx` lays pixels out and returns the frame being drawn.
///
/// A marker pixel goes in through the system call, then the buffer is searched for it. That
/// shows which of the two frames is the drawing one (it changes after every flip) and in which
/// byte order the pixels are stored. `None` means the layout was not recognised and the caller
/// has to use `put_pixel`.
fn direct_frame(which: Screen) -> Option<DirectFrame> {
    static REPORTED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
    let found = probe_frame(which);
    if !REPORTED[slot(which)].swap(true, Ordering::Relaxed) {
        match &found {
            Some(f) => println!(
                "display: {which:?} direct framebuffer, byte order {:?}",
                f.order
            ),
            None => println!("display: {which:?} layout not recognised, using put_pixel"),
        }
    }
    found
}

fn probe_frame(which: Screen) -> Option<DirectFrame> {
    let surface = (*SURFACES.lock().unwrap())[slot(which)]?;
    const MARK: u32 = 0x1122_3344;
    let (x, y) = (3usize, 2usize);
    put_pixel(which, x as u32, y as u32, MARK);
    let at = y * surface.pitch + x;
    for frame in 0..2 {
        // SAFETY: `at` is inside the first rows of each half of the buffer.
        let stored = unsafe { surface.base.add(frame * surface.half + at).read() };
        let bytes = stored.to_be_bytes();
        let mut order = [0u8; 4];
        let mut seen = [false; 4];
        for (i, b) in bytes.iter().enumerate() {
            let source = match b {
                0x11 => 0,
                0x22 => 1,
                0x33 => 2,
                0x44 => 3,
                _ => continue,
            };
            order[i] = source;
            seen[source as usize] = true;
        }
        if seen.iter().all(|s| *s) {
            // SAFETY: `frame * half` is the start of one half of the buffer.
            let dest = unsafe { surface.base.add(frame * surface.half) };
            return Some(DirectFrame {
                dest,
                pitch: surface.pitch,
                order,
            });
        }
    }
    None
}

pub fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(init_once);
}

fn init_once() {
    // SAFETY: one-time OSScreen set up; the buffers live for the rest of the process.
    unsafe {
        screen::init();
        // Both buffers must be set before the first flip: the system presents the TV and the
        // GamePad together, and a screen without a buffer makes it read address 0.
        for which in [Screen::Tv, Screen::Drc] {
            let size = screen::get_buffer_size(which) as usize;
            println!("OSScreen {which:?}: buffer size {size} bytes");
            let layout = Layout::from_size_align(size, 0x100).expect("screen buffer layout");
            let buffer = alloc_zeroed(layout);
            assert!(!buffer.is_null(), "out of memory for the screen buffer");
            cache::dc_flush_range(buffer.cast(), size as u32);
            screen::set_buffer(which, buffer.cast());
            screen::enable(which, cafe_sys::ffi::TRUE);
            let (width, height) = if which == Screen::Tv {
                (TV_WIDTH, TV_HEIGHT)
            } else {
                (896, DRC_HEIGHT)
            };
            let half = size / 8; // two frames of 4-byte pixels
            if half >= width * height {
                (*SURFACES.lock().unwrap())[slot(which)] = Some(Surface {
                    base: buffer.cast(),
                    half,
                    pitch: width,
                });
            }
        }
        for which in [Screen::Tv, Screen::Drc] {
            screen::clear_buffer(which, BLACK);
            screen::flip_buffers(which);
        }
    }
}

pub fn clear(which: Screen, color: Color) {
    // SAFETY: OSScreen was initialised by `init`.
    unsafe { screen::clear_buffer(which, color) };
}

pub fn put_pixel(which: Screen, x: u32, y: u32, color: Color) {
    // SAFETY: OSScreen clips out-of-range coordinates itself.
    unsafe { screen::put_pixel(which, x, y, color) };
}

pub fn flip(which: Screen) {
    // SAFETY: OSScreen was initialised by `init`.
    unsafe { screen::flip_buffers(which) };
}

pub const DRC_WIDTH: usize = 854;
pub const DRC_HEIGHT: usize = 480;

/// Pushes a finished menu canvas (1280x720) to both screens: 1:1 on the TV, scaled to 2/3 on the
/// GamePad.
pub fn present_canvas(canvas: &Canvas) {
    match direct_frame(Screen::Tv) {
        Some(frame) => {
            for y in 0..canvas.height.min(TV_HEIGHT) {
                let row = &canvas.pixels[y * canvas.width..(y + 1) * canvas.width];
                for (x, pixel) in row.iter().enumerate().take(TV_WIDTH) {
                    // SAFETY: y < 720 and x < 1280 stay inside the 1280x720 frame.
                    unsafe {
                        frame
                            .dest
                            .add(y * frame.pitch + x)
                            .write(frame.pixel(*pixel))
                    };
                }
            }
            finish_direct(Screen::Tv, &frame, TV_HEIGHT);
        }
        None => {
            clear(Screen::Tv, BLACK);
            for y in 0..canvas.height.min(TV_HEIGHT) {
                let row = y * canvas.width;
                for x in 0..canvas.width.min(TV_WIDTH) {
                    put_pixel(Screen::Tv, x as u32, y as u32, canvas.pixels[row + x]);
                }
            }
            flip(Screen::Tv);
        }
    }

    match direct_frame(Screen::Drc) {
        Some(frame) => {
            for y in 0..DRC_HEIGHT {
                let src = (y * 3 / 2) * canvas.width;
                for x in 0..DRC_WIDTH {
                    // SAFETY: y < 480 and x < 854 stay inside the 896x480 frame.
                    unsafe {
                        frame
                            .dest
                            .add(y * frame.pitch + x)
                            .write(frame.pixel(canvas.pixels[src + x * 3 / 2]))
                    };
                }
            }
            finish_direct(Screen::Drc, &frame, DRC_HEIGHT);
        }
        None => {
            clear(Screen::Drc, BLACK);
            for y in 0..DRC_HEIGHT {
                let row = (y * 3 / 2) * canvas.width;
                for x in 0..DRC_WIDTH {
                    put_pixel(
                        Screen::Drc,
                        x as u32,
                        y as u32,
                        canvas.pixels[row + x * 3 / 2],
                    );
                }
            }
            flip(Screen::Drc);
        }
    }
}

/// Makes the CPU writes visible to the GPU and shows the frame.
fn finish_direct(which: Screen, frame: &DirectFrame, rows: usize) {
    // SAFETY: the range is the frame that was just written.
    unsafe { cache::dc_flush_range(frame.dest.cast(), (rows * frame.pitch * 4) as u32) };
    flip(which);
}

/// Draws `frame` on the TV with the chosen scaling, then flips.
pub fn present_game(frame: &Frame, scaling: Scaling, overlay: Option<&Canvas>) {
    if frame.width == 0 || frame.height == 0 {
        return;
    }
    let (x0, y0, out_w, out_h) = scaling.fit_rect(
        frame.width as usize,
        frame.height as usize,
        TV_WIDTH,
        TV_HEIGHT,
    );
    let (fw, fh) = (frame.width as usize, frame.height as usize);
    match direct_frame(Screen::Tv) {
        Some(direct) => {
            // SAFETY: the direct frame holds TV_HEIGHT rows of `pitch` words, with TV_WIDTH shown.
            let screen = unsafe {
                std::slice::from_raw_parts_mut(
                    direct.dest,
                    direct.pitch * (TV_HEIGHT - 1) + TV_WIDTH,
                )
            };
            crate::gui::blit::scale_into(
                screen,
                direct.pitch,
                TV_WIDTH,
                TV_HEIGHT,
                &frame.pixels,
                fw,
                fh,
                (x0, y0, out_w, out_h),
                BLACK,
                |pixel| direct.pixel(pixel),
            );
            if let Some(overlay) = overlay {
                for y in 0..overlay.height {
                    for x in 0..overlay.width {
                        let at = (20 + y) * direct.pitch + 24 + x;
                        // SAFETY: the badge is a few dozen pixels in the top left corner.
                        unsafe {
                            direct
                                .dest
                                .add(at)
                                .write(direct.pixel(overlay.pixels[y * overlay.width + x]))
                        };
                    }
                }
            }
            finish_direct(Screen::Tv, &direct, TV_HEIGHT);
        }
        None => {
            clear(Screen::Tv, BLACK);
            for y in 0..out_h {
                let src_row = (y * fh / out_h) * fw;
                for x in 0..out_w {
                    put_pixel(
                        Screen::Tv,
                        (x0 + x) as u32,
                        (y0 + y) as u32,
                        frame.pixels[src_row + x * fw / out_w],
                    );
                }
            }
            if let Some(overlay) = overlay {
                for y in 0..overlay.height {
                    for x in 0..overlay.width {
                        put_pixel(
                            Screen::Tv,
                            (24 + x) as u32,
                            (20 + y) as u32,
                            overlay.pixels[y * overlay.width + x],
                        );
                    }
                }
            }
            flip(Screen::Tv);
        }
    }
}
