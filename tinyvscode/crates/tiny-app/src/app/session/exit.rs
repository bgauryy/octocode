//! Acknowledged shutdown checkpoints: failure keeps the window open.
use super::writer::{self, SavePayload};
use crate::app::App;
use std::sync::mpsc::{self, Receiver};
use tiny_core::config::{Session, WorkspaceSpec};

#[derive(Debug)]
pub(crate) struct ExitCheckpoint {
    captured: Vec<(WorkspaceSpec, Session)>,
    result: Receiver<anyhow::Result<()>>,
}
impl App {
    fn exit_sessions(&self) -> Vec<(WorkspaceSpec, Session)> {
        let mut saved: Vec<_> = self
            .parked_workspaces
            .iter()
            .map(|p| (p.spec.clone(), p.checkpoint_session(&self.ctx)))
            .collect();
        if !self.workspace_spec.is_empty() {
            saved.push((self.workspace_spec.clone(), self.session()));
        }
        saved
    }
    pub(crate) fn running_workspace_work(&self) -> bool {
        self.agent.connections.busy(&self.agent.acp)
            || self.agent.cli_chat.running()
            || self.ui_state.debugger.is_active()
            || self
                .parked_workspaces
                .iter()
                .any(|p| p.agent_busy() || p.debugger.is_active())
    }
    pub(crate) fn begin_exit_checkpoint(&mut self) {
        if self.ui_state.exit_checkpoint.is_some() {
            return;
        }
        if self.opening > 0 {
            self.notify(
                "Files are still opening. Close again when they finish.",
                true,
            );
            return;
        }
        let Some(store) = self.store.clone() else {
            self.notify(
                "State storage is unavailable. The window remains open.",
                true,
            );
            return;
        };
        let captured = self.exit_sessions();
        let mut jobs = Vec::new();
        for (spec, session) in &captured {
            let (root, baseline, terms, saved_terms) = if *spec == self.workspace_spec {
                (
                    &self.root,
                    &self.saved_session,
                    (!self.restricted).then(|| self.current_folder_terminals()),
                    &self.saved_folder_terminals,
                )
            } else {
                let Some(p) = self.parked_workspaces.iter().find(|p| p.spec == *spec) else {
                    continue;
                };
                (
                    &p.root,
                    &p.saved_session,
                    (!p.restricted).then(|| p.current_folder_terminals()),
                    &p.saved_folder_terminals,
                )
            };
            let slot = writer::slot_for(&self.home, spec, baseline, saved_terms);
            jobs.push((
                slot,
                SavePayload {
                    spec: spec.clone(),
                    root: root.clone(),
                    session: Some(session.clone()),
                    terms,
                },
            ));
        }
        let texts = self
            .parked_workspaces
            .iter()
            .flat_map(|p| super::super::terminals::scrollback_texts(&p.terminals))
            .chain(super::super::terminals::scrollback_texts(&self.terminals))
            .collect();
        let (tx, result) = mpsc::channel();
        self.ui_state.exit_checkpoint = Some(ExitCheckpoint { captured, result });
        let ctx = self.ctx.clone();
        super::super::workspace::persistence::spawn(&self.home, move || {
            let result = jobs.into_iter().try_for_each(|(slot, payload)| {
                slot.flush_sync_with(payload, |job, ws, wt| {
                    writer::persist_to_store(&slot, &store, job, ws, wt)
                })
            });
            let result =
                result.and_then(|()| super::super::terminals::save_scrollback_texts(texts, &store));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub(crate) fn poll_exit_checkpoint(&mut self) {
        let Some(job) = &self.ui_state.exit_checkpoint else {
            return;
        };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("shutdown checkpoint worker stopped"))
            }
        };
        let Some(job) = self.ui_state.exit_checkpoint.take() else {
            return;
        };
        if let Err(error) = result {
            self.fail(error);
            return;
        }
        if self.exit_sessions() != job.captured {
            self.begin_exit_checkpoint();
            return;
        }
        self.quitting = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
