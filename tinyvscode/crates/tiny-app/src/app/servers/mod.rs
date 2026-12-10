//! Language servers for the open files: which one serves a file, starting it, keeping it in
//! step, what it reports, and the offers for files that have none.

mod agent_queries;
mod route;
mod state;
#[cfg(test)]
mod tests;

use std::path::Path;

use crate::lsp::offer::Effect;
use crate::shell::notify_view::NeverChoices;

use super::App;
use super::actions::BottomView;
use super::msg::Msg;
use super::server_worker::LspJob;
use super::tabs::Tab;
pub(crate) use state::{Applied, Running, ServerId, Servers};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileLspStatus {
    Running(String),
    Starting(String),
    Failed(String),
    Unserved,
    Restricted,
}

impl App {
    /// Plans the grouped language-server offer for this folder in the background. Trusted
    /// folders only: an offer leads to running a server.
    pub(super) fn plan_lsp_offers(&self) {
        if self.restricted {
            return;
        }
        let catalog = self.lsp_offers.catalog();
        let ctx = crate::lsp::offer::find_context(&self.root, &self.home, true);
        let (root, lsp, store, excludes) = (
            self.root.clone(),
            self.config.lsp.clone(),
            self.store.clone(),
            self.config.exclude_globs.clone(),
        );
        self.spawn(move || {
            let files = tiny_core::search::files_filtered(&root, &excludes).unwrap_or_default();
            let configured = |key: &str| {
                crate::lsp::offer::command_for(&lsp, |key| store.as_ref()?.server_choice(key), key)
                    .is_some()
            };
            Msg::LspPlan(crate::lsp::offer::plan_project(
                &catalog, &ctx, &files, configured,
            ))
        });
    }

    /// Carries out what a language-server offer or install asks for.
    pub(super) fn apply_lsp(&mut self, effect: Effect) {
        match effect {
            Effect::Post(toast) => {
                let never = NeverChoices(self.store.as_deref());
                self.notifications.center.post(toast, &never);
            }
            Effect::Progress { key, progress } => {
                self.notifications.center.update_progress(&key, progress);
            }
            Effect::Use { keys, command, .. } => {
                // An explicit one-off choice, written on a worker. Never [lsp].
                if let Some(store) = self.store.clone() {
                    let (keys, command) = (keys.clone(), command.clone());
                    self.spawn(move || {
                        Msg::Quiet(
                            keys.iter()
                                .try_for_each(|key| store.set_server_choice(key, &command)),
                        )
                    });
                }
                for key in keys {
                    self.lsp.unserved.remove(&key);
                    self.lsp.chosen.insert(key, command.clone());
                }
                // Chosen by hand: tried again even if it failed before. A server picked
                // before stops once no open file uses it.
                self.lsp.failed.remove(&ServerId::of(&command));
                self.reconcile_lsp();
            }
            Effect::Choose {
                languages, servers, ..
            } => {
                // No picker yet: name the servers and where to choose one.
                self.notify(
                    format!(
                        "Servers for {}: {}. Choose one under [lsp] in the settings",
                        languages.join(", "),
                        servers.join(", ")
                    ),
                    false,
                );
            }
            Effect::Output { title, text, focus } => {
                // As show_problems does: an open Output tab of that title is replaced in place.
                let open = self
                    .tabs
                    .iter()
                    .position(|tab| matches!(tab, Tab::Output { title: t, .. } if *t == title));
                match open {
                    Some(index) => {
                        self.tabs[index] = Tab::Output { title, text };
                        if focus {
                            self.active_tab = index;
                        }
                    }
                    None if focus => self.open_tab(Tab::Output { title, text }),
                    None => {}
                }
            }
        }
    }

    /// Asks the language server where the symbol under the text cursor is defined. The
    /// answer comes back as a message, as a Cmd+click's does.
    pub(super) fn go_to_definition(&mut self) {
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) else {
            return self.notify("Go to Definition works in the editor", true);
        };
        let (path, text, at, resolved) = {
            let at = editor.cursor.unwrap_or(0);
            let pos = editor.buf.char_to_position(at);
            (
                editor.path.clone(),
                editor.buf.snapshot(),
                at,
                Some((pos, None)),
            )
        };
        let Some((server, jobs)) = self.lsp_for(&path) else {
            let why = self.why_no_server(&path);
            return self.notify(why, true);
        };
        let request = crate::lsp::Request {
            seq: 0,
            text,
            resolved,
            ask: crate::lsp::Ask::GoTo { at },
        };
        jobs.push(LspJob::Ask {
            path: path.clone(),
            request,
        });
        self.lsp.sent(&path, server);
    }

    /// Why a file has no running language server, for a notice.
    fn why_no_server(&self, path: &Path) -> String {
        let key = self.file_key(path);
        if self.restricted {
            return "Trust this folder to use a language server".to_owned();
        }
        let Some(server) = self.server_for_key(&key) else {
            if self.lsp.resolving.contains(&key) {
                return "The language server is still starting".to_owned();
            }
            return format!(
                "No language server for .{key} files: add one under [lsp] in the settings"
            );
        };
        if self.lsp.failed.contains(&server) {
            format!("The language server {server} stopped: run Language Server: Restart")
        } else {
            "The language server is still starting".to_owned()
        }
    }

    /// Shows language-server diagnostics inside the bottom Problems view.
    pub(super) fn show_problems(&mut self) {
        self.show_terminal = true;
        self.bottom_view = BottomView::Problems;
        self.focus_terminal = false;
        self.terminal_focused = false;
        self.ui_state.focus_problems = true;
    }

    pub(crate) fn has_running_lsp(&self) -> bool {
        !self.lsp.running.is_empty()
    }

    /// Status of the language server attached to `path`, in `O(1)` for the status bar.
    pub(crate) fn file_lsp_status(&self, path: &Path) -> FileLspStatus {
        if self.restricted {
            return FileLspStatus::Restricted;
        }
        let key = self.file_key(path);
        if key.is_empty() {
            return FileLspStatus::Unserved;
        }
        if let Some(server) = self.server_for_key(&key) {
            let name = server.to_string();
            if self.lsp.running.contains_key(&server) {
                FileLspStatus::Running(name)
            } else if self.lsp.failed.contains(&server) {
                FileLspStatus::Failed(name)
            } else {
                FileLspStatus::Starting(name)
            }
        } else if self.lsp.resolving.contains(&key) {
            FileLspStatus::Starting(key)
        } else {
            FileLspStatus::Unserved
        }
    }

    /// Where the server for `path` came from when it was found installed rather than set in
    /// `[lsp]` or chosen in an offer ("found on PATH").
    pub(crate) fn file_lsp_origin(&self, path: &Path) -> Option<&'static str> {
        let key = self.file_key(path);
        (!self.config.lsp.contains_key(&key))
            .then(|| self.lsp.found.get(&key).copied())
            .flatten()
    }

    /// How many errors and warnings the language servers report.
    pub(crate) fn problem_counts(&self) -> (usize, usize) {
        let count = |wanted: tiny_core::lsp::Severity| {
            self.diagnostics
                .values()
                .flat_map(|v| v.iter())
                .filter(|problem| problem.severity == wanted)
                .count()
        };
        (
            count(tiny_core::lsp::Severity::Error),
            count(tiny_core::lsp::Severity::Warning),
        )
    }
}

/// The key a file's language server is chosen and kept by: the catalog's (`Dockerfile` →
/// `dockerfile`), else the lowercase extension (the key of the `[lsp]` settings).
pub(super) fn server_key(catalog: &tiny_core::lsp::catalog::Catalog, path: &Path) -> String {
    crate::lsp::offer::file_key(catalog, path).unwrap_or_else(|| {
        path.extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    })
}
