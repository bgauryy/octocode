//! Single-line toolbars for the chat editor and dock.

use egui::{Align, Layout, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, vec2};

use super::{ICON, PAD, RADIUS, TAB, TEXT, UNIT};

pub const TARGET: f32 = 6.0 * UNIT;
pub const GAP: f32 = UNIT;

fn row_ui(ui: &mut Ui) -> Ui {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TAB), Sense::hover());
    let inset = f32::from(PAD).min(rect.width() * 0.5);
    let inside = rect.shrink2(vec2(inset, 0.0));
    let mut bar = ui.new_child(
        UiBuilder::new()
            .max_rect(inside)
            .layout(Layout::left_to_right(Align::Center)),
    );
    bar.set_clip_rect(inside.intersect(ui.clip_rect()));
    bar.spacing_mut().item_spacing.x = GAP;
    bar
}

/// Reserve a toolbar row before laying out its children.
pub fn row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    contents(&mut row_ui(ui));
}

/// Lay out the trailing actions once and return the remaining space for a title or tabs.
pub(super) fn before_actions(
    ui: &mut Ui,
    rect: Rect,
    gap: f32,
    actions: impl FnOnce(&mut Ui),
) -> Rect {
    let mut end = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    end.set_clip_rect(rect.intersect(ui.clip_rect()));
    end.spacing_mut().item_spacing.x = gap;
    actions(&mut end);
    let mut leading = rect;
    leading.max.x = (end.min_rect().left() - gap).clamp(rect.left(), rect.right());
    leading
}

/// Reserve fixed actions on the right. The returned UI owns the space for scrollable tabs.
pub fn tab_row(ui: &mut Ui, actions: impl FnOnce(&mut Ui)) -> Ui {
    let mut bar = row_ui(ui);
    let rect = bar.max_rect();
    let leading = before_actions(&mut bar, rect, GAP, actions);
    let mut tabs = bar.new_child(UiBuilder::new().max_rect(leading));
    tabs.set_clip_rect(leading.intersect(bar.clip_rect()));
    tabs
}

/// Show all tabs in a horizontally scrollable strip bounded by the row's remaining width.
pub fn tabs(ui: &mut Ui, id: &'static str, contents: impl FnOnce(&mut Ui)) {
    crate::scroll::horizontal()
        .id_salt(id)
        .min_scrolled_width(0.0)
        .max_width(ui.available_width())
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.set_min_height(TAB);
            ui.horizontal_centered(contents);
        });
}

pub fn label_width(ui: &Ui, label: &str) -> f32 {
    let galley = super::label_galley(ui, label, TEXT, ui.visuals().text_color(), f32::INFINITY);
    (galley.size().x + 2.0 * UNIT).max(TARGET)
}

/// Shared hit target and optical center for icon, text and toggle controls.
/// A long profile name yields its space to the neighboring actions.
pub fn control(ui: &mut Ui, label: &str, tip: &str, on: bool, max_width: f32) -> Response {
    let single = label.chars().nth(1).is_none();
    let size = if single { ICON } else { TEXT };
    let color = if ui.is_enabled() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let galley = super::label_galley(ui, label, size, color, max_width - 2.0 * UNIT);
    let width = (galley.size().x + 2.0 * UNIT).clamp(TARGET, max_width.max(TARGET));
    let (rect, response) = ui.allocate_exact_size(vec2(width, TARGET), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
    if on || (enabled && response.hovered()) {
        let fill = if enabled && response.is_pointer_button_down_on() {
            ui.visuals().widgets.active.weak_bg_fill
        } else if enabled && response.hovered() {
            super::hover_fill(ui)
        } else {
            super::chosen_fill(ui)
        };
        ui.painter().rect_filled(rect, RADIUS, fill);
    }
    if galley.mesh_bounds.is_positive() {
        super::paint_centered(ui, rect.center(), galley, color);
    }
    super::focus_ring(ui, &response);
    if enabled {
        response.on_hover_text(tip)
    } else {
        response.on_disabled_hover_text(tip)
    }
}

pub fn icon(ui: &mut Ui, glyph: &str, tip: &str) -> Response {
    control(ui, glyph, tip, false, TARGET)
}

pub fn remaining(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let rect = Rect::from_min_max(ui.available_rect_before_wrap().min, ui.max_rect().max);
    let mut end = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    contents(&mut end);
}
