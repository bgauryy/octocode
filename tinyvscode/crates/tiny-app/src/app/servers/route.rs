//! Which server each open document goes to: starting a server for the first file that needs
//! it, sending files to it, closing them, moving them when the settings change, and an
//! explicit restart.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::app::App;
use crate::app::msg::Msg;
use crate::app::server_worker::{Jobs, LspJob};
use crate::app::tabs::Tab;
use crate::lsp::offer::PlanAction;

use super::{ServerId, server_key};

impl App {
    /// A file's key in the current catalog.
    pub(in crate::app) fn file_key(&self, path: &Path) -> String {
        server_key(&self.lsp_offers.catalog(), path)
    }

    /// The server a key names now: the user's `[lsp]` always wins, then an earlier offer's
    /// choice.
    pub(in crate::app) fn server_for_key(&self, key: &str) -> Option<ServerId> {
        crate::lsp::offer::command_for(
            &self.config.lsp,
            |key| self.lsp.chosen.get(key).cloned(),
            key,
        )
        .map(|command| ServerId::of(&command))
    }

    /// The server a file should be sent to now, if any.
    fn wanted_server(&self, path: &Path) -> Option<ServerId> {
        if self.restricted {
            return None;
        }
        self.server_for_key(&self.file_key(path))
    }

    /// The running language server for a file, and its job queue. When it is not running
    /// it is started (unless it failed in this window); that takes a moment, and the file is
    /// sent to it once it is ready. With no command for the key, the stored choice is read
    /// or an offer may appear. `None` in a restricted folder: a language server runs the
    /// project's code.
    pub(in crate::app) fn lsp_for(&mut self, path: &Path) -> Option<(ServerId, Jobs)> {
        if self.restricted {
            return None;
        }
        let key = self.file_key(path);
        let Some(server) = self.server_for_key(&key) else {
            self.resolve_key(key, path);
            return None;
        };
        if let Some(running) = self.lsp.running.get(&server) {
            return Some((server, running.jobs.clone()));
        }
        if !self.lsp.failed.contains(&server) && !self.lsp.starting.contains_key(&server) {
            self.start_lsp(server);
        }
        None
    }

    /// Reads the stored choice for a key with no `[lsp]` entry, off the UI thread; else uses an
    /// installed server, or plans an offer to install one. Asked once per key in a window.
    fn resolve_key(&mut self, key: String, path: &Path) {
        if self.lsp.unserved.contains(&key) || !self.lsp.resolving.insert(key.clone()) {
            return;
        }
        let ask = self.lsp_offers.should_ask(&key);
        let catalog = self.lsp_offers.catalog();
        let (store, path) = (self.store.clone(), path.to_owned());
        let ctx = crate::lsp::offer::find_context(&self.root, &self.home, true);
        self.spawn(
            move || match store.as_ref().and_then(|store| store.server_choice(&key)) {
                Some(command) => Msg::LspChosen {
                    key,
                    command,
                    found: None,
                },
                None if ask => {
                    let offer = crate::lsp::offer::plan_file(&catalog, &ctx, &path, |_| false);
                    // An installed server starts without asking; it is found again on each
                    // launch (cheaply, from the discovery caches), never stored as a choice.
                    if let Some(PlanAction::Use { found }) = offer.as_ref().map(|plan| &plan.action)
                    {
                        return Msg::LspChosen {
                            key,
                            command: found.command_line(),
                            found: Some(found.how.label()),
                        };
                    }
                    Msg::LspFileOffer {
                        key,
                        offer: offer.map(Box::new),
                    }
                }
                None => Msg::LspFileOffer { key, offer: None },
            },
        );
    }

    /// Starts `server` as the next generation. Its problems carry that generation, so a
    /// report from a server since replaced is dropped.
    pub(in crate::app) fn start_lsp(&mut self, server: ServerId) {
        self.lsp.serial += 1;
        let generation = self.lsp.serial;
        self.lsp.starting.insert(server.clone(), generation);
        let (root, tx, ctx) = (self.root.clone(), self.tx.clone(), self.ctx.clone());
        let folders: Vec<(PathBuf, String)> = self
            .all_workspace_roots()
            .into_iter()
            .filter(|(_, _, restricted)| !*restricted)
            .map(|(path, name, _)| (path, name))
            .collect();
        let command = server.command();
        let events = self.server_event_handler(generation);
        self.spawn(move || {
            let report: tiny_core::lsp::OnDiagnostics =
                Box::new(move |path, version, diagnostics| {
                    // The receiver is gone only when the window has closed.
                    let _ = tx.send(Msg::Diagnostics {
                        generation,
                        path,
                        version,
                        diagnostics,
                    });
                    ctx.request_repaint();
                });
            let result = tiny_core::lsp::Server::start_roots_with_events(
                &command,
                &root,
                &folders,
                report,
                Some(events),
            );
            Msg::LspStarted {
                server,
                generation,
                result,
            }
        });
    }

    /// Tells the file's language server its current text without cloning `text` unless a
    /// running server actually takes the sync job.
    pub(in crate::app) fn lsp_sync_ref(&mut self, path: &Path, text: &str, saved: bool) {
        let Some((server, jobs)) = self.lsp_for(path) else {
            return;
        };
        jobs.push(LspJob::Sync {
            path: path.to_owned(),
            text: text.to_owned(),
            saved,
        });
        if let Some(ed) = super::super::tabs::editor_ref(&self.tabs, path) {
            jobs.push(LspJob::Revision {
                path: path.to_owned(),
                revision: ed.revision,
            });
        }
        self.lsp.sent(path, server);
        self.lsp_attach(path);
    }

    /// Sends incremental [`tiny_core::lsp::EditDelta`]s to the file's running language server in
    /// `O(edit_len)` without cloning or diffing the whole document.
    pub(in crate::app) fn lsp_sync_delta(
        &mut self,
        path: &Path,
        deltas: Vec<tiny_core::lsp::EditDelta>,
        fallback_text: Option<Arc<str>>,
        saved: bool,
    ) {
        let Some((server, jobs)) = self.lsp_for(path) else {
            return;
        };
        jobs.push(LspJob::SyncDelta {
            path: path.to_owned(),
            deltas,
            fallback_text,
            saved,
        });
        if let Some(ed) = super::super::tabs::editor_ref(&self.tabs, path) {
            jobs.push(LspJob::Revision {
                path: path.to_owned(),
                revision: ed.revision,
            });
        }
        self.lsp.sent(path, server);
        self.lsp_attach(path);
    }

    /// Tells the file's language server its current text, and that it was saved.
    pub(in crate::app) fn lsp_sync(&mut self, path: &Path, text: String, saved: bool) {
        let Some((server, jobs)) = self.lsp_for(path) else {
            return;
        };
        jobs.push(LspJob::Sync {
            path: path.to_owned(),
            text,
            saved,
        });
        if let Some(ed) = super::super::tabs::editor_ref(&self.tabs, path) {
            jobs.push(LspJob::Revision {
                path: path.to_owned(),
                revision: ed.revision,
            });
        }
        self.lsp.sent(path, server);
        self.lsp_attach(path);
    }

    /// Tells the editors of `path` about its running language server: what it can do, its
    /// problems there, and where their requests go.
    pub(in crate::app) fn lsp_attach(&mut self, path: &Path) {
        let Some(running) = self
            .lsp
            .documents
            .get(path)
            .and_then(|server| self.lsp.running.get(server))
        else {
            return;
        };
        let capabilities = Arc::clone(&running.capabilities);
        let diagnostics = self
            .diagnostics
            .get(path)
            .cloned()
            .unwrap_or_else(|| Arc::new(Vec::new()));
        for tab in &mut self.tabs {
            let Tab::Editor(editor) = tab else {
                continue;
            };
            if editor.path != path {
                continue;
            }
            let (tx, ctx, path) = (self.tx.clone(), self.ctx.clone(), path.to_owned());
            let sink: crate::lsp::Sink = Arc::new(move |request| {
                let event = crate::lsp::Event::Ask(request);
                let _ = tx.send(Msg::Lsp(path.clone(), event));
                ctx.request_repaint();
            });
            let lsp = &mut editor.view.lsp;
            if lsp.attach(Arc::clone(&capabilities), Arc::clone(&self.languages), sink) {
                lsp.set_diagnostics(Arc::clone(&diagnostics));
            }
        }
    }

    /// Tells the server a file was sent to that it is no longer open.
    pub(in crate::app) fn lsp_close(&mut self, path: &Path) {
        self.lsp.synced.remove(path);
        if let Some(server) = self.lsp.closed(path)
            && let Some(running) = self.lsp.running.get(&server)
        {
            running.jobs.push(LspJob::Close(path.to_owned()));
        }
    }

    /// Open editor files and texts matching `keep`, cloning `editor.text` only for matched files.
    pub(in crate::app) fn open_documents_matching(
        &self,
        mut keep: impl FnMut(&Path) -> bool,
    ) -> Vec<(PathBuf, String)> {
        let mut seen = HashSet::new();
        self.tabs
            .iter()
            .filter_map(|tab| match tab {
                Tab::Editor(editor) if seen.insert(editor.path.as_path()) && keep(&editor.path) => {
                    Some((editor.path.clone(), editor.text.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// Sends each open document to the server its key names now, after the settings or a
    /// choice changed: a document whose server changed is closed on the old one and opened
    /// on the new one, once. A server no open document uses any more stops.
    pub(in crate::app) fn reconcile_lsp(&mut self) {
        let mut seen = HashSet::new();
        let mut to_close = Vec::new();
        let mut to_sync = Vec::new();
        for tab in &self.tabs {
            let Tab::Editor(editor) = tab else {
                continue;
            };
            if !seen.insert(editor.path.clone()) {
                continue;
            }
            let wanted = self.wanted_server(&editor.path);
            if self.lsp.documents.get(&editor.path) == wanted.as_ref() {
                continue;
            }
            if self.lsp.documents.contains_key(&editor.path) {
                to_close.push(editor.path.clone());
            }
            if wanted.is_some() {
                to_sync.push((editor.path.clone(), editor.text.clone()));
            }
        }
        for path in to_close {
            self.lsp_close(&path);
            self.detach_editors(&path);
        }
        for (path, text) in to_sync {
            self.lsp_sync(&path, text, false);
        }
        let used: HashSet<ServerId> = self.lsp.documents.values().cloned().collect();
        let unused: Vec<ServerId> = self
            .lsp
            .running
            .keys()
            .filter(|server| !used.contains(*server))
            .cloned()
            .collect();
        for server in unused {
            self.drop_server(&server);
        }
    }

    /// Restarts the language server of the file on show: one that failed is tried again,
    /// one running is replaced, and each open document it serves is sent to the new one once.
    pub(in crate::app) fn restart_lsp(&mut self) {
        let Some(Tab::Editor(editor)) = self.tabs.get(self.active_tab) else {
            return self.notify("Restart Language Server works in the editor", true);
        };
        let path = editor.path.clone();
        let Some(server) = self.wanted_server(&path) else {
            let why = self.why_no_server(&path);
            return self.notify(why, true);
        };
        if self.lsp.starting.contains_key(&server) {
            return self.notify("The language server is still starting", true);
        }
        self.lsp.failed.remove(&server);
        self.drop_server(&server);
        // The first starts it; every document is sent to it once it is up.
        let _ = self.lsp_for(&path);
        self.notify(format!("Restarting {server}"), false);
    }

    /// Stops a running server: its documents are detached and the problems it reported go.
    /// Returns whether it was running.
    pub(in crate::app) fn drop_server(&mut self, server: &ServerId) -> bool {
        // Dropping it closes its queue: the worker ends and the server shuts down.
        let Some(running) = self.lsp.running.remove(server) else {
            return false;
        };
        self.clear_server_events(running.generation);
        let documents: Vec<PathBuf> = self
            .lsp
            .documents
            .iter()
            .filter(|(_, sent_to)| *sent_to == server)
            .map(|(path, _)| path.clone())
            .collect();
        for path in documents {
            self.lsp.documents.remove(&path);
            self.detach_editors(&path);
        }
        let reported: Vec<PathBuf> = self
            .lsp
            .applied
            .iter()
            .filter(|(_, applied)| applied.generation == running.generation)
            .map(|(path, _)| path.clone())
            .collect();
        for path in reported {
            self.lsp.applied.remove(&path);
            self.lsp_diagnostics.remove(&path);
            self.rebuild_diagnostics_for(&path);
        }
        true
    }

    /// The editors of `path` lose their server's pop-ups and problems.
    fn detach_editors(&mut self, path: &Path) {
        for tab in &mut self.tabs {
            if let Tab::Editor(editor) = tab
                && editor.path == path
            {
                editor.view.lsp.detach();
            }
        }
    }
}
