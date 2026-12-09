//! Frame-rate-independent critically-damped UI motion springs and reduced-motion detection.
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
/// move; any other is centered. The scroll eases over [`super::REVEAL_SECS`] (egui's own
/// scroll animation, which stops repainting when it lands) and snaps when `instant` or under
/// reduced motion.
pub fn reveal(ui: &Ui, target: Rect, context: f32, instant: bool) {
    let clip = ui.clip_rect();
    let wanted = target.expand2(Vec2::new(0.0, context));
    if wanted.top() >= clip.top() && wanted.bottom() <= clip.bottom() {
        return;
    }
    let delta = target.center().y - clip.center().y;
    let animation = if instant || reduce_motion_enabled() {
        ScrollAnimation::none()
    } else {
        ScrollAnimation::duration(super::REVEAL_SECS)
    };
    // egui's scroll delta moves the content: a positive offset change is a negative delta.
    ui.scroll_with_delta_animation(Vec2::new(0.0, -delta), animation);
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
    fn instant_mode_snaps_in_single_step() {
        let mut spring = Spring::default();
        spring.step_dt(0.0, 1.0 / 60.0, true);
        assert_eq!(spring.step_dt(260.0, 1.0 / 60.0, true), (260.0, false));
    }
}
