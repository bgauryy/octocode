//! Work for a plugin that has no worker yet: a bounded queue of discrete jobs plus latest-wins
//! replaceable state, handed to the worker when its activation completes.

use std::collections::VecDeque;

use crate::host::worker::{PluginWorker, Rejection, Replaceable, WORKER_QUEUE_CAPACITY, WorkerJob};

/// What waits for an activation in flight.
#[derive(Default)]
pub(crate) struct PendingWork {
    /// Discrete jobs, in order; at most [`WORKER_QUEUE_CAPACITY`], like a running worker's queue.
    jobs: VecDeque<WorkerJob>,
    /// Snapshot events and view refreshes: one entry each, the newest wins.
    state: Replaceable,
}

impl PendingWork {
    /// Queues a discrete job; refused (and never run) when as many wait as a worker could hold.
    pub(crate) fn push(&mut self, job: WorkerJob) -> Result<(), Rejection> {
        if self.jobs.len() >= WORKER_QUEUE_CAPACITY {
            return Err(Rejection::Busy);
        }
        self.jobs.push_back(job);
        Ok(())
    }

    pub(crate) fn snapshot(&mut self, kind: &str, payload_json: String) {
        self.state.events.insert(kind.to_owned(), payload_json);
    }

    pub(crate) fn view(&mut self, view: String, is_v1: bool) {
        self.state.views.insert((view, is_v1));
    }

    pub(crate) fn has_work(&self) -> bool {
        !self.jobs.is_empty() || !self.state.views.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Hands everything to `worker`, in order; returns the labels of jobs it refused.
    pub(crate) fn flush(&mut self, worker: &PluginWorker) -> Vec<(String, Rejection)> {
        let mut refused = Vec::new();
        for job in self.jobs.drain(..) {
            let label = job.label();
            if let Err(rejection) = worker.send(job) {
                refused.push((label, rejection));
            }
        }
        worker.absorb(std::mem::take(&mut self.state));
        refused
    }
}
