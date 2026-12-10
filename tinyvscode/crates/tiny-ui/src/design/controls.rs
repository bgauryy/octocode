//! Shared icon buttons, count pills, segments and buttons.

use egui::{Button, Color32, CornerRadius, Rect, Response, Sense, StrokeKind, Ui, Vec2, Widget};

use super::{BUTTON, ICON, ICON_BUTTON, RADIUS, SMALL, TEXT, UNIT, hover_fill, label_galley};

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
    // An enabled button rises a little under the pointer, over the micro-UI snap.
    let lift = super::motion::ease(
        ui,
        response.id.with("lift"),
        enabled && response.hovered(),
        super::motion::SNAP,
    );
    super::elevate(ui, rect, CornerRadius::same(RADIUS), lift);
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
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), chosen, text)
    });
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

/// Give a custom disclosure its name and expanded state without describing it as selected.
pub fn disclosure_info(ui: &Ui, response: &Response, title: &str, expanded: bool) {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), title));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.clear_selected();
        node.clear_toggled();
        node.set_expanded(expanded);
    });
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

    #[test]
    fn segments_announce_their_visible_name_and_toggle_state() {
        use egui::accesskit::Toggled;

        let ctx = crate::typeface::test_context();
        ctx.enable_accesskit();
        let output = ctx.run_ui(RawInput::default(), |ui| {
            segment(ui, "Unified", "Show a unified diff", true);
            segment(ui, "Split", "Show a side-by-side diff", false);
        });
        let tree = output
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("accessibility tree");
        for (name, toggled) in [("Unified", Toggled::True), ("Split", Toggled::False)] {
            let node = tree
                .nodes
                .iter()
                .map(|(_, node)| node)
                .find(|node| node.label() == Some(name))
                .expect("named segment");
            assert_eq!(node.role(), egui::Role::Button);
            assert_eq!(node.toggled(), Some(toggled));
        }
        output.drop_without_applying_deltas();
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
