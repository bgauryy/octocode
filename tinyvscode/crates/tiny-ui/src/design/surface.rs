//! Boxes and borders every view shares: hairlines, cards, pop-up frames and drop targets.
//!
//! A view asks for a surface here instead of composing a fill, a stroke and a radius itself,
//! so a card in the chat, on the welcome page and in a plugin view is the same card.

use egui::{Color32, Frame, Margin, Rect, Response, Stroke, StrokeKind, Style, Ui};

use super::{HAIRLINE, PAD, RADIUS, RADIUS_CARD, hover_fill, line_color, soft_line_color};
use crate::theme::{mix, tint};

/// How strongly a drop target is washed with the accent, at rest and under the pointer.
const DROP_WASH: u8 = 28;
const DROP_WASH_HOVER: u8 = 42;
/// The outline of a drop target: firmer than a hairline, so it reads while dragging.
const DROP_LINE: f32 = 1.5;

/// The hairline between two regions (a panel's edge, a card's border).
pub fn line(ui: &Ui) -> Stroke {
    Stroke::new(HAIRLINE, line_color(ui))
}

/// The hairline inside one surface (a form's rule, the halves of the command center).
pub fn soft_line(ui: &Ui) -> Stroke {
    Stroke::new(HAIRLINE, soft_line_color(ui))
}

/// The outline of whatever has the keyboard focus.
pub fn focus_stroke(ui: &Ui) -> Stroke {
    Stroke::new(HAIRLINE, ui.visuals().selection.stroke.color)
}

/// The fill of a box raised one step above its panel (a card, the composer, tool output).
pub fn raised_fill(ui: &Ui) -> Color32 {
    ui.visuals().faint_bg_color
}

/// The backdrop of a small control in its state: washed and outlined with the accent while
/// switched `on`, else the pressed or the hover fill of an enabled control under the pointer.
pub fn control_backdrop(ui: &Ui, rect: Rect, response: &Response, on: bool) {
    let visuals = ui.visuals();
    let accent = visuals.hyperlink_color;
    if on {
        let wash = mix(visuals.panel_fill, accent, 0.25);
        ui.painter().rect_filled(rect, RADIUS, wash);
        let outline = Stroke::new(HAIRLINE, accent);
        ui.painter()
            .rect_stroke(rect, RADIUS, outline, StrokeKind::Inside);
    } else if ui.is_enabled() && response.is_pointer_button_down_on() {
        let pressed = visuals.widgets.active.weak_bg_fill;
        ui.painter().rect_filled(rect, RADIUS, pressed);
    } else if ui.is_enabled() && response.hovered() {
        ui.painter().rect_filled(rect, RADIUS, hover_fill(ui));
    }
}

/// A card: a raised box with a hairline border and the panel padding inside (a permission
/// request, tool output, a workspace on the welcome page).
pub fn card(ui: &Ui) -> Frame {
    Frame::NONE
        .fill(raised_fill(ui))
        .stroke(line(ui))
        .corner_radius(RADIUS_CARD)
        .inner_margin(Margin::same(PAD))
}

/// A well: one subtle fill, no border, the control radius, a little padding (a tool's
/// request or result inside the conversation). Leaner than a [`card`]: it parts its text by
/// tone, not by a line.
pub fn well(ui: &Ui) -> Frame {
    Frame::NONE
        .fill(raised_fill(ui))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(PAD, PAD / 2))
}

/// The frame of a pop-up list or prompt: the window's fill, border and shadow with the panel
/// padding inside.
pub fn overlay_frame(style: &Style) -> Frame {
    Frame::window(style).inner_margin(Margin::same(PAD))
}

/// Marks `rect` as the place a drag would land: an accent outline, washed with the accent
/// when `filled` and more strongly when `hot` (the pointer is on it).
pub fn drop_target(ui: &Ui, rect: Rect, accent: Color32, filled: bool, hot: bool) {
    let fill = match (filled, hot) {
        (false, _) => Color32::TRANSPARENT,
        (true, false) => tint(accent, DROP_WASH),
        (true, true) => tint(accent, DROP_WASH_HOVER),
    };
    ui.painter().rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(DROP_LINE, accent),
        StrokeKind::Inside,
    );
}

/// The backdrop of an item on the rail of views under `rect`: a rounded wash of the accent
/// while `active`, the hover fill under the pointer. Returns the ink of its icon from
/// `(link, text, weak)`: the accent as text while active, the text under the pointer, the
/// weak text at rest.
pub fn rail_item(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    active: bool,
    (link, text, weak): (Color32, Color32, Color32),
) -> Color32 {
    let item = rect.shrink(1.5 * super::UNIT);
    let radius = super::RADIUS_LARGE;
    if active {
        ui.painter()
            .rect_filled(item, radius, super::selected_fill(ui));
        link
    } else if response.hovered() {
        ui.painter().rect_filled(item, radius, hover_fill(ui));
        text
    } else {
        weak
    }
}

/// A vertical rule in `tone` at `x` along `ys`: the left edge of disclosed content that
/// belongs to someone (the agent's reasoning hangs from a violet one).
pub fn tone_rule(ui: &Ui, x: f32, ys: egui::Rangef, tone: Color32) {
    ui.painter().vline(x, ys, Stroke::new(HAIRLINE, tone));
}
