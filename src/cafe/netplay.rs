//! Netplay stand-in for the Wii U.
//!
//! Cafe OS has no WebRTC/matchbox stack in this port, so netplay is never started: `init`
//! returns `None` and the core always sees `device.netplay == None`. The types and functions
//! below keep the exact shape the core calls, so no core file needs cfg gates.
#![allow(dead_code)]

use crate::{device, ui};

pub const MAX_PREDICTION_WINDOW: usize = 16;

pub struct NetplayConfig {
    pub server_addr: String,
    pub player_number: usize,
    pub number_of_players: usize,
    pub input_delay: usize,
    pub ice_config_path: std::path::PathBuf,
}

/// Stand-in for the rollback session; there is never a peer to be ahead of.
pub struct Session;

impl Session {
    pub fn frames_ahead(&self) -> i32 {
        0
    }
}

pub struct Netplay {
    pub session: Session,
    pub disconnected: bool,
    pub player_number: usize,
    pub connected: [bool; 4],
    pub input_delay: usize,
    pub inputs: Vec<ui::input::InputData>,
}

pub fn send_rtc(_netplay: &mut Netplay, _rtc: i64) {}

pub fn receive_rtc(_netplay: &mut Netplay) -> i64 {
    0
}

pub fn send_rng(_netplay: &mut Netplay, _seed: u64) {}

pub fn receive_rng(_netplay: &mut Netplay) -> u64 {
    0
}

pub fn send_save(_netplay: &mut Netplay, _save_type: &str, _save_data: &[u8]) {}

pub fn receive_save(_netplay: &mut Netplay, _save_type: &str, _save_data: &mut Vec<u8>) {}

pub fn change_input_delay(_netplay: &mut Netplay, _input_delay: usize) {}

pub fn in_rollback(_netplay: Option<&Netplay>) -> bool {
    false
}

pub fn replaying_audio(_netplay: Option<&Netplay>) -> bool {
    false
}

pub fn process_requests(_device: &mut device::Device) -> Vec<ui::input::InputData> {
    Vec::new()
}

pub fn init(
    _device: &mut device::Device,
    _netplay_config: &NetplayConfig,
    _pal: bool,
) -> Option<Netplay> {
    None
}

pub fn close(_netplay: &mut Netplay) {}
