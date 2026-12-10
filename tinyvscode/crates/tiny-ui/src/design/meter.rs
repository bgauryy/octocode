//! The context meter: how full the agent's context window is, as a small capsule beside Send.
//! Quiet in the weak text color while there is room, amber from three quarters, red from
//! nine tenths; the tooltip gives the figures.

use egui::{Color32, Pos2, Response, Sense, Ui, Vec2};

use super::ICON_BUTTON;
use crate::theme::mix;

/// The share of the window from which the meter warns, and from which it alarms.
pub const METER_WARN: f32 = 0.75;
pub const METER_ALARM: f32 = 0.90;

/// The ring's tone at `share` of the window: `(weak, warning, error)` picked by the floors.
pub fn meter_tone(share: f32, (weak, warning, error): (Color32, Color32, Color32)) -> Color32 {
    if share >= METER_ALARM {
        error
    } else if share >= METER_WARN {
        warning
    } else {
        weak
    }
}

/// The capsule's size.
const CAPSULE: Vec2 = Vec2::new(36.0, 6.0);

/// A small capsule filled from the left to `share` (`0` to `1`) in its tone over a faint
/// track, with `label` (`18k / 200k`) after it in the weak text: a gauge at rest, never an
/// open arc that reads as work in progress. With no `share` (the window is not known) only the
/// label shows, since an empty track would claim room. `tooltip` says the figures.
pub fn context_meter(
    ui: &mut Ui,
    share: Option<f32>,
    label: &str,
    available: f32,
    tones: (Color32, Color32, Color32),
    tooltip: &str,
) -> Response {
    let galley = super::label_galley(ui, label, super::SMALL, tones.0, f32::INFINITY);
    let gap = super::UNIT * 1.5;
    let capsule = if share.is_some() { CAPSULE.x } else { 0.0 };
    let gap = if label.is_empty() || share.is_none() {
        0.0
    } else {
        gap
    };
    let inline = capsule + gap + galley.size().x;
    let stacked = inline > available && share.is_some() && !label.is_empty();
    let width = if stacked {
        galley.size().x.max(capsule)
    } else {
        inline
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ICON_BUTTON), Sense::hover());
    if ui.is_rect_visible(rect)
        && let Some(share) = share
    {
        let share = share.clamp(0.0, 1.0);
        let tone = meter_tone(share, tones);
        let bar = egui::Rect::from_min_size(
            if stacked {
                Pos2::new(rect.left(), rect.bottom() - super::HAIRLINE * 2.0)
            } else {
                Pos2::new(rect.left(), rect.center().y - CAPSULE.y / 2.0)
            },
            if stacked {
                Vec2::new(width, super::HAIRLINE * 2.0)
            } else {
                CAPSULE
            },
        );
        let radius = egui::CornerRadius::same(3);
        let track = mix(ui.visuals().panel_fill, tones.0, 0.25);
        ui.painter().rect_filled(bar, radius, track);
        if share > 0.0 {
            // At least the capsule's height, so a little use still shows as a dot of fill.
            let filled = (bar.width() * share).max(bar.height());
            let fill = egui::Rect::from_min_size(bar.min, Vec2::new(filled, bar.height()));
            ui.painter().rect_filled(fill, radius, tone);
        }
        let pos = if stacked {
            Pos2::new(
                rect.left(),
                rect.center().y - galley.size().y / 2.0 - super::HAIRLINE,
            )
        } else {
            Pos2::new(bar.right() + gap, rect.center().y - galley.size().y / 2.0)
        };
        ui.painter().galley(pos, galley, tones.0);
    } else if ui.is_rect_visible(rect) {
        let pos = Pos2::new(rect.left(), rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, tones.0);
    }
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, tooltip));
    response.on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_warns_from_three_quarters_and_alarms_from_nine_tenths() {
        let tones = (Color32::GRAY, Color32::YELLOW, Color32::RED);
        assert_eq!(meter_tone(0.0, tones), Color32::GRAY);
        assert_eq!(meter_tone(METER_WARN - 0.01, tones), Color32::GRAY);
        assert_eq!(meter_tone(METER_WARN, tones), Color32::YELLOW);
        assert_eq!(meter_tone(METER_ALARM, tones), Color32::RED);
        assert_eq!(meter_tone(1.0, tones), Color32::RED);
    }
}
