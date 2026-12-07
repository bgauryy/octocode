//! Drawing the window: the rail, the side bar, the editor area, the terminal panel, the
//! status bar and the dialogs. Layout follows the five containers VS Code users know.
//!
//! This file lays the containers out; each has a file beside it: `side` (the rail and the
//! side bar), `plugin` (plugin views), `status_bar`, `bottom` (the bottom panel's header and
//! Problems), `terminal` and `terminal_list` (the terminal panel), `tabs` and `editor_area`
//! (the editor area), `dialogs`, and `glyphs` (painted icons).

use eframe::egui::{self, Frame, RichText, Sense, Ui, Vec2};
use tiny_plugin::Placement;

use crate::app::{Action, App};
use crate::look::design;

mod bottom;
mod dialogs;
mod editor_area;
mod glyphs;
mod plugin;
mod plugin_guardrails;
mod plugin_manager;
mod plugin_widgets;
mod side;
mod status_bar;
mod tabs;
mod terminal;
mod terminal_list;

#[cfg(test)]
mod tests;

/// The key, in egui's memory, of a request from the Files title bar to close every folder of
/// the tree. The tree reads and clears it when it draws.
pub(crate) const COLLAPSE_TREE: &str = "files-collapse-all";

/// The shortcut of a command, as text, for a tooltip.
fn shortcut(title: &str) -> String {
    crate::shell::commands::find(title)
        .and_then(|command| command.keys)
        .map(crate::shell::commands::Keys::label)
        .unwrap_or_default()
}

/// A tooltip with the command's shortcut after it, when it has one.
fn with_shortcut(text: &str, command: &str) -> String {
    match shortcut(command) {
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
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
    }
    let gal = design::label_galley(
        ui,
        &format!("{}  {}", crate::look::icons::EXPANDED, text.to_uppercase()),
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
    let keys = command
        .keys
        .map(crate::shell::commands::Keys::label)
        .unwrap_or_default();
    let item = egui::Button::new(label).shortcut_text(keys);
    if ui.add_enabled(enabled, item).clicked() {
        actions.push((command.action)());
    }
}

/// An item of the status bar: flat text that fills under the pointer, as high as the bar.
fn status_item(ui: &mut Ui, text: &str, color: egui::Color32, tooltip: &str) -> egui::Response {
    let galley = design::label_galley(ui, text, design::STATUS_TEXT, color, f32::INFINITY);
    let width = galley.size().x + 2.0 * f32::from(design::PAD);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, design::ROW), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, design::hover_fill(ui));
    }
    design::paint_left(ui, rect, rect.left() + f32::from(design::PAD), galley);
    response.on_hover_text(tooltip)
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
        let (panel, background) = (self.theme.panel, self.theme.background);
        let panel_fill = panel;
        egui::Panel::top("top-bar")
            .resizable(false)
            .exact_size(crate::shell::top_bar::TOP_BAR_HEIGHT)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("status-bar")
            .resizable(false)
            .exact_size(design::ROW)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("rail")
            .resizable(false)
            .default_size(design::RAIL)
            .size_range(design::RAIL..=design::RAIL)
            .frame(Frame::NONE.fill(panel))
            .show(ui, |ui| self.rail(ui));
        if self.show_sidebar {
            let side = egui::Panel::left("side-panel")
                .resizable(true)
                .default_size(self.side_width.unwrap_or(300.0))
                .size_range(200.0..=640.0)
                .frame(Frame::NONE.fill(panel))
                .show(ui, |ui| self.side_panel(ui));
            self.side_width = Some(side.response.rect.width());
        }
        if self.show_terminal {
            if self.terminal_maximized {
                let max_h = (ui.available_height() - 56.0).max(240.0);
                egui::Panel::bottom("terminal-panel-max")
                    .resizable(false)
                    .exact_size(max_h)
                    .frame(Frame::NONE.fill(panel))
                    .show(ui, |ui| self.terminal_panel(ui));
            } else {
                let terminal = egui::Panel::bottom("terminal-panel")
                    .resizable(true)
                    .default_size(self.terminal_height.unwrap_or(260.0))
                    .size_range(80.0..=900.0)
                    .frame(Frame::NONE.fill(panel))
                    .show(ui, |ui| self.terminal_panel(ui));
                self.terminal_height = Some(terminal.response.rect.height());
            }
        } else {
            self.terminal_focused = false;
        }
        for (placement, shown) in [
            (Placement::Bottom, self.show_plugin_bottom),
            (Placement::Right, self.show_plugin_right),
        ] {
            if !shown
                || !self
                    .plugins
                    .iter()
                    .any(|plugin| plugin.has_views(placement))
            {
                continue;
            }
            let panel = match placement {
                Placement::Right => egui::Panel::right("plugin-right-panel")
                    .default_size(design::PLUGIN_PANEL_WIDTH)
                    .size_range(design::PLUGIN_PANEL_WIDTH_RANGE),
                _ => egui::Panel::bottom("plugin-bottom-panel")
                    .default_size(design::PLUGIN_PANEL_HEIGHT)
                    .size_range(design::PLUGIN_PANEL_HEIGHT_RANGE),
            };
            panel
                .resizable(true)
                .frame(Frame::NONE.fill(panel_fill))
                .show(ui, |ui| self.plugin_panel(ui, placement));
        }
        if self.show_agent_panel {
            egui::Panel::right("agent-right-panel")
                .resizable(true)
                .default_size(design::PLUGIN_PANEL_WIDTH)
                .size_range(design::PLUGIN_PANEL_WIDTH_RANGE)
                .frame(Frame::NONE.fill(panel_fill))
                .show(ui, |ui| self.agent_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(background))
            .show(ui, |ui| self.central(ui));
    }
}
