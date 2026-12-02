//! Decides which video frames to draw when the emulator cannot keep real time.
//!
//! The software renderer is the part of a frame that can be left out: the commands still run so
//! the state stays right, but nothing is rasterised and the old picture stays on screen. The
//! controller keeps a running total of how late the emulator is. A frame that takes longer than
//! its period adds to it, a skipped frame (cheaper) takes from it, and when the total is more
//! than one period late the next frame is skipped. No more than `MAX_RUN` frames in a row are
//! skipped, so the picture still moves when even a skipped frame is slow.

/// Most frames skipped in a row.
pub const MAX_RUN: u32 = 3;
/// A frame longer than this (microseconds) is a pause or a load, not slowness, and resets the total.
const PAUSE_US: u32 = 2_000_000;

pub struct FrameSkip {
    period_us: i64,
    late_us: i64,
    run: u32,
}

impl FrameSkip {
    pub fn new(period_us: u32) -> Self {
        Self {
            period_us: i64::from(period_us),
            late_us: 0,
            run: 0,
        }
    }

    /// Called once per video frame with the wall time it took. Returns whether the next frame
    /// should be skipped.
    pub fn next(&mut self, frame_us: u32) -> bool {
        if frame_us > PAUSE_US {
            self.late_us = 0;
            self.run = 0;
            return false;
        }
        self.late_us =
            (self.late_us + i64::from(frame_us) - self.period_us).clamp(0, 4 * self.period_us);
        let skip = self.late_us >= self.period_us && self.run < MAX_RUN;
        self.run = if skip { self.run + 1 } else { 0 };
        skip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: u32 = 20_000;

    /// Feeds frames whose cost depends on whether the previous decision skipped drawing.
    fn simulate(drawn_us: u32, skipped_us: u32, frames: usize) -> (usize, u32) {
        let mut control = FrameSkip::new(PERIOD);
        let (mut skipping, mut skipped, mut longest_run, mut run) = (false, 0, 0u32, 0u32);
        for _ in 0..frames {
            let cost = if skipping { skipped_us } else { drawn_us };
            skipping = control.next(cost);
            if skipping {
                skipped += 1;
                run += 1;
                longest_run = longest_run.max(run);
            } else {
                run = 0;
            }
        }
        (skipped, longest_run)
    }

    #[test]
    fn never_skips_when_the_emulator_keeps_up() {
        assert_eq!(simulate(15_000, 8_000, 500).0, 0);
        assert_eq!(simulate(20_000, 10_000, 500).0, 0);
    }

    #[test]
    fn skips_about_half_when_drawing_costs_twice_the_budget_but_skipping_fits() {
        // Drawn frames take 30 ms, skipped ones 10 ms: one drawn per two frames gives 20 ms on
        // average, so about half the frames are skipped.
        let (skipped, _) = simulate(30_000, 10_000, 1000);
        assert!((450..=550).contains(&skipped), "skipped {skipped} of 1000");
    }

    #[test]
    fn never_skips_more_than_the_limit_in_a_row_even_when_everything_is_slow() {
        let (skipped, longest) = simulate(80_000, 60_000, 400);
        assert!(skipped > 0);
        assert_eq!(longest, MAX_RUN);
    }

    #[test]
    fn a_long_pause_resets_the_lateness() {
        let mut control = FrameSkip::new(PERIOD);
        for _ in 0..10 {
            control.next(60_000);
        }
        assert!(!control.next(5_000_000));
        // After the pause the emulator is back on time and nothing is skipped.
        assert!(!control.next(15_000));
    }
}
