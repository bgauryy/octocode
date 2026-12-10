//! The pictures of a run: one, or a burst a moment apart (`TINYEDITOR_SMOKE_FRAMES`) of a
//! window whose motion is left on (`TINYEDITOR_SMOKE_MOTION`), and the count of frames that
//! window drew by itself before them, and what asked for those frames.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{Context, ScreenshotCallback, ViewportCommand};

use super::picture::write_png;
use super::report;

/// The time between two pictures of a burst. No loader's period is a multiple of it, so the
/// pictures catch each loader at different moments.
pub(super) const FRAME_GAP: Duration = Duration::from_millis(230);
/// How long a run with motion on watches the window draw by itself.
pub(super) const WATCH: Duration = Duration::from_secs(2);

pub(super) struct Pictures {
    /// Whether the run leaves motion on.
    motion: bool,
    /// Pictures to take in all.
    frames: u32,
    /// Pictures asked for so far, and when the last one was.
    asked: u32,
    asked_at: Option<Instant>,
    /// Pictures written so far. Each is encoded off the UI thread, so a burst keeps its pace.
    written: Arc<AtomicU32>,
    /// The frame the watch began on, and when.
    watching: Option<(u64, Instant)>,
    /// The places in the code that asked for the watched frames (`file:line`), and in how
    /// many frames each asked.
    causes: BTreeMap<String, u32>,
}

impl Pictures {
    pub(super) fn from_env(var: &dyn Fn(&str) -> Option<String>) -> Self {
        Self {
            motion: var("SMOKE_MOTION").is_some(),
            frames: var("SMOKE_FRAMES")
                .and_then(|count| count.trim().parse().ok())
                .unwrap_or(1)
                .max(1),
            asked: 0,
            asked_at: None,
            written: Arc::default(),
            watching: None,
            causes: BTreeMap::new(),
        }
    }

    /// Starts the watch of a run with motion on. `false` when there is nothing to watch.
    pub(super) fn watch(&mut self, ctx: &Context) -> bool {
        if self.motion {
            self.watching = Some((ctx.cumulative_frame_nr(), Instant::now()));
        }
        self.motion
    }

    /// The time left of the watch.
    pub(super) fn watch_left(&self) -> Duration {
        self.watching.map_or(Duration::ZERO, |(_, since)| {
            WATCH.saturating_sub(since.elapsed())
        })
    }

    /// Whether the watch is over; reports its count once it is.
    pub(super) fn watched(&mut self, ctx: &Context) -> bool {
        let Some((first, since)) = self.watching else {
            return true;
        };
        if since.elapsed() < WATCH {
            tally(&mut self.causes, ctx);
            return false;
        }
        self.watching = None;
        report(&format!(
            "tinyeditor: smoke: motion: {} frames in {} ms, asked by {}",
            ctx.cumulative_frame_nr().saturating_sub(first),
            since.elapsed().as_millis(),
            causes_line(&std::mem::take(&mut self.causes)),
        ));
        true
    }

    /// Asks for the next picture of the run: the first at `out`, the others beside it.
    pub(super) fn shoot(&mut self, ctx: &Context, out: &Path, saved: Arc<AtomicBool>) {
        let path = frame_path(out, self.asked);
        self.asked += 1;
        self.asked_at = Some(Instant::now());
        let (written, wake, frames) = (Arc::clone(&self.written), ctx.clone(), self.frames);
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(
            move |image| {
                std::thread::spawn(move || {
                    if let Err(err) = write_png(&path, &image) {
                        report(&format!(
                            "tinyeditor: could not write {}: {err}",
                            path.display()
                        ));
                        return;
                    }
                    capture_written(&wake, &written, frames, &saved);
                });
            },
        )));
    }

    /// Takes the rest of a burst, one picture every [`FRAME_GAP`]. `true` once every picture
    /// of the run is written.
    pub(super) fn next(&mut self, ctx: &Context, out: &Path, saved: &Arc<AtomicBool>) -> bool {
        if self.asked < self.frames {
            if self.asked_at.is_none_or(|at| at.elapsed() >= FRAME_GAP) {
                self.shoot(ctx, out, Arc::clone(saved));
            }
            return false;
        }
        self.written.load(Ordering::Relaxed) >= self.frames
    }
}

/// Counts the places that asked for this frame, once each; the run's own requests are left
/// out, since only what the window shows may ask for a frame while it is watched.
fn tally(causes: &mut BTreeMap<String, u32>, ctx: &Context) {
    let mut seen: Vec<String> = ctx
        .repaint_causes()
        .iter()
        .filter(|cause| !cause.file.contains("shell/smoke"))
        .map(|cause| {
            let mut parts = cause.file.rsplit(['/', '\\']);
            let name = parts.next().unwrap_or(cause.file);
            match parts.next() {
                Some(folder) => format!("{folder}/{name}:{}", cause.line),
                None => format!("{name}:{}", cause.line),
            }
        })
        .collect();
    seen.sort();
    seen.dedup();
    for place in seen {
        *causes.entry(place).or_default() += 1;
    }
}

/// `design/motion.rs:43 ×58, agent/footer.rs:108 ×2`, most frames first; `nothing`.
fn causes_line(causes: &BTreeMap<String, u32>) -> String {
    let mut ranked: Vec<_> = causes.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    if ranked.is_empty() {
        return "nothing".to_owned();
    }
    ranked
        .iter()
        .map(|(place, count)| format!("{place} ×{count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Completion must reach the watchdog and event loop even if no further UI pass is drawn.
fn capture_written(ctx: &Context, written: &AtomicU32, frames: u32, saved: &AtomicBool) {
    if written.fetch_add(1, Ordering::AcqRel) + 1 >= frames {
        saved.store(true, Ordering::Release);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    ctx.request_repaint();
}

/// `shot.png` for the first picture, `shot.f1.png`, `shot.f2.png`, … for the others.
fn frame_path(out: &Path, frame: u32) -> PathBuf {
    if frame == 0 {
        return out.to_owned();
    }
    let extension = out
        .extension()
        .map_or_else(|| "png".into(), |ext| ext.to_string_lossy().into_owned());
    out.with_extension(format!("f{frame}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_png_writers_finish_a_burst_without_another_ui_tick() {
        let ctx = Context::default();
        let written = AtomicU32::new(0);
        let saved = AtomicBool::new(false);
        let frames = 3;
        for _ in 1..frames {
            capture_written(&ctx, &written, frames, &saved);
            assert!(!saved.load(Ordering::Acquire));
        }
        capture_written(&ctx, &written, frames, &saved);
        assert!(saved.load(Ordering::Acquire));
        assert_eq!(ctx.cumulative_frame_nr(), 0);
    }

    #[test]
    fn the_causes_of_a_watch_are_ranked_by_the_frames_they_asked_for() {
        let mut causes = BTreeMap::new();
        assert_eq!(causes_line(&causes), "nothing");
        causes.insert("design/motion.rs:43".to_owned(), 58);
        causes.insert("agent/footer.rs:108".to_owned(), 2);
        causes.insert("agent/clock.rs:9".to_owned(), 2);
        assert_eq!(
            causes_line(&causes),
            "design/motion.rs:43 ×58, agent/clock.rs:9 ×2, agent/footer.rs:108 ×2"
        );
    }

    #[test]
    fn the_pictures_of_a_burst_lie_beside_the_first() {
        let out = Path::new("/tmp/run/chat-dark.png");
        assert_eq!(frame_path(out, 0), out);
        assert_eq!(frame_path(out, 1), Path::new("/tmp/run/chat-dark.f1.png"));
        assert_eq!(frame_path(out, 12), Path::new("/tmp/run/chat-dark.f12.png"));
    }

    /// A burst is useless when its pictures all catch a loader at the same moment.
    #[test]
    fn a_burst_catches_each_loader_at_different_moments() {
        // The periods of the arc, the typing dots, the text sweep and the plan's pulse.
        for period in [1.0_f64, 1.55, 2.0] {
            let mut phases: Vec<f64> = (0..6)
                .map(|frame| (f64::from(frame) * FRAME_GAP.as_secs_f64()).rem_euclid(period))
                .collect();
            phases.sort_by(f64::total_cmp);
            for pair in phases.windows(2) {
                assert!(
                    pair[1] - pair[0] > period / 20.0,
                    "a period of {period} s repeats within a burst: {phases:?}"
                );
            }
        }
    }
}
