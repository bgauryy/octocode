//! The terminal panel: its header, the panes of the active split group side by side, the
//! terminal list at the right when there is room, and the gate shown instead of a shell in a
//! folder that is not trusted.

use eframe::egui::{self, CursorIcon, Pos2, Rect, RichText, Sense, Ui, UiBuilder};

use super::note;
use crate::app::{Action, App, BottomView};
use tiny_ui::design;

/// How renaming a terminal ended: Escape cancels; leaving the box keeps what it holds (an
/// empty name goes back to the automatic title).
pub(super) enum RenameEnd {
    Cancelled,
    Named(String),
}

impl App {
    pub(super) fn terminal_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let can_use_shells = !self.restricted || self.shell_allowed;
        let enough_width_for_sidebar = ui.available_width() >= 360.0;
        let show_sidebar_list = self.show_terminal_list && enough_width_for_sidebar;

        if self.bottom_view == BottomView::DebugConsole {
            self.bottom_panel_header(ui, can_use_shells, false);
            return self.debug_console(ui);
        }
        if self.bottom_view == BottomView::Problems {
            self.bottom_panel_header(ui, can_use_shells, false);
            return self.problems_panel_view(ui);
        }

        if !can_use_shells {
            self.bottom_panel_header(ui, false, false);
            return self.shell_gate(ui);
        }
        if self.terminals.is_empty() {
            self.new_terminal(None, None);
        }
        self.bottom_panel_header(ui, true, !show_sidebar_list);

        let body = ui.available_rect_before_wrap();
        let _ = ui.allocate_rect(body, Sense::hover());
        if body.height() <= 2.0 {
            return;
        }

        let viewport_rect = if show_sidebar_list {
            let max_list = (body.width() * 0.42).max(132.0);
            let mut list_w = self
                .terminal_list_width
                .unwrap_or(178.0)
                .clamp(132.0, max_list);
            let split_x = (body.right() - list_w).max(body.left() + 120.0);
            let drag_rect = Rect::from_min_max(
                Pos2::new(split_x - 3.0, body.top()),
                Pos2::new(split_x + 3.0, body.bottom()),
            );
            let drag_resp = ui.interact(
                drag_rect,
                egui::Id::unique("term-list-resize"),
                Sense::drag(),
            );
            if drag_resp.hovered() || drag_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if drag_resp.dragged()
                && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            {
                list_w = (body.right() - pos.x).clamp(132.0, max_list);
                self.terminal_list_width = Some(list_w);
            }
            let actual_split = (body.right() - list_w).max(body.left() + 120.0);
            let list_rect = Rect::from_min_max(Pos2::new(actual_split, body.top()), body.max);
            self.terminal_instance_list(ui, list_rect);
            ui.painter()
                .vline(actual_split - 0.5, body.y_range(), design::line(ui));
            Rect::from_min_max(body.min, Pos2::new(actual_split - 1.0, body.bottom()))
        } else {
            body
        };

        self.terminal_split_viewport(ui, viewport_rect);
    }

    /// Renders all terminals belonging to the active split group side by side inside `rect`.
    fn terminal_split_viewport(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(active_group) = self.terminals.get(self.active_terminal).map(|t| t.group_id)
        else {
            self.terminal_focused = false;
            return;
        };
        let pane_indices: Vec<usize> = self
            .terminals
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (t.group_id == active_group).then_some(i))
            .collect();
        if pane_indices.is_empty() {
            self.terminal_focused = false;
            return;
        }

        let grab = std::mem::take(&mut self.focus_terminal) && self.renaming.is_none();
        let pane_count = pane_indices.len();
        let pane_w = rect.width() / design::points(pane_count);
        let mut any_focused = false;
        let mut newly_focused_idx = None;
        let mut restart = None;

        for (slot, &term_idx) in pane_indices.iter().enumerate() {
            let left = rect.left() + design::points(slot) * pane_w;
            let right = if slot + 1 == pane_count {
                rect.right()
            } else {
                left + pane_w - 1.0
            };
            let pane_rect = Rect::from_min_max(
                Pos2::new(left, rect.top()),
                Pos2::new(right.max(left + 8.0), rect.bottom()),
            );
            let is_active_pane = term_idx == self.active_terminal;
            let mut pane_focused = false;
            if let Some(tab) = self.terminals.get_mut(term_idx) {
                let pane_id = tab.id;
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt(("term-pane", pane_id))
                        .max_rect(pane_rect),
                    |ui| {
                        if tab.terminal.disconnected()
                            && design::button(ui, "Start shell").clicked()
                        {
                            restart = Some(term_idx);
                        }
                        pane_focused = tab.view.show(
                            ui,
                            &mut tab.terminal,
                            grab && is_active_pane,
                            pane_count > 1,
                            &self.theme.terminal,
                        );
                    },
                );
            }
            if pane_focused {
                any_focused = true;
                if !is_active_pane {
                    newly_focused_idx = Some(term_idx);
                }
            }
            self.terminal_pane_drop_zone(ui, pane_rect, term_idx);
            if slot + 1 < pane_count {
                ui.painter()
                    .vline(right + 0.5, rect.y_range(), design::line(ui));
            }
        }
        if let Some(idx) = newly_focused_idx {
            self.active_terminal = idx;
        }
        if let Some(index) = restart {
            self.restart_terminal(index);
        }
        self.terminal_focused = any_focused;
    }

    pub(super) fn apply_terminal_tab_edits(
        &mut self,
        select: Option<usize>,
        close: Option<usize>,
        rename: Option<RenameEnd>,
    ) {
        if let Some(end) = rename {
            if let (Some((index, _)), RenameEnd::Named(name)) = (self.renaming.take(), end)
                && let Some(tab) = self.terminals.get_mut(index)
            {
                if name.is_empty() {
                    tab.custom_title = None;
                } else {
                    tab.custom_title = Some(name);
                }
                tab.title = tab
                    .terminal
                    .smart_title(tab.custom_title.as_deref(), &tab.fallback_title);
            }
            self.focus_terminal = true;
        }
        if let Some(index) = select {
            self.active_terminal = index;
            self.focus_terminal = true;
        }
        if let Some(index) = close {
            self.close_terminal(index);
        }
    }

    /// Shown in place of a shell in a folder that is not trusted.
    fn shell_gate(&mut self, ui: &mut Ui) {
        self.terminal_focused = false;
        ui.add_space(4.0 * design::UNIT);
        ui.vertical_centered(|ui| {
            ui.set_max_width(design::DIALOG_WIDTH);
            ui.spacing_mut().item_spacing.y = design::UNIT;
            ui.label(RichText::new("No shell is running in this folder").color(self.theme.text));
            note(
                ui,
                "A shell can run what the folder sets up for it, such as directory environment \
                 files and prompt scripts.",
            );
            ui.add_space(design::UNIT);
            ui.horizontal(|ui| {
                let label = "Trust this folder";
                let primary =
                    design::label_galley(ui, label, design::TEXT, self.theme.text, f32::INFINITY);
                let secondary = design::label_galley(
                    ui,
                    "Open a shell without trusting",
                    design::TEXT,
                    self.theme.text,
                    f32::INFINITY,
                );
                // Center the two buttons as a group.
                let group = primary.size().x + secondary.size().x + 9.0 * design::UNIT;
                ui.add_space(((ui.available_width() - group) / 2.0).max(0.0));
                if design::primary_button(ui, label, self.theme.on_accent(), 0.0).clicked() {
                    self.actions.push(Action::Trust(self.root.clone()));
                }
                if design::button(ui, "Open a shell without trusting").clicked() {
                    self.shell_allowed = true;
                }
            });
        });
    }
}
