//! Wii U entry point: platform start up, the launcher loop, and the game launch the desktop
//! `run` performs.

use crate::{
    cafe::display, cafe::menu, cafe::platform, device, gui::Action, retroachievements, ui,
    ui::SD_ROOT,
};
use std::path::{Path, PathBuf};

const FRAME: std::time::Duration = std::time::Duration::from_millis(16);

pub fn main() {
    platform::init();
    let (close_tx, handle) = crate::create_runtime();
    let _guard = handle.enter();

    if let Err(e) = run() {
        println!("gopher64: {e}");
    }

    let _ = close_tx.send(());
}

/// ROM named by `autoboot.txt` (first line). Used to start a game without the menu.
fn autoboot_rom() -> Option<PathBuf> {
    let root = Path::new(SD_ROOT);
    let text = std::fs::read_to_string(root.join("autoboot.txt")).ok()?;
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let path = Path::new(line);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join("roms").join(path)
    })
}

fn run() -> std::io::Result<()> {
    let dirs = ui::get_dirs();
    std::fs::create_dir_all(&dirs.config_dir)?;
    std::fs::create_dir_all(&dirs.cache_dir)?;
    std::fs::create_dir_all(dirs.data_dir.join("saves"))?;
    std::fs::create_dir_all(dirs.data_dir.join("states"))?;
    std::fs::create_dir_all(Path::new(SD_ROOT).join("roms"))?;

    display::init();
    crate::ui::video::log_calibration();
    *menu::MENU.lock().unwrap() = Some(menu::Menu::new(Path::new(SD_ROOT)));

    if let Some(rom) = autoboot_rom() {
        play(&rom)?;
        if !platform::running() || !menu::take_quit_to_menu() {
            return Ok(());
        }
    }

    while platform::running() {
        let action = menu::with(|m| {
            let (navs, _) = m.poll();
            let active = !navs.is_empty();
            let mut result = Action::None;
            for nav in navs {
                let action = m.gui.handle(nav);
                if action != Action::None {
                    result = action;
                    break;
                }
            }
            m.present(active);
            result
        });
        match action {
            Action::Launch(path) => {
                if let Err(e) = play(&path) {
                    println!("gopher64: {e}");
                    menu::with(|m| m.gui.toast("Could not start the game"));
                }
                menu::take_quit_to_menu();
                menu::with(|m| m.gui.open_main());
            }
            Action::Exit => break,
            _ => {}
        }
        std::thread::sleep(FRAME);
    }
    Ok(())
}

/// Runs one game until it stops (reset to menu, exit, or the system asks the app to close).
fn play(file_path: &Path) -> std::io::Result<()> {
    println!("gopher64: loading {}", file_path.display());
    let Some(rom_contents) = device::get_rom_contents(&file_path.to_path_buf()) else {
        return Err(std::io::Error::other(format!(
            "could not read ROM file: {}",
            file_path.display()
        )));
    };

    let cheats = ui::config::Cheats::new()
        .cheats
        .get(&ui::storage::get_game_crc(&rom_contents))
        .cloned()
        .unwrap_or_default();

    let settings = menu::settings();
    let mut device = device::Device::new(true);
    device.ui.video.fullscreen = true;

    device::run_game(
        &mut device,
        &rom_contents,
        ui::GameSettings {
            overclock: settings.overclock,
            disable_expansion_pak: !settings.expansion_pak,
            cheats,
            load_savestate_slot: None,
            // a fixed seed makes runs comparable with the desktop build (state-hash feature)
            rng_seed: cfg!(feature = "state-hash").then_some(0x5EED),
        },
        retroachievements::RAConfig::default(),
        None,
    );
    Ok(())
}
