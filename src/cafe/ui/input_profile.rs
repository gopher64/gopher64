//! Button indices of the N64 controller and the (empty) default profile.
//!
//! On the Wii U the GamePad mapping is fixed in `input.rs`, so profiles carry no bindings. The
//! indices are still needed because savestates, config and TAS playback address buttons by them.

pub const R_DPAD: usize = 0;
pub const L_DPAD: usize = 1;
pub const D_DPAD: usize = 2;
pub const U_DPAD: usize = 3;
pub const START_BUTTON: usize = 4;
pub const Z_TRIG: usize = 5;
pub const B_BUTTON: usize = 6;
pub const A_BUTTON: usize = 7;
pub const R_CBUTTON: usize = 8;
pub const L_CBUTTON: usize = 9;
pub const D_CBUTTON: usize = 10;
pub const U_CBUTTON: usize = 11;
pub const R_TRIG: usize = 12;
pub const L_TRIG: usize = 13;
pub const AXIS_RIGHT: usize = 14;
pub const AXIS_LEFT: usize = 15;
pub const AXIS_DOWN: usize = 16;
pub const AXIS_UP: usize = 17;
pub const HOTKEY: usize = 18;
pub const PROFILE_SIZE: usize = 19;

pub const DEADZONE_DEFAULT: i32 = 5;

pub fn get_default_profile() -> crate::ui::config::InputProfile {
    crate::ui::config::InputProfile {
        inputs: Default::default(),
        dinput: false,
        deadzone: DEADZONE_DEFAULT,
    }
}
