//! Checkpoint before releasing a workspace; failed writes leave its runtime owned and visible.
use super::ParkedWorkspace;
use crate::app::{
    App,
    session::writer::{self, SavePayload},
    tabs::Tab,
};
use std::sync::mpsc::{self, Receiver};
use tiny_core::config::{Session, WorkspaceSpec};

#[derive(Debug)]
pub(crate) struct CloseJob {
    key: String,
    captured: Session,
    stop: bool,
    result: Receiver<anyhow::Result<()>>,
}

impl ParkedWorkspace {
    pub(in crate::app) fn checkpoint_session(&self, ctx: &egui::Context) -> Session {
        let mut session = self.view_session.clone();
        session.cli_chats = self.agent.cli_chat.checkpoint();
        session.active_cli = self.agent.cli_chat.active;
        session.editors = self
            .tabs
            .iter()
            .filter_map(|tab| match tab {
                Tab::Editor(editor) => Some((editor.path.clone(), editor.checkpoint(ctx))),
                _ => None,
            })
            .chain(
                self.restore_editors
                    .iter()
                    .map(|(path, state)| (path.clone(), state.clone())),
            )
            .collect();
        session
    }
}

impl App {
    pub(crate) fn workspace_close_summary(&self, key: &str) -> String {
        let (drafts, shells, agent, debugger) = if self.workspace_spec.storage_key() == key {
            (
                self.tabs
                    .iter()
                    .filter(|tab| matches!(tab, Tab::Editor(ed) if ed.dirty))
                    .count(),
                self.terminals.len(),
                self.agent.connections.busy(&self.agent.acp) || self.agent.cli_chat.running(),
                self.ui_state.debugger.is_active(),
            )
        } else if let Some(p) = self
            .parked_workspaces
            .iter()
            .find(|p| p.spec.storage_key() == key)
        {
            (
                p.dirty_tab_count(),
                p.terminals.len(),
                p.agent_busy(),
                p.debugger.is_active(),
            )
        } else {
            return "Workspace is already closed.".into();
        };
        format!(
            "{drafts} unsaved files · {shells} terminals · Agent {} · Debugger {}",
            if agent { "running" } else { "idle" },
            if debugger { "running" } else { "idle" }
        )
    }

    pub(crate) fn keep_workspace_running(&mut self, key: &str) {
        if self.workspace_spec.storage_key() == key {
            self.switch_workspace(WorkspaceSpec::NoWorkspace);
        }
    }

    pub(crate) fn checkpoint_and_close_workspace(&mut self, key: &str, stop: bool) {
        if self.ui_state.workspace_closing.is_some() {
            return;
        }
        if self.workspace_spec.storage_key() == key {
            if self.opening > 0 {
                self.notify(
                    "Files are still opening. Try closing again when they finish.",
                    true,
                );
                return;
            }
            self.switch_workspace(WorkspaceSpec::NoWorkspace);
        }
        let Some(parked) = self
            .parked_workspaces
            .iter()
            .find(|p| p.spec.storage_key() == key)
        else {
            return;
        };
        if !parked.opening_paths.is_empty() {
            self.notify(
                "Activate this workspace to finish opening its files before closing it.",
                true,
            );
            return;
        }
        let Some(store) = self.store.clone() else {
            self.notify("State storage is unavailable; workspace kept open.", true);
            return;
        };
        let captured = parked.checkpoint_session(&self.ctx);
        let slot = writer::slot_for(
            &self.home,
            &parked.spec,
            &parked.saved_session,
            &parked.saved_folder_terminals,
        );
        let payload = SavePayload {
            spec: parked.spec.clone(),
            root: parked.root.clone(),
            session: Some(captured.clone()),
            terms: (!parked.restricted).then(|| parked.current_folder_terminals()),
        };
        let texts = crate::app::terminals::scrollback_texts(&parked.terminals);
        let (tx, result) = mpsc::channel();
        let ctx = self.ctx.clone();
        self.ui_state.workspace_closing = Some(CloseJob {
            key: key.into(),
            captured,
            stop,
            result,
        });
        super::persistence::spawn(&self.home, move || {
            let saved = slot.flush_sync_with(payload, |job, ws, wt| {
                writer::persist_to_store(&slot, &store, job, ws, wt)
            });
            let saved =
                saved.and_then(|()| crate::app::terminals::save_scrollback_texts(texts, &store));
            let _ = tx.send(saved);
            ctx.request_repaint();
        });
    }

    pub(crate) fn poll_workspace_close(&mut self) {
        let Some(job) = &self.ui_state.workspace_closing else {
            return;
        };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("checkpoint worker disconnected"))
            }
        };
        let Some(job) = self.ui_state.workspace_closing.take() else {
            return;
        };
        if let Err(error) = result {
            self.fail(error);
            return;
        }
        let Some(index) = self
            .parked_workspaces
            .iter()
            .position(|p| p.spec.storage_key() == job.key)
        else {
            return;
        };
        let parked = &self.parked_workspaces[index];
        if parked.checkpoint_session(&self.ctx) != job.captured {
            self.notify("Workspace changed during its checkpoint; it remains open. Close again to save the latest changes.", true);
            return;
        }
        if !job.stop && (parked.agent_busy() || parked.debugger.is_active()) {
            self.notify(
                "Workspace has running work and remains in the background.",
                false,
            );
            return;
        }
        let mut parked = self.parked_workspaces.remove(index);
        writer::release_closed(&self.home, &parked.spec);
        parked.release_ui_state(&self.ctx);
        parked.agent.stop_socket();
        parked.stop_lsp();
        if job.stop {
            parked.debugger.stop();
            parked.kill_shells();
        }
        self.notify(
            "Workspace checkpoint saved. Reopen it from Recent to resume.",
            false,
        );
    }
}

impl App {
    pub(super) fn restore_cold_checkpoint(&mut self) {
        let saved = match self
            .store
            .as_ref()
            .map(|s| s.workspace_session(&self.workspace_spec))
            .transpose()
        {
            Ok(saved) => saved.flatten(),
            Err(error) => {
                self.notify(
                    format!("Workspace recovery failed; saved state was retained: {error:#}"),
                    true,
                );
                None
            }
        };
        if let Some(session) = saved.clone() {
            self.restore_session(session);
        }
        self.saved_session = saved.unwrap_or_else(|| self.session());
    }
}
