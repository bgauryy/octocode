//! What language servers and their offers send back: a server started or exited, problems,
//! answers to an editor's questions, and offer plans.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use tiny_core::notify::NeverStore;

use crate::lsp::offer::Plan;
use crate::shell::notify_view::NeverChoices;

use super::App;
use super::msg::Msg;
use super::server_worker::{Jobs, LspJob, spawn_lsp_worker};
use super::servers::{Applied, Running, ServerId};
use super::tabs::Tab;

impl App {
    /// Sends an open file's whole text to its server again, after the server missed an edit.
    pub(super) fn lsp_resync(&mut self, path: &std::path::Path) {
        let text = super::tabs::editor_ref(&self.tabs, path).map(|ed| ed.text.clone());
        if let Some(text) = text {
            self.lsp_sync_ref(path, &text, false);
        }
    }

    /// Invalidates cached inlay hints on tabs served by `server` after `workspace/inlayHint/refresh`.
    pub(super) fn on_lsp_inlay_refresh(&mut self, server: &ServerId) {
        for tab in &mut self.tabs {
            if let Tab::Editor(ed) = tab
                && self.lsp.documents.get(&ed.path) == Some(server)
            {
                ed.view.lsp.inlays.bump_refresh();
            }
        }
    }

    /// A server of generation `generation` started (or did not). One no longer wanted (a
    /// restart or a settings change replaced it, or no open file uses it) is dropped; else
    /// each open document it serves is sent to it once.
    pub(super) fn on_lsp_started(
        &mut self,
        server: ServerId,
        generation: u64,
        result: Result<tiny_core::lsp::Server>,
    ) {
        if self.lsp.starting.get(&server) != Some(&generation) {
            self.clear_server_events(generation);
            return;
        }
        self.lsp.starting.remove(&server);
        let started = match result {
            Ok(started) => started,
            Err(err) => {
                self.clear_server_events(generation);
                if let Some(queued) = self.lsp.pending_headless.remove(&server) {
                    let msg = format!("language server {server} failed to start: {err:#}");
                    for job in queued {
                        if let LspJob::Headless { reply, .. } = job {
                            let _ = reply.0.send(Err(anyhow::anyhow!(msg.clone())));
                        }
                    }
                }
                // Reported once; started again only by a restart or a new choice. The
                // catalog's note says what the server needs (TypeScript 5 beside it, …).
                let note = crate::lsp::offer::start_failure_note(
                    &self.lsp_offers.catalog(),
                    &server.command(),
                );
                self.lsp.failed.insert(server);
                return self.fail(match note {
                    Some(note) => anyhow::anyhow!("{err:#}\n{note}"),
                    None => err,
                });
            }
        };
        let jobs = Jobs::default();
        // An exit is its own event, so an idle server that crashes is noticed at once.
        let (tx, ctx, closing) = (self.tx.clone(), self.ctx.clone(), jobs.clone());
        let exited = server.clone();
        started.on_exit(Box::new(move || {
            closing.close();
            let _ = tx.send(Msg::LspExited {
                server: exited,
                generation,
            });
            ctx.request_repaint();
        }));
        let (refresh_tx, refresh_ctx, refresh_srv) =
            (self.tx.clone(), self.ctx.clone(), server.clone());
        started.on_inlay_refresh(Arc::new(move || {
            let _ = refresh_tx.send(Msg::LspInlayRefresh(refresh_srv.clone()));
            refresh_ctx.request_repaint();
        }));
        let pid = started.pid();
        let capabilities = Arc::new(started.capabilities().clone());
        spawn_lsp_worker(
            started,
            generation,
            jobs.clone(),
            self.lsp_offers.catalog(),
            self.tx.clone(),
            self.ctx.clone(),
        );
        self.lsp.running.insert(
            server.clone(),
            Running {
                generation,
                pid,
                jobs,
                capabilities,
            },
        );
        let matching = if self.restricted {
            Vec::new()
        } else {
            self.open_documents_matching(|path| {
                self.server_for_key(&self.file_key(path)).as_ref() == Some(&server)
            })
        };
        let queued_headless = self
            .lsp
            .pending_headless
            .remove(&server)
            .unwrap_or_default();
        let used = !matching.is_empty() || !queued_headless.is_empty();
        for (path, text) in matching {
            self.lsp_sync(&path, text, false);
        }
        for job in queued_headless {
            if let LspJob::Headless {
                ref path,
                ref query,
                ..
            } = job
                && query.action != tiny_core::agent::window::LspAction::Symbols
            {
                self.lsp.sent(path, server.clone());
            }
            if let Some(running) = self.lsp.running.get(&server) {
                running.jobs.push(job);
            }
        }
        if !used {
            self.drop_server(&server);
        }
    }

    /// The server of generation `generation` exited; one started since is not touched. Its
    /// files lose their problems and pop-ups until a restart.
    pub(super) fn on_lsp_exited(&mut self, server: ServerId, generation: u64) {
        let current = self
            .lsp
            .running
            .get(&server)
            .is_some_and(|running| running.generation == generation);
        if !current {
            return;
        }
        self.drop_server(&server);
        self.notify(
            format!(
                "Language server {server} exited. Run Language Server: Restart to start it again"
            ),
            true,
        );
        self.lsp.failed.insert(server);
    }

    /// Problems a server reports for a file. A report from a server since replaced, or about
    /// a document version older than the one shown, is dropped; one without a version (a
    /// closed file's, from a workspace scan) is taken.
    pub(super) fn on_diagnostics(
        &mut self,
        generation: u64,
        path: PathBuf,
        version: Option<i32>,
        diagnostics: Vec<tiny_core::lsp::Diagnostic>,
    ) {
        let incoming = Applied {
            generation,
            version,
        };
        if !self.lsp.is_current(generation) || !self.lsp.is_newer(&path, incoming) {
            return;
        }
        if diagnostics.is_empty() {
            self.lsp_diagnostics.remove(&path);
        } else {
            self.lsp_diagnostics.insert(path.clone(), diagnostics);
        }
        self.rebuild_diagnostics_for(&path);
        self.lsp.applied.insert(path, incoming);
        self.agent.diag_pulse.bump();
    }

    /// An editor's question goes to the server its file was sent to; an answer goes to the
    /// editor.
    pub(super) fn on_lsp_event(&mut self, path: PathBuf, event: crate::lsp::Event) {
        match event {
            crate::lsp::Event::Ask(request) => {
                let (pending_deltas, revision) = self
                    .tabs
                    .iter_mut()
                    .find_map(|tab| match tab {
                        Tab::Editor(ed) if ed.path == path && !ed.pending_deltas.is_empty() => {
                            Some((ed.take_lsp_deltas(), ed.revision))
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                let running = self
                    .lsp
                    .documents
                    .get(&path)
                    .and_then(|server| self.lsp.running.get(server));
                if let Some(running) = running {
                    if !pending_deltas.is_empty() {
                        running.jobs.push(LspJob::SyncDelta {
                            path: path.clone(),
                            deltas: pending_deltas,
                            fallback_text: None,
                            saved: false,
                        });
                        running.jobs.push(LspJob::Revision {
                            path: path.clone(),
                            revision,
                        });
                    }
                    running.jobs.push(LspJob::Ask { path, request });
                }
            }
            crate::lsp::Event::Answer { seq, answer } => match answer {
                crate::lsp::Answer::References(locs) => self.on_lsp_references(locs),
                crate::lsp::Answer::Locations { target, locations } => {
                    self.on_lsp_locations(target, locations);
                }
                crate::lsp::Answer::Rename(res) => self.on_lsp_rename(res),
                crate::lsp::Answer::CodeAction(items) => self.on_lsp_code_actions(items),
                crate::lsp::Answer::Format(result) => self.on_lsp_format(&path, seq, result),
                other => {
                    let editor = super::tabs::editor_mut(&mut self.tabs, &path);
                    if let Some(editor) = editor {
                        editor.view.lsp.answer(seq, other);
                    }
                }
            },
        }
    }

    pub(super) fn on_lsp_plan(&mut self, offers: Vec<Plan>) {
        let never = NeverChoices(self.store.as_deref());
        let is_never = |key: &str| never.get(&crate::lsp::offer::never_key(key));
        if let Some(toast) = self.lsp_offers.project_offer(offers, is_never) {
            self.notifications.center.post(toast, &never);
        }
        // Files that opened before the plan: only the languages it did not offer.
        for toast in self.lsp_offers.deferred_offers() {
            self.notifications.center.post(toast, &never);
        }
    }

    /// A key's stored choice was read: its open files go to that server.
    pub(super) fn on_lsp_chosen(
        &mut self,
        key: String,
        command: String,
        found: Option<&'static str>,
    ) {
        self.lsp.resolving.remove(&key);
        match found {
            Some(found) => self.lsp.found.insert(key.clone(), found),
            None => self.lsp.found.remove(&key),
        };
        self.lsp.chosen.insert(key, command);
        self.reconcile_lsp();
    }

    pub(super) fn on_lsp_file_offer(&mut self, key: &str, offer: Option<Box<Plan>>) {
        self.lsp.resolving.remove(key);
        // Not asked again in this window; a Use clears it.
        self.lsp.unserved.insert(key.to_owned());
        if let Some(toast) = offer.and_then(|offer| self.lsp_offers.file_offer(*offer, key)) {
            let never = NeverChoices(self.store.as_deref());
            self.notifications.center.post(toast, &never);
        }
    }
}
