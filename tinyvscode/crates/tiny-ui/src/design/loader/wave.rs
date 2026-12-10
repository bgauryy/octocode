//! The agent's two live marks: the thinking wave (bars that pulse while it reasons or
//! streams) and the streaming bar (a blue-to-violet band, determinate or travelling).

use egui::{Color32, CornerRadius, Mesh, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::super::{UNIT, motion};
use crate::theme::mix;

/// The bars of a thinking wave, their width and the gap between two.
const BARS: u8 = 7;
const BAR: f32 = 2.0;
const BAR_GAP: f32 = 2.0;
/// The height of the streaming bar.
const STREAM: f32 = 3.0;
/// The seconds the streaming bar's band takes to cross it.
const STREAM_SECS: f64 = 1.6;

/// The width of a thinking wave.
pub const THINKING_WAVE_WIDTH: f32 = BARS as f32 * (BAR + BAR_GAP) - BAR_GAP;

/// A thinking wave `height` points high, its bars shaded from `colors.0` to `colors.1`. It
/// pulses while `active` (and motion is on) and lies as a still, low wave otherwise. Keeps
/// its size either way, so what follows does not move when the agent stops.
pub fn thinking_wave(ui: &mut Ui, height: f32, colors: (Color32, Color32), active: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(THINKING_WAVE_WIDTH, height), Sense::hover());
    thinking_wave_in(ui, rect, colors, active);
}

/// The same wave painted in `rect`, for a row that laid out its cell itself (the reasoning
/// disclosure, after its words).
pub fn thinking_wave_in(ui: &Ui, rect: Rect, colors: (Color32, Color32), active: bool) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let height = rect.height();
    let time = if active { motion::ambient(ui) } else { None };
    for bar in 0..BARS {
        let share = f32::from(bar) / f32::from(BARS - 1);
        let level = time.map_or_else(|| rest(bar), |time| wave(time, bar));
        let h = (height * (0.25 + 0.75 * level)).max(BAR);
        let x = rect.left() + f32::from(bar) * (BAR + BAR_GAP);
        let bar_rect = Rect::from_center_size(pos2(x + BAR / 2.0, rect.center().y), vec2(BAR, h));
        let color = mix(colors.0, colors.1, share);
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(1), color);
    }
}

/// The still shape of the wave: highest in the middle.
fn rest(bar: u8) -> f32 {
    let middle = f32::from(BARS - 1) / 2.0;
    0.5 * (1.0 - (f32::from(bar) - middle).abs() / middle)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "The wave is bounded to [0, 1]."
)]
fn wave(time: f64, bar: u8) -> f32 {
    let phase = std::f64::consts::TAU * (time / 1.1 - 0.13 * f64::from(bar));
    (0.5 + 0.5 * phase.sin()) as f32
}

/// The streaming bar across the available width: filled to `progress` (`0` to `1`) in a
/// blue-to-violet gradient, or, when the length is unknown (`None`), a band of that gradient
/// travelling over a faint track while motion is on.
pub fn stream_bar(ui: &mut Ui, colors: (Color32, Color32), progress: Option<f32>) {
    let progress = progress
        .filter(|done| done.is_finite())
        .map(|done| done.clamp(0.0, 1.0));
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), STREAM), Sense::hover());
    response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, ui.is_enabled(), "Working");
        info.value = progress.map(|done| f64::from(done) * 100.0);
        info
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    let radius = CornerRadius::same(1);
    let track = mix(ui.visuals().panel_fill, colors.0, 0.14);
    ui.painter().rect_filled(rect, radius, track);
    let span = if let Some(done) = progress {
        rect.left()..=rect.left() + rect.width() * done.clamp(0.0, 1.0)
    } else {
        let band = (rect.width() * 0.3).max(8.0 * UNIT).min(rect.width());
        let left = if let Some(time) = motion::ambient(ui) {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "The period bounds the phase to [0, 1)."
            )]
            let phase = (time.rem_euclid(STREAM_SECS) / STREAM_SECS) as f32;
            rect.left() - band + (rect.width() + band) * phase
        } else {
            // An isolated band still denotes activity without suggesting a measured percentage.
            rect.center().x - band / 2.0
        };
        left.max(rect.left())..=(left + band).min(rect.right())
    };
    let (left, right) = (*span.start(), *span.end());
    if right > left {
        gradient(
            ui,
            Rect::from_x_y_ranges(left..=right, rect.y_range()),
            colors,
        );
    }
}

/// Fills `rect` with a gradient from `colors.0` at its left to `colors.1` at its right.
fn gradient(ui: &Ui, rect: Rect, (from, to): (Color32, Color32)) {
    let mut mesh = Mesh::default();
    let corners = [
        (rect.left_top(), from),
        (rect.right_top(), to),
        (rect.right_bottom(), to),
        (rect.left_bottom(), from),
    ];
    for (pos, color) in corners {
        mesh.colored_vertex(Pos2::new(pos.x, pos.y), color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

#[cfg(test)]
mod tests;
