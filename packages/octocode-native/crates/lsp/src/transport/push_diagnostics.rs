//! Push-diagnostics cache for a JSON-RPC LSP connection.
//!
//! Records complete `textDocument/publishDiagnostics` notifications the server
//! pushes unprompted against the process's shared memory budget, and lets callers
//! wait for a report at (or above) a requested document version. The transport
//! admits each whole notification before this store sees it; pagination belongs
//! to the caller, so this store must never discard a report's suffix.

use crate::clock::LspClock;
use octocode_io::memo::{Memo, MemoryBudget};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;
use tokio::time::Instant;

struct PushDiagnosticsRecord {
    params: Value,
    empty_since: Option<Instant>,
    /// The document changed on the server after this report. A server that
    /// publishes only when its diagnostics change (typescript-language-server)
    /// never replaces it, so after a wait for a fresh report it still
    /// stands, flagged.
    superseded: AtomicBool,
}

pub(super) struct PushDiagnosticsStore {
    records: Memo<String, PushDiagnosticsRecord>,
    changed: Notify,
}

impl Default for PushDiagnosticsStore {
    fn default() -> Self {
        Self::with_budget(&octocode_engine::memory::MEMORY)
    }
}

impl PushDiagnosticsStore {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The reports are what the server said, not reused results: the store
    /// never opts in to the cache bypass ([`Memo::reusable`]), so a call with
    /// caching off reads what its server publishes while it waits.
    fn with_budget(budget: &'static MemoryBudget) -> Self {
        Self {
            records: Memo::new(budget),
            changed: Notify::new(),
        }
    }

    #[cfg(test)]
    fn record(&self, params: Value) {
        self.record_at(params, Instant::now());
    }

    pub(super) fn record_at(&self, params: Value, received: Instant) {
        let Some(uri) = params.get("uri").and_then(Value::as_str).map(str::to_owned) else {
            return;
        };
        // Repeated unversioned empty passes share the first timestamp.
        // A document sync supersedes the record and starts a new sequence.
        let empty_since = (!params["version"].is_number()
            && params["diagnostics"].as_array().is_some_and(Vec::is_empty))
        .then(|| self.empty_since(&uri).unwrap_or(received));
        let weight = std::mem::size_of::<PushDiagnosticsRecord>()
            .saturating_add(std::mem::size_of::<String>())
            .saturating_add(uri.len())
            .saturating_add(octocode_engine::json_size::heap_bytes(&params));
        // Admission and whole-entry eviction belong to the process budget.
        // An unretained report is unavailable, never an empty clean report.
        self.records.insert(
            uri,
            PushDiagnosticsRecord {
                params,
                empty_since,
                superseded: AtomicBool::new(false),
            },
            weight,
            None,
        );
        self.changed.notify_waiters();
    }

    /// The document's text changed on the server: its report, if any, is
    /// kept but marked, so a reader prefers a fresh publish and falls back
    /// to it only once none arrived in time.
    pub(super) fn supersede(&self, uri: &str) {
        if let Some(record) = self.records.get(uri) {
            record.value.superseded.store(true, Ordering::Relaxed);
        }
    }

    /// A file changed on disk, and the server was told: any document's report
    /// may now be out of date, as a new module can resolve another file's
    /// import.
    pub(super) fn supersede_all(&self) {
        for uri in self.records.contents().0 {
            self.supersede(&uri);
        }
    }

    pub(super) fn clear(&self, uri: &str) {
        self.records.remove(uri);
    }

    /// The report for `uri`: a fresh one (published since the last sync, at
    /// or above `min_version`), or, with `allow_superseded`, the one the
    /// last sync superseded, flagged `superseded: true`.
    pub(super) fn report(
        &self,
        uri: &str,
        min_version: Option<i64>,
        allow_superseded: bool,
    ) -> Option<Value> {
        // Memo releases its lock after cloning only the Arc: materializing a
        // large report never holds up other document publications or reads.
        let record = self.records.get(uri)?.value;
        let superseded = record.superseded.load(Ordering::Relaxed);
        if superseded && !allow_superseded {
            return None;
        }
        if let Some(min_version) = min_version
            && !superseded
        {
            // A record tagged with an older version belongs to a superseded
            // sync and must not be returned as fresh. A record WITHOUT a
            // version (typescript-language-server never sends one) is
            // accepted as current: every document sync marks the record it
            // held, so an unmarked one was published after that sync.
            if let Some(version) = record.params.get("version").and_then(Value::as_i64)
                && version < min_version
            {
                return None;
            }
        }
        Some(json!({
            "kind": "full",
            "items": record.params.get("diagnostics").cloned().unwrap_or_else(|| json!([])),
            "version": record.params.get("version").cloned().unwrap_or(Value::Null),
            "source": "push",
            "superseded": superseded,
        }))
    }

    /// Waits until every one of `documents` (`uri`, minimum version) has a
    /// fresh report, or `until` on `clock`; `true` when every one has.
    pub(super) async fn wait_for_all(
        &self,
        documents: &[(String, Option<i64>)],
        until: Instant,
        clock: &LspClock,
    ) -> bool {
        let all_fresh = || {
            documents
                .iter()
                .all(|(uri, min_version)| self.report(uri, *min_version, false).is_some())
        };
        self.wait_until(all_fresh, until, clock).await
    }

    fn empty_since(&self, uri: &str) -> Option<Instant> {
        let entry = self.records.get(uri)?.value;
        if entry.superseded.load(Ordering::Relaxed) {
            return None;
        }
        entry.empty_since
    }

    /// Only an unversioned empty pass may be provisional. A version or
    /// diagnostics ends the wait immediately. Neither a cached notification
    /// nor another empty pass can move the original deadline.
    pub(super) async fn settle_empty(
        &self,
        uri: &str,
        settle: std::time::Duration,
        until: Instant,
        clock: &LspClock,
    ) {
        if let Some(first) = self.empty_since(uri) {
            let deadline = (first + settle).min(until);
            if deadline > clock.now() {
                self.wait_until(|| self.empty_since(uri).is_none(), deadline, clock)
                    .await;
            }
        }
    }

    async fn wait_until(&self, ready: impl Fn() -> bool, until: Instant, clock: &LspClock) -> bool {
        loop {
            if ready() {
                return true;
            }
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if ready() {
                return true;
            }
            if clock.timeout_at(until, notified).await.is_err() {
                return ready();
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod supersede_tests;
