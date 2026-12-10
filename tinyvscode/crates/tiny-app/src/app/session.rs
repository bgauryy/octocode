//! The session: what the window had open, saved and restored.

mod exit;
#[cfg(test)]
mod recovery_tests;
pub(super) mod writer;
pub(crate) use exit::ExitCheckpoint;

use std::time::Instant;

use tiny_core::config::{Session, SessionTab};
use tiny_core::git::DiffKind;

use crate::shell::web::WebTab;

use super::App;
use super::msg::Msg;
use super::tabs::{SideView, Tab};

impl App {
    /// The window as it is, for the store.
    pub(super) fn session(&self) -> Session {
        let tab = |tab: &Tab| match tab {
            Tab::Editor(_) | Tab::Viewer(_) => tab.path().map(|path| {
                SessionTab::Editor(path.strip_prefix(&self.root).unwrap_or(path).to_owned())
            }),
            Tab::Web(web) => match &web.preview_of {
                Some(path) => Some(SessionTab::Editor(
                    path.strip_prefix(&self.root).unwrap_or(path).to_owned(),
                )),
                None if web.url().is_empty() => None,
                None => Some(SessionTab::Web(web.url().to_owned())),
            },
            Tab::Diff => self.selected.as_ref().map(|selected| SessionTab::Diff {
                path: selected.change.path.clone(),
                staged: selected.kind == DiffKind::Staged,
            }),
            Tab::Output { .. }
            | Tab::Commit(_)
            | Tab::MultiReview(_)
            | Tab::Chat
            | Tab::Settings(_)
            | Tab::Welcome => None,
        };
        let mut tabs: Vec<SessionTab> = self.tabs.iter().filter_map(tab).collect();
        for path in self.opening_paths.keys() {
            let pending =
                SessionTab::Editor(path.strip_prefix(&self.root).unwrap_or(path).to_owned());
            if !tabs.contains(&pending) {
                tabs.push(pending);
            }
        }

        let active = self.tabs.get(self.active_tab).and_then(tab);
        Session {
            cli_chats: self.agent.cli_chat.checkpoint(),
            active_cli: self.agent.cli_chat.active,
            split_tab: self.ui_state.split_tab,
            split_ratio: self.ui_state.split_ratio,
            focused_pane: self.ui_state.focused_pane,
            editors: self
                .tabs
                .iter()
                .filter_map(|tab| {
                    if let Tab::Editor(editor) = tab {
                        Some((editor.path.clone(), editor.checkpoint(&self.ctx)))
                    } else {
                        None
                    }
                })
                .chain(
                    self.restore_editors
                        .iter()
                        .map(|(path, state)| (path.clone(), state.clone())),
                )
                .collect(),
            active_tab: active
                .and_then(|active| tabs.iter().position(|tab| *tab == active))
                .unwrap_or(0),
            tabs,
            terminals: if self.restricted {
                self.session_terminals.0.clone()
            } else {
                self.terminals.iter().map(|tab| tab.title.clone()).collect()
            },
            show_terminal: if self.restricted {
                self.session_terminals.1
            } else {
                self.show_terminal
            },
            show_sidebar: self.show_sidebar,
            split: self.split,
            side_view: self.side_view.id().to_owned(),
            side_width: self.side_width,
            terminal_height: self.terminal_height,
        }
    }

    /// Brings back what a saved session had open. Shells start only in a trusted folder.
    pub(super) fn restore_session(&mut self, session: Session) {
        self.ui_state.restore_split = session.split_tab.and_then(|i| session.tabs.get(i).cloned());
        self.ui_state.split_tab = None;
        self.ui_state.split_ratio = if session.split_ratio > 0.0 {
            session.split_ratio.clamp(0.1, 0.9)
        } else {
            0.5
        };
        self.ui_state.focused_pane = session.focused_pane.min(1);
        if session.cli_chats.iter().any(|chat| chat.interrupted) {
            self.notify("A previous CLI turn was interrupted. Its conversation is available; send a message to continue.", true);
        }
        self.agent
            .cli_chat
            .restore(session.cli_chats, session.active_cli);
        self.attach_cli_history();
        self.restore_editors = session.editors;
        self.show_sidebar = session.show_sidebar;
        self.split = session.split;
        self.side_view = SideView::from_id(&session.side_view).unwrap_or(self.side_view);
        self.side_width = session.side_width;
        self.terminal_height = session.terminal_height;
        self.restore_active = session.tabs.get(session.active_tab).cloned();
        self.session_terminals = (session.terminals.clone(), session.show_terminal);
        for tab in session.tabs {
            match tab {
                SessionTab::Editor(path) => {
                    self.restore_order.push(Some(self.root.join(&path)));
                    self.open_file_at(&path, None, false);
                }
                SessionTab::Web(url) => {
                    // `None` keeps the web tab's place among the files, which arrive later.
                    self.restore_order.push(None);
                    self.tabs.push(Tab::Web(WebTab::browser(&url)));
                }
                SessionTab::Diff { path, staged } => self.restore_diff = Some((path, staged)),
            }
        }
        if !self.restricted {
            let saved_terms = self
                .store
                .as_ref()
                .and_then(|s| s.workspace_terminals(&self.workspace_spec).ok().flatten());
            if let Some(ft) = saved_terms
                && !ft.tabs.is_empty()
            {
                self.saved_folder_terminals = ft.clone();
                let active_idx = ft.active;
                for saved in ft.tabs {
                    let cold = self
                        .store
                        .as_ref()
                        .and_then(|s| s.terminal_snapshot(saved.id).ok().flatten())
                        .and_then(|bytes| crate::terminal::daemon::decode_cold_snapshot(&bytes));
                    let cwd = saved.cwd.unwrap_or_else(|| self.root.clone());
                    let group_id = if saved.group_id > 0 {
                        self.next_terminal_group = self.next_terminal_group.max(saved.group_id + 1);
                        Some(saved.group_id)
                    } else {
                        None
                    };
                    self.new_terminal_persistent(
                        &cwd,
                        saved.custom_title,
                        None,
                        Some(saved.id),
                        group_id,
                        None,
                        cold.as_deref(),
                    );
                }
                self.active_terminal = active_idx.min(self.terminals.len().saturating_sub(1));
            } else {
                for title in session.terminals {
                    self.new_terminal(Some(title), None);
                }
                self.active_terminal = 0;
            }
            self.show_terminal = session.show_terminal;
            self.focus_terminal = self.show_terminal;
        }
        self.activate_restored();
    }

    /// Selects the tab that was active in the saved session, once it exists.
    pub(super) fn activate_restored(&mut self) {
        if self.opening == 0
            && let Some(split) = self.ui_state.restore_split.take()
        {
            self.ui_state.split_tab = self.tabs.iter().position(|tab| match &split {
                SessionTab::Editor(path) => {
                    tab.path().is_some_and(|open| open == self.root.join(path))
                }
                SessionTab::Web(url) => matches!(tab, Tab::Web(web) if web.url() == url),
                SessionTab::Diff { .. } => matches!(tab, Tab::Diff),
            });
        }

        let found = match &self.restore_active {
            None => return,
            Some(SessionTab::Editor(path)) => {
                let full = self.root.join(path);
                let found = self
                    .tabs
                    .iter()
                    .position(|tab| tab.path().is_some_and(|open| open == full));
                if found.is_none() && self.opening > 0 {
                    // Still being read from disk.
                    return;
                }
                found
            }
            Some(SessionTab::Web(url)) => self
                .tabs
                .iter()
                .position(|tab| matches!(tab, Tab::Web(web) if web.url() == url)),
            Some(SessionTab::Diff { .. }) if self.restore_diff.is_some() => return,
            Some(SessionTab::Diff { .. }) => {
                self.tabs.iter().position(|tab| matches!(tab, Tab::Diff))
            }
        };
        self.restore_active = None;
        if let Some(index) = found {
            self.active_tab = index;
        }
    }

    /// Saves the session when it differs from the saved one. `wait` writes before returning
    /// (at exit); otherwise the write happens on a background thread.
    #[expect(
        clippy::print_stderr,
        reason = "the window is closing: no notification can show a failed save any more"
    )]
    pub(super) fn save_session(&mut self, wait: bool) {
        self.session_checked = Instant::now();
        if self.opening > 0 && !wait {
            return;
        }
        if self.workspace_spec.is_empty() {
            return;
        }
        let session = self.session();
        let ft = if self.restricted {
            self.saved_folder_terminals.clone()
        } else {
            self.current_folder_terminals()
        };
        let Some(store) = self.store.clone() else {
            return;
        };
        let slot = writer::slot_for(
            &self.home,
            &self.workspace_spec,
            &self.saved_session,
            &self.saved_folder_terminals,
        );
        let payload = writer::SavePayload {
            spec: self.workspace_spec.clone(),
            root: self.root.clone(),
            session: Some(session.clone()),
            terms: (!self.restricted).then(|| ft.clone()),
        };
        if wait {
            let res = slot.flush_sync_with(payload, |job, write_sess, write_terms| {
                writer::persist_to_store(&slot, &store, job, write_sess, write_terms)
            });
            if let Err(err) = res {
                eprintln!("tinyeditor: {err:#}");
            } else {
                self.saved_session = session;
                self.saved_folder_terminals = ft;
            }
            if !self.restricted {
                super::terminals::persist_terminal_snapshots(&self.terminals, &store);
            }
        } else if slot.enqueue(payload) {
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                if let Err(err) = slot
                    .drain_with(|job, ws, wt| writer::persist_to_store(&slot, &store, job, ws, wt))
                {
                    let _ = tx.send(Msg::Quiet(Err(err)));
                    ctx.request_repaint();
                }
            });
        }
    }
}
