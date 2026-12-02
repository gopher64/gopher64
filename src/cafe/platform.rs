//! Process life cycle and controller input for Cafe OS.
//!
//! `ProcUI` tells the app when the HOME menu takes the foreground or the console is shutting
//! down; ignoring it gets the app killed instead of closed cleanly. `VPAD` reads the GamePad.

use cafe_sys::{coreinit, proc_ui, vpad};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Called by ProcUI when the system asks the app to save before it is moved to the background.
unsafe extern "C" fn save_done() {
    // SAFETY: plain system call with no arguments.
    unsafe { coreinit::foreground::ready_to_release() };
}

pub fn init() {
    // SAFETY: one-time system initialisation, called from the main thread before anything else.
    unsafe {
        proc_ui::init(Some(save_done));
    }
}

/// Pumps ProcUI messages. Returns `false` once the app has to exit.
pub fn running() -> bool {
    if EXIT_REQUESTED.load(Ordering::Relaxed) {
        return false;
    }
    loop {
        // SAFETY: ProcUI was initialised by `init`.
        let status = unsafe { proc_ui::process_messages(cafe_sys::ffi::TRUE) };
        if status == proc_ui::Status::EXITING {
            EXIT_REQUESTED.store(true, Ordering::Relaxed);
            return false;
        } else if status == proc_ui::Status::RELEASE_FOREGROUND {
            // SAFETY: allowed while releasing the foreground.
            unsafe { proc_ui::draw_done_release() };
        }
        // The blocking call only waits while the app is in the background, so reaching this
        // point means it is in the foreground (or on its way out, handled above).
        return true;
    }
}

pub fn request_exit() {
    EXIT_REQUESTED.store(true, Ordering::Relaxed);
}

/// Buttons as bit flags, same layout as the GamePad (`vpad::Button`).
#[derive(Clone, Copy, Default)]
pub struct Pad {
    pub hold: u32,
    pub left: (f32, f32),
    pub right: (f32, f32),
}

const MAX_SAMPLES: usize = 16;

/// Presses seen since the last [`take_pressed`], so a quick tap between two reads is not lost.
static PRESSED: AtomicU32 = AtomicU32::new(0);
static LATEST: Mutex<Pad> = Mutex::new(Pad {
    hold: 0,
    left: (0.0, 0.0),
    right: (0.0, 0.0),
});

/// Reads the GamePad and returns the newest state.
pub fn read_pad() -> Pad {
    let mut samples = [const { core::mem::MaybeUninit::<vpad::Status>::zeroed() }; MAX_SAMPLES];
    let mut error = vpad::Error::SUCCESS;
    // SAFETY: `samples` holds MAX_SAMPLES zeroed, writable `Status` values.
    let count = unsafe {
        vpad::read(
            vpad::Channel::C0,
            samples[0].as_mut_ptr(),
            MAX_SAMPLES as u32,
            &mut error,
        )
    };
    let mut latest = LATEST.lock().unwrap();
    if count >= 1 && error == vpad::Error::SUCCESS {
        let mut pressed = 0;
        for sample in &samples[..count as usize] {
            // SAFETY: VPADRead filled the first `count` samples.
            pressed |= unsafe { sample.assume_init_ref() }.trigger.0;
        }
        PRESSED.fetch_or(pressed, Ordering::Relaxed);
        // SAFETY: as above; sample 0 is the newest.
        let newest = unsafe { samples[0].assume_init_ref() };
        *latest = Pad {
            hold: newest.hold.0,
            left: (newest.left_stick.x, newest.left_stick.y),
            right: (newest.right_stick.x, newest.right_stick.y),
        };
    }
    *latest
}

/// Buttons pressed since the previous call (an edge, not a level).
pub fn take_pressed() -> u32 {
    PRESSED.swap(0, Ordering::Relaxed)
}
