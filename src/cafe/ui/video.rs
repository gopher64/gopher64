#![allow(non_camel_case_types)]
//! Video for the core, backed by the software RDP and `OSScreen`.
//!
//! The function names and signatures match the desktop `ui::video`, which wraps `parallel-rdp`.

use crate::softrdp::{GfxInfo, SoftRdp};
use crate::{cafe, device, ui};
use std::sync::Mutex;
use std::time::Instant;

pub type MESSAGE_LENGTH = u32;
pub const MESSAGE_LENGTH_MESSAGE_VERY_SHORT: MESSAGE_LENGTH = 500;
pub const MESSAGE_LENGTH_MESSAGE_SHORT: MESSAGE_LENGTH = 3000;
pub const MESSAGE_LENGTH_MESSAGE_LONG: MESSAGE_LENGTH = 6000;

static RDP: Mutex<Option<SoftRdp>> = Mutex::new(None);

/// Frames shown since `since`, to report the speed once a second.
struct Fps {
    since: Instant,
    frames: u32,
    label: String,
}

static FPS: Mutex<Option<Fps>> = Mutex::new(None);

fn gfx_info(device: &mut device::Device) -> GfxInfo {
    GfxInfo {
        rdram: device.rdram.mem.as_mut_ptr(),
        rdram_size: device.rdram.size,
        dmem: device.rsp.mem.as_mut_ptr(),
        dpc_current: &mut device.rdp.regs_dpc[device::rdp::DPC_CURRENT_REG],
        dpc_start: &mut device.rdp.regs_dpc[device::rdp::DPC_START_REG],
        dpc_end: &mut device.rdp.regs_dpc[device::rdp::DPC_END_REG],
        dpc_status: &mut device.rdp.regs_dpc[device::rdp::DPC_STATUS_REG],
        pal: device.cart.pal,
    }
}

fn with_rdp<R>(f: impl FnOnce(&mut SoftRdp) -> R) -> Option<R> {
    RDP.lock().unwrap().as_mut().map(f)
}

pub fn init(device: &mut device::Device, _netplay: bool) {
    cafe::display::init();
    let info = gfx_info(device);
    *RDP.lock().unwrap() = Some(SoftRdp::new(info));
    *FPS.lock().unwrap() = Some(Fps {
        since: Instant::now(),
        frames: 0,
        label: String::new(),
    });
    let settings = cafe::menu::settings();
    cafe::menu::apply_settings(device, &settings);
}

pub fn close(_ui: &ui::Ui) {
    *RDP.lock().unwrap() = None;
    *FPS.lock().unwrap() = None;
}

/// Counts a shown frame and returns the badge text once the setting asks for it.
fn fps_label(show: bool) -> Option<String> {
    let mut guard = FPS.lock().unwrap();
    let fps = guard.as_mut()?;
    fps.frames += 1;
    let elapsed = fps.since.elapsed();
    if elapsed.as_secs_f32() >= 1.0 {
        fps.label = format!("{:.0} FPS", fps.frames as f32 / elapsed.as_secs_f32());
        fps.since = Instant::now();
        fps.frames = 0;
    }
    (show && !fps.label.is_empty()).then(|| fps.label.clone())
}

/// Writes the frame as a binary PPM on the SD card every 20th presented frame (state-hash builds
/// only), so the picture can be inspected from the host.
#[cfg(feature = "state-hash")]
fn dump_frame(frame: &crate::softrdp::Frame) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    if n % 20 != 0 || frame.width == 0 {
        return;
    }
    let mut out = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    for p in &frame.pixels {
        out.extend_from_slice(&[(p >> 24) as u8, (p >> 16) as u8, (p >> 8) as u8]);
    }
    let _ = std::fs::write(format!("{}/frame-{n:05}.ppm", ui::SD_ROOT), out);
}

pub fn update_screen() {
    let settings = cafe::menu::settings();
    let overlay =
        fps_label(settings.show_fps).map(|label| cafe::menu::with(|m| m.gui.badge(&label)));
    with_rdp(|rdp| {
        #[cfg(feature = "state-hash")]
        dump_frame(rdp.frame());
        cafe::display::present_game(rdp.frame(), settings.scaling, overlay.as_ref())
    });
}

pub fn render_frame() {
    with_rdp(|rdp| rdp.render_frame());
}

pub fn state_size() -> usize {
    with_rdp(|rdp| rdp.state_size()).unwrap_or(0)
}

pub fn save_state(rdp_state: *mut u8) {
    with_rdp(|rdp| {
        // SAFETY: the caller sized the buffer with `state_size`.
        let out = unsafe { std::slice::from_raw_parts_mut(rdp_state, rdp.state_size()) };
        rdp.save_state(out);
    });
}

pub fn idle() {}

pub fn load_state(device: &mut device::Device, rdp_state: *const u8, rdp_state_len: usize) {
    let info = gfx_info(device);
    let registers = device.vi.regs;
    with_rdp(|rdp| {
        rdp.set_gfx_info(info);
        // SAFETY: the caller passes a buffer of `rdp_state_len` bytes.
        rdp.load_state(unsafe { std::slice::from_raw_parts(rdp_state, rdp_state_len) });
        for (reg, value) in registers.iter().enumerate() {
            rdp.set_vi_register(reg as u32, *value);
        }
    });
}

pub fn pause_loop(_ui: &mut ui::Ui, _frame_time: f64) {}

/// Raises the reset interrupt, the same way the desktop hotkey does.
pub fn reset_game(device: &mut device::Device) {
    device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] |= device::cop0::COP0_CAUSE_IP4;
    device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] &= !device::cop0::COP0_CAUSE_EXCCODE_MASK;
    device::events::create_event(
        device,
        device::events::EVENT_TYPE_NMI,
        device.cpu.clock_rate, // 1 second
    );
}

/// Polls the system once per frame. Returns `(speed limiter toggled, paused)`.
pub fn check_callback(device: &mut device::Device) -> (bool, bool) {
    device.cpu.running = cafe::platform::running();
    let pause_requested = cafe::menu::with(|m| m.poll().1);
    if device.cpu.running && pause_requested {
        let frame = with_rdp(|rdp| rdp.frame().clone());
        let backdrop = frame
            .as_ref()
            .map(|f| (f.pixels.as_slice(), f.width as usize, f.height as usize));
        cafe::menu::pause(device, backdrop);
    }
    (false, false)
}

pub fn set_register(reg: u32, value: u32) {
    with_rdp(|rdp| rdp.set_vi_register(reg, value));
}

pub fn process_rdp_list(now: u64) -> u64 {
    with_rdp(|rdp| rdp.process_commands(now)).unwrap_or(0)
}

pub fn translate_rdp_busy_until(old_count: u64, new_count: u64) {
    with_rdp(|rdp| rdp.translate_busy_until(old_count, new_count));
}

// The software RDP runs commands synchronously, so there is never a pending access to wait for.
pub fn check_rdram_read(_address: u32, _length: u32) {}

pub fn check_rdram_write(_address: u32, _length: u32) {}

pub fn onscreen_message(message: &str, _milliseconds: MESSAGE_LENGTH) {
    println!("[osd] {message}");
    cafe::menu::with(|m| m.gui.toast(message));
}
