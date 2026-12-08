//! What the terminal's menus and commands do to its tabs.

use eframe::egui;

use super::App;
use super::actions::BottomView;
use super::terminals::TerminalDo;

impl App {
    /// What the terminal's menu and its tabs' menu do.
    pub(super) fn terminal_do(&mut self, what: TerminalDo) {
        match what {
            TerminalDo::Copy => {
                if let Some(tab) = self.terminals.get(self.active_terminal)
                    && let Some(text) = tab.terminal.selection_text()
                {
                    self.ctx.copy_text(text);
                    tab.terminal.clear_selection();
                }
            }
            TerminalDo::Paste => {
                // The pasted text arrives as the keyboard's paste would: to the terminal
                // with the focus.
                self.focus_terminal = true;
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            TerminalDo::SelectAll => {
                if let Some(tab) = self.terminals.get(self.active_terminal) {
                    tab.terminal.select_all();
                }
            }
            TerminalDo::Find => {
                if let Some(tab) = self.terminals.get_mut(self.active_terminal) {
                    self.show_terminal = true;
                    self.bottom_view = BottomView::Terminal;
                    tab.view.open_find();
                }
            }
            TerminalDo::Clear => {
                if let Some(tab) = self.terminals.get(self.active_terminal) {
                    tab.terminal.clear();
                }
            }
            TerminalDo::ClearAt(index) => {
                if let Some(tab) = self.terminals.get(index) {
                    tab.terminal.clear();
                }
            }
            TerminalDo::Split(index) => self.split_terminal(index),
            TerminalDo::Rename(index) => {
                if let Some(tab) = self.terminals.get(index) {
                    let seed = tab
                        .custom_title
                        .clone()
                        .unwrap_or_else(|| tab.title.clone());
                    self.renaming = Some((index, seed));
                }
            }
            TerminalDo::Close(index) => self.close_terminal(index),
            TerminalDo::CloseOthers(keep) => {
                for index in (0..self.terminals.len()).rev() {
                    if index != keep {
                        self.close_terminal(index);
                    }
                }
            }
        }
    }

    /// Starts renaming the terminal on show, seeded with its title.
    pub(super) fn rename_terminal(&mut self) {
        if let Some(tab) = self.terminals.get(self.active_terminal) {
            self.show_terminal = true;
            self.bottom_view = BottomView::Terminal;
            let seed = tab
                .custom_title
                .clone()
                .unwrap_or_else(|| tab.title.clone());
            self.renaming = Some((self.active_terminal, seed));
        }
    }

    pub(crate) fn hide_bottom_panel(&mut self) {
        self.show_terminal = false;
        self.focus_terminal = false;
        self.terminal_focused = false;
    }

    pub(super) fn toggle_terminal(&mut self) {
        if self.show_terminal && self.bottom_view != BottomView::Terminal {
            self.bottom_view = BottomView::Terminal;
            self.focus_terminal = true;
        } else {
            self.show_terminal = !self.show_terminal || !self.terminal_focused;
            self.focus_terminal = self.show_terminal;
        }
    }

    pub(super) fn toggle_maximize_terminal(&mut self) {
        self.show_terminal = true;
        self.terminal_maximized = !self.terminal_maximized;
        if self.bottom_view == BottomView::Terminal {
            self.focus_terminal = true;
        }
    }
}
