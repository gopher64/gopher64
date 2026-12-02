//! RetroAchievements stand-in for the Wii U.
//!
//! The real client is a C library plus a network stack, neither available here. Every call is a
//! no-op, so hardcore mode is never on and the core runs unchanged.
#![allow(dead_code)]

#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct RAConfig {
    pub username: String,
    pub token: String,
    pub enabled: bool,
    pub hardcore: bool,
    pub challenge: bool,
    pub leaderboard: bool,
    pub rich_presence: bool,
}

pub fn load_game(
    _rom: &[u8],
    _rom_size: usize,
    _discord_rich_presence: bool,
) -> (
    Option<tokio::sync::watch::Sender<()>>,
    Option<tokio::task::JoinHandle<()>>,
) {
    (None, None)
}

pub fn unload_game(
    _discord_watch_tx: Option<tokio::sync::watch::Sender<()>>,
    _discord_handle: Option<tokio::task::JoinHandle<()>>,
) {
}

pub fn get_rich_presence() -> Option<String> {
    None
}

pub fn set_rdram(_rdram: *const u8, _rdram_size: usize) {}

pub fn do_frame() {}

pub fn do_idle() {}

pub fn init_client(_hardcore: bool, _challenge: bool, _leaderboard: bool) {}

pub fn shutdown_client() {}

pub fn get_hardcore() -> bool {
    false
}

pub fn login_user(_username: String, _password: String, tx: tokio::sync::oneshot::Sender<bool>) {
    let _ = tx.send(false);
}

pub fn logout_user() {}

pub fn login_token_user(_username: String, _token: String, tx: tokio::sync::oneshot::Sender<bool>) {
    let _ = tx.send(false);
}

pub fn get_username() -> Option<String> {
    None
}

pub fn state_size() -> usize {
    0
}

pub fn save_state(_state: *mut u8, _state_size: usize) {}

pub fn load_state(_state: *const u8, _state_size: usize) {}
