//! Live per-worker rows for a running `swarm` call: workers record their state on a shared board
//! and the calling thread relays snapshots as `tool_call_update` frames (in progress, never
//! journaled), at most one per [`MIN_GAP`] plus one final frame once every worker is done.
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::HostUpdate;

/// `_meta` key of a swarm call's live worker rows.
pub(in crate::agent) const META: &str = "tinyeditor/swarm";
const MIN_GAP: Duration = Duration::from_millis(250);
const MAX_ACTION_CHARS: usize = 120;

struct Row {
    id: String,
    role: String,
    mode: String,
    status: &'static str,
    started: Option<Instant>,
    elapsed_ms: Option<u64>,
    rounds: usize,
    last_action: Option<String>,
}

pub(super) struct Board {
    rows: Mutex<Vec<Row>>,
    ping: Mutex<Sender<()>>,
}

impl Board {
    /// `workers`: `(id, role, mode)` in call order.
    pub(super) fn new(workers: Vec<(String, String, String)>, ping: Sender<()>) -> Self {
        let rows = workers
            .into_iter()
            .map(|(id, role, mode)| Row {
                id,
                role,
                mode,
                status: "queued",
                started: None,
                elapsed_ms: None,
                rounds: 0,
                last_action: None,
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
        self.edit(index, |row| {
            row.status = "running";
            row.started = Some(Instant::now());
        });
    }

    /// A worker finished a tool round; `action` names its last call (`read src/lib.rs`).
    pub(super) fn step(&self, index: usize, rounds: usize, action: &str) {
        let action: String = action
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_ACTION_CHARS)
            .collect();
        self.edit(index, |row| {
            row.rounds = rounds;
            row.last_action = Some(action);
        });
    }

    pub(super) fn finish(&self, index: usize, outcome: &Value) {
        let status = match outcome["status"].as_str() {
            Some("completed") => "completed",
            Some("incomplete") => "incomplete",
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

    fn snapshot(&self) -> Value {
        let rows = self.rows.lock().expect("swarm board");
        let workers: Vec<Value> = rows
            .iter()
            .map(|row| {
                json!({
                    "id": row.id, "role": row.role, "mode": row.mode, "status": row.status,
                    "elapsedMs": row.elapsed_ms.unwrap_or_else(|| elapsed(row.started)),
                    "rounds": row.rounds, "lastAction": row.last_action,
                })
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

/// Relays board changes until every worker is done, then sends the final rows.
pub(super) fn relay(update: &mut HostUpdate, call_id: &str, board: &Board, pings: &Receiver<()>) {
    let frame = |board: &Board| {
        let mut update =
            json!({"sessionUpdate":"tool_call_update","toolCallId":call_id,"status":"in_progress"});
        update["_meta"][META] = board.snapshot();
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
    }
    let _ = update(frame(board));
}
