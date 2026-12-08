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
use tiny_config::{FolderTerminals, Session, Store, WorkspaceSpec};

#[derive(Clone, PartialEq, Eq)]
struct SlotKey {
    home: PathBuf,
    spec: WorkspaceSpec,
}

#[derive(Clone)]
pub(super) struct SavePayload {
    pub spec: WorkspaceSpec,
    pub root: PathBuf,
    pub session: Session,
    pub terms: Option<FolderTerminals>,
}

struct SlotState {
    seeded: bool,
    committed_session: Session,
    committed_terms: FolderTerminals,
    in_flight: bool,
    in_flight_target: Option<(Session, Option<FolderTerminals>)>,
    pending: Option<SavePayload>,
}

pub(super) struct WorkspaceSlot {
    state: Mutex<SlotState>,
    idle: Condvar,
}

type SlotEntry = (SlotKey, Arc<WorkspaceSlot>);

static SLOTS: OnceLock<Mutex<Vec<SlotEntry>>> = OnceLock::new();

pub(super) fn slot_for(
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
        if let Some((_, existing)) = entries.iter().find(|(k, _)| *k == key) {
            Arc::clone(existing)
        } else {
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
    /// Queues `payload` if it differs from the last committed (or already queued) snapshot.
    /// Returns `true` when the caller should spawn the single background drain loop for this slot.
    pub(super) fn enqueue(&self, payload: SavePayload) -> bool {
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let sess_same = payload.session == st.committed_session;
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
    pub(super) fn drain_with<F>(&self, mut commit_fn: F) -> Result<()>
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
                let write_sess = job.session != st.committed_session;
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
                    if write_sess {
                        st.committed_session = job.session;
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

    /// Waits for any in-flight background commit to finish, discards superseded pending work,
    /// and commits `final_payload` synchronously.
    pub(super) fn flush_sync_with<F>(&self, final_payload: SavePayload, commit_fn: F) -> Result<()>
    where
        F: FnOnce(&SavePayload, bool) -> Result<()>,
    {
        let write_sess = {
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.pending = None;
            while st.in_flight {
                st = self
                    .idle
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            st.pending = None;
            st.in_flight = true;
            final_payload.session != st.committed_session
        };
        let res = commit_fn(&final_payload, write_sess);
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        st.in_flight = false;
        if res.is_ok() {
            st.committed_session = final_payload.session;
            if let Some(ft) = final_payload.terms {
                st.committed_terms = ft;
            }
        }
        self.idle.notify_all();
        res
    }
}

pub(super) fn persist_to_store(
    store: &Store,
    job: &SavePayload,
    write_sess: bool,
    write_terms: bool,
) -> Result<()> {
    if write_sess {
        store.save_workspace_session(&job.spec, &job.session)?;
    }
    if write_terms && let Some(ft) = &job.terms {
        store.save_folder_terminals(&job.root, ft)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tiny_config::{SessionTab, Store};

    use super::*;

    fn sample_session(tab_name: &str) -> Session {
        Session {
            tabs: vec![SessionTab::Editor(PathBuf::from(tab_name))],
            active_tab: 0,
            ..Session::default()
        }
    }

    #[test]
    fn delayed_commit_coalesces_newer_snapshots_and_flush_on_exit_wins_deterministically() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap().0);
        let root = dir.path().join("ws");
        std::fs::create_dir_all(&root).unwrap();
        let spec = WorkspaceSpec::SingleFolder(root.clone());
        let slot = slot_for(
            dir.path(),
            &spec,
            &Session::default(),
            &FolderTerminals::default(),
        );

        let s1 = sample_session("older.rs");
        let s2 = sample_session("middle.rs");
        let s3 = sample_session("latest_on_exit.rs");

        assert!(slot.enqueue(SavePayload {
            spec: spec.clone(),
            root: root.clone(),
            session: s1,
            terms: None,
        }));

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let commits = Arc::new(AtomicUsize::new(0));
        let slot_bg = Arc::clone(&slot);
        let store_bg = Arc::clone(&store);
        let entered_bg = Arc::clone(&entered);
        let release_bg = Arc::clone(&release);
        let commits_bg = Arc::clone(&commits);

        let bg = std::thread::spawn(move || {
            slot_bg
                .drain_with(|job, ws, wt| {
                    let n = commits_bg.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        entered_bg.wait();
                        release_bg.wait();
                    }
                    persist_to_store(&store_bg, job, ws, wt)
                })
                .unwrap();
        });

        // Wait until commit #1 (`s1`) is paused mid-flight, then queue `s2` (coalesced) and
        // immediately flush `s3` on exit once `s1` unblocks.
        entered.wait();
        assert!(!slot.enqueue(SavePayload {
            spec: spec.clone(),
            root: root.clone(),
            session: s2,
            terms: None,
        }));

        let slot_exit = Arc::clone(&slot);
        let store_exit = Arc::clone(&store);
        let spec_exit = spec.clone();
        let root_exit = root.clone();
        let s3_expected = s3.clone();
        let exit_thread = std::thread::spawn(move || {
            slot_exit
                .flush_sync_with(
                    SavePayload {
                        spec: spec_exit,
                        root: root_exit,
                        session: s3_expected,
                        terms: None,
                    },
                    |job, ws| persist_to_store(&store_exit, job, ws, false),
                )
                .unwrap();
        });

        release.wait();
        bg.join().unwrap();
        exit_thread.join().unwrap();

        let reopened = store.workspace_session(&spec).unwrap().unwrap();
        assert_eq!(
            reopened.tabs, s3.tabs,
            "exit snapshot must never be overwritten by older worker"
        );
    }

    #[test]
    fn failed_commit_does_not_mark_snapshot_saved_so_unchanged_retry_succeeds() {
        let dir = tempfile::TempDir::new().unwrap();
        let store = Store::open(dir.path()).unwrap().0;
        let root = dir.path().join("ws-retry");
        std::fs::create_dir_all(&root).unwrap();
        let spec = WorkspaceSpec::SingleFolder(root.clone());
        let slot = slot_for(
            dir.path(),
            &spec,
            &Session::default(),
            &FolderTerminals::default(),
        );

        let target = sample_session("must_retry.rs");
        let payload = SavePayload {
            spec: spec.clone(),
            root,
            session: target.clone(),
            terms: None,
        };

        assert!(slot.enqueue(payload.clone()));
        let fail_once = AtomicBool::new(true);
        let res = slot.drain_with(|job, ws, wt| {
            if fail_once.swap(false, Ordering::SeqCst) {
                anyhow::bail!("simulated transient redb commit error");
            }
            persist_to_store(&store, job, ws, wt)
        });
        assert!(res.is_err());
        assert!(store.workspace_session(&spec).unwrap().is_none());

        // Re-submitting the EXACT SAME unchanged `payload` must enqueue again because the failed
        // commit did NOT advance `committed_session`!
        assert!(slot.enqueue(payload));
        slot.drain_with(|job, ws, wt| persist_to_store(&store, job, ws, wt))
            .unwrap();
        let saved = store.workspace_session(&spec).unwrap().unwrap();
        assert_eq!(saved.tabs, target.tabs);
    }
}
