//! The Settings page's frame, drawn with the shared design: a title row with its actions at
//! the right, a navigation column of list rows under small-capital group names, a full-height
//! divider, and rows for the entries of a section.

use egui::{Response, RichText, Sense, Ui, Vec2};

use tiny_ui::design;
use tiny_ui::icons;

/// The margin around the page.
pub(super) const PAGE_MARGIN: i8 = 16;
pub(super) use design::panel::note;

pub(super) fn header(ui: &mut Ui, actions: impl FnOnce(&mut Ui)) {
    let compact = ui.available_width() < design::DIALOG_WIDTH;
    design::panel::page_header(ui, "Settings", |ui| {
        if compact {
            let menu = design::toolbar::icon(ui, icons::MORE, "Settings actions");
            egui::Popup::menu(&menu).show(actions);
        } else {
            actions(ui);
        }
    });
}

/// A full-width line under the title row.
pub(super) fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, design::soft_line(ui));
}

/// The divider between the navigation and the section, from `top` to the page's bottom.
pub(super) fn divider(ui: &Ui, x: f32, top: f32) {
    ui.painter()
        .vline(x, top..=ui.max_rect().bottom(), design::soft_line(ui));
}

/// A group name of the navigation, in small capitals.
pub(super) fn group(ui: &mut Ui, name: &str) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), design::ROW), Sense::hover());
    let galley = design::label_galley(
        ui,
        &name.to_uppercase(),
        design::SMALL,
        ui.visuals().weak_text_color(),
        rect.width(),
    );
    design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
}

/// A section of the navigation: a list row, filled while `selected`.
pub(super) fn nav_row(ui: &mut Ui, name: &str, selected: bool, popup: bool) -> Response {
    let (rect, response) = design::list_row(ui, selected);
    response.widget_info(|| {
        if popup {
            egui::WidgetInfo::selected(egui::Role::MenuItemRadio, ui.is_enabled(), selected, name)
        } else {
            egui::WidgetInfo::labeled(egui::Role::Tab, ui.is_enabled(), name)
        }
    });
    if !popup {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_selected(selected);
        });
    }
    design::focus_ring(ui, &response);
    let color = if selected {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let pad = f32::from(design::PAD);
    let galley = design::label_galley(ui, name, design::TEXT, color, rect.width() - 2.0 * pad);
    design::paint_left(ui, rect, rect.left() + pad, galley);
    response
}

/// An entry of a section (a profile, a server, a credential): its name, a dimmer detail, and
/// a chevron at the right that says it opens. Returns whether it was clicked.
pub(super) fn entry_row(ui: &mut Ui, name: &str, detail: &str) -> bool {
    let (rect, response) = design::list_row(ui, false);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{name} {detail}"),
        )
    });
    design::focus_ring(ui, &response);
    let pad = f32::from(design::PAD);
    let weak = ui.visuals().weak_text_color();
    let chevron = design::label_galley(ui, icons::COLLAPSED, design::SMALL, weak, f32::INFINITY);
    let chevron_left = rect.right() - pad - chevron.size().x;
    design::paint_left(ui, rect, chevron_left, chevron);
    let mut content = rect;
    content.max.x = chevron_left - pad;
    design::panel::row_description(ui, content, name, detail);
    response.clicked()
}

/// The widest a form gets, so its fields do not stretch across a wide window.
pub(super) const FORM_WIDTH: f32 = 520.0;

/// Gives `ui` a form's measures: fields as wide as the form, controls as high as a dialog
/// button, and a little more room between rows than a list has.
pub(super) fn form_style(ui: &mut Ui) {
    // Short of the pane's edge, where the scroll bar floats over full-width fields.
    let width = (ui.available_width() - design::SCROLL_BAR - design::UNIT).clamp(0.0, FORM_WIDTH);
    ui.set_max_width(width);
    let spacing = ui.spacing_mut();
    spacing.item_spacing.y = 1.5 * design::UNIT;
    spacing.interact_size.y = design::BUTTON;
    // Short of the form's edge, where the scroll bar floats.
    spacing.text_edit_width = (width - design::SCROLL_BAR - 4.0 * design::UNIT).max(0.0);
}

/// A secondary button, dimmed and inert while `enabled` is false.
pub(super) fn button_if(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    // No child scope, so a wrapping row still wraps it.
    ui.add_enabled(enabled, |ui: &mut Ui| design::button(ui, text))
}

/// The caption above a field.
pub(super) fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(design::UNIT);
    ui.label(RichText::new(text).strong());
}
