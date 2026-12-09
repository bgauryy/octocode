//! Frame counters for `TINYEDITOR_TIMING`: how many frames were drawn, how long building each
//! took, and how long each took in all.
//!
//! Building a frame is this app's own code: taking results, laying out and emitting shapes.
//! A whole frame adds what the UI library does after it: turning shapes into triangles and
//! handing them to the GPU. The gap between the two is the renderer's share.

use std::time::{Duration, Instant};

/// A whole frame longer than this misses a 60 Hz display's refresh, and is reported by itself.
const SLOW_FRAME_SECS: f32 = 1.0 / 60.0;

pub(super) struct FrameStats {
    pub(super) frames: u32,
    pub(super) total: Duration,
    pub(super) longest: Duration,
    pub(super) since: Instant,
    /// The build time of the frame before this one: the whole-frame time arrives a frame late.
    last_build: Duration,
    /// Each whole frame in seconds: build, tessellation and GPU submit, without the wait for
    /// the display. At most a few hundred between two prints.
    whole: Vec<f32>,
}

impl FrameStats {
    pub(super) fn new() -> Self {
        Self {
            frames: 0,
            total: Duration::ZERO,
            longest: Duration::ZERO,
            since: Instant::now(),
            last_build: Duration::ZERO,
            whole: Vec::new(),
        }
    }

    /// The build time of this frame, and the whole time of the one before it as the window
    /// reports it (`None` on the first frame).
    #[expect(
        clippy::print_stderr,
        reason = "frame timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(super) fn record(&mut self, build: Duration, whole_before: Option<f32>) {
        if let Some(whole) = whole_before {
            if whole > SLOW_FRAME_SECS {
                eprintln!(
                    "tinyeditor: slow frame: {:.1} ms in all, {:.1} ms building it",
                    f64::from(whole) * 1000.0,
                    self.last_build.as_secs_f64() * 1000.0,
                );
            }
            self.whole.push(whole);
        }
        self.frames += 1;
        self.total += build;
        self.longest = self.longest.max(build);
        self.last_build = build;
    }

    /// Prints the numbers since the last print and starts over.
    pub(super) fn print(&mut self) {
        self.print_as("");
    }

    /// As [`Self::print`], with `label` naming what the frames were for (`scroll: `).
    #[expect(
        clippy::print_stderr,
        reason = "startup and frame timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(super) fn print_as(&mut self, label: &str) {
        if self.frames > 0 {
            let whole = self.whole_summary();
            eprintln!(
                "tinyeditor: {label}{} frames in {} ms; building one took {:.2} ms on average, {:.2} ms at most{whole}",
                self.frames,
                self.since.elapsed().as_millis(),
                self.total.as_secs_f64() * 1000.0 / f64::from(self.frames),
                self.longest.as_secs_f64() * 1000.0,
            );
        }
        *self = Self::new();
    }

    /// The whole-frame part of the line: average, 95th percentile and worst.
    fn whole_summary(&mut self) -> String {
        if self.whole.is_empty() {
            return String::new();
        }
        self.whole.sort_unstable_by(f32::total_cmp);
        let count = self.whole.len();
        let sum: f64 = self.whole.iter().copied().map(f64::from).sum();
        // The sample at or above 95% of the others; the worst one when there are few.
        let p95 = self.whole[(count * 95 / 100).min(count - 1)];
        let ms = |seconds: f64| seconds * 1000.0;
        #[expect(
            clippy::cast_precision_loss,
            reason = "a few hundred frames are far below f64's exact integers"
        )]
        let average = sum / count as f64;
        format!(
            "; a whole frame took {:.2} ms on average, {:.2} ms at the 95th percentile, {:.2} ms at most",
            ms(average),
            ms(f64::from(p95)),
            ms(f64::from(self.whole[count - 1])),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_frame_summary_orders_average_percentile_and_worst() {
        let mut stats = FrameStats::new();
        for frame in 1..=100_u16 {
            // Every value from 1 ms to 100 ms once, out of order.
            let ms = (frame * 37) % 101;
            stats.record(Duration::from_millis(1), Some(f32::from(ms) / 1000.0));
        }
        let line = stats.whole_summary();
        assert!(line.contains("50.50 ms on average"), "{line}");
        assert!(line.contains("96.00 ms at the 95th percentile"), "{line}");
        assert!(line.contains("100.00 ms at most"), "{line}");
        assert_eq!(FrameStats::new().whole_summary(), "");
    }
}
