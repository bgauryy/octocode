//! Per-workspace serialized session persistence coordinator.
//!
//! Guarantees:
//! 1. At most one writer commits to `redb` per `(home, WorkspaceSpec)` at a time, so an older
//!    snapshot can never finish after and overwrite a newer snapshot.
//! 2. Intermediate snapshots arriving while a commit is in flight coalesce into `pending`.
//! 3. `committed_session` / `committed_terms` advance strictly *after* `store` commits succeed;
//!    a failed commit leaves the previous committed state intact so unchanged retries run.
//! 4. Synchronous exit flushes (`flush_sync`) wait for any in-flight background commit to finish
//!    before writing the final state.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use anyhow::Result;
use tiny_core::config::{FolderTerminals, Session, Store, WorkspaceSpec};

#[derive(Clone, PartialEq, Eq)]
struct SlotKey {
    home: PathBuf,
    spec: WorkspaceSpec,
}

#[derive(Clone)]
pub(in crate::app) struct SavePayload {
    pub spec: WorkspaceSpec,
    pub root: PathBuf,
    pub session: Option<Session>,
    pub terms: Option<FolderTerminals>,
}

struct SlotState {
    seeded: bool,
    committed_session: Session,
    committed_terms: FolderTerminals,
    in_flight: bool,
    in_flight_target: Option<(Option<Session>, Option<FolderTerminals>)>,
    pending: Option<SavePayload>,
}

pub(in crate::app) struct WorkspaceSlot {
    state: Mutex<SlotState>,
    idle: Condvar,
}

type SlotEntry = (SlotKey, Arc<WorkspaceSlot>);

const MAX_WORKSPACE_SLOTS: usize = 64;

static SLOTS: OnceLock<Mutex<Vec<SlotEntry>>> = OnceLock::new();

fn prune_idle_slots(entries: &mut Vec<SlotEntry>) {
    while entries.len() >= MAX_WORKSPACE_SLOTS {
        let Some(victim) = entries.iter().position(|(_, slot)| {
            Arc::strong_count(slot) == 1
                && slot
                    .state
                    .try_lock()
                    .is_ok_and(|st| !st.in_flight && st.pending.is_none())
        }) else {
            break;
        };
        entries.remove(victim);
    }
}

pub(in crate::app) fn slot_for(
    home: &Path,
    spec: &WorkspaceSpec,
    seed_session: &Session,
    seed_terms: &FolderTerminals,
) -> Arc<WorkspaceSlot> {
    let map_mutex = SLOTS.get_or_init(|| Mutex::new(Vec::new()));
    let key = SlotKey {
        home: home.to_path_buf(),
        spec: spec.clone(),
    };
    let slot = {
        let mut entries = map_mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(idx) = entries.iter().position(|(k, _)| *k == key) {
            let entry = entries.remove(idx);
            let arc = Arc::clone(&entry.1);
            entries.push(entry);
            arc
        } else {
            prune_idle_slots(&mut entries);
            let created = Arc::new(WorkspaceSlot {
                state: Mutex::new(SlotState {
                    seeded: false,
                    committed_session: Session::default(),
                    committed_terms: FolderTerminals::default(),
                    in_flight: false,
                    in_flight_target: None,
                    pending: None,
                }),
                idle: Condvar::new(),
            });
            entries.push((key, Arc::clone(&created)));
            created
        }
    };
    {
        let mut st = slot
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !st.seeded {
            st.seeded = true;
            st.committed_session = seed_session.clone();
            st.committed_terms = seed_terms.clone();
        }
    }
    slot
}

impl WorkspaceSlot {
    pub(in crate::app) fn wait_idle(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while state.in_flight {
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Queues `payload` if it differs from the last committed (or already queued) snapshot.
    /// Returns `true` when the caller should spawn the single background drain loop for this slot.
    pub(in crate::app) fn enqueue(&self, mut payload: SavePayload) -> bool {
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pending) = &st.pending {
            if payload.session.is_none() {
                payload.session.clone_from(&pending.session);
            }
            if payload.terms.is_none() {
                payload.terms.clone_from(&pending.terms);
            }
        }
        if let Some(pending) = &st.pending
            && pending.session == payload.session
            && pending.terms == payload.terms
        {
            return false;
        }
        if st.pending.is_none()
            && let Some((ref cur_s, ref cur_t)) = st.in_flight_target
            && *cur_s == payload.session
            && *cur_t == payload.terms
        {
            return false;
        }
        let sess_same = payload
            .session
            .as_ref()
            .is_none_or(|s| *s == st.committed_session);
        let terms_same = payload
            .terms
            .as_ref()
            .is_none_or(|ft| *ft == st.committed_terms);
        if st.pending.is_none() && !st.in_flight && sess_same && terms_same {
            return false;
        }
        st.pending = Some(payload);
        if st.in_flight {
            false
        } else {
            st.in_flight = true;
            true
        }
    }

    /// Drains queued snapshots in strict order using `commit_fn`, advancing `committed_*` only
    /// when `commit_fn` succeeds.
    pub(in crate::app) fn drain_with<F>(&self, mut commit_fn: F) -> Result<()>
    where
        F: FnMut(&SavePayload, bool, bool) -> Result<()>,
    {
        let mut last_res = Ok(());
        loop {
            let (job, write_sess, write_terms) = {
                let mut st = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(job) = st.pending.take() else {
                    st.in_flight = false;
                    st.in_flight_target = None;
                    self.idle.notify_all();
                    return last_res;
                };
                let write_sess = job
                    .session
                    .as_ref()
                    .is_some_and(|s| *s != st.committed_session);
                let write_terms = job
                    .terms
                    .as_ref()
                    .is_some_and(|ft| *ft != st.committed_terms);
                st.in_flight_target = Some((job.session.clone(), job.terms.clone()));
                (job, write_sess, write_terms)
            };
            if !write_sess && !write_terms {
                continue;
            }
            let res = commit_fn(&job, write_sess, write_terms);
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.in_flight_target = None;
            match res {
                Ok(()) => {
                    if let Some(session) = job.session
                        && write_sess
                    {
                        st.committed_session = session;
                    }
                    if let Some(ft) = job.terms
                        && write_terms
                    {
                        st.committed_terms = ft;
                    }
                    last_res = Ok(());
                }
                Err(err) => {
                    last_res = Err(err);
                }
            }
        }
    }

    /// Waits for prior queued writes, commits the supplied fields, then drains work
    /// queued during that commit. A terminal-only flush never replaces editor state.
    pub(in crate::app) fn flush_sync_with<F>(
        &self,
        final_payload: SavePayload,
        mut commit_fn: F,
    ) -> Result<()>
    where
        F: FnMut(&SavePayload, bool, bool) -> Result<()>,
    {
        let write_sess = {
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while st.in_flight {
                st = self
                    .idle
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            st.in_flight = true;
            final_payload
                .session
                .as_ref()
                .is_some_and(|s| *s != st.committed_session)
        };
        let res = commit_fn(&final_payload, write_sess, final_payload.terms.is_some());
        let more = {
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if res.is_ok() {
                if let Some(session) = final_payload.session {
                    st.committed_session = session;
                }
                if let Some(ft) = final_payload.terms {
                    st.committed_terms = ft;
                }
            }
            let more = st.pending.is_some();
            if !more {
                st.in_flight = false;
                self.idle.notify_all();
            }
            more
        };
        if more {
            self.drain_with(commit_fn)?;
        }
        res
    }
}

/// A closed workspace no longer needs the coordinator's committed draft allocations.
/// Queued writes keep their slot until they have acknowledged completion.
pub(in crate::app) fn release_closed(home: &Path, spec: &WorkspaceSpec) {
    let Some(slots) = SLOTS.get() else {
        return;
    };
    let mut slots = slots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    slots.retain(|(key, slot)| {
        if key.home != home || key.spec != *spec {
            return true;
        }
        let state = slot
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.in_flight || state.pending.is_some()
    });
}

pub(in crate::app) fn persist_to_store(
    slot: &WorkspaceSlot,
    store: &Store,
    job: &SavePayload,
    write_sess: bool,
    write_terms: bool,
) -> Result<()> {
    anyhow::ensure!(
        job.spec.primary_root() == Some(job.root.as_path()),
        "workspace checkpoint root changed"
    );
    let (expected_session, expected_terms) = {
        let state = slot
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            state.committed_session.clone(),
            state.committed_terms.clone(),
        )
    };
    store.compare_workspace_state(
        &job.spec,
        write_sess.then_some(&expected_session),
        write_terms.then_some(&expected_terms),
        job.session.as_ref().filter(|_| write_sess),
        job.terms.as_ref().filter(|_| write_terms),
    )
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "writer_partial_tests.rs"]
mod partial_tests;
