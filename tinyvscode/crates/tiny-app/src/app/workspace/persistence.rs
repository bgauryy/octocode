//! Parked workspaces share the active workspace's ordered persistence coordinator.
mod workers;
use super::ParkedWorkspace;
use crate::app::session::writer::{self, SavePayload, WorkspaceSlot};
use std::{path::Path, sync::Arc};
use tiny_core::config::Store;
pub(in crate::app) use workers::{spawn, wait};

impl ParkedWorkspace {
    pub(crate) fn checkpoint_background(
        &self,
        store: &Arc<Store>,
        home: &Path,
        ctx: &egui::Context,
    ) {
        let (slot, job) = self.terminal_save(home, ctx);
        if !slot.enqueue(job) {
            return;
        }
        let store = Arc::clone(store);
        spawn(home, move || {
            if let Err(error) =
                slot.drain_with(|job, ws, wt| writer::persist_to_store(&slot, &store, job, ws, wt))
            {
                workers::report(format_args!("workspace checkpoint: {error:#}"));
            }
        });
    }

    fn terminal_save(&self, home: &Path, ctx: &egui::Context) -> (Arc<WorkspaceSlot>, SavePayload) {
        let slot = writer::slot_for(
            home,
            &self.spec,
            &self.saved_session,
            &self.saved_folder_terminals,
        );
        let job = SavePayload {
            spec: self.spec.clone(),
            root: self.root.clone(),
            session: Some(self.checkpoint_session(ctx)),
            terms: (!self.restricted).then(|| self.current_folder_terminals()),
        };
        (slot, job)
    }

    /// Exit waits for older writes before saving the parked session and terminal state.
    pub(crate) fn persist_terminals(&self, store: &Store, home: &Path, ctx: &egui::Context) {
        if self.restricted || self.root.as_os_str().is_empty() {
            return;
        }
        let (slot, job) = self.terminal_save(home, ctx);
        let _ = slot.flush_sync_with(job, |job, ws, wt| {
            writer::persist_to_store(&slot, store, job, ws, wt)
        });
        crate::app::terminals::persist_terminal_snapshots(&self.terminals, store);
    }

    /// Queue on the UI thread before eviction; disk writes and compression stay off-frame.
    pub(crate) fn persist_terminals_off_thread(
        &self,
        store: &Arc<Store>,
        home: &Path,
        ctx: &egui::Context,
    ) {
        self.persist_terminals_with_cleanup(store, home, ctx, Vec::new());
    }

    pub(crate) fn persist_terminals_with_cleanup(
        &self,
        store: &Arc<Store>,
        home: &Path,
        ctx: &egui::Context,
        ids: Vec<u64>,
    ) {
        if self.restricted || self.root.as_os_str().is_empty() {
            return;
        }
        let (slot, job) = self.terminal_save(home, ctx);
        let drain = slot.enqueue(job);
        let texts = crate::app::terminals::scrollback_texts(&self.terminals);
        let store = Arc::clone(store);
        spawn(home, move || {
            if drain {
                if let Err(error) = slot
                    .drain_with(|job, ws, wt| writer::persist_to_store(&slot, &store, job, ws, wt))
                {
                    workers::report(format_args!("terminal state persistence: {error:#}"));
                }
            } else {
                slot.wait_idle();
            }
            if let Err(error) = crate::app::terminals::save_scrollback_texts(texts, &store) {
                workers::report(format_args!("terminal snapshot: {error:#}"));
            }
            for id in ids {
                if let Err(error) = store.remove_terminal_snapshot(id) {
                    workers::report(format_args!("terminal snapshot cleanup: {error:#}"));
                }
            }
        });
    }
}
