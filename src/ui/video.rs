#![allow(non_snake_case)]
#![allow(non_camel_case_types)]
include!(concat!(env!("OUT_DIR"), "/parallel_bindings.rs"));
use crate::{device, netplay, retroachievements, ui};

const PAL_WIDESCREEN_WIDTH: i32 = 512;
const PAL_STANDARD_WIDTH: i32 = 384;
const PAL_HEIGHT: i32 = 288;
const NTSC_WIDESCREEN_WIDTH: i32 = 426;
const NTSC_STANDARD_WIDTH: i32 = 320;
const NTSC_HEIGHT: i32 = 240;

/// Test harness (feature `softrdp`): with `GOPHER64_SOFTRDP_DUMP=<dir>` the picture comes from the
/// software RDP used on the Wii U instead of parallel-rdp, and every 30th frame is written to
/// `<dir>` as a PPM. It lets the Wii U renderer be judged at full speed on a desktop.
#[cfg(feature = "softrdp")]
mod soft {
    use crate::softrdp::{GfxInfo, SoftRdp};
    use std::sync::Mutex;

    pub struct Harness {
        pub rdp: SoftRdp,
        pub dir: std::path::PathBuf,
        pub shown: u32,
    }

    pub static HARNESS: Mutex<Option<Harness>> = Mutex::new(None);

    pub fn start(device: &mut crate::device::Device) {
        let Ok(dir) = std::env::var("GOPHER64_SOFTRDP_DUMP") else {
            return;
        };
        let info = GfxInfo {
            rdram: device.rdram.mem.as_mut_ptr(),
            rdram_size: device.rdram.size,
            dmem: device.rsp.mem.as_mut_ptr(),
            dpc_current: &mut device.rdp.regs_dpc[crate::device::rdp::DPC_CURRENT_REG],
            dpc_start: &mut device.rdp.regs_dpc[crate::device::rdp::DPC_START_REG],
            dpc_end: &mut device.rdp.regs_dpc[crate::device::rdp::DPC_END_REG],
            dpc_status: &mut device.rdp.regs_dpc[crate::device::rdp::DPC_STATUS_REG],
            pal: device.cart.pal,
        };
        std::fs::create_dir_all(&dir).unwrap();
        let mut rdp = SoftRdp::new(info);
        if std::env::var_os("GOPHER64_SOFTRDP_THREAD").is_some() {
            println!("softrdp thread: {}", rdp.enable_thread());
            // Hashing frames needs them in step with the emulation.
            rdp.set_blocking_frames(std::env::var_os("GOPHER64_FRAME_HASH").is_some());
        }
        *HARNESS.lock().unwrap() = Some(Harness {
            rdp,
            dir: dir.into(),
            shown: 0,
        });
    }

    pub fn with<R>(f: impl FnOnce(&mut Harness) -> R) -> Option<R> {
        HARNESS.lock().unwrap().as_mut().map(f)
    }

    pub fn present(h: &mut Harness) {
        let frame = h.rdp.frame();
        if std::env::var_os("GOPHER64_FRAME_HASH").is_some() {
            let hash = frame.pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, p| {
                (h ^ u64::from(*p)).wrapping_mul(0x0000_0100_0000_01b3)
            });
            println!("frame-hash {} {:016x}", h.shown, hash);
        }
        if h.shown.is_multiple_of(30) && frame.width != 0 {
            let mut out = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
            for p in &frame.pixels {
                out.extend_from_slice(&[(p >> 24) as u8, (p >> 16) as u8, (p >> 8) as u8]);
            }
            let _ = std::fs::write(h.dir.join(format!("frame-{:05}.ppm", h.shown)), out);
        }
        h.shown += 1;
    }
}

fn build_gfx_info(device: &mut device::Device, netplay: bool) -> GFX_INFO {
    GFX_INFO {
        RDRAM: device.rdram.mem.as_mut_ptr(),
        DMEM: device.rsp.mem.as_mut_ptr(),
        RDRAM_SIZE: device.rdram.size,
        DPC_CURRENT_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_CURRENT_REG],
        DPC_START_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_START_REG],
        DPC_END_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_END_REG],
        DPC_STATUS_REG: &mut device.rdp.regs_dpc[device::rdp::DPC_STATUS_REG],
        PAL: device.cart.pal,
        fullscreen: device.ui.video.fullscreen,
        widescreen: device.ui.video.widescreen,
        vsync: if !netplay {
            device.ui.config.video.vsync
        } else {
            false
        },
        integer_scaling: device.ui.config.video.integer_scaling,
        upscale: device.ui.config.video.upscale,
        ssaa: device.ui.config.video.ssaa,
        crt: device.ui.config.video.crt,
    }
}

pub fn init(device: &mut device::Device, netplay: bool) {
    ui::sdl_init(sdl3_sys::init::SDL_INIT_VIDEO);
    ui::ttf_init();

    unsafe {
        std::env::set_var("PARALLEL_RDP_SINGLE_THREADED_COMMAND", "1");
    }

    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        if ui::android::is_adreno_gpu() {
            println!("Adreno GPU detected");
            unsafe {
                let path = sdl3_sys::system::SDL_GetAndroidInternalStoragePath();
                if !path.is_null() {
                    std::env::set_var(
                        "GOPHER64_INTERNAL_DATA_PATH",
                        std::ffi::CStr::from_ptr(path).to_str().unwrap(),
                    );
                }

                let adrenotools = c"libadrenotools.so";
                sdl3_sys::vulkan::SDL_Vulkan_LoadLibrary(adrenotools.as_ptr());
            }
        }
    }

    let window_title = std::ffi::CString::new("gopher64").unwrap();

    let mut flags = sdl3_sys::video::SDL_WINDOW_VULKAN
        | sdl3_sys::video::SDL_WINDOW_RESIZABLE
        | sdl3_sys::video::SDL_WINDOW_INPUT_FOCUS;

    if device.ui.video.fullscreen {
        flags |= sdl3_sys::video::SDL_WINDOW_FULLSCREEN;
    }

    let scale = if device.ui.config.video.upscale > 1 && !device.ui.config.video.ssaa {
        device.ui.config.video.upscale as i32
    } else {
        2
    };

    let (window_width, window_height) = if device.cart.pal {
        (
            if device.ui.video.widescreen {
                PAL_WIDESCREEN_WIDTH * scale
            } else {
                PAL_STANDARD_WIDTH * scale
            },
            PAL_HEIGHT * scale,
        )
    } else {
        (
            if device.ui.video.widescreen {
                NTSC_WIDESCREEN_WIDTH * scale
            } else {
                NTSC_STANDARD_WIDTH * scale
            },
            NTSC_HEIGHT * scale,
        )
    };

    device.ui.video.window = unsafe {
        sdl3_sys::video::SDL_CreateWindow(window_title.as_ptr(), window_width, window_height, flags)
    };
    if device.ui.video.window.is_null() {
        let err = sdl3_sys::error::SDL_GetError();
        panic!(
            "Could not create window: {}",
            if err.is_null() {
                "Unknown error"
            } else {
                unsafe { std::ffi::CStr::from_ptr(err).to_str().unwrap() }
            }
        );
    }
    if !unsafe { sdl3_sys::video::SDL_ShowWindow(device.ui.video.window) } {
        let err = sdl3_sys::error::SDL_GetError();
        panic!(
            "Could not show window: {}",
            if err.is_null() {
                "Unknown error"
            } else {
                unsafe { std::ffi::CStr::from_ptr(err).to_str().unwrap() }
            }
        );
    }
    unsafe {
        sdl3_sys::everything::SDL_HideCursor();
    }

    let gfx_info = build_gfx_info(device, netplay);

    unsafe {
        let font_bytes = include_bytes!("../../data/ui/RobotoMono-Regular.ttf");
        if !rdp_init(
            device.ui.video.window as *mut std::ffi::c_void,
            gfx_info,
            font_bytes.as_ptr() as *const std::ffi::c_void,
            font_bytes.len(),
            device.ui.storage.save_state_slot,
        ) {
            panic!("Failed to init parallel-rdp.");
        }
    }

    #[cfg(feature = "softrdp")]
    soft::start(device);

    fps_counter(&mut device.ui);
}

fn fps_counter(ui: &mut ui::Ui) {
    let mut fps_rx = ui.video.fps_rx.take().unwrap();
    let mut vis_rx = ui.video.vis_rx.take().unwrap();
    tokio::spawn(async move {
        loop {
            let mut fps: u32 = 0;
            let mut vis: u32 = 0;
            loop {
                match fps_rx.try_recv() {
                    Ok(_fps_update) => fps += 1,
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return,
                }
            }
            loop {
                match vis_rx.try_recv() {
                    Ok(_vis_update) => vis += 1,
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return,
                }
            }
            unsafe { rdp_set_fps(fps, vis) };
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

pub fn close(ui: &ui::Ui) {
    unsafe {
        rdp_close();
        sdl3_sys::video::SDL_DestroyWindow(ui.video.window);
    }
}

pub fn update_screen() {
    #[cfg(feature = "softrdp")]
    if soft::with(soft::present).is_some() {
        return;
    }
    unsafe { rdp_update_screen() }
}

pub fn render_frame() {
    #[cfg(feature = "softrdp")]
    if soft::with(|h| h.rdp.render_frame()).is_some() {
        return;
    }
    unsafe { rdp_render_frame() }
}

pub fn state_size() -> usize {
    unsafe { rdp_state_size() }
}

pub fn save_state(rdp_state: *mut u8) {
    unsafe { rdp_save_state(rdp_state) }
}

pub fn idle() {
    unsafe { rdp_idle() }
}

pub fn load_state(device: &mut device::Device, rdp_state: *const u8, rdp_state_len: usize) {
    let gfx_info = build_gfx_info(device, device.netplay.is_some());
    unsafe {
        rdp_load_state(gfx_info, rdp_state, rdp_state_len);
        for (reg, item) in device.vi.regs.iter().enumerate() {
            rdp_set_vi_register(reg as u32, *item)
        }
    }
}

pub fn pause_loop(ui: &mut ui::Ui, frame_time: f64) {
    let mut paused = true;
    let mut frame_advance = false;
    while paused && !frame_advance {
        std::thread::sleep(std::time::Duration::from_secs_f64(frame_time));
        unsafe { sdl3_sys::events::SDL_PumpEvents() };
        ui::input::get(ui, 0); // to gather hotkey input
        retroachievements::do_idle();
        let callback = unsafe { rdp_check_callback() };
        paused = callback.paused;
        frame_advance = callback.frame_advance;
    }
}

pub fn check_callback(device: &mut device::Device) -> (bool, bool) {
    let mut speed_limiter_toggled = false;
    let callback = unsafe { rdp_check_callback() };
    // Test harness: run as fast as possible to measure the emulator, not the frame limiter.
    #[cfg(feature = "softrdp")]
    let callback = {
        let mut callback = callback;
        if std::env::var_os("GOPHER64_NO_LIMIT").is_some() {
            callback.enable_speedlimiter = false;
        }
        callback
    };
    device.cpu.running = callback.emu_running;
    if device.netplay.is_none() && device.bk2_playback.is_none() {
        if callback.save_state {
            device.ui.savestate.save_state = true;
        } else if callback.load_state {
            device.ui.savestate.load_state = true;
        }
        if callback.load_rewind && device.ui.config.emulation.rewind {
            device.ui.savestate.load_rewind = true;
        }
        if callback.reset_game {
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] |= device::cop0::COP0_CAUSE_IP4;
            device.cpu.cop0.regs[device::cop0::COP0_CAUSE_REG] &=
                !device::cop0::COP0_CAUSE_EXCCODE_MASK;

            device::events::create_event(
                device,
                device::events::EVENT_TYPE_NMI,
                device.cpu.clock_rate, // 1 second
            );
        }
    }
    if device.netplay.is_none() && device.ui.speed_limiter.enabled != callback.enable_speedlimiter {
        speed_limiter_toggled = true;
        device.ui.speed_limiter.enabled = callback.enable_speedlimiter;
    }

    if device.ui.storage.save_state_slot != callback.save_state_slot {
        onscreen_message(
            &format!("Switching savestate slot to {}", callback.save_state_slot),
            ui::video::MESSAGE_LENGTH_MESSAGE_VERY_SHORT,
        );
        device.ui.storage.save_state_slot = callback.save_state_slot;
        device
            .ui
            .storage
            .paths
            .savestate_file_path
            .set_extension(format!("state{}", callback.save_state_slot));
    }
    if callback.lower_volume {
        ui::audio::lower_audio_volume(&mut device.ui);
    } else if callback.raise_volume {
        ui::audio::raise_audio_volume(&mut device.ui);
    }

    if let Some(netplay) = &mut device.netplay {
        if callback.decrease_input_delay {
            netplay::change_input_delay(netplay, netplay.input_delay.saturating_sub(1));
        } else if callback.increase_input_delay {
            netplay::change_input_delay(netplay, netplay.input_delay + 1);
        }
    }
    (speed_limiter_toggled, callback.paused)
}

pub fn set_register(reg: u32, value: u32) {
    #[cfg(feature = "softrdp")]
    if soft::with(|h| h.rdp.set_vi_register(reg, value)).is_some() {
        return;
    }
    unsafe {
        rdp_set_vi_register(reg, value);
    }
}

pub fn process_rdp_list(now: u64) -> u64 {
    #[cfg(feature = "softrdp")]
    if let Some(next) = soft::with(|h| h.rdp.process_commands(now)) {
        return next;
    }
    unsafe { rdp_process_commands(now) }
}

pub fn translate_rdp_busy_until(old_count: u64, new_count: u64) {
    #[cfg(feature = "softrdp")]
    if soft::with(|h| h.rdp.translate_busy_until(old_count, new_count)).is_some() {
        return;
    }
    unsafe { rdp_translate_busy_until(old_count, new_count) }
}

// emulated read: wait if the RDP has queued writes to this range
pub fn check_rdram_read(address: u32, length: u32) {
    #[cfg(feature = "softrdp")]
    if soft::with(|_| ()).is_some() {
        crate::softrdp::thread::before_access(address, length);
        return;
    }
    unsafe { rdp_check_rdram(address, length, false) }
}

// emulated write: wait if the RDP has queued reads or writes to this range
pub fn check_rdram_write(address: u32, length: u32) {
    #[cfg(feature = "softrdp")]
    if soft::with(|_| ()).is_some() {
        crate::softrdp::thread::before_access(address, length);
        return;
    }
    unsafe { rdp_check_rdram(address, length, true) }
}

pub fn onscreen_message(message: &str, milliseconds: MESSAGE_LENGTH) {
    unsafe {
        let c_message = std::ffi::CString::new(message).unwrap();
        rdp_onscreen_message(c_message.as_ptr(), milliseconds)
    };
}
