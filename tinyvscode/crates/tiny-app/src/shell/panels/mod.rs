//! Drawing the window: the rail, the side bar, the editor area, the terminal panel, the
//! status bar and the dialogs. Layout follows the five containers VS Code users know.
//!
//! This file lays the containers out; each has a file beside it: `side` (the rail and the
//! side bar), `plugin` (plugin views), `status_bar`, `bottom` (the bottom panel's header and
//! Problems), `terminal` and `terminal_list` (the terminal panel), `tabs` and `editor_area`
//! (the editor area), `dialogs`, and `glyphs` (painted icons).

use eframe::egui::{self, Frame, RichText, Sense, Ui, Vec2};

use crate::app::{Action, App};
use tiny_ui::design;

mod bottom;
mod breadcrumbs;
mod chat_editor;
mod dialogs;
mod dnd_editor;
mod dnd_zones;
mod editor_area;
mod facts;
mod glyphs;
mod output;
mod plugin;
mod plugin_entry;
mod plugin_guardrails;
mod plugin_manager;
mod plugin_text;
mod plugin_widgets;
mod rail_settings;
mod right_panel;
mod side;
mod sizing;
mod status_bar;
mod tabs;
mod terminal;
mod terminal_actions;
mod terminal_list;

#[cfg(test)]
mod tests;

/// The key, in egui's memory, of a request from the Files title bar to close every folder of
/// the tree. The tree reads and clears it when it draws.
pub(crate) const COLLAPSE_TREE: &str = "files-collapse-all";

/// The shortcut of a command in the window `ctx`, as text, for a tooltip.
fn shortcut(ctx: &egui::Context, title: &str) -> String {
    crate::shell::commands::find(title)
        .map(|command| crate::shell::commands::Keymap::label_in(ctx, command))
        .unwrap_or_default()
}

/// A tooltip with the command's shortcut after it, when it has one.
fn with_shortcut(ctx: &egui::Context, text: &str, command: &str) -> String {
    match shortcut(ctx, command) {
        keys if keys.is_empty() => text.to_owned(),
        keys => format!("{text} ({keys})"),
    }
}

/// A small heading in capitals, as the side bar sections use.
pub(crate) fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(design::SMALL)
            .color(ui.visuals().weak_text_color()),
    );
}

/// Interactive section header row for a multi-root folder inside the Files view.
pub(super) fn heading_row(ui: &mut Ui, text: &str) -> egui::Response {
    let size = Vec2::new(ui.available_width(), design::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
    }
    let gal = design::label_galley(
        ui,
        &format!("{}  {}", tiny_ui::icons::EXPANDED, text.to_uppercase()),
        design::SMALL,
        ui.visuals().strong_text_color(),
        rect.width() - 2.0 * f32::from(design::PAD),
    );
    design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), gal);
    response
}

/// A menu entry that runs a command of the palette, with its shortcut at the right. Commands
/// another version may not have are left out.
fn menu_command(ui: &mut Ui, title: &str, label: &str, enabled: bool, actions: &mut Vec<Action>) {
    let Some(command) = crate::shell::commands::find(title) else {
        return;
    };
    let keys = crate::shell::commands::Keymap::label_in(ui.ctx(), command);
    if design::menu_item(ui, label, keys, enabled).clicked() {
        actions.push((command.action)());
    }
}

/// An item of the status bar: flat text that fills under the pointer, as high as the bar.
fn status_item(ui: &mut Ui, text: &str, color: egui::Color32, tooltip: &str) -> egui::Response {
    // A long branch name or plugin label is cut, so the items beside it keep their place; the
    // tooltip then carries the whole text.
    let galley = design::label_galley(ui, text, design::STATUS_TEXT, color, design::TAB_MAX);
    let cut = galley.elided;
    let width = galley.size().x + 2.0 * f32::from(design::PAD);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, design::ROW), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
    }
    design::focus_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
    if cut {
        response.on_hover_text(format!("{text}\n{tooltip}"))
    } else {
        response.on_hover_text(tooltip)
    }
}

/// A line of secondary text that wraps, for empty views and explanations.
fn note(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(design::SMALL)
                .color(ui.visuals().weak_text_color()),
        )
        .wrap(),
    );
}

impl App {
    pub(crate) fn panels(&mut self, ui: &mut Ui) {
        crate::shell::dnd::begin_frame(ui.ctx());
        let breadcrumb_before = self.breadcrumb_key();
        let (panel, background) = (self.theme.panel, self.theme.background);
        let panel_fill = panel;
        egui::Panel::top("top-bar")
            .resizable(false)
            .exact_size(crate::shell::top_bar::TOP_BAR_HEIGHT)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| self.top_bar(ui));
        // The status bar's place is kept now; its items are drawn after the editor, so they show
        // this frame's caret and text without asking for a second frame.
        let status_rect = egui::Panel::bottom("status-bar")
            .resizable(false)
            .exact_size(design::ROW)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| ui.max_rect())
            .inner;
        egui::Panel::left("rail")
            .resizable(false)
            .default_size(design::RAIL)
            .size_range(design::RAIL..=design::RAIL)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| self.rail(ui));
        self.layout_docks(ui, panel_fill);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(background))
            .show(ui, |ui| {
                // The design gallery is a development page: the shipped build leaves it out.
                #[cfg(any(test, feature = "scripted"))]
                if crate::shell::smoke::gallery_requested() {
                    return design::gallery::show(ui, &self.theme);
                }
                self.central(ui);
            });
        self.finish_dnd_frame(ui);
        let mut status = ui.new_child(egui::UiBuilder::new().max_rect(status_rect));
        self.status_bar(&mut status);
        if self.breadcrumb_key() != breadcrumb_before {
            ui.ctx().request_repaint();
        }
    }
}
