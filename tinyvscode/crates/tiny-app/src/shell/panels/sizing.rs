//! Workbench size budgets. Resizing the window changes the rendered size, while dragging a dock's
//! divider sets its preferred size.

use eframe::egui::{self, Color32, Frame, Panel, Rect, Sense, Ui};
use tiny_core::plugin::Placement;

use crate::agent::AgentTab;
use crate::app::{App, Tab, ui_state::RightPanelFocus};
use tiny_ui::design;

const EDITOR_HEIGHT: f32 = 208.0;
const EDITOR_WIDTH: f32 = 248.0;
const SIDEBAR_MIN: f32 = 148.0;
const TERMINAL_MIN: f32 = 80.0;
const TERMINAL_DEFAULT: f32 = 260.0;
const SIDEBAR_MAX: f32 = 640.0;
const TERMINAL_MAX: f32 = 900.0;

#[derive(Clone, Copy)]
enum Dock {
    Side,
    Right,
    Bottom,
    PluginBottom,
}

impl Dock {
    fn desired_size(self, rect: Rect, pos: egui::Pos2) -> f32 {
        match self {
            Self::Side => pos.x - rect.left(),
            Self::Right => rect.right() - pos.x,
            Self::Bottom | Self::PluginBottom => rect.bottom() - pos.y,
        }
    }

    fn resize(self, ui: &mut Ui, rect: Rect, size: f32, limits: (f32, f32)) -> Option<f32> {
        let (id, label, edge) = match self {
            Self::Side => ("sidebar-divider", "Resize Primary Side Bar", rect.right()),
            Self::Right => ("right-divider", "Resize Secondary Side Bar", rect.left()),
            Self::Bottom => ("bottom-divider", "Resize Bottom Panel", rect.top()),
            Self::PluginBottom => ("plugin-bottom-divider", "Resize Plugin Panel", rect.top()),
        };
        let grip = (edge - 3.0)..=(edge + 3.0);
        let horizontal = matches!(self, Self::Side | Self::Right);
        let (divider, cursor, decrease, increase) = if horizontal {
            let (decrease, increase) = if matches!(self, Self::Side) {
                (egui::Key::ArrowLeft, egui::Key::ArrowRight)
            } else {
                (egui::Key::ArrowRight, egui::Key::ArrowLeft)
            };
            (
                Rect::from_x_y_ranges(grip, rect.y_range()),
                egui::CursorIcon::ResizeHorizontal,
                decrease,
                increase,
            )
        } else {
            (
                Rect::from_x_y_ranges(rect.x_range(), grip),
                egui::CursorIcon::ResizeVertical,
                egui::Key::ArrowDown,
                egui::Key::ArrowUp,
            )
        };
        if limits.1 <= limits.0 {
            return None;
        }
        let response = ui.interact(divider, ui.make_persistent_id(id), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(size), label));
        response.clone().on_hover_cursor(cursor);
        if response.hovered() || response.dragged() || response.has_focus() {
            ui.painter().rect_filled(
                divider.shrink(1.5),
                0.0,
                ui.visuals().selection.stroke.color,
            );
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(pos) = response.interact_pointer_pos()
        {
            return Some(self.desired_size(rect, pos).clamp(limits.0, limits.1));
        }
        let change = if response.has_focus() {
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: horizontal,
                        vertical_arrows: !horizontal,
                        ..Default::default()
                    },
                );
            });
            ui.input_mut(|input| {
                if tiny_ui::input::take_key(input, egui::Modifiers::NONE, decrease) {
                    -design::ROW
                } else if tiny_ui::input::take_key(input, egui::Modifiers::NONE, increase) {
                    design::ROW
                } else {
                    0.0
                }
            })
        } else {
            0.0
        };
        (change != 0.0).then(|| (size + change).clamp(limits.0, limits.1))
    }
}

fn side_sizes(available: f32, right: bool, editor: f32, saved: Option<f32>) -> (f32, f32) {
    let right_min = if right {
        *design::PLUGIN_PANEL_WIDTH_RANGE.start()
    } else {
        0.0
    };
    let max = (available - editor - right_min).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
    let preferred = saved.unwrap_or_else(|| (available * 0.4).min(300.0));
    (preferred.clamp(SIDEBAR_MIN, max), max)
}

fn bottom_sizes(available: f32, plugin_bottom: bool, saved: Option<f32>) -> (f32, f32) {
    let plugin_min = if plugin_bottom {
        *design::PLUGIN_PANEL_HEIGHT_RANGE.start()
    } else {
        0.0
    };
    let max = (available - EDITOR_HEIGHT - plugin_min).clamp(TERMINAL_MIN, TERMINAL_MAX);
    (
        saved.unwrap_or(TERMINAL_DEFAULT).clamp(TERMINAL_MIN, max),
        max,
    )
}

impl App {
    pub(super) fn layout_docks(&mut self, ui: &mut Ui, fill: Color32) {
        let right = self.is_right_panel_open();
        let editor_w = if self.ui_state.split_tab.is_some() {
            2.0 * design::SPLIT_MIN_PANE + design::SPLIT_DIVIDER + 2.0 * f32::from(design::PAD)
        } else {
            EDITOR_WIDTH
        };
        let chat_dock = right && self.show_agent_panel && self.chat_dock_active();
        let chat_editor = matches!(self.tabs.get(self.active_tab), Some(Tab::Chat))
            || self
                .ui_state
                .split_tab
                .is_some_and(|index| matches!(self.tabs.get(index), Some(Tab::Chat)));
        self.layout_sidebar(ui, fill, right, editor_w, chat_dock);

        let plugin_bottom = self.show_plugin_bottom
            && self
                .plugins
                .iter()
                .any(|plugin| plugin.has_views(Placement::Bottom));
        self.layout_bottom(ui, fill, plugin_bottom, chat_dock || chat_editor);
        if plugin_bottom {
            self.layout_plugin_bottom(ui, fill);
        }
        self.ui_state.right_panel_width = if right {
            self.layout_right(ui, fill, editor_w)
        } else {
            0.0
        };
    }

    fn layout_plugin_bottom(&mut self, ui: &mut Ui, fill: Color32) {
        let min = *design::PLUGIN_PANEL_HEIGHT_RANGE.start();
        let max = (ui.available_height() - EDITOR_HEIGHT)
            .clamp(min, *design::PLUGIN_PANEL_HEIGHT_RANGE.end());
        let height = self
            .ui_state
            .preferred_plugin_panel_height
            .unwrap_or(design::PLUGIN_PANEL_HEIGHT)
            .clamp(min, max);
        let panel = Panel::bottom("plugin-bottom-panel")
            .resizable(false)
            .exact_size(height)
            .frame(Frame::NONE.fill(fill))
            .show(ui, |ui| self.plugin_panel(ui, Placement::Bottom));
        if let Some(next) = Dock::PluginBottom.resize(ui, panel.response.rect, height, (min, max))
            && (height - next).abs() >= 0.5
        {
            self.ui_state.preferred_plugin_panel_height = Some(next);
            ui.ctx().request_repaint();
        }
    }

    fn chat_dock_active(&self) -> bool {
        self.agent.tab == AgentTab::Chat
            && self.ui_state.right_panel_focus == RightPanelFocus::Agent
    }

    fn layout_right(&mut self, ui: &mut Ui, fill: Color32, editor_w: f32) -> f32 {
        let min = *design::PLUGIN_PANEL_WIDTH_RANGE.start();
        let max =
            (ui.available_width() - editor_w).clamp(min, *design::PLUGIN_PANEL_WIDTH_RANGE.end());
        let width = self
            .ui_state
            .preferred_right_panel_width
            .unwrap_or_else(|| {
                if self.chat_dock_active() {
                    (ui.available_width() * 0.4).max(design::PLUGIN_PANEL_WIDTH)
                } else {
                    design::PLUGIN_PANEL_WIDTH
                }
            })
            .clamp(min, max);
        let panel = Panel::right("right-panel")
            .resizable(false)
            .exact_size(width)
            .frame(Frame::NONE.fill(fill))
            .show(ui, |ui| self.right_panel(ui));
        if let Some(next) = Dock::Right.resize(ui, panel.response.rect, width, (min, max))
            && (width - next).abs() >= 0.5
        {
            self.ui_state.preferred_right_panel_width = Some(next);
            ui.ctx().request_repaint();
        }
        panel.response.rect.width()
    }

    fn layout_sidebar(
        &mut self,
        ui: &mut Ui,
        fill: Color32,
        right: bool,
        editor_w: f32,
        chat_dock: bool,
    ) {
        let available = ui.available_width();
        let (mut target, max) = side_sizes(available, right, editor_w, self.side_width);
        if chat_dock && self.side_width.is_none() {
            // Reserve room for the chat before sizing the default file sidebar.
            let chat_width = self
                .ui_state
                .preferred_right_panel_width
                .unwrap_or(design::PLUGIN_PANEL_WIDTH);
            target = target.min((available - editor_w - chat_width).max(SIDEBAR_MIN));
        }
        let target = if self.show_sidebar { target } else { 0.0 };
        let width = self.ui_state.sidebar_spring.step(ui.ctx(), target).min(max);
        if width < 1.0 {
            return;
        }
        let panel = Panel::left("side-panel")
            .resizable(false)
            .exact_size(width)
            .frame(Frame::NONE.fill(fill))
            .show(ui, |ui| self.side_panel(ui));
        if self.show_sidebar
            && (width - target).abs() < 1.0
            && let Some(next) =
                Dock::Side.resize(ui, panel.response.rect, width, (SIDEBAR_MIN, max))
            && (width - next).abs() >= 0.5
        {
            self.side_width = Some(next);
            self.ui_state.sidebar_spring.snap(next);
            ui.ctx().request_repaint();
        }
    }

    fn layout_bottom(&mut self, ui: &mut Ui, fill: Color32, plugin_bottom: bool, chat: bool) {
        let available = ui.available_rect_before_wrap();
        let preferred = self
            .terminal_height
            .or_else(|| chat.then(|| (available.height() / 3.0).min(TERMINAL_DEFAULT)));
        let (target, normal_max) = bottom_sizes(available.height(), plugin_bottom, preferred);
        let max = if self.terminal_maximized {
            (available.height() - 56.0).max(TERMINAL_MIN)
        } else {
            normal_max
        };
        let target = if !self.show_terminal {
            0.0
        } else if self.terminal_maximized {
            max
        } else {
            target
        };
        let height = self
            .ui_state
            .terminal_spring
            .step(ui.ctx(), target)
            .min(max);
        if height < 1.0 {
            self.terminal_focused = false;
            return;
        }
        let panel = Panel::bottom("terminal-panel")
            .resizable(false)
            .exact_size(height)
            .frame(Frame::NONE.fill(fill))
            .show(ui, |ui| self.terminal_panel(ui));
        if self.show_terminal
            && !self.terminal_maximized
            && (height - target).abs() < 1.0
            && let Some(next) =
                Dock::Bottom.resize(ui, panel.response.rect, height, (TERMINAL_MIN, max))
            && (height - next).abs() >= 0.5
        {
            self.terminal_height = Some(next);
            self.ui_state.terminal_spring.snap(next);
            ui.ctx().request_repaint();
        }
        if !self.show_terminal {
            self.terminal_focused = false;
        }
    }
}

#[cfg(test)]
mod tests;
