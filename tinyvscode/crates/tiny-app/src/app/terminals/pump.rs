//! Closing terminals and pumping output, titles, clipboard, and `OSC 8` links each frame.

use super::super::App;
use super::super::actions::BottomView;
use super::super::msg::Msg;

impl App {
    /// Ends a shell, asking first if it has a foreground process running.
    pub(crate) fn close_terminal(&mut self, index: usize) {
        let Some(tab) = self.terminals.get(index) else {
            return;
        };
        if tiny_core::app_env("SMOKE").is_none()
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
        let daemon_id = removed.terminal.daemon_id();
        let tab_id = removed.id;
        removed.terminal.mark_kill_on_close();
        if let Some(store) = self.store.clone() {
            self.spawn(move || {
                let first = store.remove_terminal_snapshot(tab_id);
                let second = match daemon_id {
                    Some(did) if did != tab_id => store.remove_terminal_snapshot(did),
                    _ => Ok(()),
                };
                Msg::Quiet(first.and(second))
            });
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
        let palette = crate::terminal::ansi_palette(&self.theme.terminal);
        for index in (0..self.terminals.len()).rev() {
            let tab = &mut self.terminals[index];
            tab.terminal
                .set_visible(panel_shows_terms && Some(tab.group_id) == active_group);
            let changed = tab.terminal.pump(&palette);
            if changed {
                let next_title = tab
                    .terminal
                    .smart_title(tab.custom_title.as_deref(), &tab.fallback_title);
                if tab.title != next_title {
                    tab.title = next_title;
                }
                if let Some(text) = tab.terminal.take_clipboard() {
                    self.ctx.copy_text(text);
                }
            }
            if let Some(uri) = tab.view.take_clicked_link() {
                links.push(uri);
            }
            let spawn_err = tab.terminal.take_spawn_error();
            let exited = tab.terminal.exited();
            if let Some(err) = spawn_err {
                self.notify(err, true);
            }
            if exited {
                self.force_close_terminal(index);
            }
        }
        for uri in links {
            if uri.starts_with("http://") || uri.starts_with("https://") {
                if let Err(err) = crate::shell::web::open_externally(&uri) {
                    self.notify(format!("could not open {uri}: {err}"), true);
                }
            } else if let Some(path) = tiny_core::lsp::path_of(&uri)
                && self.owning_root(&path).is_some()
            {
                self.open_file_at(&path, None, true);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::{Duration, Instant};

    use crate::app::App;
    use crate::terminal::daemon;

    #[test]
    fn closing_daemon_backed_tab_removes_snapshot_saved_under_daemon_id() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-pump-tests");
        let _ = std::fs::create_dir_all(&base);
        let tmp = tempfile::TempDir::new_in(base).unwrap();
        let home = tmp.path().join("home");
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&ws).unwrap();

        let _daemon =
            daemon::in_process::InProcessDaemon::start(daemon::socket_path(&home)).unwrap();

        let mut app = App::for_test(home.clone(), ws.clone(), true);
        app.new_terminal_persistent(&ws, None, None, None, None, None, None);
        assert_eq!(app.terminals.len(), 1);
        let dl = Instant::now() + Duration::from_secs(5);
        while app.terminals[0].terminal.daemon_id().is_none() {
            app.pump_terminals();
            assert!(Instant::now() < dl, "daemon_id never assigned");
            std::thread::sleep(Duration::from_millis(10));
        }
        let tab_id = app.terminals[0].id;
        let daemon_id = app.terminals[0].terminal.daemon_id().unwrap();
        assert_ne!(
            tab_id, daemon_id,
            "async boot assigns synthetic tab.id before daemon_id"
        );

        let store = app.store.clone().expect("store");
        store.save_terminal_snapshot(daemon_id, b"snap").unwrap();
        assert!(store.terminal_snapshot(daemon_id).unwrap().is_some());

        app.force_close_terminal(0);
        let dl = Instant::now() + Duration::from_secs(3);
        while store.terminal_snapshot(daemon_id).unwrap().is_some() {
            app.receive();
            assert!(
                Instant::now() < dl,
                "snapshot under daemon_id leaked after close"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
