//! Closing terminals and pumping output, titles, clipboard, and `OSC 8` links each frame.

use std::path::PathBuf;

use super::super::App;
use super::super::actions::BottomView;
use super::super::msg::Msg;

impl App {
    /// Ends a shell, asking first if it has a foreground process running.
    pub(crate) fn close_terminal(&mut self, index: usize) {
        let Some(tab) = self.terminals.get(index) else {
            return;
        };
        if crate::env("SMOKE").is_none()
            && tab.terminal.has_running_process()
            && let Some(proc_name) = tab.terminal.foreground_process()
        {
            self.confirm_close_terminal = Some((tab.id, proc_name.to_owned()));
            return;
        }
        self.force_close_terminal(index);
    }

    /// Terminates a shell immediately and removes its saved snapshot.
    pub(crate) fn force_close_terminal(&mut self, index: usize) {
        if index >= self.terminals.len() {
            return;
        }
        let was_active = self.active_terminal == index;
        let mut removed = self.terminals.remove(index);
        let closed_group = removed.group_id;
        removed.terminal.mark_kill_on_close();
        if let Some(store) = self.store.clone() {
            let id = removed.id;
            self.spawn(move || Msg::Quiet(store.remove_terminal_snapshot(id)));
        }
        match &mut self.renaming {
            Some((ren_idx, _)) if *ren_idx == index => self.renaming = None,
            Some((ren_idx, _)) if *ren_idx > index => *ren_idx -= 1,
            _ => {}
        }
        if self.terminals.is_empty() {
            self.active_terminal = 0;
            self.show_terminal = false;
        } else if was_active {
            let left_sibling = index.checked_sub(1).filter(|&i| {
                self.terminals
                    .get(i)
                    .is_some_and(|t| t.group_id == closed_group)
            });
            let right_sibling = (index < self.terminals.len())
                .then_some(index)
                .filter(|&i| self.terminals[i].group_id == closed_group);
            self.active_terminal = left_sibling
                .or(right_sibling)
                .or_else(|| {
                    self.terminals
                        .iter()
                        .position(|t| t.group_id == closed_group)
                })
                .unwrap_or_else(|| index.min(self.terminals.len() - 1));
            self.focus_terminal = self.show_terminal;
        } else {
            if self.active_terminal > index {
                self.active_terminal -= 1;
            }
            self.focus_terminal = self.show_terminal;
        }
    }

    /// Answers what every shell asked for since the last frame, hidden ones included, and
    /// drops the shells that have exited.
    pub(in crate::app) fn pump_terminals(&mut self) {
        let mut links = Vec::new();
        let active_group = self.terminals.get(self.active_terminal).map(|t| t.group_id);
        let panel_shows_terms = self.show_terminal && self.bottom_view == BottomView::Terminal;
        for index in (0..self.terminals.len()).rev() {
            let tab = &mut self.terminals[index];
            tab.terminal
                .set_visible(panel_shows_terms && Some(tab.group_id) == active_group);
            tab.terminal.pump(&self.theme.terminal);
            tab.title = tab
                .terminal
                .smart_title(tab.custom_title.as_deref(), &tab.fallback_title);
            if let Some(text) = tab.terminal.take_clipboard() {
                self.ctx.copy_text(text);
            }
            if let Some(uri) = tab.view.take_clicked_link() {
                links.push(uri);
            }
            if tab.terminal.exited() {
                self.force_close_terminal(index);
            }
        }
        for uri in links {
            if uri.starts_with("http://") || uri.starts_with("https://") {
                if let Err(err) = crate::shell::web::open_externally(&uri) {
                    self.notify(format!("could not open {uri}: {err}"), true);
                }
            } else if let Some(rest) = uri.strip_prefix("file://") {
                let path_str = rest
                    .strip_prefix("localhost/")
                    .map(|p| format!("/{p}"))
                    .or_else(|| rest.starts_with('/').then(|| rest.to_owned()));
                if let Some(p) = path_str {
                    let path = PathBuf::from(p);
                    if self.owning_root(&path).is_some() {
                        self.open_file_at(&path, None, true);
                    }
                }
            }
        }
    }
}
