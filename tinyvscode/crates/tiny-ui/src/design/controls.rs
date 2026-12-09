//! The shared controls: icon buttons, title bars, count pills and buttons.

use egui::{
    Align, Button, Color32, CornerRadius, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, Widget,
};

use super::{
    BUTTON, ICON, ICON_BUTTON, PAD, RADIUS, SMALL, TAB, TEXT, UNIT, hover_fill, label_galley,
    paint_left,
};

/// A small frameless button with a glyph or a short word, and a tooltip. `on` draws it as a
/// toggle that is switched on (the search options).
pub struct IconButton<'a> {
    glyph: &'a str,
    tooltip: &'a str,
    size: f32,
    on: Option<bool>,
}

impl<'a> IconButton<'a> {
    pub fn new(glyph: &'a str, tooltip: &'a str) -> Self {
        Self {
            glyph,
            tooltip,
            size: ICON,
            on: None,
        }
    }

    /// A toggle: drawn with the accent while `on`.
    pub fn toggle(glyph: &'a str, tooltip: &'a str, on: bool) -> Self {
        Self {
            size: SMALL,
            on: Some(on),
            ..Self::new(glyph, tooltip)
        }
    }

    /// The glyph at another text size.
    #[must_use]
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let visuals = ui.visuals().clone();
        let enabled = ui.is_enabled();
        let on = self.on == Some(true);
        let color = if !enabled {
            visuals.weak_text_color()
        } else if on {
            visuals.text_color()
        } else if self.on.is_some() {
            visuals.weak_text_color()
        } else {
            visuals.text_color()
        };
        let galley = label_galley(ui, self.glyph, self.size, color, f32::INFINITY);
        let width = (galley.size().x + 1.5 * UNIT).max(ICON_BUTTON);
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, ICON_BUTTON), Sense::click());
        super::control_backdrop(ui, rect, &response, on);
        if galley.mesh_bounds.is_positive() {
            super::paint_centered(ui, rect.center(), galley, color);
        }
        response.widget_info(|| match self.on {
            Some(selected) => {
                egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, self.tooltip)
            }
            None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, self.tooltip),
        });
        super::focus_ring(ui, &response);
        if self.tooltip.is_empty() {
            response
        } else if enabled {
            response.on_hover_text(self.tooltip)
        } else {
            response.on_disabled_hover_text(self.tooltip)
        }
    }
}

/// The title row of a view or panel: its name in small capitals at the left, and at the
/// right whatever `toolbar` adds, laid out right to left (put the most used action first).
/// Both ends keep the panel padding, so the title and its last button line up with the boxes,
/// counts and columns of the view below.
pub fn title_bar(ui: &mut Ui, title: &str, toolbar: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(ui.available_width(), TAB);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let pad = f32::from(PAD);
    let left = rect.left() + pad;
    let galley = label_galley(
        ui,
        &title.to_uppercase(),
        SMALL,
        ui.visuals().text_color(),
        rect.width() / 2.0,
    );
    paint_left(ui, rect, left, galley);
    let tools = Rect::from_min_max(
        Pos2::new(rect.center().x, rect.top()),
        Pos2::new(rect.right() - pad, rect.bottom()),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(tools)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = UNIT / 2.0;
            toolbar(ui);
        },
    );
}

/// Paints a count in a rounded pill whose right edge is at `right`, centered on `y`.
/// Returns the pill's rectangle, so buttons can go to its left.
pub fn pill(ui: &Ui, right: f32, y: f32, count: usize) -> Rect {
    let visuals = ui.visuals();
    super::count_badge(
        ui,
        right,
        y,
        (&count.to_string(), SMALL),
        (visuals.widgets.inactive.bg_fill, visuals.text_color()),
        None,
    )
}

/// The one primary action of a place (commit, trust, a dialog's answer): filled with the
/// accent. `text_color` is the color that reads on it ([`crate::theme::Theme::on_accent`]).
pub fn primary_button(ui: &mut Ui, text: &str, text_color: Color32, width: f32) -> Response {
    let accent = ui.visuals().hyperlink_color;
    filled_button(ui, text, (accent, text_color), width)
}

/// An answer that destroys work (discard, delete, kill): filled with the error color, so it
/// never looks like the safe choice.
pub fn danger_button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let fill = ui.visuals().error_fg_color;
    filled_button(ui, text, (fill, crate::theme::readable_on(fill)), width)
}

fn filled_button(
    ui: &mut Ui,
    text: &str,
    (accent, text_color): (Color32, Color32),
    width: f32,
) -> Response {
    let visuals = ui.visuals().clone();
    let enabled = ui.is_enabled();
    let galley = label_galley(ui, text, TEXT, text_color, f32::INFINITY);
    let width = width.max(galley.size().x + 4.0 * UNIT);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, BUTTON), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    // Disabled is neutral, not a faded accent: a pale accent leaves a light label unreadable
    // on light themes.
    let fill = if !enabled {
        crate::theme::mix(visuals.panel_fill, visuals.text_color(), 0.12)
    } else if response.is_pointer_button_down_on() {
        crate::theme::mix(accent, text_color, 0.2)
    } else if response.hovered() {
        crate::theme::mix(accent, text_color, 0.1)
    } else {
        accent
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(RADIUS),
            super::focus_stroke(ui),
            StrokeKind::Outside,
        );
    }
    // A disabled `Ui` already fades what is painted in it: the label starts from the full
    // text color, or it would be dimmed twice and vanish into the fill.
    let color = if enabled {
        text_color
    } else {
        visuals.text_color()
    };
    let pos = rect.center() - galley.size() / 2.0;
    // The galley was laid out in the ink that reads on the fill: a disabled button has
    // another fill, so its label is painted over in the color that reads there.
    ui.painter()
        .galley_with_override_text_color(pos, galley, color);
    response
}

/// A secondary button, as high as a primary one.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).min_size(Vec2::new(0.0, BUTTON)))
}

/// The fill of the chosen one of a few choices side by side (the bottom panel's views, the
/// diff's Unified and Split): neutral, so the accent stays for actions and marks. It is the
/// fill of a pressed control, a step stronger than the hover fill: a chosen item stays
/// pressed, and one of the others under the pointer does not look chosen too.
pub fn chosen_fill(ui: &Ui) -> Color32 {
    ui.visuals().widgets.active.weak_bg_fill
}

/// One of a few choices side by side, as a word: filled while `chosen`, dimmer otherwise.
pub fn segment(ui: &mut Ui, text: &str, tooltip: &str, chosen: bool) -> Response {
    let visuals = ui.visuals().clone();
    let color = if chosen {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    let galley = label_galley(ui, text, SMALL, color, f32::INFINITY);
    let size = Vec2::new(galley.size().x + 3.0 * UNIT, ICON_BUTTON);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let radius = CornerRadius::same(RADIUS);
    if chosen {
        ui.painter().rect_filled(rect, radius, chosen_fill(ui));
    } else if response.hovered() {
        ui.painter().rect_filled(rect, radius, hover_fill(ui));
    }
    let pos = rect.center() - galley.size() / 2.0;
    ui.painter().galley(pos, galley, color);
    super::focus_ring(ui, &response);
    response.on_hover_text(tooltip)
}

/// The side of a keycap and the gap between two.
const KEYCAP: f32 = 18.0;

/// Paints a shortcut (`Cmd+Shift+P`) as keycaps, one per key, ending at `right` and centered
/// on `y`, when the complete shortcut fits. Returns the left edge of the first painted cap.
pub fn keycaps(ui: &Ui, right: f32, y: f32, max_width: f32, keys: &str) -> f32 {
    let visuals = ui.visuals();
    let (weak, line) = (
        visuals.weak_text_color(),
        visuals.widgets.noninteractive.bg_stroke.color,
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
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(RADIUS),
            Stroke::new(super::HAIRLINE, line),
            StrokeKind::Inside,
        );
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, weak);
        left = rect.left();
        cursor -= width + gap;
    }
    left
}

#[cfg(test)]
mod tests {
    use egui::{RawInput, Shape};

    use super::*;
    use crate::theme::{TEXT_CONTRAST, Theme, contrast};

    /// One of a few choices under the pointer must not look like the chosen one: the chosen
    /// fill stands out from the panel more than the hover fill does, and the text of the
    /// theme still reads on it.
    #[test]
    fn a_chosen_item_is_told_from_a_hovered_one() {
        for theme in [Theme::dark(), Theme::light()] {
            let ctx = crate::typeface::test_context();
            ctx.set_visuals(theme.visuals());
            let output = ctx.run_ui(RawInput::default(), |ui| {
                let (hover, chosen) = (hover_fill(ui), chosen_fill(ui));
                let panel = ui.visuals().panel_fill;
                let name = &theme.name;
                assert!(
                    contrast(chosen, panel) > contrast(hover, panel) + 0.1,
                    "{name}: chosen {chosen:?} is not told from hover {hover:?}"
                );
                assert!(contrast(theme.text, chosen) >= TEXT_CONTRAST, "{name}");
            });
            output.drop_without_applying_deltas();
        }
    }

    /// A disabled filled button swaps its accent for a neutral fill; its label must follow.
    #[test]
    fn a_disabled_filled_button_keeps_a_readable_label() {
        for theme in [Theme::dark(), Theme::light()] {
            let ctx = crate::typeface::test_context();
            ctx.set_visuals(theme.visuals());
            let output = ctx.run_ui(RawInput::default(), |ui| {
                ui.add_enabled_ui(false, |ui| {
                    primary_button(ui, "Commit", theme.on_accent(), 0.0);
                    danger_button(ui, "Discard", 0.0);
                });
            });
            // What reaches the screen: each color as painted, laid over what is under it.
            let over = |top: Color32, under: Color32| {
                let keep = 1.0 - f32::from(top.a()) / 255.0;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a channel times a share in 0..=1 stays in 0..=255"
                )]
                let channel = |t: u8, u: u8| t.saturating_add((f32::from(u) * keep) as u8);
                Color32::from_rgb(
                    channel(top.r(), under.r()),
                    channel(top.g(), under.g()),
                    channel(top.b(), under.b()),
                )
            };
            let fills: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Rect(rect) => Some(over(rect.fill, theme.panel)),
                    _ => None,
                })
                .collect();
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(text) => text.override_text_color,
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            assert_eq!((labels.len(), fills.len()), (2, 2), "{}", theme.name);
            for (ink, fill) in labels.into_iter().zip(fills) {
                // Disabled text is exempt from the text floor, but it must stay legible.
                let ink = over(ink, fill);
                assert!(
                    contrast(ink, fill) >= TEXT_CONTRAST / 2.0,
                    "{}: {ink:?} on {fill:?}",
                    theme.name
                );
            }
        }
    }
}
