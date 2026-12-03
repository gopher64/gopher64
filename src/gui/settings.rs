//! Settings the menu edits, stored as JSON next to the other config files.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scaling {
    /// Largest 4:3 image that fits the screen.
    Fit,
    /// Largest whole-number multiple of the game resolution.
    Integer,
    /// Fill the whole screen.
    Stretch,
}

impl Scaling {
    pub fn label(self) -> &'static str {
        match self {
            Scaling::Fit => "Fit (4:3)",
            Scaling::Integer => "Integer",
            Scaling::Stretch => "Stretch",
        }
    }

    /// Where a `width` x `height` game image lands on a `target_w` x `target_h` screen:
    /// `(x, y, w, h)`.
    pub fn fit_rect(
        self,
        width: usize,
        height: usize,
        target_w: usize,
        target_h: usize,
    ) -> (usize, usize, usize, usize) {
        let (w, h) = match self {
            Scaling::Stretch => (target_w, target_h),
            Scaling::Integer => {
                let k = (target_w / width.max(1))
                    .min(target_h / height.max(1))
                    .max(1);
                (width * k, height * k)
            }
            Scaling::Fit => {
                // the largest 4:3 box that fits, the shape an N64 image is meant to have
                let h = target_h.min(target_w * 3 / 4);
                (h * 4 / 3, h)
            }
        };
        (
            target_w.saturating_sub(w) / 2,
            target_h.saturating_sub(h) / 2,
            w,
            h,
        )
    }

    pub fn next(self, forward: bool) -> Scaling {
        const ALL: [Scaling; 3] = [Scaling::Fit, Scaling::Integer, Scaling::Stretch];
        let i = ALL.iter().position(|s| *s == self).unwrap_or(0);
        ALL[(i + if forward { 1 } else { ALL.len() - 1 }) % ALL.len()]
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GuiSettings {
    pub scaling: Scaling,
    pub show_fps: bool,
    /// 0 to 100 in steps of 5.
    pub volume: u8,
    pub overclock: bool,
    pub expansion_pak: bool,
    pub state_slot: u8,
    /// Draw on a second thread (a second core on the Wii U). Off by default: it gives identical
    /// pictures and a few percent more speed on a desktop, but it has not been measured on a
    /// console. Not in the menu; set `"rdp_thread": true` in `config/interface.json` to try it.
    pub rdp_thread: bool,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            scaling: Scaling::Fit,
            show_fps: false,
            volume: 80,
            overclock: false,
            expansion_pak: true,
            state_slot: 0,
            rdp_thread: false,
        }
    }
}

impl GuiSettings {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice::<GuiSettings>(&data).ok())
            .map(|mut s| {
                s.volume = s.volume.min(100) / 5 * 5;
                s.state_slot = s.state_slot.min(9);
                s
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            path,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_clamps() {
        let dir = std::env::temp_dir().join("gopher64-gui-settings-test");
        let path = dir.join("gui.json");
        let s = GuiSettings {
            volume: 35,
            scaling: Scaling::Stretch,
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert_eq!(GuiSettings::load(&path), s);

        std::fs::write(&path, br#"{"volume": 99, "state_slot": 40}"#).unwrap();
        let loaded = GuiSettings::load(&path);
        assert_eq!(loaded.volume, 95);
        assert_eq!(loaded.state_slot, 9);
        assert_eq!(loaded.scaling, Scaling::Fit);

        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(GuiSettings::load(&path), GuiSettings::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fit_keeps_four_by_three_and_centers() {
        assert_eq!(
            Scaling::Fit.fit_rect(320, 240, 1280, 720),
            (160, 0, 960, 720)
        );
        assert_eq!(
            Scaling::Stretch.fit_rect(320, 240, 1280, 720),
            (0, 0, 1280, 720)
        );
        assert_eq!(
            Scaling::Integer.fit_rect(320, 240, 1280, 720),
            (160, 0, 960, 720)
        );
        // 3x of 400x300 would overflow the 720 rows, so 2x
        assert_eq!(
            Scaling::Integer.fit_rect(400, 300, 1280, 720),
            (240, 60, 800, 600)
        );
        // a 4:3 screen leaves no bars for Fit
        assert_eq!(Scaling::Fit.fit_rect(320, 240, 800, 600), (0, 0, 800, 600));
    }

    #[test]
    fn scaling_cycles_both_ways() {
        assert_eq!(Scaling::Fit.next(true), Scaling::Integer);
        assert_eq!(Scaling::Fit.next(false), Scaling::Stretch);
        assert_eq!(Scaling::Stretch.next(true), Scaling::Fit);
    }

    #[test]
    fn the_drawing_thread_is_off_by_default_and_read_from_json() {
        assert!(!GuiSettings::default().rdp_thread);
        let parsed: GuiSettings = serde_json::from_str(r#"{"rdp_thread": true}"#).unwrap();
        assert!(parsed.rdp_thread);
        assert_eq!(
            parsed.volume,
            GuiSettings::default().volume,
            "other fields keep their defaults"
        );
    }
}
