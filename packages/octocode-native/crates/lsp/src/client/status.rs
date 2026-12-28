//! Readiness, liveness, capability, and busy-state queries.

use super::{LspLease, NativeLspClient};
use crate::transport::{OpenWork, Readiness, STARTUP_SETTLE_MS, ServerHealth};
use serde_json::Value;
use std::sync::{Arc, atomic::Ordering};
use tokio::time::{Duration, Instant};

/// Longest a later acquire re-waits for a server whose first readiness wait
/// timed out: long enough to catch an index that is about to finish, short
/// enough that a call does not pay a language's whole budget again.
pub(crate) const RESUME_REWAIT_MS: u32 = 15_000;

impl NativeLspClient {
    /// Wait for the server to finish any post-`initialized` indexing, returning
    /// how the wait ended, so a caller can tell a confirmed-idle server apart
    /// from one that never reported progress or is still busy. Tests drive
    /// the startup wait with it; callers owe [`Self::wait_for_project_readiness`].
    #[cfg(test)]
    pub(crate) async fn wait_for_ready(
        &self,
        timeout_ms: Option<u32>,
    ) -> octocode_engine::error::Result<Readiness> {
        let readiness = self
            .wait_until_ready(u64::from(timeout_ms.unwrap_or(45_000)))
            .await;
        self.record_readiness(readiness);
        Ok(readiness)
    }

    /// The startup readiness wait: the settle for a first `$/progress`, then
    /// the drain of the load it announced, within `budget_ms`.
    async fn wait_until_ready(&self, budget_ms: u64) -> Readiness {
        self.inner
            .progress
            .wait_until_idle(budget_ms, self.settle_ms(self.startup_settle_ms()))
            .await
    }

    /// Store how this server's latest readiness wait ended ([`Self::readiness`]).
    fn record_readiness(&self, readiness: Readiness) {
        *self
            .inner
            .readiness
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(readiness);
    }

    /// `false` if the client was never started/already stopped, or if its
    /// connection's read loop has observed the server process close (crash).
    /// Lets the JS client pool evict a stale pooled entry at the next
    /// `acquire()` instead of returning a client whose requests will just
    /// fail until the idle timer eventually reaps it.
    pub async fn is_alive(&self) -> bool {
        match self.inner.connection.lock().await.as_ref() {
            Some(connection) => connection.is_alive(),
            None => false,
        }
    }

    /// Lock-free liveness check updated on connection start, failure, and stop.
    #[must_use]
    pub fn is_alive_fast(&self) -> bool {
        self.inner.alive.load(Ordering::Acquire)
    }

    /// Whether this client watches external project config files (e.g.
    /// `compile_commands.json` / `.clangd`) that require async disk
    /// revalidation when idle.
    #[must_use]
    pub fn has_project_config_watch(&self) -> bool {
        self.inner.has_project_config_watch
    }

    /// See `crate::config::serves_requests_concurrently`.
    pub fn serves_requests_concurrently(&self) -> bool {
        crate::config::serves_requests_concurrently(&self.inner.config)
    }

    /// See `crate::config::workspace_symbol_cap_advice`.
    pub fn workspace_symbol_cap_advice(&self) -> &'static str {
        crate::config::workspace_symbol_cap_advice(&self.inner.config)
    }

    /// See `crate::config::workspace_symbol_limit`.
    pub fn workspace_symbol_limit(&self) -> Option<usize> {
        crate::config::workspace_symbol_limit(&self.inner.config)
    }

    /// The configuration this client's server runs under.
    pub fn config(&self) -> &crate::types::LspLanguageServerConfig {
        &self.inner.config
    }

    /// Whether this server is still building its index: its answers so far may
    /// miss files. A server with no project index is never building one.
    pub fn is_indexing(&self) -> bool {
        crate::clangd_database::indexes_project(&self.inner.config)
            && self.inner.progress.has_active()
    }

    /// What an answer of this server depends on beyond the files it reads:
    /// the server (this client, never reused), the document text it holds
    /// ([`Self::documents_sent`]) and the work it began. `None` while any work
    /// is open (indexing, a load): an answer then may change with no edit.
    /// An equal state later means the same server holds the same documents
    /// and began no work since.
    #[must_use]
    pub fn answer_state(&self) -> Option<String> {
        if self.inner.progress.has_active() {
            return None;
        }
        Some(format!(
            "{}:{}:{}",
            self.inner.instance,
            self.documents_sent(),
            self.inner.progress.begins()
        ))
    }

    /// Whether `file_path` is open on this server and a caller's wait after
    /// its open ended short of a timeout ([`Self::open_document_and_wait`]):
    /// the load that open may have started is over, so a request on the file
    /// owes no load wait, whatever work the server begins later.
    pub fn has_loaded_document(&self, file_path: &str) -> bool {
        let Ok(uri) = crate::uri::path_to_uri(file_path) else {
            return false;
        };
        self.inner
            .open_docs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .waited(&uri)
    }

    /// What the server says is wrong with it right now: while it does, what it
    /// answers may be incomplete or wrong.
    pub fn health(&self) -> Option<ServerHealth> {
        self.inner.progress.health()
    }

    /// The work the server reports open now, oldest first (see
    /// [`OpenWork`]): what a reply names while the server is still loading.
    pub fn work_snapshot(&self) -> Vec<OpenWork> {
        self.inner.progress.snapshot()
    }

    /// Whether this server has finished an index of its project: it announced the
    /// work (clangd does, even reusing shards), shows none open, and wrote shards.
    /// That speaks only for the files [`Self::index_covers`].
    pub fn has_finished_index(&self) -> bool {
        crate::clangd_database::indexes_project(&self.inner.config)
            && self.inner.progress.begins() > 0
            && !self.inner.progress.has_active()
            && crate::clangd_database::has_index_shards(&self.inner.config)
    }

    /// Whether `file` (canonical) differs from when this server started: its index
    /// holds what the file said then, and clangd does not watch files.
    pub fn changed_since_start(&self, file: &str) -> bool {
        use crate::clangd_database::file_state;
        match self
            .inner
            .listed_files
            .get()
            .and_then(|listed| listed.get(file))
        {
            Some(state) => file_state(file) != *state,
            None => {
                let Some(started) = self.inner.started_at.get() else {
                    return true;
                };
                file_state(file).is_some_and(|(modified, _)| modified > *started)
            }
        }
    }

    /// The listed files that differ from when this server started.
    pub fn changed_listed_files(&self) -> Vec<String> {
        use crate::clangd_database::file_state;
        self.inner
            .listed_files
            .get()
            .into_iter()
            .flatten()
            .filter(|(file, state)| file_state(file) != **state)
            .map(|(file, _)| file.clone())
            .collect()
    }

    /// The names this server's index holds (see `clangd_database::indexed_names`).
    pub fn indexed_names(&self) -> std::collections::HashSet<String> {
        crate::clangd_database::indexed_names(&self.inner.config)
    }

    /// Whether this server's index holds `file` (canonical) as it is on disk: it
    /// wrote a shard for that name, the database lists the file (a header reaches
    /// the index through its includers instead), and it has not changed since.
    pub fn index_covers(&self, file: &str, indexed: &std::collections::HashSet<String>) -> bool {
        let path = std::path::Path::new(file);
        let named = path
            .file_name()
            .is_some_and(|name| indexed.contains(&*name.to_string_lossy()));
        let listed = self
            .inner
            .listed_files
            .get()
            .is_some_and(|listed| listed.contains_key(file));
        let header = path.extension().is_some_and(|extension| {
            [
                "h", "hh", "hpp", "hxx", "cuh", "inl", "ipp", "tpp", "inc", "def",
            ]
            .contains(&&*extension.to_string_lossy().to_lowercase())
        });
        named && (listed || header) && !self.changed_since_start(file)
    }

    pub fn has_capability(&self, capability: String) -> bool {
        let capabilities = self
            .inner
            .capabilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        capabilities
            .as_ref()
            .map(|value| capability_supported(value, &capability))
            .unwrap_or(false)
    }

    /// How this server's last readiness wait ended; `None` before its first.
    pub fn readiness(&self) -> Option<Readiness> {
        *self
            .inner
            .readiness
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// TypeScript and clangd without a background index start their work at
    /// `didOpen`. Skip only the silent startup settle. The first open still
    /// waits, and progress already announced at startup still drains.
    fn startup_settle_ms(&self) -> u64 {
        let config = self.config();
        if crate::family::is_typescript_family(self.language_id())
            || (crate::family::is_c_family(self.language_id())
                && crate::config::is_clangd_command(&config.command)
                && crate::clangd_database::background_index(config) == Some(false))
        {
            0
        } else {
            STARTUP_SETTLE_MS
        }
    }

    /// `settle` bounded by [`LspClientOptions::settle_cap`](crate::client::LspClientOptions::settle_cap).
    pub(super) fn settle(&self, settle: Duration) -> Duration {
        self.inner
            .options
            .settle_cap
            .map_or(settle, |cap| settle.min(cap))
    }

    /// [`Self::settle`] in milliseconds.
    pub(super) fn settle_ms(&self, settle_ms: u64) -> u64 {
        u64::try_from(self.settle(Duration::from_millis(settle_ms)).as_millis())
            .unwrap_or(settle_ms)
    }

    pub(crate) fn language_id(&self) -> Option<&str> {
        self.inner.config.language_id.as_deref()
    }

    /// Serialize readiness probes on this server so simultaneous semantic requests
    /// share its first completed wait. Outlines only need this on an empty answer.
    /// `deadline` (a caller's [`Self::load_deadline`]; none: no bound) ends
    /// every part of it, the queue behind another call's probe included.
    /// `false` when it ended there before the server's readiness was known:
    /// the server is still starting its load, so it is not asked yet.
    pub async fn wait_for_project_readiness(&self, deadline: Option<Instant>) -> bool {
        let Some(timeout) = crate::pool::readiness_timeout(self.language_id()) else {
            return true;
        };
        let queue = self.inner.readiness_wait.lock();
        let _wait = match deadline {
            Some(deadline) => match self.inner.clock.timeout_at(deadline, queue).await {
                Ok(wait) => wait,
                Err(_) => return self.readiness().is_some(),
            },
            None => queue.await,
        };
        self.resume_timed_out_readiness(timeout, deadline).await
    }

    /// The readiness wait a pooled client owes before it is handed out: the
    /// whole `timeout_ms` for a client that never waited (just started), and
    /// up to [`RESUME_REWAIT_MS`] again for one whose last wait ended in
    /// `timeout` (the server kept indexing since, so the next call can see
    /// it finish instead of failing on the stored `timeout`, without paying
    /// the whole budget on every call). Any other readiness returns at
    /// once. A re-wait never pays the silent-server settle again: a
    /// `timeout` means the server already reported progress. The wait holds
    /// a lease, so idle expiry cannot stop the server under it.
    ///
    /// `deadline` cuts the budget to the time left before it. A cut that
    /// ends the startup settle before any progress came says nothing of the
    /// server, so no readiness is stored (a later call pays the whole
    /// settle) and the wait returns `false`; otherwise `true`.
    pub(crate) async fn resume_timed_out_readiness(
        &self,
        timeout_ms: u32,
        deadline: Option<Instant>,
    ) -> bool {
        let owed = match self.readiness() {
            None => timeout_ms,
            Some(Readiness::Timeout) => timeout_ms.min(RESUME_REWAIT_MS),
            Some(Readiness::ProgressIdle | Readiness::SilentServer) => return true,
        };
        let left = deadline.map(|deadline| {
            u32::try_from(self.inner.clock.millis_until(deadline)).unwrap_or(u32::MAX)
        });
        let budget = left.map_or(owed, |left| owed.min(left));
        let _activity = self.lease();
        let readiness = self.wait_until_ready(u64::from(budget)).await;
        let settle_ms = self.settle_ms(self.startup_settle_ms());
        if readiness == Readiness::SilentServer && budget < owed && u64::from(budget) < settle_ms {
            return self.readiness().is_some();
        }
        self.record_readiness(readiness);
        true
    }

    /// Mark this client busy for as long as the returned guard lives. Hold
    /// one across a whole multi-request operation (document syncs, readiness
    /// waits, and the gaps between requests) so the pool's idle timer and LRU
    /// eviction never stop the server mid-operation. Requests, syncs, and
    /// diagnostic waits take their own lease internally.
    pub fn lease(&self) -> LspLease {
        LspLease::new(&self.inner.activity)
    }

    /// `true` when `other` is a clone of this client (same server process
    /// state), not merely one with an equal config.
    pub(crate) fn same_client(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// `true` while any request, sync, diagnostic wait, or [`LspLease`] is
    /// outstanding on this client (or a clone of it).
    pub(crate) fn is_busy(&self) -> bool {
        self.inner.activity.load(Ordering::Acquire) > 0
    }

    /// The bytes the server tree held at the last watchdog sample.
    pub(crate) fn last_resident_bytes(&self) -> u64 {
        self.inner.resident_bytes.load(Ordering::Relaxed)
    }
}

fn capability_supported(capabilities: &Value, capability: &str) -> bool {
    capabilities
        .get(capability)
        .map(capability_value_supported)
        .unwrap_or(false)
}

fn capability_value_supported(value: &Value) -> bool {
    match value {
        Value::Bool(enabled) => *enabled,
        Value::Null => false,
        Value::Object(_) => true,
        Value::Array(items) => !items.is_empty(),
        _ => false,
    }
}
