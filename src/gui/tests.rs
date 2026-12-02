use super::app::{Action, Gui, Nav};
use super::canvas::{Canvas, rgba};
use super::rom::RomEntry;
use super::settings::Scaling;
use super::theme::*;
use std::path::PathBuf;

fn fake_roms(n: usize) -> Vec<RomEntry> {
    (0..n)
        .map(|i| RomEntry {
            path: PathBuf::from(format!("/roms/game{i}.z64")),
            name: format!("game{i}.z64"),
            title: format!("GAME NUMBER {i}"),
            region: ["USA", "Europe", "Japan"][i % 3],
            size: 8 << 20,
        })
        .collect()
}

fn gui_with(n: usize, name: &str) -> (Gui, PathBuf) {
    let dir = std::env::temp_dir().join(format!("gopher64-gui-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut gui = Gui::new(&dir, Some(&dir.join("gui.json")));
    gui.set_roms(fake_roms(n));
    (gui, dir)
}

fn press(gui: &mut Gui, navs: &[Nav]) -> Action {
    let mut last = Action::None;
    for nav in navs {
        last = gui.handle(*nav);
    }
    last
}

#[test]
fn text_and_buttons_meet_contrast_targets() {
    for (fg, bg, name) in [
        (TEXT, PANEL, "text on panel"),
        (TEXT, BG_BOTTOM, "text on background"),
        (TEXT_DIM, PANEL, "dim text on panel"),
        (TEXT_DIM, BG_BOTTOM, "dim text on background"),
        (ON_PRIMARY, PRIMARY, "label on the selected card"),
        (PRIMARY, PANEL, "accent on panel"),
        (ON_PRIMARY, N64_YELLOW, "toast"),
    ] {
        let ratio = contrast(fg, bg);
        assert!(ratio >= 4.5, "{name}: {ratio:.2}:1 is below 4.5:1");
    }
}

#[test]
fn main_menu_wraps_and_opens_screens() {
    let (mut gui, _dir) = gui_with(3, "main");
    // Up from the first item wraps to Exit
    assert_eq!(press(&mut gui, &[Nav::Up, Nav::Accept]), Action::Exit);
    let (mut gui, _dir) = gui_with(3, "main2");
    // Choose game then Back returns to the menu; Down x1 then Accept opens Settings
    assert_eq!(press(&mut gui, &[Nav::Accept, Nav::Back]), Action::None);
    assert_eq!(press(&mut gui, &[Nav::Down, Nav::Accept]), Action::None);
    // inside settings Back goes back again
    assert_eq!(press(&mut gui, &[Nav::Back]), Action::None);
}

#[test]
fn browser_launches_the_selected_rom() {
    let (mut gui, _dir) = gui_with(5, "browser");
    // opening the browser rescans the (empty) folder, so put the fake list back
    press(&mut gui, &[Nav::Accept]);
    gui.set_roms(fake_roms(5));
    let action = press(&mut gui, &[Nav::Down, Nav::Down, Nav::Accept]);
    assert_eq!(action, Action::Launch(PathBuf::from("/roms/game2.z64")));
}

#[test]
fn browser_paging_stays_in_range() {
    let (mut gui, _dir) = gui_with(20, "paging");
    press(&mut gui, &[Nav::Accept]);
    gui.set_roms(fake_roms(20));
    press(
        &mut gui,
        &[Nav::PageDown, Nav::PageDown, Nav::PageDown, Nav::PageDown],
    );
    assert_eq!(
        press(&mut gui, &[Nav::Accept]),
        Action::Launch(PathBuf::from("/roms/game19.z64"))
    );
    press(&mut gui, &[Nav::PageUp; 10]);
    assert_eq!(
        press(&mut gui, &[Nav::Accept]),
        Action::Launch(PathBuf::from("/roms/game0.z64"))
    );
}

#[test]
fn empty_browser_does_not_launch() {
    let (mut gui, _dir) = gui_with(0, "empty");
    assert_eq!(
        press(&mut gui, &[Nav::Accept, Nav::Down, Nav::Accept]),
        Action::None
    );
}

#[test]
fn settings_change_and_persist() {
    let (mut gui, dir) = gui_with(1, "settings");
    // Main -> Settings
    press(&mut gui, &[Nav::Down, Nav::Accept]);
    assert_eq!(gui.settings.scaling, Scaling::Fit);
    assert_eq!(gui.handle(Nav::Right), Action::SettingsChanged);
    assert_eq!(gui.settings.scaling, Scaling::Integer);
    // row 1: show fps toggles with Accept
    gui.handle(Nav::Down);
    gui.handle(Nav::Accept);
    assert!(gui.settings.show_fps);
    // row 2: volume steps by 5 and clamps
    gui.handle(Nav::Down);
    for _ in 0..30 {
        gui.handle(Nav::Right);
    }
    assert_eq!(gui.settings.volume, 100);
    for _ in 0..30 {
        gui.handle(Nav::Left);
    }
    assert_eq!(gui.settings.volume, 0);
    // rows 3 and 4
    press(&mut gui, &[Nav::Down, Nav::Accept, Nav::Down, Nav::Accept]);
    assert!(gui.settings.overclock);
    assert!(!gui.settings.expansion_pak);

    // a new Gui reads what was saved
    let reloaded = Gui::new(&dir, Some(&dir.join("gui.json")));
    assert_eq!(reloaded.settings, gui.settings);
}

#[test]
fn pause_menu_actions() {
    let (mut gui, _dir) = gui_with(1, "pause");
    gui.open_pause(None);
    assert!(gui.is_paused());
    assert_eq!(press(&mut gui, &[Nav::Accept]), Action::Resume);
    assert_eq!(press(&mut gui, &[Nav::Back]), Action::Resume);
    assert_eq!(press(&mut gui, &[Nav::Down, Nav::Accept]), Action::Reset);
    assert_eq!(
        press(&mut gui, &[Nav::Down, Nav::Accept]),
        Action::SaveState(0)
    );
    assert_eq!(
        press(&mut gui, &[Nav::Down, Nav::Accept]),
        Action::LoadState(0)
    );
    // slot row: Right moves to slot 2, wrapping at 10
    gui.handle(Nav::Down);
    gui.handle(Nav::Right);
    assert_eq!(gui.settings.state_slot, 1);
    for _ in 0..9 {
        gui.handle(Nav::Right);
    }
    assert_eq!(gui.settings.state_slot, 0);
    gui.handle(Nav::Left);
    assert_eq!(gui.settings.state_slot, 9);
    assert_eq!(
        press(&mut gui, &[Nav::Up, Nav::Accept]),
        Action::LoadState(9)
    );
    // last row quits to the menu
    assert_eq!(
        press(
            &mut gui,
            &[Nav::Up, Nav::Up, Nav::Up, Nav::Up, Nav::Up, Nav::Up]
        ),
        Action::None
    );
    gui.open_pause(None);
    assert_eq!(press(&mut gui, &[Nav::Up, Nav::Accept]), Action::QuitToMenu);
}

#[test]
fn canvas_primitives_clip_and_blend() {
    let mut c = Canvas::new(10, 10);
    c.clear(rgba(0, 0, 0, 255));
    c.fill_rect(-5, -5, 100, 100, rgba(10, 20, 30, 255));
    assert_eq!(c.pixels[0], rgba(10, 20, 30, 255));
    assert_eq!(c.pixels[99], rgba(10, 20, 30, 255));
    // 50% white over (10,20,30)
    c.fill_rect(0, 0, 1, 1, rgba(255, 255, 255, 128));
    let p = c.pixels[0];
    assert!(
        (p >> 24) as i32 - 132 <= 1 && (p >> 24) as i32 - 132 >= -1,
        "r = {}",
        p >> 24
    );
    // fully outside draws nothing and does not panic
    c.fill_round_rect(50, 50, 10, 10, 3, rgba(1, 2, 3, 255));
    c.stroke_round_rect(-20, -20, 5, 5, 2, 1, rgba(1, 2, 3, 255));
    // rounded corners leave the corner pixel untouched
    let mut r = Canvas::new(20, 20);
    r.fill_round_rect(0, 0, 20, 20, 8, rgba(255, 0, 0, 255));
    assert_eq!(r.pixels[0], rgba(0, 0, 0, 255));
    assert_eq!(r.pixels[10 * 20 + 10], rgba(255, 0, 0, 255));
}

/// Minimal PNG (stored deflate blocks) so rendered screens can be looked at.
fn png(width: usize, height: usize, pixels: &[u32]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut table = [0u32; 256];
        for (n, slot) in table.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        !data.iter().fold(!0u32, |c, &b| {
            table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8)
        })
    }
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let p = pixels[y * width + x];
            raw.extend_from_slice(&[(p >> 24) as u8, (p >> 16) as u8, (p >> 8) as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[test]
fn every_screen_renders_and_can_be_dumped() {
    let (mut gui, _dir) = gui_with(24, "render");
    let dump = std::env::var("GUI_DUMP_DIR").ok().map(PathBuf::from);
    if let Some(dir) = &dump {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut shots: Vec<(&str, Vec<u32>)> = Vec::new();
    let mut snap = |name: &'static str, gui: &mut Gui| {
        let canvas = gui.render();
        let distinct = canvas
            .pixels
            .iter()
            .take(canvas.width * 200)
            .collect::<std::collections::HashSet<_>>()
            .len();
        assert!(distinct > 8, "{name} looks empty ({distinct} colors)");
        shots.push((name, canvas.pixels.clone()));
    };
    snap("1-main", &mut gui);
    press(&mut gui, &[Nav::Accept]);
    gui.set_roms(fake_roms(24));
    press(&mut gui, &[Nav::PageDown]);
    snap("2-browser", &mut gui);
    gui.set_roms(Vec::new());
    snap("3-browser-empty", &mut gui);
    press(&mut gui, &[Nav::Back, Nav::Down, Nav::Accept]);
    snap("4-settings", &mut gui);
    press(&mut gui, &[Nav::Back, Nav::Down, Nav::Accept]);
    snap("5-about", &mut gui);
    gui.open_pause(None);
    // a fake game frame behind the pause menu
    let frame: Vec<u32> = (0..320 * 240)
        .map(|i| rgba((i % 320 / 2) as u8, 120, (i / 320) as u8, 255))
        .collect();
    gui.open_pause(Some((&frame, 320, 240)));
    snap("6-pause", &mut gui);
    gui.toast("State saved to slot 1");
    snap("7-toast", &mut gui);
    if let Some(dir) = dump {
        for (name, pixels) in shots {
            std::fs::write(dir.join(format!("{name}.png")), png(WIDTH, HEIGHT, &pixels)).unwrap();
        }
    }
}

/// Regenerates the home menu icon and splash screens in assets/wiiu.
/// Run with `cargo test --lib generate_wuhb_assets -- --ignored`.
#[test]
#[ignore]
fn generate_wuhb_assets() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/wiiu");
    std::fs::create_dir_all(&dir).unwrap();
    let (mut gui, _tmp) = gui_with(0, "assets");
    for (name, w, h) in [("tv.png", 1280, 720), ("drc.png", 854, 480)] {
        let c = gui.splash(w, h);
        std::fs::write(dir.join(name), png(w, h, &c.pixels)).unwrap();
    }
    let icon = gui.icon();
    std::fs::write(dir.join("icon.png"), png(128, 128, &icon.pixels)).unwrap();
}
