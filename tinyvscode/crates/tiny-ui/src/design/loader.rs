//! The loaders: every "something is happening" mark in the window, on one clock.
//!
//! All of them tick through [`motion::ambient`], so they share one frame rate, stand still
//! under reduced motion and stop repainting while the window is hidden.

use std::sync::Arc;

use egui::{Color32, Galley, Pos2, Rangef, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::{GLYPH_STROKE, ROW, motion};
use crate::theme::mix;

mod wave;
pub use wave::{THINKING_WAVE_WIDTH, stream_bar, thinking_wave, thinking_wave_in};

/// The strips a text sweep is painted in: enough for a smooth edge at any label width.
const STRIPS: u8 = 15;
/// The seconds one sweep takes to cross its label.
const SWEEP_SECS: f64 = 2.0;
/// The width the three typing dots take.
const DOTS_WIDTH: f32 = 29.0;

/// A turning arc `side` points across: work whose length is not known (connecting, loading).
pub fn wait_arc(ui: &mut Ui, side: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    wait_arc_in(ui, rect, color);
}

/// The same arc painted in `rect`, for a row that laid out the cell of its mark itself (a
/// running tool, in the column where a finished one shows its check).
pub fn wait_arc_in(ui: &Ui, rect: Rect, color: Color32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let side = rect.width().min(rect.height());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The remainder is bounded to one rotation."
    )]
    let phase = motion::ambient(ui).map_or(0.0, |time| {
        time.rem_euclid(1.0) as f32 * std::f32::consts::TAU
    });
    let radius = side * 0.365;
    // A tapered trail makes the direction legible without pulsing the whole row.
    // More segments keep a small arc smooth at Retina scale.
    let mut previous = rect.center() + Vec2::angled(phase) * radius;
    for segment in 0..32_u8 {
        let end = f32::from(segment + 1) / 32.0;
        let angle = phase + end * std::f32::consts::TAU * 0.75;
        let next = rect.center() + Vec2::angled(angle) * radius;
        ui.painter().line_segment(
            [previous, next],
            Stroke::new(GLYPH_STROKE, color.gamma_multiply(0.25 + 0.75 * end)),
        );
        previous = next;
    }
}

/// Three dots that ripple while a reply streams. They keep a row's height whether or not
/// `shown`, so what follows does not move when the cue ends.
pub fn typing_dots(ui: &mut Ui, shown: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(DOTS_WIDTH, ROW), Sense::hover());
    if !shown || !ui.is_rect_visible(rect) {
        return;
    }
    let time = motion::ambient(ui);
    let muted = ui.visuals().weak_text_color();
    let accent = ui.visuals().hyperlink_color;
    for dot in 0..3 {
        let level = time.map_or(0.0, |time| ripple(time, dot));
        let center = pos2(
            rect.left() + 6.0 + 6.5 * f32::from(dot),
            rect.center().y - 1.4 * level,
        );
        ui.painter()
            .circle_filled(center, 1.7 + 0.35 * level, mix(muted, accent, 0.55 * level));
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "The wave is bounded to [0, 1]."
)]
fn ripple(time: f64, dot: u8) -> f32 {
    (std::f64::consts::TAU * (time / 1.55 - 0.16 * f64::from(dot)))
        .sin()
        .max(0.0) as f32
}

/// How far a running mark's color moves toward the text color at `time`: a slow breath.
#[expect(
    clippy::cast_possible_truncation,
    reason = "The pulse is bounded to [0, 0.45]."
)]
pub fn pulse(time: f64) -> f32 {
    (0.225 * (1.0 - (time * std::f64::consts::PI).cos())) as f32
}

/// A soft band travels the length of the label and clears both ends before it repeats.
fn band(width: f32, time: f64) -> (f32, f32) {
    let radius = (width * 0.32).clamp(12.0, 64.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The period bounds the fraction to [0, 1) before conversion to screen coordinates."
    )]
    let phase = (time.rem_euclid(SWEEP_SECS) / SWEEP_SECS) as f32;
    ((width + 2.0 * radius).mul_add(phase, -radius), radius)
}

/// The pieces a sweeping label is painted in at `time`, left to right: a span of `xs` and how
/// far its text moves toward the highlight (`0` outside the band). The pieces touch on whole
/// pixels and do not overlap, so every pixel of the label is painted once: text painted
/// twice gets heavier, since its soft edges blend twice.
fn sweep_pieces(
    origin: f32,
    xs: Rangef,
    time: f64,
    pixels_per_point: f32,
) -> impl Iterator<Item = (Rangef, f32)> {
    let (center, radius) = band(xs.span(), time);
    let step = 2.0 * radius / f32::from(STRIPS);
    let edge = move |strip: u8| {
        let x = origin + center - radius + f32::from(strip) * step;
        ((x * pixels_per_point).round() / pixels_per_point).clamp(xs.min, xs.max)
    };
    let leading = (Rangef::new(xs.min, edge(0)), 0.0);
    let trailing = (Rangef::new(edge(STRIPS), xs.max), 0.0);
    let band = (0..STRIPS).map(move |strip| {
        let middle = (f32::from(strip) + 0.5) * step - radius;
        let strength = (1.0 - (middle / radius).abs()).powi(2);
        (Rangef::new(edge(strip), edge(strip + 1)), strength)
    });
    std::iter::once(leading)
        .chain(band)
        .chain(std::iter::once(trailing))
        .filter(|(span, _)| span.span() > 0.0)
}

/// Paints one shaped line of text in `base`; while `moving`, a `highlight` band sweeps across
/// it (a running tool's name, live reasoning).
pub fn text_sweep(
    ui: &Ui,
    pos: Pos2,
    galley: &Arc<Galley>,
    rect: Rect,
    (base, highlight): (Color32, Color32),
    moving: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    // The columns of `rect` (where a truncated label ends) and every row the glyphs reach:
    // a line is as high as its font says, and descenders hang below that.
    let glyphs = galley.mesh_bounds.translate(pos.to_vec2());
    let rows = Rangef::new(
        rect.top().min(glyphs.top()),
        rect.bottom().max(glyphs.bottom()),
    );
    let shown = Rect::from_x_y_ranges(rect.x_range(), rows).intersect(ui.clip_rect());
    let Some(time) = moving.then(|| motion::ambient(ui)).flatten() else {
        ui.painter()
            .with_clip_rect(shown)
            .galley_with_override_text_color(pos, Arc::clone(galley), base);
        return;
    };
    let highlight = mix(highlight, ui.visuals().hyperlink_color, 0.18);
    for (span, strength) in sweep_pieces(pos.x, rect.x_range(), time, ui.pixels_per_point()) {
        let clip = Rect::from_x_y_ranges(span, rows).intersect(shown);
        if clip.is_positive() {
            ui.painter()
                .with_clip_rect(clip)
                .galley_with_override_text_color(
                    pos,
                    Arc::clone(galley),
                    mix(base, highlight, strength),
                );
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::RawInput;

    use super::*;

    #[test]
    fn highlight_sweeps_left_to_right_and_restarts_outside_the_label() {
        for width in [16.0, 100.0, 1000.0] {
            let (start, radius) = band(width, 0.0);
            assert!((start + radius).abs() < f32::EPSILON);
            assert!((band(width, SWEEP_SECS / 2.0).0 - width * 0.5).abs() < f32::EPSILON);
            assert!(band(width, SWEEP_SECS - 0.001).0 > width);
            assert!((band(width, SWEEP_SECS).0 - start).abs() < f32::EPSILON);
        }
    }

    /// At any moment of a sweep, on any display, the pieces of the label lie side by side
    /// from its left edge to its right: no pixel is painted twice and none is left out.
    #[test]
    fn a_sweep_paints_every_pixel_of_its_label_once() {
        for pixels_per_point in [1.0_f32, 1.5, 2.0] {
            for width in [16.0_f32, 100.5, 1000.0] {
                let xs = Rangef::new(37.25, 37.25 + width);
                let mut brightest = 0.0_f32;
                for frame in 0..=60_u8 {
                    let time = SWEEP_SECS * f64::from(frame) / 60.0;
                    let pieces: Vec<_> = sweep_pieces(xs.min, xs, time, pixels_per_point).collect();
                    let (first, last) = (pieces[0].0, pieces[pieces.len() - 1].0);
                    assert!((first.min - xs.min).abs() < f32::EPSILON, "{pieces:?}");
                    assert!((last.max - xs.max).abs() < f32::EPSILON, "{pieces:?}");
                    for pair in pieces.windows(2) {
                        let (left, right) = (pair[0].0, pair[1].0);
                        assert!((left.max - right.min).abs() < f32::EPSILON, "{pieces:?}");
                        let pixel = left.max * pixels_per_point;
                        assert!((pixel - pixel.round()).abs() < 1e-3, "{pieces:?}");
                    }
                    for (_, strength) in &pieces {
                        assert!((0.0..=1.0).contains(strength));
                        brightest = brightest.max(*strength);
                    }
                }
                assert!(
                    brightest > 0.8,
                    "the band never crossed a {width} wide label"
                );
            }
        }
    }

    /// The same, as painted: with motion on, the text shapes of a sweeping label do not
    /// overlap. (With reduced motion on in this environment the label stands still, in one.)
    #[test]
    fn a_sweeping_label_is_not_painted_over_itself() {
        let ctx = crate::typeface::test_context();
        let mut clips = Vec::new();
        let output = ctx.run_ui(
            RawInput {
                time: Some(SWEEP_SECS / 2.0),
                ..Default::default()
            },
            |ui| {
                let ink = ui.visuals().weak_text_color();
                let galley = super::super::label_galley(ui, "Running the tests", 13.0, ink, 400.0);
                let rect = Rect::from_min_size(pos2(20.0, 20.0), galley.size());
                text_sweep(ui, rect.min, &galley, rect, (ink, Color32::WHITE), true);
                ui.painter().for_each_shape(|shape| {
                    if matches!(shape.shape, egui::Shape::Text(_)) {
                        clips.push(shape.clip_rect);
                    }
                });
            },
        );
        output.drop_without_applying_deltas();
        assert!(!clips.is_empty());
        for (at, clip) in clips.iter().enumerate() {
            for other in &clips[at + 1..] {
                let shared = clip.intersect(*other);
                assert!(
                    shared.width() <= 0.0 || shared.height() <= 0.0,
                    "{clip:?} and {other:?} are painted twice where they meet"
                );
            }
        }
    }

    /// A line of text is as high as its font says, and descenders hang below that: a label
    /// cut at its own line loses the feet of its g and p, standing still or sweeping.
    #[test]
    fn a_label_keeps_the_ink_below_its_line() {
        let ctx = crate::typeface::test_context();
        for moving in [false, true] {
            let mut cuts = Vec::new();
            let output = ctx.run_ui(
                RawInput {
                    time: Some(SWEEP_SECS / 2.0),
                    ..Default::default()
                },
                |ui| {
                    let ink = ui.visuals().weak_text_color();
                    let galley =
                        super::super::label_galley(ui, "Waiting for approval", 12.0, ink, 400.0);
                    let rect = Rect::from_min_size(pos2(20.0, 20.0), galley.size());
                    let glyphs = galley.mesh_bounds.translate(rect.min.to_vec2());
                    assert!(
                        glyphs.bottom() > rect.bottom(),
                        "nothing hangs below the line"
                    );
                    text_sweep(ui, rect.min, &galley, rect, (ink, Color32::WHITE), moving);
                    ui.painter().for_each_shape(|shape| {
                        if matches!(shape.shape, egui::Shape::Text(_)) {
                            cuts.push((shape.clip_rect, glyphs));
                        }
                    });
                },
            );
            output.drop_without_applying_deltas();
            assert!(!cuts.is_empty());
            for (clip, glyphs) in cuts {
                assert!(
                    clip.top() <= glyphs.top() && clip.bottom() >= glyphs.bottom(),
                    "moving={moving}: {clip:?} cuts the glyphs at {glyphs:?}"
                );
            }
        }
    }

    #[test]
    fn loaders_stand_still_and_ask_for_no_repaint_without_animation() {
        let ctx = crate::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |time, loaders: bool| {
            let output = ctx.run_ui(
                RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    if loaders {
                        wait_arc(ui, ROW, Color32::GRAY);
                        typing_dots(ui, true);
                    }
                },
            );
            let shapes: Vec<_> = output
                .shapes
                .iter()
                .map(|shape| shape.shape.visual_bounding_rect())
                .collect();
            let delay = output
                .viewport_output
                .values()
                .map(|viewport| viewport.repaint_delay)
                .min();
            output.drop_without_applying_deltas();
            (shapes, delay)
        };
        // egui asks for a frame of its own while a context settles: let it.
        frame(0.0, false);
        frame(0.0, true);
        let (still, delay) = frame(0.0, true);
        assert!(!still.is_empty());
        assert!(delay.is_some_and(|delay| delay > motion::AMBIENT_FRAME));
        assert_eq!(frame(0.7, true).0, still);
    }
}
