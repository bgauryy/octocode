//! Per-plugin background worker: a bounded queue of discrete jobs (`capacity = 64`) that refuses
//! work it cannot take, latest-wins replaceable state (snapshot events, view refreshes) that never
//! needs a slot and is drained after every job, cancellation tickets checked at dequeue, a
//! generation on every reply, an explicit stop, and fault isolation.

mod guest;
mod job;
#[cfg(test)]
mod tests;
mod tool;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::Context;

pub use guest::Guest;
pub use job::{JobTicket, Rejection, WorkerJob, WorkerReply, WorkerStats};
pub use tool::{TOOL_WAIT, ToolCall, ToolFailure, await_tool};

use crate::app::Msg;

/// Bounded queue depth per plugin worker.
pub const WORKER_QUEUE_CAPACITY: usize = 64;
/// Consecutive Wasm trap threshold before isolating a plugin as `Faulted`.
const MAX_CONSECUTIVE_FAULTS: u32 = 5;

/// Latest-wins state: the newest payload per snapshot event (`editor:active-changed`,
/// `editor:selection-changed`, `git:status-changed`) and the views to render again.
#[derive(Default)]
pub struct Replaceable {
    pub events: BTreeMap<String, String>,
    /// `(view id, is_v1)`.
    pub views: BTreeSet<(String, bool)>,
}

impl Replaceable {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.views.is_empty()
    }
}

#[derive(Default)]
struct Pending {
    state: Replaceable,
    /// A wake is in the queue (or about to be).
    queued_wake: bool,
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    pending: Mutex<Pending>,
    accepted: AtomicU64,
    rejected: AtomicU64,
    executed: AtomicU64,
    abandoned: AtomicU64,
}

impl Shared {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where replies go: the UI thread, tagged with the plugin and the worker's generation.
struct Out {
    plugin: String,
    generation: u64,
    tx: Sender<Msg>,
    ctx: Context,
}

impl Out {
    fn send(&self, reply: WorkerReply) {
        let _ = self.tx.send(Msg::PluginWork {
            plugin: self.plugin.clone(),
            generation: self.generation,
            reply,
        });
        self.ctx.request_repaint();
    }
}

/// Handle held by [`crate::app::LoadedPlugin`] (and nothing else) to send jobs to its worker.
#[derive(Clone)]
pub struct PluginWorker {
    /// `None` is a wake: drain the replaceable state.
    tx: SyncSender<Option<WorkerJob>>,
    shared: Arc<Shared>,
}

impl PluginWorker {
    /// Spawns a dedicated background thread owning `guest`; every reply carries `generation`.
    pub fn spawn(
        plugin_id: String,
        generation: u64,
        guest: impl Guest,
        ui_tx: Sender<Msg>,
        ctx: Context,
    ) -> Self {
        let (tx, rx) = sync_channel(WORKER_QUEUE_CAPACITY);
        let shared = Arc::new(Shared::default());
        let background = Arc::clone(&shared);
        let out = Out {
            plugin: plugin_id,
            generation,
            tx: ui_tx,
            ctx,
        };
        std::thread::spawn(move || run(guest, &rx, &background, &out));
        Self { tx, shared }
    }

    /// Enqueues a discrete job, or says why it was refused (and so never runs).
    pub fn send(&self, job: WorkerJob) -> Result<(), Rejection> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Err(Rejection::Stopped);
        }
        match self.tx.try_send(Some(job)) {
            Ok(()) => {
                self.shared.accepted.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(TrySendError::Full(_)) => {
                self.shared.rejected.fetch_add(1, Ordering::Relaxed);
                Err(Rejection::Busy)
            }
            Err(TrySendError::Disconnected(_)) => Err(Rejection::Stopped),
        }
    }

    /// Replaces the pending payload of a snapshot event (latest wins).
    pub fn send_coalesced(&self, kind: &str, payload_json: String) {
        self.replace(|state| {
            state.events.insert(kind.to_owned(), payload_json);
        });
    }

    /// Asks for a view to be rendered again; repeated asks before it runs collapse into one.
    pub fn refresh_view(&self, view: String, is_v1: bool) {
        self.replace(|state| {
            state.views.insert((view, is_v1));
        });
    }

    /// Adds replaceable state carried over from before activation.
    pub fn absorb(&self, carried: Replaceable) {
        if carried.is_empty() {
            return;
        }
        self.replace(|state| {
            state.events.extend(carried.events);
            state.views.extend(carried.views);
        });
    }

    fn replace(&self, update: impl FnOnce(&mut Replaceable)) {
        if self.shared.stopped.load(Ordering::Acquire) {
            return;
        }
        let wake = {
            let mut pending = self.shared.pending();
            update(&mut pending.state);
            !std::mem::replace(&mut pending.queued_wake, true)
        };
        // A full queue needs no wake: the worker drains this state after the job it runs next.
        if wake && self.tx.try_send(None).is_err() {
            self.shared.pending().queued_wake = false;
        }
    }

    /// Stops the worker: it runs no further job (queued tool calls answer "stopped") and its
    /// replies already on the way carry a generation the UI no longer accepts.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Release);
        // Wake an idle worker so it exits now rather than at its next job.
        let _ = self.tx.try_send(None);
    }

    pub fn stats(&self) -> WorkerStats {
        WorkerStats {
            accepted: self.shared.accepted.load(Ordering::Relaxed),
            rejected: self.shared.rejected.load(Ordering::Relaxed),
            executed: self.shared.executed.load(Ordering::Relaxed),
            abandoned: self.shared.abandoned.load(Ordering::Relaxed),
        }
    }
}

fn run(mut guest: impl Guest, rx: &Receiver<Option<WorkerJob>>, shared: &Shared, out: &Out) {
    let mut faults = 0u32;
    while let Ok(item) = rx.recv() {
        if shared.stopped.load(Ordering::Acquire) {
            break;
        }
        let ran = item.and_then(|job| execute(&mut guest, job, shared, out));
        let drained = drain(&mut guest, shared, out);
        // Only guest calls count toward (or reset) the fault streak.
        for outcome in [ran, drained].into_iter().flatten() {
            match outcome {
                Ok(()) => faults = 0,
                Err(err) => {
                    faults += 1;
                    if faults >= MAX_CONSECUTIVE_FAULTS {
                        out.send(WorkerReply::Faulted(err));
                        return;
                    }
                }
            }
        }
    }
}

/// Runs the replaceable state gathered so far, newest payloads only; `None` when there was none.
fn drain(guest: &mut impl Guest, shared: &Shared, out: &Out) -> Option<Result<(), String>> {
    let state = {
        let mut pending = shared.pending();
        pending.queued_wake = false;
        std::mem::take(&mut pending.state)
    };
    if state.is_empty() {
        return None;
    }
    let mut last_err = None;
    for (kind, payload) in state.events {
        if let Err(err) = guest.event(&kind, &payload) {
            last_err = Some(format!("{err:#}"));
        }
    }
    for (view, is_v1) in state.views {
        let failed = if is_v1 {
            let result = guest.view_nodes(&view);
            let failed = result.as_ref().err().map(|e| format!("{e:#}"));
            out.send(WorkerReply::Nodes { view, result });
            failed
        } else {
            let result = guest.view(&view);
            let failed = result.as_ref().err().map(|e| format!("{e:#}"));
            out.send(WorkerReply::View { view, result });
            failed
        };
        last_err = failed.or(last_err);
    }
    Some(last_err.map_or(Ok(()), Err))
}

/// Runs one discrete job; `None` when its caller withdrew it before it started.
fn execute(
    guest: &mut impl Guest,
    job: WorkerJob,
    shared: &Shared,
    out: &Out,
) -> Option<Result<(), String>> {
    if let WorkerJob::AgentTool { ticket, .. } = &job
        && !ticket.start()
    {
        shared.abandoned.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    shared.executed.fetch_add(1, Ordering::Relaxed);
    let fault = |result: &anyhow::Result<String>| result.as_ref().err().map(|e| format!("{e:#}"));
    let failed = match job {
        WorkerJob::RunCommand {
            command,
            context,
            title,
        } => {
            let result = guest.run(&command, &context);
            let failed = fault(&result);
            out.send(WorkerReply::Output { title, result });
            failed
        }
        WorkerJob::RunMenuItem {
            command,
            context,
            title,
            call,
        } => {
            let selected = call.selection.as_ref().map(|s| s.text.as_str());
            let result = guest.run_on(&command, &context, selected);
            let failed = fault(&result);
            out.send(WorkerReply::Result {
                title,
                call,
                result,
            });
            failed
        }
        WorkerJob::Event { kind, payload_json } => fault(&guest.event(&kind, &payload_json)),
        WorkerJob::Notification {
            plugin_name,
            key,
            button,
        } => {
            let result = guest.notification(&key, &button);
            let failed = fault(&result);
            out.send(WorkerReply::Notice {
                plugin_name,
                result,
            });
            failed
        }
        WorkerJob::AgentTool {
            tool_name,
            arguments,
            reply,
            ..
        } => {
            let result = guest.agent_tool(&tool_name, &arguments);
            let failed = fault(&result);
            let _ = reply.send(result);
            failed
        }
    };
    Some(failed.map_or(Ok(()), Err))
}
