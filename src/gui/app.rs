//! The menu: screens, navigation and drawing.
//!
//! The layout follows the usual console-emulator launcher: a header with the title, a list on the
//! left, details on the right and a bar of button hints at the bottom, all driven by the D-pad
//! and A/B. Input arrives as [`Nav`] events and the result is a plain [`Canvas`], so the whole
//! thing runs (and is tested) on the host without a console.

use super::canvas::{Canvas, Color, with_alpha};
use super::font::{Face, Fonts};
use super::rom::{self, RomEntry};
use super::settings::GuiSettings;
use super::theme::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
    PageUp,
    PageDown,
}

/// What the host application has to do after an input event.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    None,
    Launch(PathBuf),
    Resume,
    Reset,
    SaveState(u8),
    LoadState(u8),
    /// A setting changed and was saved.
    SettingsChanged,
    Exit,
    QuitToMenu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Main,
    Browser,
    Settings,
    About,
    Pause,
}

const MAIN_ITEMS: [(&str, &str); 4] = [
    ("Choose game", "Browse the ROMs on your SD card"),
    ("Settings", "Video, audio and emulation options"),
    ("About", "Credits and licenses"),
    ("Exit", "Return to the Wii U menu"),
];

const PAUSE_ITEMS: [&str; 7] = [
    "Resume",
    "Reset game",
    "Save state",
    "Load state",
    "State slot",
    "Settings",
    "Quit to menu",
];

const SETTINGS_ROWS: usize = 6;

pub struct Gui {
    fonts: Fonts,
    pub canvas: Canvas,
    pub settings: GuiSettings,
    settings_path: Option<PathBuf>,
    rom_dir: PathBuf,
    roms: Vec<RomEntry>,
    screen: Screen,
    history: Vec<Screen>,
    main_index: usize,
    browser_index: usize,
    settings_index: usize,
    pause_index: usize,
    toast: Option<String>,
    /// Last game image shown behind the pause menu: pixels, width, height.
    backdrop: Option<(Vec<u32>, usize, usize)>,
}

impl Gui {
    pub fn new(rom_dir: &Path, settings_path: Option<&Path>) -> Self {
        let settings = settings_path.map(GuiSettings::load).unwrap_or_default();
        Self {
            fonts: Fonts::new(),
            canvas: Canvas::new(WIDTH, HEIGHT),
            settings,
            settings_path: settings_path.map(Path::to_path_buf),
            rom_dir: rom_dir.to_path_buf(),
            roms: rom::scan(rom_dir),
            screen: Screen::Main,
            history: Vec::new(),
            main_index: 0,
            browser_index: 0,
            settings_index: 0,
            pause_index: 0,
            toast: None,
            backdrop: None,
        }
    }

    /// Replaces the ROM list (used by tests and after a rescan).
    pub fn set_roms(&mut self, roms: Vec<RomEntry>) {
        self.roms = roms;
        self.browser_index = self.browser_index.min(self.roms.len().saturating_sub(1));
    }

    pub fn roms(&self) -> &[RomEntry] {
        &self.roms
    }

    /// Opens the in-game menu on top of the last game image.
    pub fn open_pause(&mut self, frame: Option<(&[u32], usize, usize)>) {
        self.backdrop = frame.map(|(p, w, h)| (p.to_vec(), w, h));
        self.screen = Screen::Pause;
        self.history.clear();
        self.pause_index = 0;
    }

    /// Shows the launcher from the start.
    pub fn open_main(&mut self) {
        self.screen = Screen::Main;
        self.history.clear();
        self.backdrop = None;
    }

    pub fn is_paused(&self) -> bool {
        self.screen == Screen::Pause
    }

    /// Identifies the screen being shown, so a caller can tell when it changed.
    pub fn screen_id(&self) -> u8 {
        self.screen as u8
    }

    /// Whether a message is on screen, which has to be redrawn until it goes away.
    pub fn has_toast(&self) -> bool {
        self.toast.is_some()
    }

    pub fn toast(&mut self, message: impl Into<String>) {
        self.toast = Some(message.into());
    }

    fn push(&mut self, screen: Screen) {
        self.history.push(self.screen);
        self.screen = screen;
    }

    fn pop(&mut self) {
        if let Some(previous) = self.history.pop() {
            self.screen = previous;
        }
    }

    fn save_settings(&mut self) -> Action {
        if let Some(path) = &self.settings_path
            && self.settings.save(path).is_err()
        {
            self.toast = Some("Could not save settings".to_string());
        }
        Action::SettingsChanged
    }

    /// Applies one input event and reports what the host must do.
    pub fn handle(&mut self, nav: Nav) -> Action {
        self.toast = None;
        match self.screen {
            Screen::Main => self.handle_main(nav),
            Screen::Browser => self.handle_browser(nav),
            Screen::Settings => self.handle_settings(nav),
            Screen::About => {
                if matches!(nav, Nav::Back | Nav::Accept) {
                    self.pop();
                }
                Action::None
            }
            Screen::Pause => self.handle_pause(nav),
        }
    }

    fn step(index: usize, len: usize, nav: Nav, page: usize) -> usize {
        if len == 0 {
            return 0;
        }
        match nav {
            Nav::Up => (index + len - 1) % len,
            Nav::Down => (index + 1) % len,
            Nav::PageUp => index.saturating_sub(page),
            Nav::PageDown => (index + page).min(len - 1),
            _ => index,
        }
    }

    fn handle_main(&mut self, nav: Nav) -> Action {
        self.main_index = Self::step(self.main_index, MAIN_ITEMS.len(), nav, 1);
        if nav == Nav::Accept {
            match self.main_index {
                0 => {
                    self.roms = rom::scan(&self.rom_dir);
                    self.browser_index = self.browser_index.min(self.roms.len().saturating_sub(1));
                    self.push(Screen::Browser);
                }
                1 => self.push(Screen::Settings),
                2 => self.push(Screen::About),
                _ => return Action::Exit,
            }
        }
        Action::None
    }

    fn handle_browser(&mut self, nav: Nav) -> Action {
        self.browser_index = Self::step(self.browser_index, self.roms.len(), nav, BROWSER_ROWS);
        match nav {
            Nav::Back => self.pop(),
            Nav::Accept => {
                if let Some(rom) = self.roms.get(self.browser_index) {
                    return Action::Launch(rom.path.clone());
                }
            }
            _ => {}
        }
        Action::None
    }

    fn handle_settings(&mut self, nav: Nav) -> Action {
        self.settings_index = Self::step(self.settings_index, SETTINGS_ROWS, nav, 1);
        let delta = match nav {
            Nav::Left => -1,
            Nav::Right | Nav::Accept => 1,
            _ => 0,
        };
        if nav == Nav::Back || (nav == Nav::Accept && self.settings_index == SETTINGS_ROWS - 1) {
            self.pop();
            return Action::None;
        }
        if delta == 0 {
            return Action::None;
        }
        let s = &mut self.settings;
        match self.settings_index {
            0 => s.scaling = s.scaling.next(delta > 0),
            1 => s.show_fps = !s.show_fps,
            2 if nav != Nav::Accept => {
                s.volume = (s.volume as i32 + 5 * delta).clamp(0, 100) as u8;
            }
            3 => s.overclock = !s.overclock,
            4 => s.expansion_pak = !s.expansion_pak,
            _ => return Action::None,
        }
        self.save_settings()
    }

    fn handle_pause(&mut self, nav: Nav) -> Action {
        self.pause_index = Self::step(self.pause_index, PAUSE_ITEMS.len(), nav, 1);
        if nav == Nav::Back {
            return Action::Resume;
        }
        let slot = self.settings.state_slot;
        if self.pause_index == 4 && matches!(nav, Nav::Left | Nav::Right) {
            self.settings.state_slot = if nav == Nav::Right {
                (slot + 1) % 10
            } else {
                (slot + 9) % 10
            };
            return self.save_settings();
        }
        if nav != Nav::Accept {
            return Action::None;
        }
        match self.pause_index {
            0 => Action::Resume,
            1 => Action::Reset,
            2 => Action::SaveState(slot),
            3 => Action::LoadState(slot),
            4 => {
                self.settings.state_slot = (slot + 1) % 10;
                self.save_settings()
            }
            5 => {
                self.push(Screen::Settings);
                Action::None
            }
            _ => Action::QuitToMenu,
        }
    }

    /// A small label (for example the frame rate) drawn over the game.
    pub fn badge(&mut self, text: &str) -> Canvas {
        let w = Canvas::text_width(&mut self.fonts, Face::SemiBold, SIZE_SMALL, text) + 28;
        let mut canvas = Canvas::new(w as usize, 40);
        canvas.clear(0x000000FF);
        canvas.fill_round_rect(0, 0, w, 40, 10, with_alpha(PANEL, 235));
        canvas.stroke_round_rect(0, 0, w, 40, 10, 2, BORDER);
        canvas.text(
            &mut self.fonts,
            Face::SemiBold,
            SIZE_SMALL,
            14,
            7,
            PRIMARY,
            text,
        );
        canvas
    }

    /// The app icon (square) or a splash screen of any size, drawn with the launcher's colors.
    pub fn splash(&mut self, w: usize, h: usize) -> Canvas {
        let mut c = Canvas::new(w, h);
        c.gradient_v(0, h as i32, BG_TOP, BG_BOTTOM);
        let k = h as f32 / 720.0;
        let px = |v: f32| ((v * k).round() as i32).max(1);
        let cx = w as i32 / 2;
        let title = px(132.0) as u16;
        let sub = px(36.0) as u16;
        let width_a = Canvas::text_width(&mut self.fonts, Face::SemiBold, title, "GOPHER");
        let width_b = Canvas::text_width(&mut self.fonts, Face::SemiBold, title, "64");
        let x = cx - (width_a + width_b + px(8.0)) / 2;
        let y = h as i32 / 2 - px(120.0);
        c.text(&mut self.fonts, Face::SemiBold, title, x, y, TEXT, "GOPHER");
        c.text(
            &mut self.fonts,
            Face::SemiBold,
            title,
            x + width_a + px(8.0),
            y,
            PRIMARY,
            "64",
        );
        let tagline = "Nintendo 64 emulator for Wii U";
        let tw = Canvas::text_width(&mut self.fonts, Face::Regular, sub, tagline);
        c.text(
            &mut self.fonts,
            Face::Regular,
            sub,
            cx - tw / 2,
            y + px(170.0),
            TEXT_DIM,
            tagline,
        );
        let size = px(26.0);
        let gap = px(14.0);
        let total = 4 * size + 3 * gap;
        for (i, color) in [N64_RED, N64_BLUE, PRIMARY, N64_YELLOW]
            .into_iter()
            .enumerate()
        {
            c.fill_round_rect(
                cx - total / 2 + i as i32 * (size + gap),
                y + px(250.0),
                size,
                size,
                px(6.0),
                color,
            );
        }
        c
    }

    /// The 128x128 home menu icon.
    pub fn icon(&mut self) -> Canvas {
        let mut c = Canvas::new(128, 128);
        c.clear(0x000000FF);
        c.fill_round_rect(0, 0, 128, 128, 26, BG_BOTTOM);
        c.fill_round_rect(0, 0, 128, 128, 26, with_alpha(PRIMARY, 40));
        c.stroke_round_rect(0, 0, 128, 128, 26, 5, PRIMARY);
        let marks = [N64_RED, N64_BLUE, PRIMARY, N64_YELLOW];
        for (i, color) in marks.iter().enumerate() {
            c.fill_round_rect(22 + i as i32 * 22, 18, 18, 18, 4, *color);
        }
        let w = Canvas::text_width(&mut self.fonts, Face::SemiBold, 76, "64");
        c.text(
            &mut self.fonts,
            Face::SemiBold,
            76,
            (128 - w) / 2,
            40,
            PRIMARY,
            "64",
        );
        c
    }

    // ------------------------------------------------------------------ drawing

    /// Draws the current screen and returns the canvas.
    pub fn render(&mut self) -> &Canvas {
        if self.screen == Screen::Pause
            || (self.screen == Screen::Settings && self.backdrop.is_some())
        {
            self.draw_backdrop();
        } else {
            self.canvas.clear(BG_BOTTOM);
            self.canvas.gradient_v(0, HEIGHT as i32, BG_TOP, BG_BOTTOM);
        }
        match self.screen {
            Screen::Main => self.draw_main(),
            Screen::Browser => self.draw_browser(),
            Screen::Settings => self.draw_settings(),
            Screen::About => self.draw_about(),
            Screen::Pause => self.draw_pause(),
        }
        if let Some(message) = self.toast.clone() {
            self.draw_toast(&message);
        }
        &self.canvas
    }

    fn draw_backdrop(&mut self) {
        self.canvas.clear(0x000000FF);
        if let Some((pixels, w, h)) = &self.backdrop {
            self.canvas.blit_fit(pixels, *w, *h);
        }
        self.canvas.dim(150);
    }

    fn text(&mut self, face: Face, px: u16, x: i32, y: i32, color: Color, s: &str) -> i32 {
        self.canvas.text(&mut self.fonts, face, px, x, y, color, s)
    }

    fn text_right(&mut self, face: Face, px: u16, right: i32, y: i32, color: Color, s: &str) {
        let w = Canvas::text_width(&mut self.fonts, face, px, s);
        self.text(face, px, right - w, y, color, s);
    }

    fn text_center(&mut self, face: Face, px: u16, cx: i32, y: i32, color: Color, s: &str) {
        let w = Canvas::text_width(&mut self.fonts, face, px, s);
        self.text(face, px, cx - w / 2, y, color, s);
    }

    /// Shortens `s` with an ellipsis so it fits in `max_w` pixels.
    fn fit(&mut self, face: Face, px: u16, max_w: i32, s: &str) -> String {
        if Canvas::text_width(&mut self.fonts, face, px, s) <= max_w {
            return s.to_string();
        }
        let mut out: String = s.to_string();
        while !out.is_empty() {
            out.pop();
            let candidate = format!("{}...", out.trim_end());
            if Canvas::text_width(&mut self.fonts, face, px, &candidate) <= max_w {
                return candidate;
            }
        }
        String::new()
    }

    fn draw_header(&mut self, title: &str) {
        let w = WIDTH as i32;
        self.canvas
            .fill_rect(0, 0, w, HEADER_H, with_alpha(0x000000FF, 90));
        self.canvas.fill_rect(0, HEADER_H - 2, w, 2, BORDER);
        // logo mark: four N64 colored blocks
        let marks = [N64_RED, N64_BLUE, PRIMARY, N64_YELLOW];
        for (i, c) in marks.iter().enumerate() {
            let (cx, cy) = (MARGIN + (i as i32 % 2) * 22, 30 + (i as i32 / 2) * 22);
            self.canvas.fill_round_rect(cx, cy, 18, 18, 4, *c);
        }
        let x = MARGIN + 56;
        let width = self.text(Face::SemiBold, SIZE_TITLE, x, 24, TEXT, "GOPHER");
        self.text(Face::SemiBold, SIZE_TITLE, x + width + 4, 24, PRIMARY, "64");
        self.text_right(Face::SemiBold, SIZE_H2, w - MARGIN, 36, TEXT_DIM, title);
    }

    fn draw_footer(&mut self, hints: &[(&str, Color, &str)]) {
        let w = WIDTH as i32;
        let y = HEIGHT as i32 - FOOTER_H;
        self.canvas
            .fill_rect(0, y, w, FOOTER_H, with_alpha(0x000000FF, 110));
        self.canvas.fill_rect(0, y, w, 2, BORDER);
        let mut x = MARGIN;
        for (glyph, color, label) in hints {
            self.canvas.fill_circle(x + 20, y + 42, 20, *color);
            self.text_center(
                Face::SemiBold,
                SIZE_SMALL + 2,
                x + 20,
                y + 28,
                0x000000FF,
                glyph,
            );
            let used = self.text(Face::Regular, SIZE_BODY, x + 52, y + 26, TEXT, label);
            x += 52 + used + 44;
        }
    }

    fn draw_toast(&mut self, message: &str) {
        let w = Canvas::text_width(&mut self.fonts, Face::SemiBold, SIZE_BODY, message) + 56;
        let x = (WIDTH as i32 - w) / 2;
        let y = HEIGHT as i32 - FOOTER_H - 76;
        self.canvas.fill_round_rect(x, y, w, 52, RADIUS, N64_YELLOW);
        self.text(
            Face::SemiBold,
            SIZE_BODY,
            x + 28,
            y + 8,
            ON_PRIMARY,
            message,
        );
    }

    fn draw_main(&mut self) {
        self.draw_header("Nintendo 64 emulator");
        let x = MARGIN;
        let mut y = HEADER_H + 40;
        for (i, (label, hint)) in MAIN_ITEMS.iter().enumerate() {
            let selected = i == self.main_index;
            self.draw_card(x, y, 560, 88, selected);
            let color = if selected { ON_PRIMARY } else { TEXT };
            self.text(Face::SemiBold, SIZE_H2, x + 32, y + 12, color, label);
            let dim = if selected {
                with_alpha(ON_PRIMARY, 220)
            } else {
                TEXT_DIM
            };
            self.text(Face::Regular, SIZE_SMALL, x + 32, y + 54, dim, hint);
            y += 104;
        }
        // right panel: what the app is
        let px = 700;
        self.canvas.fill_round_rect(
            px,
            HEADER_H + 40,
            WIDTH as i32 - px - MARGIN,
            408,
            RADIUS,
            PANEL,
        );
        self.canvas.stroke_round_rect(
            px,
            HEADER_H + 40,
            WIDTH as i32 - px - MARGIN,
            408,
            RADIUS,
            2,
            BORDER,
        );
        self.text(
            Face::SemiBold,
            SIZE_H2,
            px + 32,
            HEADER_H + 64,
            PRIMARY,
            "Native Wii U port",
        );
        let count = self.roms.len();
        let lines = [
            "Port of the gopher64 emulator".to_string(),
            "Software rendering on the CPU".to_string(),
            String::new(),
            format!(
                "{} ROM{} on the SD card",
                count,
                if count == 1 { "" } else { "s" }
            ),
            "ROM folder:".to_string(),
            "sd:/wiiu/apps/gopher64/roms".to_string(),
        ];
        let mut ly = HEADER_H + 124;
        for line in lines {
            let fitted = self.fit(
                Face::Regular,
                SIZE_SMALL + 2,
                WIDTH as i32 - px - MARGIN - 64,
                &line,
            );
            let color = if line.starts_with("sd:") {
                TEXT
            } else {
                TEXT_DIM
            };
            self.text(Face::Regular, SIZE_SMALL + 2, px + 32, ly, color, &fitted);
            ly += 38;
        }
        self.draw_footer(&[("A", PRIMARY, "Select"), ("D", N64_BLUE, "Move")]);
    }

    fn draw_card(&mut self, x: i32, y: i32, w: i32, h: i32, selected: bool) {
        if selected {
            self.canvas.glow(x, y, w, h, RADIUS, PRIMARY, 8);
            self.canvas.fill_round_rect(x, y, w, h, RADIUS, PRIMARY);
        } else {
            self.canvas.fill_round_rect(x, y, w, h, RADIUS, PANEL);
            self.canvas.stroke_round_rect(x, y, w, h, RADIUS, 2, BORDER);
        }
    }

    fn draw_browser(&mut self) {
        self.draw_header("Choose game");
        let list_x = MARGIN;
        let list_w = 700;
        let top = HEADER_H + 24;
        let (first, _) = self.visible_range();
        if self.roms.is_empty() {
            self.canvas
                .fill_round_rect(list_x, top, list_w, 300, RADIUS, PANEL);
            self.text(
                Face::SemiBold,
                SIZE_H2,
                list_x + 32,
                top + 32,
                N64_YELLOW,
                "No ROMs found",
            );
            let help = [
                "Copy .z64, .n64, .v64, .zip or .7z files to",
                "sd:/wiiu/apps/gopher64/roms",
                "then open this screen again.",
            ];
            for (i, line) in help.iter().enumerate() {
                self.text(
                    Face::Regular,
                    SIZE_BODY,
                    list_x + 32,
                    top + 100 + i as i32 * 44,
                    TEXT_DIM,
                    line,
                );
            }
        }
        let row_h = BROWSER_ROW_H;
        for row in 0..BROWSER_ROWS {
            let index = first + row;
            let Some(entry) = self.roms.get(index).cloned() else {
                break;
            };
            let y = top + row as i32 * row_h;
            let selected = index == self.browser_index;
            self.draw_card(list_x, y, list_w, row_h - 8, selected);
            let name = if entry.title.is_empty() {
                entry.name.clone()
            } else {
                entry.title.clone()
            };
            let name = self.fit(Face::SemiBold, SIZE_BODY, list_w - 200, &name);
            let color = if selected { ON_PRIMARY } else { TEXT };
            self.text(Face::SemiBold, SIZE_BODY, list_x + 24, y + 10, color, &name);
            let dim = if selected {
                with_alpha(ON_PRIMARY, 220)
            } else {
                TEXT_DIM
            };
            self.text_right(
                Face::Regular,
                SIZE_SMALL,
                list_x + list_w - 24,
                y + 14,
                dim,
                entry.region,
            );
        }
        // scroll bar
        if self.roms.len() > BROWSER_ROWS {
            let track_h = BROWSER_ROWS as i32 * row_h - 8;
            let x = list_x + list_w + 12;
            self.canvas
                .fill_round_rect(x, top, 8, track_h, 4, PANEL_RAISED);
            let thumb_h = (track_h * BROWSER_ROWS as i32 / self.roms.len() as i32).max(36);
            let thumb_y =
                top + (track_h - thumb_h) * first as i32 / (self.roms.len() - BROWSER_ROWS) as i32;
            self.canvas
                .fill_round_rect(x, thumb_y, 8, thumb_h, 4, PRIMARY);
        }
        // details
        let dx = list_x + list_w + 48;
        let dw = WIDTH as i32 - dx - MARGIN;
        self.canvas.fill_round_rect(dx, top, dw, 388, RADIUS, PANEL);
        self.canvas
            .stroke_round_rect(dx, top, dw, 388, RADIUS, 2, BORDER);
        if let Some(entry) = self.roms.get(self.browser_index).cloned() {
            let title = if entry.title.is_empty() {
                entry.name.clone()
            } else {
                entry.title.clone()
            };
            let title = self.fit(Face::SemiBold, SIZE_H2, dw - 48, &title);
            self.text(Face::SemiBold, SIZE_H2, dx + 24, top + 24, PRIMARY, &title);
            let rows = [
                (
                    "File",
                    self.fit(Face::Regular, SIZE_SMALL + 2, dw - 160, &entry.name),
                ),
                ("Size", rom::format_size(entry.size)),
                (
                    "Region",
                    if entry.region.is_empty() {
                        "-".to_string()
                    } else {
                        entry.region.to_string()
                    },
                ),
            ];
            for (i, (label, value)) in rows.iter().enumerate() {
                let y = top + 96 + i as i32 * 44;
                self.text(Face::Regular, SIZE_SMALL + 2, dx + 24, y, TEXT_DIM, label);
                self.text(Face::SemiBold, SIZE_SMALL + 2, dx + 140, y, TEXT, value);
            }
            self.text(
                Face::Regular,
                SIZE_SMALL,
                dx + 24,
                top + 330,
                TEXT_DIM,
                "Press A to play",
            );
        }
        let counter = if self.roms.is_empty() {
            String::new()
        } else {
            format!("{} / {}", self.browser_index + 1, self.roms.len())
        };
        self.text_right(
            Face::Regular,
            SIZE_SMALL,
            WIDTH as i32 - MARGIN,
            HEIGHT as i32 - FOOTER_H - 36,
            TEXT_DIM,
            &counter,
        );
        self.draw_footer(&[
            ("A", PRIMARY, "Play"),
            ("B", N64_RED, "Back"),
            ("L", N64_BLUE, "Page up"),
            ("R", N64_BLUE, "Page down"),
        ]);
    }

    /// First visible row and the number of rows shown.
    fn visible_range(&self) -> (usize, usize) {
        let len = self.roms.len();
        let first = if self.browser_index < BROWSER_ROWS / 2 || len <= BROWSER_ROWS {
            0
        } else {
            (self.browser_index - BROWSER_ROWS / 2).min(len - BROWSER_ROWS)
        };
        (first, BROWSER_ROWS.min(len))
    }

    fn draw_settings(&mut self) {
        self.draw_header("Settings");
        let s = self.settings.clone();
        let rows: [(&str, String, &str); SETTINGS_ROWS] = [
            (
                "Screen size",
                s.scaling.label().to_string(),
                "How the game image fills the TV",
            ),
            (
                "Show frame rate",
                on_off(s.show_fps),
                "Display the speed while playing",
            ),
            ("Volume", format!("{}%", s.volume), "Game audio level"),
            (
                "Overclock CPU",
                on_off(s.overclock),
                "Faster emulated CPU, fewer slowdowns in some games",
            ),
            (
                "Expansion Pak (8 MB)",
                on_off(s.expansion_pak),
                "Needed by a few games, turn off if one fails to start",
            ),
            ("Back", String::new(), ""),
        ];
        let x = MARGIN;
        let w = WIDTH as i32 - 2 * MARGIN;
        let mut y = HEADER_H + 24;
        for (i, (label, value, hint)) in rows.iter().enumerate() {
            let selected = i == self.settings_index;
            let h = 68;
            self.draw_card(x, y, w, h, selected);
            let fg = if selected { ON_PRIMARY } else { TEXT };
            let dim = if selected {
                with_alpha(ON_PRIMARY, 220)
            } else {
                TEXT_DIM
            };
            if value.is_empty() {
                self.text(Face::SemiBold, SIZE_BODY, x + 28, y + 16, fg, label);
            } else {
                self.text(Face::SemiBold, SIZE_BODY, x + 28, y + 5, fg, label);
                self.text(Face::Regular, SIZE_SMALL - 2, x + 28, y + 39, dim, hint);
                let shown = if selected {
                    format!("<  {value}  >")
                } else {
                    value.clone()
                };
                self.text_right(Face::SemiBold, SIZE_BODY, x + w - 28, y + 16, fg, &shown);
            }
            y += h + 8;
        }
        self.draw_footer(&[
            ("A", PRIMARY, "Change"),
            ("D", N64_BLUE, "Adjust"),
            ("B", N64_RED, "Back"),
        ]);
    }

    fn draw_about(&mut self) {
        self.draw_header("About");
        let x = MARGIN;
        let w = WIDTH as i32 - 2 * MARGIN;
        self.canvas
            .fill_round_rect(x, HEADER_H + 24, w, 440, RADIUS, PANEL);
        self.canvas
            .stroke_round_rect(x, HEADER_H + 24, w, 440, RADIUS, 2, BORDER);
        let lines: [(Face, u16, Color, &str); 9] = [
            (Face::SemiBold, SIZE_H2, PRIMARY, "Gopher64 for Wii U"),
            (
                Face::Regular,
                SIZE_BODY,
                TEXT,
                "Port of the gopher64 N64 emulator to the Wii U.",
            ),
            (Face::Regular, SIZE_BODY, TEXT_DIM, ""),
            (Face::SemiBold, SIZE_BODY, TEXT, "Emulator core"),
            (
                Face::Regular,
                SIZE_SMALL + 2,
                TEXT_DIM,
                "gopher64 by Logan McNaughton and contributors (GPL-3.0)",
            ),
            (Face::SemiBold, SIZE_BODY, TEXT, "Wii U toolchain"),
            (
                Face::Regular,
                SIZE_SMALL + 2,
                TEXT_DIM,
                "rust-wiiu: Rust for Cafe OS, cafe-sys bindings",
            ),
            (Face::SemiBold, SIZE_BODY, TEXT, "Interface"),
            (
                Face::Regular,
                SIZE_SMALL + 2,
                TEXT_DIM,
                "Layout inspired by Snes9x GX. Font: Chakra Petch (SIL OFL).",
            ),
        ];
        let mut y = HEADER_H + 48;
        for (face, px, color, text) in lines {
            self.text(face, px, x + 32, y, color, text);
            y += if text.is_empty() { 20 } else { px as i32 + 18 };
        }
        self.draw_footer(&[("B", N64_RED, "Back")]);
    }

    fn draw_pause(&mut self) {
        let w = 560;
        let row_h = 60;
        let h = PAUSE_ITEMS.len() as i32 * row_h + 96;
        let x = (WIDTH as i32 - w) / 2;
        let y = (HEIGHT as i32 - h) / 2;
        self.canvas
            .fill_round_rect(x, y, w, h, RADIUS + 4, with_alpha(PANEL, 245));
        self.canvas
            .stroke_round_rect(x, y, w, h, RADIUS + 4, 2, PRIMARY);
        self.text_center(
            Face::SemiBold,
            SIZE_H2,
            x + w / 2,
            y + 20,
            PRIMARY,
            "Paused",
        );
        for (i, label) in PAUSE_ITEMS.iter().enumerate() {
            let ry = y + 84 + i as i32 * row_h;
            let selected = i == self.pause_index;
            if selected {
                self.canvas
                    .fill_round_rect(x + 20, ry, w - 40, row_h - 8, RADIUS, PRIMARY);
            }
            let fg = if selected { ON_PRIMARY } else { TEXT };
            self.text(Face::SemiBold, SIZE_BODY, x + 44, ry + 10, fg, label);
            if i == 4 {
                let value = format!("{}", self.settings.state_slot + 1);
                let shown = if selected {
                    format!("<  {value}  >")
                } else {
                    value
                };
                self.text_right(Face::SemiBold, SIZE_BODY, x + w - 44, ry + 10, fg, &shown);
            }
        }
        self.draw_footer(&[
            ("A", PRIMARY, "Select"),
            ("B", N64_RED, "Resume"),
            ("D", N64_BLUE, "Move"),
        ]);
    }
}

const BROWSER_ROWS: usize = 7;
const BROWSER_ROW_H: i32 = 68;

fn on_off(on: bool) -> String {
    if on { "On" } else { "Off" }.to_string()
}
