//! Frame-rate-independent critically-damped UI motion springs, the design's easing curves,
//! and reduced-motion detection.
//!
//! The curves are the spec's: panels and drawers spring in on `cubic-bezier(0.16, 1, 0.3, 1)`
//! ([`PANEL`], [`DRAWER`]), small controls snap on `cubic-bezier(0.4, 0, 0.2, 1)` ([`SNAP`]),
//! and one view gives way to the next on an ease-out ([`SMART`]). [`ease`] runs one of them
//! for a two-state control and stands still under reduced motion.
//!
//! Uses analytical critically-damped harmonic oscillation (`zeta = 1.0`, `omega = 34.0`) stepped
//! by `ctx.input(|i| i.stable_dt)`. Snaps cleanly to `target` once within sub-pixel epsilon so
//! idle windows request `0` repaints (`0 ms` idle CPU in `budget.sh`).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::Duration;

use egui::style::ScrollAnimation;
use egui::{Context, Id, Rect, Ui, Vec2};

const OMEGA: f32 = 34.0;
const EPSILON_POS: f32 = 0.5;
const EPSILON_VEL: f32 = 2.0;

/// The frame pitch of ambient motion (loaders, a running step's pulse): 30 frames a second.
/// At 15 a band of light crossing a status line moved a dozen points a frame and read as a
/// stutter; this is half the cost of the display's own rate, paid only while something runs.
pub const AMBIENT_FRAME: Duration = Duration::from_millis(33);
/// How long a confirmation stays ("Copied" after a copy).
pub const FLASH: Duration = Duration::from_millis(1200);

/// The clock of ambient motion, for something painted this frame: the time to draw at, with
/// the next frame asked for. `None` when it should stand still (animations off, reduced
/// motion, a hidden window), and then nothing repaints.
pub fn ambient(ui: &Ui) -> Option<f64> {
    if ui.style().animation_time <= 0.0 || reduce_motion_enabled() {
        return None;
    }
    let (visible, time) = ui.input(|input| (input.viewport().visible(), input.time));
    if visible == Some(false) {
        return None;
    }
    ui.ctx().request_repaint_after(AMBIENT_FRAME);
    Some(time)
}

/// Starts the confirmation kept under `id`, and asks for the frame that ends it.
pub fn flash(ui: &Ui, id: Id) {
    let until = ui.input(|input| input.time) + FLASH.as_secs_f64();
    ui.data_mut(|data| data.insert_temp(id, until));
    ui.ctx().request_repaint();
    ui.ctx().request_repaint_after(FLASH);
}

/// Whether the confirmation started by [`flash`] under `id` still shows.
pub fn flashing(ui: &Ui, id: Id) -> bool {
    let now = ui.input(|input| input.time);
    ui.data(|data| data.get_temp::<f64>(id))
        .is_some_and(|until| now < until)
}

/// A CSS `cubic-bezier(x1, y1, x2, y2)` easing curve from `(0, 0)` to `(1, 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

impl Curve {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// The eased progress at linear progress `t` (clamped to `0..=1`): the curve's `y` where
    /// its `x` is `t`, found by bisection (both control `x`s lie in `0..=1`, so `x` rises).
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 || t >= 1.0 {
            return t;
        }
        let bezier = |a: f32, b: f32, s: f32| {
            let r = 1.0 - s;
            3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
        };
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        for _ in 0..24 {
            let mid = f32::midpoint(low, high);
            if bezier(self.x1, self.x2, mid) < t {
                low = mid;
            } else {
                high = mid;
            }
        }
        bezier(self.y1, self.y2, f32::midpoint(low, high))
    }
}

/// A curve and how long it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub curve: Curve,
    pub secs: f32,
}

/// A panel or drawer opening: fast out, long soft landing, 300 ms.
pub const PANEL: Motion = Motion {
    curve: Curve::new(0.16, 1.0, 0.3, 1.0),
    secs: 0.300,
};
/// A panel sliding in from the side (the chat drawer): the panel's curve over 320 ms.
pub const DRAWER: Motion = Motion {
    secs: 0.320,
    ..PANEL
};
/// A small control changing state (a pill, a hover lift, a segment): 150 ms.
pub const SNAP: Motion = Motion {
    curve: Curve::new(0.4, 0.0, 0.2, 1.0),
    secs: 0.150,
};
/// One view giving way to the next: an ease-out over 280 ms.
pub const SMART: Motion = Motion {
    curve: Curve::new(0.0, 0.0, 0.58, 1.0),
    secs: 0.280,
};

/// How far the two-state control under `id` has moved toward `on`, `0` to `1`, along
/// `motion`'s curve (and back along it mirrored). Snaps under reduced motion; egui asks for
/// the frames while it moves and none once it lands.
pub fn ease(ui: &Ui, id: Id, on: bool, motion: Motion) -> f32 {
    let instant = reduce_motion_enabled() || ui.style().animation_time <= 0.0;
    let secs = if instant { 0.0 } else { motion.secs };
    let linear = ui.ctx().animate_bool_with_time(id, on, secs);
    if on {
        motion.curve.at(linear)
    } else {
        1.0 - motion.curve.at(1.0 - linear)
    }
}

/// The value under `id` gliding to `target` over `motion`'s time (a box growing to its new
/// height); it jumps under reduced motion. egui asks for the frames until it lands.
pub fn glide(ui: &Ui, id: Id, target: f32, motion: Motion) -> f32 {
    let instant = reduce_motion_enabled() || ui.style().animation_time <= 0.0;
    let secs = if instant { 0.0 } else { motion.secs };
    ui.ctx().animate_value_with_time(id, target, secs)
}

/// Whether a scripted run drives the window: its pictures must not catch a moving frame.
static SCRIPTED: AtomicBool = AtomicBool::new(false);

/// Tells the motion layer a scripted run drives the window. Called once, at startup.
pub fn set_scripted(scripted: bool) {
    SCRIPTED.store(scripted, Ordering::Relaxed);
}

/// `0` = unprobed, `1` = full motion, `2` = reduced motion.
static OS_REDUCE_MOTION: AtomicU8 = AtomicU8::new(0);

/// Turns egui's own animations (collapsing headers, `scroll_to_me`, popups) off while reduced
/// motion is on; cheap to call every frame, and it notices the OS setting once it is known.
pub fn sync_style(ctx: &Context) {
    if !reduce_motion_enabled() || ctx.global_style().animation_time == 0.0 {
        return;
    }
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
        style.scroll_animation = ScrollAnimation::none();
    });
}

/// Returns `true` when motion animations should snap in 1 frame (`TINYEDITOR_REDUCE_MOTION=1`,
/// OS Accessibility Reduce Motion, or a scripted run, see [`set_scripted`]).
pub fn reduce_motion_enabled() -> bool {
    if SCRIPTED.load(Ordering::Relaxed) {
        return true;
    }
    if let Some(val) = std::env::var_os("TINYEDITOR_REDUCE_MOTION") {
        let lower = val.to_string_lossy().to_ascii_lowercase();
        if matches!(lower.as_str(), "1" | "true" | "yes" | "on") {
            return true;
        }
        if matches!(lower.as_str(), "0" | "false" | "no" | "off") {
            return false;
        }
    }
    match OS_REDUCE_MOTION.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            probe_os_reduce_motion_once();
            false
        }
    }
}

fn probe_os_reduce_motion_once() {
    if OS_REDUCE_MOTION
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::thread::Builder::new()
            .name("probe-reduce-motion".into())
            .spawn(|| {
                let reduced = std::process::Command::new("defaults")
                    .args(["read", "com.apple.universalaccess", "reduceMotion"])
                    .output()
                    .ok()
                    .is_some_and(|out| out.stdout.trim_ascii() == b"1");
                OS_REDUCE_MOTION.store(if reduced { 2 } else { 1 }, Ordering::Release);
            });
    }
}

/// Zero-overshoot critically-damped spring state for panel sizes and UI transitions.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spring {
    value: f32,
    velocity: f32,
    initialized: bool,
}

impl Spring {
    /// Steps toward `target` using `dt` seconds (`(value, animating)`).
    pub fn step_dt(&mut self, target: f32, raw_dt: f32, instant: bool) -> (f32, bool) {
        if !self.initialized || instant || !target.is_finite() {
            self.value = target;
            self.velocity = 0.0;
            self.initialized = true;
            return (target, false);
        }
        let disp = self.value - target;
        if disp.abs() < EPSILON_POS && self.velocity.abs() < EPSILON_VEL {
            self.value = target;
            self.velocity = 0.0;
            return (target, false);
        }
        let dt = raw_dt.clamp(1.0 / 240.0, 0.05);
        let exp = (-OMEGA * dt).exp();
        let term = self.velocity + OMEGA * disp;
        let next_disp = (disp + term * dt) * exp;
        let next_vel = (self.velocity - term * OMEGA * dt) * exp;
        if next_disp.abs() < EPSILON_POS && next_vel.abs() < EPSILON_VEL {
            self.value = target;
            self.velocity = 0.0;
            (target, false)
        } else {
            self.value = target + next_disp;
            self.velocity = next_vel;
            (self.value, true)
        }
    }

    /// Steps toward `target` on `ctx`, requesting a repaint only while still in motion.
    pub fn step(&mut self, ctx: &Context, target: f32) -> f32 {
        let dt = ctx.input(|i| i.stable_dt);
        let (val, moving) = self.step_dt(target, dt, reduce_motion_enabled());
        if moving {
            ctx.request_repaint();
        }
        val
    }

    /// Snaps immediately to `value` (used when the user manually drags a splitter).
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.velocity = 0.0;
        self.initialized = true;
    }
}

/// Called inside a vertical `ScrollArea`'s content: scrolls it so `target` (screen points)
/// shows with `context` points around it. A target already in view with its context does not
/// move; any other moves only far enough to reveal its context. The scroll eases over [`super::REVEAL_SECS`] (egui's own
/// scroll animation, which stops repainting when it lands) and snaps when `instant` or under
/// reduced motion.
pub fn reveal(ui: &Ui, target: Rect, context: f32, instant: bool) {
    let delta = reveal_delta(ui.clip_rect(), target, context);
    if delta.abs() <= f32::EPSILON {
        return;
    }
    let animation = if instant || reduce_motion_enabled() {
        ScrollAnimation::none()
    } else {
        ScrollAnimation::duration(super::REVEAL_SECS)
    };
    // egui's scroll delta moves the content: a positive offset change is a negative delta.
    ui.scroll_with_delta_animation(Vec2::new(0.0, -delta), animation);
}

fn reveal_delta(clip: Rect, target: Rect, context: f32) -> f32 {
    if target.height() > clip.height() {
        return target.top() - clip.top();
    }
    let context = context.min(((clip.height() - target.height()) / 2.0).max(0.0));
    let wanted = target.expand2(Vec2::new(0.0, context));
    if wanted.top() < clip.top() {
        wanted.top() - clip.top()
    } else if wanted.bottom() > clip.bottom() {
        wanted.bottom() - clip.bottom()
    } else {
        0.0
    }
}

/// [`reveal`] for row `row` of a `ScrollArea::show_rows` list of `row_h`-point rows, called
/// in its closure before any row is added, while the cursor is at row `first` (the start of
/// the range shown).
pub fn reveal_row(ui: &Ui, first: usize, row: usize, row_h: f32, instant: bool) {
    let pitch = row_h + ui.spacing().item_spacing.y;
    let cursor = ui.cursor();
    let top = cursor.top() + (super::points(row) - super::points(first)) * pitch;
    let target = Rect::from_x_y_ranges(cursor.left()..=cursor.left() + 1.0, top..=top + row_h);
    reveal(ui, target, super::REVEAL_CONTEXT_ROWS * pitch, instant);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_moves_to_nearest_edge_and_keeps_oversized_rows_stable() {
        let clip = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(200., 200.));
        let row = |top, height| Rect::from_min_size(egui::pos2(0., top), Vec2::new(100., height));
        for (top, height, expected) in [
            (150., 20., 0.),
            (180., 20., 20.),
            (-10., 20., -30.),
            (0., 300., 0.),
        ] {
            assert!((reveal_delta(clip, row(top, height), 20.) - expected).abs() <= f32::EPSILON);
        }
    }

    #[test]
    fn critically_damped_spring_converges_without_overshoot_and_stops_repainting() {
        let mut spring = Spring::default();
        assert_eq!(spring.step_dt(0.0, 1.0 / 60.0, false), (0.0, false));

        let mut frames = 0usize;
        let mut settled = false;
        for _ in 0..60 {
            let (val, moving) = spring.step_dt(300.0, 1.0 / 60.0, false);
            assert!((0.0..=300.5).contains(&val), "overshot target: {val}");
            frames += 1;
            if !moving {
                assert!((val - 300.0).abs() < f32::EPSILON);
                settled = true;
                break;
            }
        }
        assert!(settled && frames > 2 && frames < 30, "frames={frames}");
        assert_eq!(spring.step_dt(300.0, 1.0 / 60.0, false), (300.0, false));
    }

    #[test]
    fn every_curve_runs_from_rest_to_rest_and_never_turns_back() {
        for motion in [PANEL, DRAWER, SNAP, SMART] {
            let curve = motion.curve;
            assert_eq!((curve.at(0.0), curve.at(1.0)), (0.0, 1.0));
            let mut last = 0.0;
            for step in 1..=50_u8 {
                let y = curve.at(f32::from(step) / 50.0);
                assert!(
                    y + 1e-4 >= last && y <= 1.0 + 1e-4,
                    "{motion:?} at {step}: {y}"
                );
                last = y;
            }
        }
        // The panel's spring is most of the way there while the snap is still starting.
        assert!(PANEL.curve.at(0.2) > 0.6 && SNAP.curve.at(0.2) < 0.3);
    }

    #[test]
    fn instant_mode_snaps_in_single_step() {
        let mut spring = Spring::default();
        spring.step_dt(0.0, 1.0 / 60.0, true);
        assert_eq!(spring.step_dt(260.0, 1.0 / 60.0, true), (260.0, false));
    }
}
