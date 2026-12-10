//! Live per-worker rows for a running `swarm` call: workers record their state on a shared board
//! and the calling thread relays snapshots as `tool_call_update` frames (in progress, never
//! journaled), at most one per [`MIN_GAP`] plus one final frame once every worker is done. The
//! settled rows, briefs included, are journaled with the call's completed card instead.
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::{HostUpdate, State, turn_usage};

/// `_meta` key of a swarm call's live worker rows.
pub(in crate::agent) const META: &str = crate::acp::SWARM_PROGRESS;
const MIN_GAP: Duration = Duration::from_millis(250);
const MAX_ACTION_CHARS: usize = 120;

/// What the board knows of a worker before it runs: `(id, role, mode, model, turn state,
/// brief {plan, goals, kpis, references})`.
pub(super) type Seat = (String, String, String, String, Arc<Mutex<State>>, Value);

/// The most recent calls kept per worker for its read-only drill-down.
pub(super) const TRAIL_LEN: usize = 20;

struct Row {
    id: String,
    role: String,
    mode: String,
    model: String,
    usage: Arc<Mutex<State>>,
    brief: Value,
    status: &'static str,
    started: Option<Instant>,
    started_at: Option<u64>,
    elapsed_ms: Option<u64>,
    rounds: usize,
    tool_calls: usize,
    last_action: Option<String>,
    last_note: Option<String>,
    trail: VecDeque<Value>,
    stopped: bool,
}

pub(in crate::agent) struct Board {
    rows: Mutex<Vec<Row>>,
    ping: Mutex<Sender<()>>,
}

/// One finished call of a worker, for its row and trail.
pub(super) struct Call<'a> {
    pub tool: &'a str,
    pub summary: String,
    pub ok: bool,
    pub elapsed_ms: u64,
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_ACTION_CHARS)
        .collect()
}

impl Board {
    pub(super) fn new(workers: Vec<Seat>, ping: Sender<()>) -> Self {
        let rows = workers
            .into_iter()
            .map(|(id, role, mode, model, usage, brief)| Row {
                id,
                role,
                mode,
                model,
                usage,
                brief,
                status: "queued",
                started: None,
                started_at: None,
                elapsed_ms: None,
                rounds: 0,
                tool_calls: 0,
                last_action: None,
                last_note: None,
                trail: VecDeque::new(),
                stopped: false,
            })
            .collect();
        Self {
            rows: Mutex::new(rows),
            ping: Mutex::new(ping),
        }
    }

    fn edit(&self, index: usize, change: impl FnOnce(&mut Row)) {
        if let Some(row) = self.rows.lock().expect("swarm board").get_mut(index) {
            change(row);
        }
        let _ = self.ping.lock().expect("swarm board ping").send(());
    }

    pub(super) fn start(&self, index: usize) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        self.edit(index, |row| {
            row.status = "running";
            row.started = Some(Instant::now());
            row.started_at = Some(now);
        });
    }

    /// A worker finished `call` in round `rounds`.
    pub(super) fn call(&self, index: usize, rounds: usize, call: &Call<'_>) {
        let action = clean(format!("{} {}", call.tool, call.summary).trim());
        let entry = json!({
            "tool": call.tool, "summary": clean(&call.summary),
            "status": if call.ok { "completed" } else { "failed" }, "elapsedMs": call.elapsed_ms,
        });
        self.edit(index, |row| {
            row.rounds = rounds;
            row.tool_calls += 1;
            row.last_action = Some(action);
            if row.trail.len() == TRAIL_LEN {
                row.trail.pop_front();
            }
            row.trail.push_back(entry);
        });
    }

    /// The visible text a worker wrote in its latest round: its partial result if stopped.
    pub(super) fn note(&self, index: usize, text: &str) {
        if !text.trim().is_empty() {
            let text = text.trim().to_owned();
            self.edit(index, |row| row.last_note = Some(text));
        }
    }

    /// Marks a queued or running worker stopped and returns its turn state to cancel.
    pub(in crate::agent) fn stop(&self, worker_id: &str) -> Option<Arc<Mutex<State>>> {
        let mut rows = self.rows.lock().expect("swarm board");
        let row = rows
            .iter_mut()
            .find(|row| row.id == worker_id && matches!(row.status, "queued" | "running"))?;
        row.stopped = true;
        Some(Arc::clone(&row.usage))
    }

    /// A stopped worker's outcome: what it had, marked stopped.
    pub(super) fn settle_stopped(&self, index: usize, outcome: &mut Value) {
        let rows = self.rows.lock().expect("swarm board");
        let Some(row) = rows.get(index).filter(|row| row.stopped) else {
            return;
        };
        outcome["status"] = json!("stopped");
        if outcome["result"].as_str().is_none_or(str::is_empty) {
            outcome["result"] =
                json!(row.last_note.clone().unwrap_or_else(|| {
                    "Stopped by the user before writing a result.".to_owned()
                }));
        }
        if let Some(fields) = outcome.as_object_mut() {
            fields.remove("error");
        }
    }

    pub(super) fn finish(&self, index: usize, outcome: &Value) {
        let status = match outcome["status"].as_str() {
            Some("completed") => "completed",
            Some("incomplete") => "incomplete",
            Some("stopped") => "stopped",
            _ => "failed",
        };
        self.edit(index, |row| {
            row.status = status;
            row.elapsed_ms = Some(elapsed(row.started));
            if let Some(rounds) = outcome["rounds"].as_u64() {
                row.rounds = usize::try_from(rounds).unwrap_or(usize::MAX);
            }
        });
    }

    fn done(&self) -> bool {
        self.rows
            .lock()
            .expect("swarm board")
            .iter()
            .all(|row| !matches!(row.status, "queued" | "running"))
    }

    /// The rows; a `settled` frame (the journaled one) also carries each worker's brief.
    pub(super) fn snapshot(&self, settled: bool) -> Value {
        let rows = self.rows.lock().expect("swarm board");
        let workers: Vec<Value> = rows
            .iter()
            .map(|row| {
                let usage = row.usage.lock().expect("worker state mutex").cache.clone();
                let mut out = json!({
                    "id": row.id, "role": row.role, "mode": row.mode, "status": row.status,
                    "model": row.model, "startedAt": row.started_at,
                    "elapsedMs": row.elapsed_ms.unwrap_or_else(|| elapsed(row.started)),
                    "rounds": row.rounds, "toolCalls": row.tool_calls,
                    "lastAction": row.last_action, "trail": row.trail,
                    "modelRequests": usage.responses.unwrap_or(0),
                    "inputTokens": usage.input.tokens, "outputTokens": usage.output.tokens,
                    "cacheReadTokens": usage.cache_read.tokens,
                    "cacheWriteTokens": usage.cache_write.tokens,
                });
                if settled {
                    out["brief"] = row.brief.clone();
                }
                out
            })
            .collect();
        json!({ "workers": workers })
    }
}

fn elapsed(started: Option<Instant>) -> u64 {
    started.map_or(0, |at| {
        u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
    })
}

/// Relays board changes until every worker is done, then sends the final rows. The turn's
/// cumulative usage (`turn`: state and model) goes out alongside at most once per second.
pub(super) fn relay(
    update: &mut HostUpdate,
    call_id: &str,
    board: &Board,
    pings: &Receiver<()>,
    turn: (&Mutex<State>, &str),
) {
    let mut usage_at = None;
    let frame = |board: &Board| {
        let mut update =
            json!({"sessionUpdate":"tool_call_update","toolCallId":call_id,"status":"in_progress"});
        update["_meta"][META] = board.snapshot(false);
        update
    };
    let mut last: Option<Instant> = None;
    let mut dirty = true;
    while !board.done() {
        match pings.recv_timeout(MIN_GAP) {
            Ok(()) => dirty = true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if dirty && last.is_none_or(|at| at.elapsed() >= MIN_GAP) {
            let _ = update(frame(board));
            last = Some(Instant::now());
            dirty = false;
        }
        turn_usage::tick(update, turn.0, turn.1, &mut usage_at, false);
    }
    let _ = update(frame(board));
    turn_usage::tick(update, turn.0, turn.1, &mut usage_at, true);
}
