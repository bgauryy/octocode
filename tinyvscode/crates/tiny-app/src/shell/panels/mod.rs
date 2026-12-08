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
mod breadcrumbs;
mod dialogs;
mod dnd_editor;
mod dnd_zones;
mod editor_area;
mod facts;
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
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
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
        crate::shell::dnd::begin_frame(ui.ctx());
        let caret_before = self.caret_key();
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
        let side_target = if self.show_sidebar {
            self.side_width.unwrap_or(300.0)
        } else {
            0.0
        };
        let side_anim = self.ui_state.sidebar_spring.step(ui.ctx(), side_target);
        if self.show_sidebar || side_anim > 1.0 {
            let side = if self.show_sidebar && (side_anim - side_target).abs() < 1.0 {
                egui::Panel::left("side-panel")
                    .resizable(true)
                    .default_size(side_target)
                    .size_range(200.0..=640.0)
            } else {
                egui::Panel::left("side-panel")
                    .resizable(false)
                    .exact_size(side_anim.max(1.0))
            };
            let shown = side
                .frame(Frame::NONE.fill(panel))
                .show(ui, |ui| self.side_panel(ui));
            if self.show_sidebar && (side_anim - side_target).abs() < 1.0 {
                let w = shown.response.rect.width();
                self.side_width = Some(w);
                self.ui_state.sidebar_spring.snap(w);
            }
        }
        let term_target = if !self.show_terminal {
            0.0
        } else if self.terminal_maximized {
            (ui.available_height() - 56.0).max(240.0)
        } else {
            self.terminal_height.unwrap_or(260.0)
        };
        let term_anim = self.ui_state.terminal_spring.step(ui.ctx(), term_target);
        if self.show_terminal || term_anim > 1.0 {
            if self.terminal_maximized
                || !self.show_terminal
                || (term_anim - term_target).abs() >= 1.0
            {
                egui::Panel::bottom("terminal-panel-max")
                    .resizable(false)
                    .exact_size(term_anim.max(1.0))
                    .frame(Frame::NONE.fill(panel))
                    .show(ui, |ui| self.terminal_panel(ui));
            } else {
                let terminal = egui::Panel::bottom("terminal-panel")
                    .resizable(true)
                    .default_size(term_target)
                    .size_range(80.0..=900.0)
                    .frame(Frame::NONE.fill(panel))
                    .show(ui, |ui| self.terminal_panel(ui));
                let h = terminal.response.rect.height();
                self.terminal_height = Some(h);
                self.ui_state.terminal_spring.snap(h);
            }
            if !self.show_terminal {
                self.terminal_focused = false;
            }
        } else {
            self.terminal_focused = false;
        }
        self.plugin_and_agent_panels(ui, panel_fill);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(background))
            .show(ui, |ui| self.central(ui));
        self.finish_dnd_frame(ui);
        // The status bar was drawn before the editor moved its caret or changed its text.
        if self.caret_key() != caret_before {
            ui.ctx().request_repaint();
        }
    }

    fn plugin_and_agent_panels(&mut self, ui: &mut Ui, panel_fill: egui::Color32) {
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
    }
}
