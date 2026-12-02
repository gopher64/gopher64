//! GamePad to N64 controller.
//!
//! The mapping is fixed: left stick is the analog stick, the right stick is the C buttons, ZL/ZR
//! are Z, L/R are the shoulders, X/Y are extra C-up/C-left, PLUS is START.

use super::input_profile::*;
use crate::{cafe::platform, device, ui};
use cafe_sys::vpad::Button;

const X_AXIS_SHIFT: usize = 16;
const Y_AXIS_SHIFT: usize = 24;
const MAX_AXIS_VALUE: f32 = 85.0;
const STICK_DEADZONE: f32 = 0.15;
const C_STICK_THRESHOLD: f32 = 0.5;

#[derive(Default)]
pub struct Controllers {
    pub last_key_state: u32,
}

#[derive(Default, PartialEq, Copy, Clone, serde::Serialize, serde::Deserialize)]
pub struct InputData {
    pub data: u32,
    pub pak_change_pressed: bool,
}

fn bit(index: usize) -> u32 {
    1 << index
}

fn axis(value: f32) -> u32 {
    let value = if value.abs() < STICK_DEADZONE {
        0.0
    } else {
        value
    };
    (value.clamp(-1.0, 1.0) * MAX_AXIS_VALUE).round() as i8 as u8 as u32
}

/// Maps a pad sample to the N64 button word the core expects.
pub fn map_pad(pad: &platform::Pad) -> u32 {
    let held = |b: Button| pad.hold & b.0 != 0;
    let mut keys = 0;
    let mut set = |on: bool, index: usize| {
        if on {
            keys |= bit(index);
        }
    };
    set(held(Button::A), A_BUTTON);
    set(held(Button::B), B_BUTTON);
    set(held(Button::PLUS), START_BUTTON);
    set(held(Button::ZL) || held(Button::ZR), Z_TRIG);
    set(held(Button::L), L_TRIG);
    set(held(Button::R), R_TRIG);
    set(held(Button::UP), U_DPAD);
    set(held(Button::DOWN), D_DPAD);
    set(held(Button::LEFT), L_DPAD);
    set(held(Button::RIGHT), R_DPAD);
    set(
        held(Button::X) || pad.right.1 > C_STICK_THRESHOLD,
        U_CBUTTON,
    );
    set(pad.right.1 < -C_STICK_THRESHOLD, D_CBUTTON);
    set(
        held(Button::Y) || pad.right.0 < -C_STICK_THRESHOLD,
        L_CBUTTON,
    );
    set(pad.right.0 > C_STICK_THRESHOLD, R_CBUTTON);
    keys |= axis(pad.left.0) << X_AXIS_SHIFT;
    keys |= axis(pad.left.1) << Y_AXIS_SHIFT;
    keys
}

pub fn init(device: &mut device::Device, _netplay: bool) {
    device.ui.config.input.controller_enabled = [true, false, false, false];
}

pub fn close(_ui: &mut ui::Ui) {}

pub fn set_rumble(_ui: &ui::Ui, _channel: usize, _rumble: u8) {}

pub fn get(ui: &mut ui::Ui, channel: usize) -> InputData {
    if channel != 0 {
        return InputData::default();
    }
    let pad = platform::read_pad();
    let keys = map_pad(&pad);
    ui.input.controllers[channel].last_key_state = keys;
    InputData {
        data: keys,
        // MINUS opens the pause menu, so the memory pak swap uses the right stick button
        pak_change_pressed: pad.hold & Button::STICK_R.0 != 0,
    }
}
