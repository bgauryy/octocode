//! More specimens of the design gallery: menu entries, the pop-up frame and the states a
//! control shows without the pointer (keyboard focus, switched on).

use egui::{Frame, Margin, Sense, Ui, Vec2};

use super::super::{self as design, IconButton};
use crate::icons;
use crate::theme::Theme;

/// Every kind of menu entry, in the frame a menu opens in.
pub(super) fn menus(ui: &mut Ui) {
    super::section(ui, "Menu");
    floating(ui, |ui| {
        Frame::menu(ui.style()).show(ui, |ui| {
            ui.set_width(design::MENU_WIDTH.min(ui.available_width()));
            egui::containers::menu::menu_style(ui.style_mut());
            design::menu_item(ui, "Copy", "Cmd+C".to_owned(), true);
            design::menu_item(ui, "Paste", "Cmd+V".to_owned(), false);
            design::menu_separator(ui);
            ui.add(design::menu_entry("Word Wrap", "Alt+Z".to_owned(), true));
            ui.add(design::menu_entry("Minimap", String::new(), false));
        });
    });
}

/// Room around a floating frame for its shadow, which is drawn outside the frame.
fn floating(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .inner_margin(Margin::symmetric(2 * design::PAD, design::PAD))
        .show(ui, add);
}

/// The frame of a pop-up list with its rows: one chosen, one under the keyboard cursor.
pub(super) fn overlay(ui: &mut Ui, theme: &Theme) {
    super::section(ui, "Pop-up list");
    floating(ui, |ui| rows_in_overlay(ui, theme));
}

fn rows_in_overlay(ui: &mut Ui, theme: &Theme) {
    design::overlay_frame(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        design::tight(ui, |ui| {
            let mut cursor = None;
            for (name, detail, selected) in [
                ("Go to File", "Cmd+P", true),
                ("Show All Commands", "Cmd+Shift+P", false),
                ("Open Recent", "Ctrl+R", false),
            ] {
                let (rect, _) = design::list_row(ui, selected);
                let text = design::row_text(ui, &[(name, theme.text)]);
                let galley = design::one_line(ui, text, rect.width() / 2.0);
                design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
                design::keycaps(
                    ui,
                    rect.right(),
                    rect.center().y,
                    rect.width() / 2.0,
                    detail,
                );
                if !selected && cursor.is_none() {
                    cursor = Some(rect.y_range());
                }
            }
            if let Some(ys) = cursor {
                design::focus_outline(ui, ys.min..=ys.max);
            }
        });
    });
}

/// What a small control shows by itself: switched on, and with the keyboard focus.
pub(super) fn states(ui: &mut Ui) {
    super::section(ui, "States");
    ui.horizontal(|ui| {
        let size = Vec2::splat(design::BUTTON);
        for on in [false, true] {
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            design::control_backdrop(ui, rect, &response, on);
            let ink = ui.visuals().text_color();
            let galley = design::label_galley(ui, icons::SEARCH, design::ICON, ink, f32::INFINITY);
            design::paint_centered(ui, rect.center(), galley, ink);
        }
        let focused = ui.add(IconButton::new(icons::RELOAD, ""));
        ui.painter().rect_stroke(
            focused.rect.shrink(0.5),
            design::RADIUS,
            design::focus_stroke(ui),
            egui::StrokeKind::Inside,
        );
    });
}
