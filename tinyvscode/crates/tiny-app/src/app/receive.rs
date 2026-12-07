//! Taking the results background threads send back ([`Msg`]): each goes to the part of the
//! window it is about.

use std::path::PathBuf;

use anyhow::Result;

use crate::scm::commit::CommitView;
use crate::shell::notify_view::NeverChoices;

use super::App;
use super::file_ops::DeleteAsk;
use super::msg::Msg;
use super::tabs::Tab;

impl App {
    pub(crate) fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.take(msg);
        }
        self.poll_parked_workspaces();
    }

    /// Bounded per-frame drain used by `App::ui` so bursts of background search batches or
    /// language-server notifications never delay an interactive keystroke frame.
    pub(crate) fn receive_bounded(&mut self) {
        let started = std::time::Instant::now();
        let mut count = 0usize;
        while let Ok(msg) = self.rx.try_recv() {
            self.take(msg);
            count += 1;
            if count >= 48
                || (count >= 8 && started.elapsed() >= std::time::Duration::from_millis(3))
            {
                self.ctx.request_repaint();
                break;
            }
        }
        self.poll_parked_workspaces();
    }

    /// One result. An answer for a diff no longer selected, or a file that could not be read
    /// for a restored tab, is dropped.
    pub(super) fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Status(result) => self.on_status(result),
            Msg::Diff(selected, result) => self.on_diff(&selected, result),
            Msg::Done(result) => self.on_done(result),
            Msg::Committed(result) => self.on_committed(result),
            Msg::Quiet(result) => {
                if let Err(err) = result {
                    self.fail(err);
                }
            }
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
            Msg::Trash(items) => self.list_trash(items),
            Msg::AskDelete { path, files } => self.on_ask_delete(path, files),
            Msg::Plugins(plugins, errors) => self.on_plugins(plugins, &errors),
            Msg::Agent(request) => crate::agent::handle(self, request),
            Msg::Acp(event) => self.on_acp_event(event),
            Msg::PickedPath { purpose, path } => {
                self.actions
                    .push(super::Action::PickedPath { purpose, path });
            }
            Msg::HandoffOpen { target, trust } => self.on_handoff_open(target, trust),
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
