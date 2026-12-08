//! The shared controls: icon buttons, title bars, count pills and buttons.

use eframe::egui::{
    Align, Button, Color32, CornerRadius, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, Widget,
};

use super::{
    BUTTON, ICON, ICON_BUTTON, PAD, PILL, PILL_HEIGHT, RADIUS, SMALL, TAB, TEXT, UNIT, hover_fill,
    label_galley, paint_left,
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
        let radius = CornerRadius::same(RADIUS);
        if on {
            let tint = crate::look::theme::mix(visuals.panel_fill, visuals.hyperlink_color, 0.25);
            ui.painter().rect_filled(rect, radius, tint);
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, visuals.hyperlink_color),
                StrokeKind::Inside,
            );
        } else if enabled && response.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, radius, visuals.widgets.active.weak_bg_fill);
        } else if enabled && response.hovered() {
            ui.painter().rect_filled(rect, radius, hover_fill(ui));
        }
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
    let galley = label_galley(
        ui,
        &count.to_string(),
        SMALL,
        visuals.text_color(),
        f32::INFINITY,
    );
    let width = (galley.size().x + 2.0 * UNIT).max(PILL_HEIGHT);
    let rect = Rect::from_min_max(
        Pos2::new(right - width, y - PILL_HEIGHT / 2.0),
        Pos2::new(right, y + PILL_HEIGHT / 2.0),
    );
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(PILL),
        visuals.widgets.inactive.bg_fill,
    );
    super::paint_centered(ui, rect.center(), galley, visuals.text_color());
    rect
}

/// The one primary action of a place (commit, trust, a dialog's answer): filled with the
/// accent. `text_color` is the color that reads on it ([`crate::look::theme::Theme::on_accent`]).
pub fn primary_button(ui: &mut Ui, text: &str, text_color: Color32, width: f32) -> Response {
    let accent = ui.visuals().hyperlink_color;
    filled_button(ui, text, (accent, text_color), width)
}

/// An answer that destroys work (discard, delete, kill): filled with the error color, so it
/// never looks like the safe choice.
pub fn danger_button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let fill = ui.visuals().error_fg_color;
    filled_button(
        ui,
        text,
        (fill, crate::look::theme::readable_on(fill)),
        width,
    )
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
        crate::look::theme::mix(visuals.panel_fill, visuals.text_color(), 0.12)
    } else if response.is_pointer_button_down_on() {
        crate::look::theme::mix(accent, text_color, 0.2)
    } else if response.hovered() {
        crate::look::theme::mix(accent, text_color, 0.1)
    } else {
        accent
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(RADIUS), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(RADIUS),
            Stroke::new(1.0, visuals.selection.stroke.color),
            StrokeKind::Outside,
        );
    }
    let color = if enabled {
        text_color
    } else {
        visuals.weak_text_color()
    };
    let pos = rect.center() - galley.size() / 2.0;
    ui.painter().galley(pos, galley, color);
    response
}

/// A secondary button, as high as a primary one.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    ui.add(Button::new(text).min_size(Vec2::new(0.0, BUTTON)))
}

/// The fill of the chosen one of a few choices side by side (the bottom panel's views, the
/// diff's Unified and Split): neutral, so the accent stays for actions and marks.
pub fn chosen_fill(ui: &Ui) -> Color32 {
    let visuals = ui.visuals();
    crate::look::theme::mix(visuals.panel_fill, visuals.text_color(), 0.13)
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
            Stroke::new(1.0, line),
            StrokeKind::Inside,
        );
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, weak);
        left = rect.left();
        cursor -= width + gap;
    }
    left
}
