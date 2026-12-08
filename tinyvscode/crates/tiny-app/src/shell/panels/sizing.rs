//! Workbench size budgets. Resizing the window changes the rendered size, while dragging a dock's
//! divider sets its preferred size.

use eframe::egui::{self, Color32, Frame, Panel, Rect, Sense, Ui};
use tiny_plugin::Placement;

use crate::app::App;
use crate::look::design;

const EDITOR_HEIGHT: f32 = 208.0;
const EDITOR_WIDTH: f32 = 248.0;
const SIDEBAR_MIN: f32 = 148.0;
const TERMINAL_MIN: f32 = 80.0;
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
                if input.consume_key(egui::Modifiers::NONE, decrease) {
                    -design::ROW
                } else if input.consume_key(egui::Modifiers::NONE, increase) {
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
    (saved.unwrap_or(260.0).clamp(TERMINAL_MIN, max), max)
}

impl App {
    pub(super) fn layout_docks(&mut self, ui: &mut Ui, fill: Color32) {
        let right = self.is_right_panel_open();
        let editor_w = if self.ui_state.split_tab.is_some() {
            2.0 * design::SPLIT_MIN_PANE + design::SPLIT_DIVIDER + 2.0 * f32::from(design::PAD)
        } else {
            EDITOR_WIDTH
        };
        self.layout_sidebar(ui, fill, right, editor_w);

        let plugin_bottom = self.show_plugin_bottom
            && self
                .plugins
                .iter()
                .any(|plugin| plugin.has_views(Placement::Bottom));
        self.layout_bottom(ui, fill, plugin_bottom);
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

    fn layout_right(&mut self, ui: &mut Ui, fill: Color32, editor_w: f32) -> f32 {
        let min = *design::PLUGIN_PANEL_WIDTH_RANGE.start();
        let max =
            (ui.available_width() - editor_w).clamp(min, *design::PLUGIN_PANEL_WIDTH_RANGE.end());
        let width = self
            .ui_state
            .preferred_right_panel_width
            .unwrap_or(design::PLUGIN_PANEL_WIDTH)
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

    fn layout_sidebar(&mut self, ui: &mut Ui, fill: Color32, right: bool, editor_w: f32) {
        let (target, max) = side_sizes(ui.available_width(), right, editor_w, self.side_width);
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

    fn layout_bottom(&mut self, ui: &mut Ui, fill: Color32, plugin_bottom: bool) {
        let available = ui.available_rect_before_wrap();
        let (target, normal_max) =
            bottom_sizes(available.height(), plugin_bottom, self.terminal_height);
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
mod tests {
    use super::*;

    #[test]
    fn both_visible_docks_leave_room_and_keep_dimensions_after_window_resize() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut app = App::for_test(
            temp.path().join("home"),
            temp.path().join("workspace"),
            false,
        );
        app.show_sidebar = true;
        app.show_terminal = true;
        app.show_agent_panel = true;
        app.side_width = Some(320.0);
        app.terminal_height = Some(260.0);
        app.ui_state.preferred_right_panel_width = Some(296.0);
        let ctx = crate::look::typeface::test_context();

        let mut layout = |width: f32, height: f32, expected: (f32, f32)| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    ui.add_space(crate::shell::top_bar::TOP_BAR_HEIGHT + design::ROW);
                    Panel::left("test-rail")
                        .exact_size(design::RAIL)
                        .show(ui, |_| ());
                    app.layout_docks(ui, app.theme.panel);
                    let editor = ui.available_rect_before_wrap();
                    assert!(editor.width() >= expected.0 - 1.0, "{editor:?}");
                    assert!(editor.height() >= expected.1 - 1.0, "{editor:?}");
                },
            );
            out.textures_delta.clear();
        };
        layout(640.0, 400.0, (EDITOR_WIDTH, EDITOR_HEIGHT));
        layout(1280.0, 840.0, (600.0, 500.0));
        assert_eq!(app.side_width, Some(320.0));
        assert_eq!(app.terminal_height, Some(260.0));
        assert!((app.ui_state.right_panel_width - 296.0).abs() < 1.0);
    }

    #[test]
    fn compact_terminal_reserves_editor_space_and_larger_window_restores_preference() {
        let body = 400.0 - crate::shell::top_bar::TOP_BAR_HEIGHT - design::ROW;
        let preferred = Some(260.0);
        let (compact, _) = bottom_sizes(body, false, preferred);
        assert!(body - compact >= EDITOR_HEIGHT);
        assert!(compact >= TERMINAL_MIN);
        assert!((bottom_sizes(800.0, false, preferred).0 - 260.0).abs() < 1.0);
    }

    #[test]
    fn compact_left_and_right_docks_share_width_without_erasing_preferences() {
        let available = 640.0 - design::RAIL;
        let right_min = *design::PLUGIN_PANEL_WIDTH_RANGE.start();
        let (compact, _) = side_sizes(available, true, EDITOR_WIDTH, Some(375.0));
        assert!(compact >= SIDEBAR_MIN);
        assert!(available - compact - right_min >= EDITOR_WIDTH);
        assert!((side_sizes(1200.0, true, EDITOR_WIDTH, Some(375.0)).0 - 375.0).abs() < 1.0);
    }
}
