//! Turns held buttons into navigation events with key repeat.

use super::app::Nav;

/// Frames a direction must be held before it starts repeating, then frames between repeats.
const REPEAT_DELAY: u32 = 24;
const REPEAT_RATE: u32 = 5;

/// Which buttons are held this frame.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Buttons {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub accept: bool,
    pub back: bool,
    pub page_up: bool,
    pub page_down: bool,
}

#[derive(Default)]
pub struct Repeater {
    previous: Buttons,
    held: [u32; 4],
}

impl Repeater {
    /// Events produced by this frame's button state.
    ///
    /// A, B and the page buttons fire once per press. Directions fire on press and then repeat.
    pub fn update(&mut self, now: Buttons) -> Vec<Nav> {
        let mut out = Vec::new();
        let edge = |was: bool, is: bool| is && !was;
        if edge(self.previous.accept, now.accept) {
            out.push(Nav::Accept);
        }
        if edge(self.previous.back, now.back) {
            out.push(Nav::Back);
        }
        if edge(self.previous.page_up, now.page_up) {
            out.push(Nav::PageUp);
        }
        if edge(self.previous.page_down, now.page_down) {
            out.push(Nav::PageDown);
        }
        let dirs = [
            (now.up, Nav::Up),
            (now.down, Nav::Down),
            (now.left, Nav::Left),
            (now.right, Nav::Right),
        ];
        for (i, (down, nav)) in dirs.into_iter().enumerate() {
            if !down {
                self.held[i] = 0;
                continue;
            }
            let frames = self.held[i];
            if frames == 0
                || (frames >= REPEAT_DELAY && (frames - REPEAT_DELAY).is_multiple_of(REPEAT_RATE))
            {
                out.push(nav);
            }
            self.held[i] = frames + 1;
        }
        self.previous = now;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(up: bool) -> Buttons {
        Buttons {
            up,
            ..Default::default()
        }
    }

    #[test]
    fn direction_fires_then_repeats() {
        let mut r = Repeater::default();
        let mut events = 0;
        let mut first_repeat = None;
        for frame in 0..60u32 {
            let fired = r.update(dir(true)).len();
            events += fired;
            if frame > 0 && fired > 0 && first_repeat.is_none() {
                first_repeat = Some(frame);
            }
        }
        assert_eq!(first_repeat, Some(REPEAT_DELAY));
        // press + (60 - 24) / 5 rounded up
        assert_eq!(
            events,
            1 + (60 - REPEAT_DELAY).div_ceil(REPEAT_RATE) as usize
        );
    }

    #[test]
    fn release_resets_the_repeat() {
        let mut r = Repeater::default();
        for _ in 0..30 {
            r.update(dir(true));
        }
        r.update(dir(false));
        assert_eq!(r.update(dir(true)), vec![Nav::Up]);
        assert!(r.update(dir(true)).is_empty());
    }

    #[test]
    fn action_buttons_fire_once_per_press() {
        let mut r = Repeater::default();
        let a = Buttons {
            accept: true,
            ..Default::default()
        };
        assert_eq!(r.update(a), vec![Nav::Accept]);
        for _ in 0..50 {
            assert!(r.update(a).is_empty());
        }
        r.update(Buttons::default());
        assert_eq!(r.update(a), vec![Nav::Accept]);
    }

    #[test]
    fn several_buttons_in_one_frame() {
        let mut r = Repeater::default();
        let both = Buttons {
            down: true,
            back: true,
            ..Default::default()
        };
        assert_eq!(r.update(both), vec![Nav::Back, Nav::Down]);
    }
}
