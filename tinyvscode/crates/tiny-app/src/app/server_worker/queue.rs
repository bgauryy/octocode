//! The jobs waiting for one language server's worker. The UI thread pushes without waiting;
//! the worker takes them in order. A document keeps at most its latest unsent revision on
//! either side of each save: a burst of edits is sent as its last text, a save stays at the
//! revision that was saved, and a newer question of one kind replaces an older one still
//! waiting. So a slow server holds a bounded number of snapshots per document.

use std::collections::VecDeque;
use std::mem::discriminant;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::LspJob;

/// The queue a worker and the app share. Cloning it shares it.
#[derive(Clone, Default)]
pub(crate) struct Jobs(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<LspJob>,
    /// Set when the server is dropped or has exited: the worker takes nothing more.
    closed: bool,
}

impl Jobs {
    fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves the queue usable: every update is whole.
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues a job; never waits for the worker.
    pub(crate) fn push(&self, job: LspJob) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        enqueue(&mut state.jobs, job);
        drop(state);
        self.0.ready.notify_one();
    }

    /// The next job, waiting for one; `None` once the queue is closed.
    pub(super) fn pop(&self) -> Option<LspJob> {
        let mut state = self.state();
        loop {
            if state.closed {
                return None;
            }
            if let Some(job) = state.jobs.pop_front() {
                return Some(job);
            }
            state = self
                .0
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Ends the worker: the jobs still waiting are dropped.
    pub(in crate::app) fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.jobs.clear();
        drop(state);
        self.0.ready.notify_all();
    }

    /// Every job waiting, in order, without waiting for more.
    #[cfg(test)]
    pub(super) fn take_all(&self) -> Vec<LspJob> {
        self.state().jobs.drain(..).collect()
    }

    /// The document text the waiting jobs hold, in bytes.
    #[cfg(test)]
    pub(in crate::app) fn bytes(&self) -> usize {
        self.state().jobs.iter().map(LspJob::text_len).sum()
    }
}

/// Adds `job` to `jobs`, keeping only what the server still needs for its document.
pub(super) fn enqueue(jobs: &mut VecDeque<LspJob>, job: LspJob) {
    let path = job.path().to_owned();
    match &job {
        // A newer question of a kind replaces the waiting one: the editor wants only the
        // newest answer of each kind.
        LspJob::Ask { request, .. } => {
            let kind = discriminant(&request.ask);
            jobs.retain(|queued| {
                !matches!(queued, LspJob::Ask { path: p, request: r }
                    if *p == path && discriminant(&r.ask) == kind)
            });
        }
        // What a closed document still waited for no longer matters; a save stays.
        LspJob::Close(_) => jobs.retain(|queued| {
            queued.path() != path
                || matches!(
                    queued,
                    LspJob::Sync { saved: true, .. }
                        | LspJob::SyncDelta { saved: true, .. }
                        | LspJob::Close(_)
                        | LspJob::Headless { .. }
                )
        }),
        LspJob::Revision { .. } | LspJob::Sync { .. } | LspJob::SyncDelta { .. } => {
            jobs.retain(|queued| !matches!(queued, LspJob::Revision { path: p, .. } if *p == path));
        }
        LspJob::Headless { .. } => {}
    }
    jobs.push_back(job);
    merge_syncs(jobs, &path);
}

/// Merges each `Sync` of `path` into the one before it when no other job of `path` is
/// between them, unless that would carry an unsaved revision across a save: unsaved v1,
/// saved v2, unsaved v3 stays two syncs (v2 saved, then v3).
fn merge_syncs(jobs: &mut VecDeque<LspJob>, path: &Path) {
    let mut previous: Option<usize> = None;
    let mut index = 0;
    while let Some(job) = jobs.get(index) {
        if job.path() != path {
            index += 1;
            continue;
        }
        let merge = match (previous.and_then(|at| jobs.get(at)), job) {
            (Some(LspJob::Sync { saved: before, .. }), LspJob::Sync { saved: after, .. }) => {
                !before || *after
            }
            _ => false,
        };
        if merge
            && let Some(LspJob::Sync { text, saved, .. }) = jobs.remove(index)
            && let Some(LspJob::Sync {
                text: kept,
                saved: kept_saved,
                ..
            }) = previous.and_then(|at| jobs.get_mut(at))
        {
            *kept = text;
            *kept_saved = saved;
            continue;
        }
        previous = Some(index);
        index += 1;
    }
}
