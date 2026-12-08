//! Overflow actions for the terminal header, including session selection in compact layouts.

use eframe::egui::{self, Popup, ScrollArea, Ui};

use super::menu_command;
use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;

impl App {
    /// The `…` menu of the terminal actions.
    pub(super) fn terminal_more_menu(&mut self, ui: &mut Ui, show_sessions: bool) {
        let more = ui.add(IconButton::new(icons::MORE, "More terminal actions"));
        let show_list = self.show_terminal_list;
        let mut menu_actions = Vec::new();
        let mut selected = None;
        Popup::menu(&more).show(|ui| {
            ui.set_min_width(design::MENU_WIDTH);
            if show_sessions {
                self.terminal_session_menu(ui, &mut selected);
            }
            menu_command(
                ui,
                "Terminal: New Terminal",
                "New Terminal",
                true,
                &mut menu_actions,
            );
            menu_command(
                ui,
                "Terminal: Split Terminal",
                "Split Terminal",
                true,
                &mut menu_actions,
            );
            design::menu_separator(ui);
            menu_command(
                ui,
                "Terminal: Find in Terminal",
                "Find in Terminal",
                true,
                &mut menu_actions,
            );
            menu_command(
                ui,
                "Terminal: Clear Terminal",
                "Clear Terminal",
                true,
                &mut menu_actions,
            );
            menu_command(
                ui,
                "Terminal: Rename Terminal…",
                "Rename Terminal…",
                true,
                &mut menu_actions,
            );
            design::menu_separator(ui);
            let toggle_lbl = if show_list {
                "Hide Terminal List"
            } else {
                "Show Terminal List"
            };
            if design::menu_item(ui, toggle_lbl, String::new(), true).clicked() {
                menu_actions.push(Action::ToggleTerminalList);
            }
            menu_command(
                ui,
                "Terminal: Close Terminal",
                "Kill Terminal",
                true,
                &mut menu_actions,
            );
        });
        self.actions.extend(menu_actions);
        self.apply_terminal_tab_edits(selected, None, None);
    }
    fn terminal_session_menu(&self, ui: &mut Ui, selected: &mut Option<usize>) {
        design::submenu(ui, "Switch Terminal", |ui| {
            ScrollArea::vertical()
                .max_height(ui.ctx().content_rect().height() * 0.5)
                .show(ui, |ui| {
                    for (index, terminal) in self.terminals.iter().enumerate() {
                        if ui
                            .add(
                                egui::Button::selectable(
                                    index == self.active_terminal,
                                    &terminal.title,
                                )
                                .truncate(),
                            )
                            .on_hover_text(&terminal.title)
                            .clicked()
                        {
                            *selected = Some(index);
                            ui.close();
                        }
                    }
                });
        });
    }
}
