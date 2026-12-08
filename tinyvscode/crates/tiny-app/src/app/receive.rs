//! Taking the results background threads send back ([`Msg`]): each goes to the part of the
//! window it is about.

use std::path::PathBuf;

use anyhow::Result;
use eframe::egui;

use crate::scm::commit::CommitView;
use crate::shell::notify_view::NeverChoices;

use super::App;
use super::file_ops::DeleteAsk;
use super::msg::Msg;
use super::tabs::Tab;

impl App {
    #[cfg(test)]
    pub(crate) fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.take(msg);
        }
        self.poll_parked_workspaces();
    }

    /// Fair round-robin, time- and count-budgeted message drain across the active workspace
    /// (`self.rx`) and all warm `parked_workspaces`, used by both `App::logic` and `App::ui`.
    /// Requests a follow-up wakeup whenever a slice hits its cap so hidden/minimized windows
    /// keep making progress without starving input or any workspace queue.
    pub(crate) fn receive_scheduled(&mut self, ctx: &egui::Context) -> bool {
        const PASS_MSG_BUDGET: usize = 64;
        const SLICE_QUANTUM: usize = 16;
        const PASS_TIME_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

        let started = std::time::Instant::now();
        let mut total = 0usize;
        let mut capped = false;

        while total < PASS_MSG_BUDGET {
            let queues = 1 + self.parked_workspaces.len();
            let start_slot = self.sched_cursor % queues;
            let mut round_took = 0usize;

            for step in 0..queues {
                let room = (PASS_MSG_BUDGET - total).min(SLICE_QUANTUM);
                if room == 0 {
                    capped = true;
                    break;
                }
                let slot = (start_slot + step) % queues;
                if slot == 0 {
                    let mut slice_took = 0usize;
                    while slice_took < room {
                        let Ok(msg) = self.rx.try_recv() else {
                            break;
                        };
                        self.take(msg);
                        slice_took += 1;
                        if total + slice_took >= 8 && started.elapsed() >= PASS_TIME_BUDGET {
                            capped = true;
                            break;
                        }
                    }
                    total += slice_took;
                    round_took += slice_took;
                    if slice_took == room {
                        capped = true;
                    }
                } else {
                    let parked_idx = slot - 1;
                    let (took, hit_limit) = self.poll_parked_workspace_slice(parked_idx, room);
                    total += took;
                    round_took += took;
                    if hit_limit {
                        capped = true;
                    }
                }
                if total >= PASS_MSG_BUDGET || (total >= 8 && started.elapsed() >= PASS_TIME_BUDGET)
                {
                    capped = true;
                    break;
                }
            }

            self.sched_cursor = self.sched_cursor.wrapping_add(1);
            if round_took == 0 || (total >= 8 && started.elapsed() >= PASS_TIME_BUDGET) {
                break;
            }
        }

        self.pump_parked_terminals();
        if capped {
            ctx.request_repaint();
        }
        capped
    }

    /// One result. An answer for a diff no longer selected, or a file that could not be read
    /// for a restored tab, is dropped.
    pub(super) fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Status(result) => self.on_status(result),
            Msg::Diff(selected, result) => self.on_diff(&selected, result),
            Msg::Done(result) => self.on_done(result),
            Msg::BranchSwitched {
                branch,
                notice,
                result,
            } => self.on_branch_switched(&branch, notice, result),
            Msg::Committed(result) => self.on_committed(result),
            Msg::Quiet(Err(err)) => self.fail(err),
            Msg::Quiet(Ok(())) => {}
            Msg::PluginWork {
                plugin,
                generation,
                reply,
            } => self.on_plugin_work(&plugin, generation, reply),
            Msg::PluginHost {
                plugin,
                generation,
                msg,
            } => {
                // A retired instance's host messages are dropped.
                if self.is_current_plugin(&plugin, generation) {
                    self.take(*msg);
                }
            }
            Msg::PluginActivated {
                id,
                generation,
                result,
            } => self.on_plugin_activated(&id, generation, *result),
            Msg::PluginUpdated(updated) => self.on_plugin_updated(*updated),
            msg @ (Msg::PluginDiagnostics { .. }
            | Msg::PluginOpenForm { .. }
            | Msg::PluginShowPanel { .. }
            | Msg::PluginRefreshView { .. }
            | Msg::PluginOpenFile { .. }
            | Msg::PluginStaged(_)) => self.take_plugin_v1_msg(msg),
            Msg::HostUi(req) => crate::host::ops_ui::handle_host_ui(self, req),
            Msg::PluginTerminal { plugin, command } => self.on_plugin_terminal(plugin, command),
            Msg::PluginNotification(notification) => {
                let never = NeverChoices(self.store.as_deref());
                self.notifications.center.post(*notification, &never);
            }
            Msg::Recolored(path, recolored) => self.on_recolored(&path, recolored),
            Msg::HighlightAdded { title, result } => self.on_highlight_added(&title, result),
            Msg::SearchBatch(generation, batch) => self.search.add(generation, batch),
            Msg::SearchDone {
                generation,
                result,
                took,
            } => self.search.finish(generation, result, took),
            Msg::Log(result) => self.on_log(result),
            Msg::Commit {
                hash,
                subject,
                result,
            } => match result {
                Ok(diff) => self.open_tab(Tab::Commit(CommitView::new(hash, subject, &diff))),
                Err(err) => self.fail(err),
            },
            msg @ (Msg::LspStarted { .. }
            | Msg::LspExited { .. }
            | Msg::Diagnostics { .. }
            | Msg::Definition(_)
            | Msg::LspResync(_)
            | Msg::Lsp(_, _)
            | Msg::LspPlan(_)
            | Msg::LspChosen { .. }
            | Msg::LspFileOffer { .. }) => self.take_lsp_msg(msg),
            Msg::Opened {
                path,
                result,
                line,
                activate,
            } => self.on_opened(&path, result, line, activate),
            Msg::Branches(result) => match result {
                Ok(branches) => self.branches = branches,
                Err(err) => self.fail(err),
            },
            Msg::Files(result) => self.on_files(result),
            Msg::LastMessage(result) => self.on_last_message(result),
            Msg::FileDone(result) => self.on_file_done(result),
            Msg::FileUndone(op, result) => self.file_undone(op, result),
            Msg::Plugins(plugins, errors) => self.on_plugins(plugins, &errors),
            Msg::Agent(request) => crate::agent::handle(self, request),
            Msg::Acp(event) => self.on_acp_event(event),
            Msg::AgentChangeset(work) => self.on_changeset_work(*work),
            Msg::Replaced(tally) => self.on_replaced(tally),
            msg @ (Msg::PickedPath { .. }
            | Msg::HandoffOpen { .. }
            | Msg::RootTreeLoaded { .. }
            | Msg::SymbolsLoaded { .. }
            | Msg::TasksLoaded(_)
            | Msg::TimelineLoaded { .. }
            | Msg::Trash(_)
            | Msg::AskDelete { .. }) => self.take_async_ui_msg(msg),
        }
    }

    fn take_async_ui_msg(&mut self, msg: Msg) {
        match msg {
            Msg::PickedPath { purpose, path } => {
                self.actions
                    .push(super::Action::PickedPath { purpose, path });
            }
            Msg::HandoffOpen { target, trust } => self.on_handoff_open(target, trust),
            Msg::Trash(items) => self.list_trash(items),
            Msg::AskDelete { path, files } => self.on_ask_delete(path, files),
            Msg::RootTreeLoaded { root, tree } => {
                self.tree.adopt_loaded_root(&root, tree);
                self.note_explorer_loaded();
            }
            Msg::SymbolsLoaded {
                generation,
                symbols,
                meta,
            } => {
                self.symbol_index.apply_loaded(generation, symbols, meta);
                if let Some(overlay) = &mut self.overlay {
                    overlay.invalidate_candidates();
                }
            }
            Msg::TasksLoaded(tasks) => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.set_tasks_loaded(tasks);
                }
            }
            Msg::TimelineLoaded { path, entries } => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.set_timeline_loaded(path, entries);
                }
            }
            _ => {}
        }
    }

    fn take_lsp_msg(&mut self, msg: Msg) {
        match msg {
            Msg::LspStarted {
                server,
                generation,
                result,
            } => self.on_lsp_started(server, generation, result),
            Msg::LspExited { server, generation } => self.on_lsp_exited(server, generation),
            Msg::Diagnostics {
                generation,
                path,
                version,
                diagnostics,
            } => self.on_diagnostics(generation, path, version, diagnostics),
            Msg::Definition(result) => match result {
                Ok(Some(found)) => self.open_file_at(&found.path, Some(found.line), true),
                Ok(None) => self.notify("No definition found", false),
                Err(err) => self.fail(err),
            },
            Msg::Lsp(path, event) => self.on_lsp_event(path, event),
            Msg::LspResync(path) => self.lsp_resync(&path),
            Msg::LspPlan(offers) => self.on_lsp_plan(offers),
            Msg::LspChosen { key, command } => self.on_lsp_chosen(key, command),
            Msg::LspFileOffer { key, offer } => self.on_lsp_file_offer(&key, offer),
            _ => {}
        }
    }

    fn take_plugin_v1_msg(&mut self, msg: Msg) {
        match msg {
            Msg::PluginDiagnostics {
                plugin,
                path,
                diagnostics,
            } => self.on_plugin_diagnostics(plugin, path, diagnostics),
            Msg::PluginOpenForm {
                plugin,
                title,
                html,
            } => self.on_plugin_open_form(&plugin, &title, html),
            Msg::PluginShowPanel { plugin, view } => self.on_plugin_show_panel(&plugin, &view),
            Msg::PluginRefreshView { plugin, view } => {
                self.refresh_plugin_view_by_id(&plugin, &view);
            }
            Msg::PluginOpenFile { path, line } => self.open_file_at(&path, line, true),
            Msg::PluginStaged(result) => self.on_plugin_staged(result),
            _ => {}
        }
    }

    /// The files of the folder, for the file picker.
    fn on_files(&mut self, result: Result<Vec<PathBuf>>) {
        match result {
            Ok(files) => {
                self.files = files
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
            }
            Err(err) => self.fail(err),
        }
    }

    /// The last commit's message, for an amend whose box is still empty.
    fn on_last_message(&mut self, result: Result<String>) {
        if let Ok(message) = result
            && self.amend
            && self.commit_message.trim().is_empty()
        {
            self.commit_message = message;
        }
    }

    /// What a delete would remove, for the question before it.
    fn on_ask_delete(&mut self, path: PathBuf, files: Option<usize>) {
        let unsaved = self.has_unsaved_under(&path);
        self.confirm_delete = Some(DeleteAsk {
            path,
            files,
            unsaved,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::channel;

    use crate::agent::{Call, Request, Ticket};
    use crate::app::{App, Msg};

    #[test]
    fn receive_scheduled_bounds_floods_requests_repaint_and_serves_both_queues_fairly() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-app-tests");
        std::fs::create_dir_all(&base).unwrap();
        let home = tempfile::TempDir::new_in(&base).unwrap();
        let ws1 = tempfile::TempDir::new_in(&base).unwrap();
        let ws2 = tempfile::TempDir::new_in(&base).unwrap();

        let mut app = App::for_test(home.path().to_path_buf(), ws1.path().to_path_buf(), true);
        let parked_tx = app.tx.clone();
        app.switch_workspace(tiny_config::WorkspaceSpec::SingleFolder(
            ws2.path().to_path_buf(),
        ));

        // Flood both parked (`ws1`) and active (`ws2`) queues beyond a single pass budget,
        // placing an Agent Context request after the initial slice in each queue.
        for _ in 0..80 {
            parked_tx.send(Msg::Quiet(Ok(()))).unwrap();
            app.tx.send(Msg::Quiet(Ok(()))).unwrap();
        }
        let (parked_ctx_tx, parked_ctx_rx) = channel();
        parked_tx
            .send(Msg::Agent(Request {
                ticket: Ticket::default(),
                call: Call::Context {
                    reply: parked_ctx_tx,
                },
            }))
            .unwrap();
        let (active_ctx_tx, active_ctx_rx) = channel();
        app.tx
            .send(Msg::Agent(Request {
                ticket: Ticket::default(),
                call: Call::Context {
                    reply: active_ctx_tx,
                },
            }))
            .unwrap();

        let ctx = crate::look::typeface::test_context();
        let repainted = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&repainted);
        ctx.set_request_repaint_callback(move |_| {
            flag.store(true, Ordering::Relaxed);
        });

        // Pass 1 must cap at its budget and request a repaint wakeup.
        assert!(app.receive_scheduled(&ctx));
        assert!(repainted.load(Ordering::Relaxed));

        // Subsequent scheduled passes drain both queues fairly without starving either agent call.
        for _ in 0..8 {
            if !app.receive_scheduled(&ctx) {
                break;
            }
        }
        assert_eq!(parked_ctx_rx.try_recv().unwrap()["warm"], true);
        assert!(active_ctx_rx.try_recv().is_ok());
        assert!(!app.receive_scheduled(&ctx));
    }
}
