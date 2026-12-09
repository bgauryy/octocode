//! Shortcuts drawn as key caps: one raised face per key (`Cmd` `Shift` `P`).

use egui::{CornerRadius, Pos2, Rect, Stroke, StrokeKind, Ui};

use super::{RADIUS, SMALL, UNIT, label_galley};

/// The side of a keycap and the gap between two.
const KEYCAP: f32 = 18.0;

/// Paints a shortcut (`Cmd+Shift+P`) as keycaps, one per key, ending at `right` and centered
/// on `y`, when the complete shortcut fits. Returns the left edge of the first painted cap.
pub fn keycaps(ui: &Ui, right: f32, y: f32, max_width: f32, keys: &str) -> f32 {
    let visuals = ui.visuals();
    let (weak, line, face) = (
        visuals.weak_text_color(),
        visuals.widgets.noninteractive.bg_stroke.color,
        visuals.extreme_bg_color,
    );
    // `Cmd++` is the plus key: an empty part after a `+` stands for it. A space parts the
    // two presses of a two-key shortcut, drawn with a wider gap between them.
    let mut parts: Vec<(&str, bool)> = Vec::new();
    for (at, press) in keys
        .split(' ')
        .filter(|press| !press.is_empty())
        .enumerate()
    {
        let start = parts.len();
        parts.extend(
            press
                .split('+')
                .filter(|part| !part.is_empty())
                .map(|part| (part, false)),
        );
        if press.ends_with('+') {
            parts.push(("+", false));
        }
        if at > 0
            && let Some(first) = parts.get_mut(start)
        {
            first.1 = true;
        }
    }
    let caps: Vec<_> = parts
        .into_iter()
        .rev()
        .map(|(part, parted)| {
            let galley = label_galley(ui, part, SMALL, weak, f32::INFINITY);
            let width = (galley.size().x + 2.0 * UNIT).max(KEYCAP);
            let gap = if parted { 3.0 * UNIT } else { UNIT };
            (galley, width, gap)
        })
        .collect();
    let width = caps.iter().map(|(_, width, gap)| width + gap).sum::<f32>() - UNIT;
    if caps.is_empty() || width > max_width {
        return right;
    }
    let mut cursor = right;
    let mut left = right;
    for (galley, width, gap) in caps {
        let rect = Rect::from_min_max(
            Pos2::new(cursor - width, y - KEYCAP / 2.0),
            Pos2::new(cursor, y + KEYCAP / 2.0),
        );
        // A key-cap badge: a raised face with a hairline and a heavier lower edge.
        ui.painter()
            .rect_filled(rect, CornerRadius::same(RADIUS), face);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(RADIUS),
            Stroke::new(super::HAIRLINE, line),
            StrokeKind::Inside,
        );
        ui.painter().hline(
            rect.x_range().shrink(f32::from(RADIUS) / 2.0),
            rect.bottom() - super::HAIRLINE / 2.0,
            Stroke::new(super::HAIRLINE, line),
        );
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, weak);
        left = rect.left();
        cursor -= width + gap;
    }
    left
}
