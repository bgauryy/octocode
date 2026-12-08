//! The Settings page's frame, drawn with the shared design: a title row with its actions at
//! the right, a navigation column of list rows under small-capital group names, a full-height
//! divider, and rows for the entries of a section.

use egui::{Align, Layout, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};

use crate::look::design;
use crate::look::icons;

/// The margin around the page.
pub(super) const PAGE_MARGIN: i8 = 16;
/// The height of the title row: a dialog button with room around it.
const HEADER: f32 = design::BUTTON + 2.0 * design::UNIT;
/// The size of the page title.
const PAGE_TITLE: f32 = design::TITLE + 4.0;

/// The title row: "Settings" at the left and `actions` laid out right to left at the right
/// (add the rightmost first), all centered on one line.
pub(super) fn header(ui: &mut Ui, actions: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER), Sense::hover());
    let title = design::label_galley(
        ui,
        "Settings",
        PAGE_TITLE,
        ui.visuals().strong_text_color(),
        rect.width() / 2.0,
    );
    let title_end = rect.left() + title.size().x + 2.0 * design::UNIT;
    design::paint_left(ui, rect, rect.left(), title);
    let tools = Rect::from_min_max(Pos2::new(title_end, rect.top()), rect.max);
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(tools)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0 * design::UNIT;
            if rect.width() < design::DIALOG_WIDTH {
                let menu = design::toolbar::icon(ui, icons::MORE, "Settings actions");
                egui::Popup::menu(&menu).show(actions);
            } else {
                actions(ui);
            }
        },
    );
}

/// A line of secondary text: the status under the title, a section's description.
pub(super) fn note(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(design::SMALL)
            .line_height(Some(design::SMALL_LINE))
            .color(ui.visuals().weak_text_color()),
    );
}

/// A full-width line under the title row.
pub(super) fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, design::soft_line_color(ui)),
    );
}

/// The divider between the navigation and the section, from `top` to the page's bottom.
pub(super) fn divider(ui: &Ui, x: f32, top: f32) {
    ui.painter().vline(
        x,
        top..=ui.max_rect().bottom(),
        Stroke::new(1.0, design::soft_line_color(ui)),
    );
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
    let job = design::row_text(ui, &[(name, ui.visuals().text_color()), (detail, weak)]);
    let galley = design::one_line(ui, job, chevron_left - rect.left() - 3.0 * pad);
    design::paint_left(ui, rect, rect.left() + pad, galley);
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

/// The caption above a field.
pub(super) fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(design::UNIT);
    ui.label(RichText::new(text).strong());
}
