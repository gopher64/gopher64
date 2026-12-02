//! The launcher/pause menu session shared between the app loop and the game.
//!
//! The app loop owns the launcher; while a game runs, the video callback opens the pause menu
//! from the same [`Menu`], so settings and the state slot stay in sync.

use crate::cafe::{display, platform};
use crate::device;
use crate::gui::{
    Action, Gui, Nav,
    nav::{Buttons, Repeater},
    settings::GuiSettings,
};
use cafe_sys::vpad::Button;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

/// Set when the player chose "Quit to menu" so the app loop returns to the launcher.
static QUIT_TO_MENU: AtomicBool = AtomicBool::new(false);

pub static MENU: Mutex<Option<Menu>> = Mutex::new(None);

/// A scripted button press, for automated tests (see `test_input.txt` in the app folder).
enum Scripted {
    Nav(Nav),
    Pause,
}

pub struct Menu {
    pub gui: Gui,
    repeater: Repeater,
    script: VecDeque<(u64, Scripted)>,
    frame: u64,
    shown_screen: Option<u8>,
}

fn parse_script(text: &str) -> VecDeque<(u64, Scripted)> {
    let mut out = VecDeque::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(frame), Some(name)) = (
            parts.next().and_then(|f| f.parse::<u64>().ok()),
            parts.next(),
        ) else {
            continue;
        };
        let event = match name {
            "up" => Scripted::Nav(Nav::Up),
            "down" => Scripted::Nav(Nav::Down),
            "left" => Scripted::Nav(Nav::Left),
            "right" => Scripted::Nav(Nav::Right),
            "accept" | "a" => Scripted::Nav(Nav::Accept),
            "back" | "b" => Scripted::Nav(Nav::Back),
            "pause" => Scripted::Pause,
            _ => continue,
        };
        out.push_back((frame, event));
    }
    out
}

impl Menu {
    pub fn new(root: &Path) -> Self {
        let script = std::fs::read_to_string(root.join("test_input.txt"))
            .map(|t| parse_script(&t))
            .unwrap_or_default();
        Self {
            gui: Gui::new(
                &root.join("roms"),
                Some(&root.join("config").join("interface.json")),
            ),
            repeater: Repeater::default(),
            script,
            frame: 0,
            shown_screen: None,
        }
    }

    /// Reads the GamePad (and the test script) once. Returns the navigation events and whether the
    /// pause menu was requested.
    pub fn poll(&mut self) -> (Vec<Nav>, bool) {
        self.frame += 1;
        let pad = platform::read_pad();
        let held = |b: Button| pad.hold & b.0 != 0;
        let stick = 0.55;
        let buttons = Buttons {
            up: held(Button::UP) || pad.left.1 > stick,
            down: held(Button::DOWN) || pad.left.1 < -stick,
            left: held(Button::LEFT) || pad.left.0 < -stick,
            right: held(Button::RIGHT) || pad.left.0 > stick,
            accept: held(Button::A),
            back: held(Button::B),
            page_up: held(Button::L),
            page_down: held(Button::R),
        };
        let mut navs = self.repeater.update(buttons);
        let mut pause = platform::take_pressed() & Button::MINUS.0 != 0;
        while self.script.front().is_some_and(|(at, _)| *at <= self.frame) {
            match self.script.pop_front() {
                Some((_, Scripted::Nav(nav))) => navs.push(nav),
                Some((_, Scripted::Pause)) => pause = true,
                None => {}
            }
        }
        (navs, pause)
    }

    /// Draws and shows the menu, but only when something changed. Drawing the 1280x720 canvas and
    /// writing both screens costs far more than the rest of a menu frame on the Wii U, so a menu
    /// that nobody touches is left alone. Every half second it is refreshed anyway.
    pub fn present(&mut self, active: bool) {
        let screen = self.gui.screen_id();
        let changed = self.shown_screen != Some(screen);
        if !(active || changed || self.gui.has_toast() || self.frame.is_multiple_of(30)) {
            return;
        }
        self.shown_screen = Some(screen);
        display::present_canvas(self.gui.render());
    }
}

/// Runs `f` on the shared menu. Panics if the app has not created it.
pub fn with<R>(f: impl FnOnce(&mut Menu) -> R) -> R {
    f(MENU.lock().unwrap().as_mut().expect("menu not created"))
}

pub fn take_quit_to_menu() -> bool {
    QUIT_TO_MENU.swap(false, Ordering::Relaxed)
}

pub fn settings() -> GuiSettings {
    with(|m| m.gui.settings.clone())
}

fn set_state_slot(device: &mut device::Device, slot: u8) {
    if device.ui.storage.save_state_slot != u32::from(slot) {
        device.ui.storage.save_state_slot = u32::from(slot);
        device
            .ui
            .storage
            .paths
            .savestate_file_path
            .set_extension(format!("state{slot}"));
    }
}

/// Applies the saved volume to a running game.
pub fn apply_settings(device: &mut device::Device, settings: &GuiSettings) {
    device.ui.audio.gain = f32::from(settings.volume) / 100.0;
    crate::cafe::audio::set_volume(device.ui.audio.gain);
}

/// Shows the pause menu over `frame` and blocks until the player resumes, resets or quits.
pub fn pause(device: &mut device::Device, frame: Option<(&[u32], usize, usize)>) {
    with(|m| m.gui.open_pause(frame));
    loop {
        if !platform::running() {
            device.cpu.running = false;
            return;
        }
        let action = with(|m| {
            let (navs, _) = m.poll();
            let active = !navs.is_empty();
            let mut last = Action::None;
            for nav in navs {
                let action = m.gui.handle(nav);
                if action != Action::None {
                    last = action;
                    break;
                }
            }
            m.present(active);
            last
        });
        match action {
            Action::Resume => break,
            Action::Reset => {
                crate::ui::video::reset_game(device);
                break;
            }
            Action::SaveState(slot) => {
                set_state_slot(device, slot);
                device.ui.savestate.save_state = true;
                with(|m| m.gui.toast(format!("Saving state {}", slot + 1)));
                break;
            }
            Action::LoadState(slot) => {
                set_state_slot(device, slot);
                device.ui.savestate.load_state = true;
                break;
            }
            Action::QuitToMenu => {
                QUIT_TO_MENU.store(true, Ordering::Relaxed);
                device.cpu.running = false;
                break;
            }
            Action::SettingsChanged => {
                let s = settings();
                apply_settings(device, &s);
            }
            Action::Launch(_) | Action::Exit | Action::None => {}
        }
        std::thread::sleep(FRAME);
    }
    with(|m| m.gui.open_main());
}
