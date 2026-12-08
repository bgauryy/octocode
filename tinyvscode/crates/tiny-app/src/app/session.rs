//! The session: what the window had open, saved and restored.

mod writer;

use std::time::Instant;

use tiny_config::{Session, SessionTab, TERMINAL_SNAPSHOT_BYTES};
use tiny_git::DiffKind;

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
        let tabs: Vec<SessionTab> = self.tabs.iter().filter_map(tab).collect();
        let active = self.tabs.get(self.active_tab).and_then(tab);
        Session {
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
                .and_then(|s| s.folder_terminals(&self.root).ok().flatten());
            if let Some(ft) = saved_terms
                && !ft.tabs.is_empty()
            {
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
            session: session.clone(),
            terms: (!self.restricted).then(|| ft.clone()),
        };
        if wait {
            let restricted = self.restricted;
            let res = slot.flush_sync_with(payload, |job, write_sess| {
                writer::persist_to_store(&store, job, write_sess, !restricted)
            });
            if let Err(err) = res {
                eprintln!("tinyeditor: {err:#}");
            } else {
                self.saved_session = session;
                self.saved_folder_terminals = ft;
            }
            if !self.restricted {
                for tab in &self.terminals {
                    let text = tab.terminal.export_scrollback_text(400);
                    if let Some(bytes) = crate::terminal::daemon::encode_cold_snapshot(
                        &text,
                        TERMINAL_SNAPSHOT_BYTES,
                    ) {
                        let id = tab.terminal.daemon_id().unwrap_or(tab.id);
                        let _ = store.save_terminal_snapshot(id, &bytes);
                    }
                }
            }
        } else if slot.enqueue(payload) {
            let tx = self.tx.clone();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                if let Err(err) =
                    slot.drain_with(|job, ws, wt| writer::persist_to_store(&store, job, ws, wt))
                {
                    let _ = tx.send(Msg::Quiet(Err(err)));
                    ctx.request_repaint();
                }
            });
        }
    }
}
