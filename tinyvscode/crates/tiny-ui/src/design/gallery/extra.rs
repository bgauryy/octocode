//! More specimens of the design gallery: menu entries, the pop-up frame and the states a
//! control shows without the pointer (keyboard focus, switched on).

use egui::{Frame, Margin, Sense, Ui, Vec2};

use super::super as design;
use crate::icons;
use crate::theme::Theme;

/// Every kind of menu entry, in the frame a menu opens in.
pub(super) fn menus(ui: &mut Ui) {
    super::section(ui, "Menu");
    super::state(ui, "sample-menu", (true, false), |ui, (wrap, minimap)| {
        floating(ui, |ui| {
            Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_width(design::MENU_WIDTH.min(ui.available_width()));
                egui::containers::menu::menu_style(ui.style_mut());
                if design::menu_item(ui, "Copy", "Cmd+C".to_owned(), true).clicked() {
                    ui.ctx().copy_text("Design System menu sample".to_owned());
                }
                design::menu_item(ui, "Paste", "Cmd+V".to_owned(), false);
                design::menu_separator(ui);
                for (name, key, choice) in [("Word Wrap", "Alt+Z", wrap), ("Minimap", "", minimap)]
                {
                    if ui
                        .add(design::menu_entry(name, key.to_owned(), *choice))
                        .clicked()
                    {
                        *choice = !*choice;
                    }
                }
            });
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
        super::state(ui, "overlay-choice", 0_usize, |ui, chosen| {
            design::tight(ui, |ui| {
                let mut cursor = None;
                for (index, (name, detail)) in [
                    ("Go to File", "Cmd+P"),
                    ("Show All Commands", "Cmd+Shift+P"),
                    ("Open Recent", "Ctrl+R"),
                ]
                .into_iter()
                .enumerate()
                {
                    let selected = index == *chosen;
                    let (rect, response) = design::list_row(ui, selected);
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
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            selected,
                            name,
                        )
                    });
                    if response.clicked() {
                        *chosen = index;
                    }
                    if response.has_focus() || (!selected && cursor.is_none()) {
                        cursor = Some(rect.y_range());
                    }
                }
                if let Some(ys) = cursor {
                    design::focus_outline(ui, ys.min..=ys.max);
                }
            });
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
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            design::RADIUS,
            design::focus_stroke(ui),
            egui::StrokeKind::Inside,
        );
        let ink = ui.visuals().text_color();
        let galley = design::label_galley(ui, icons::RELOAD, design::ICON, ink, f32::INFINITY);
        design::paint_centered(ui, rect.center(), galley, ink);
    });
}
