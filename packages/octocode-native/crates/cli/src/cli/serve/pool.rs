//! Shared warm-runtime pool, graceful drain, and root-env scrubbing for
//! `octocode-mcp serve --stdio` and `octocode-mcp serve --socket`.

use octocode_native::runtime::ToolRuntime;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Maximum concurrent calls admitted per warm server (`serve --socket` and
/// `serve --stdio`), matching [`octocode_runtime_base::execution::RequestLimits`]
/// default pending capacity (`64`).
pub(super) const MAX_CONNECTIONS: usize = 64;

/// Memory-derived warm runtime capacity: scales from [`octocode_engine::memory::MEMORY`]
/// (`1` slot per `16 MiB` of process budget, floor `16`) so multi-package
/// monorepo sessions never thrash at fixed `4`/`8` caps while small containers
/// stay bounded.
pub(super) fn runtime_pool_capacity(memory_limit_bytes: usize) -> usize {
    const BYTES_PER_SLOT: usize = 16 * 1024 * 1024;
    (memory_limit_bytes / BYTES_PER_SLOT).max(16)
}

/// Default warm-runtime pool capacity for this host.
pub(super) fn default_runtime_capacity() -> usize {
    runtime_pool_capacity(octocode_engine::memory::MEMORY.limit())
}

/// Least-recently-used runtime table with idle expiry (`ttl`) and memory-scaled
/// `cap` (`entries` stays least-recently-used first).
pub(super) struct Recent<K, V> {
    pub(super) cap: usize,
    pub(super) ttl: Duration,
    /// Least recently used first.
    pub(super) entries: Vec<(K, V)>,
    used_at: Vec<Instant>,
}

impl<K: PartialEq, V> Recent<K, V> {
    pub(super) fn new(cap: usize) -> Self {
        Self::with_ttl(cap, octocode_engine::memory::IDLE)
    }

    pub(super) fn with_ttl(cap: usize, ttl: Duration) -> Self {
        Self {
            cap: cap.max(1),
            ttl,
            entries: Vec::new(),
            used_at: Vec::new(),
        }
    }

    /// Evict entries untouched for `self.ttl` at `now`, returning them so
    /// callers can drain and close them cleanly.
    pub(super) fn expire(&mut self, now: Instant) -> Vec<V> {
        let mut expired = Vec::new();
        let mut i = 0;
        while i < self.entries.len() {
            if now.saturating_duration_since(self.used_at[i]) >= self.ttl {
                self.used_at.remove(i);
                expired.push(self.entries.remove(i).1);
            } else {
                i += 1;
            }
        }
        expired
    }

    /// Look up `key`, promoting it to most-recently-used when unexpired.
    pub(super) fn get(&mut self, key: &K) -> Option<&V> {
        let now = Instant::now();
        let at = self.entries.iter().position(|(k, _)| k == key)?;
        if now.saturating_duration_since(self.used_at[at]) >= self.ttl {
            return None;
        }
        let entry = self.entries.remove(at);
        self.used_at.remove(at);
        self.entries.push(entry);
        self.used_at.push(now);
        self.entries.last().map(|(_, value)| value)
    }

    /// Insert `value` at `key`, returning any replaced/expired/capacity-evicted
    /// values so the caller can drain and close them.
    pub(super) fn insert_all(&mut self, key: K, value: V) -> Vec<V> {
        let now = Instant::now();
        let mut evicted = self.expire(now);
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].0 == key {
                self.used_at.remove(i);
                evicted.push(self.entries.remove(i).1);
            } else {
                i += 1;
            }
        }
        self.entries.push((key, value));
        self.used_at.push(now);
        while self.entries.len() > self.cap {
            self.used_at.remove(0);
            evicted.push(self.entries.remove(0).1);
        }
        evicted
    }

    pub(super) fn drain(&mut self) -> Vec<V> {
        self.used_at.clear();
        self.entries.drain(..).map(|(_, value)| value).collect()
    }
}

/// Thread-safe ref-counted runtime wrapper that tracks active in-flight calls
/// so an evicted runtime runs [`ToolRuntime::close`] deterministically after its
/// last active request finishes.
pub(super) struct ManagedRuntime {
    pub(super) runtime: ToolRuntime,
    identity: String,
    active: AtomicUsize,
    closing: AtomicBool,
    drained: Notify,
    #[cfg(test)]
    drain_polls: AtomicUsize,
}

impl ManagedRuntime {
    pub(super) fn new(runtime: ToolRuntime) -> Arc<Self> {
        Self::with_identity(runtime, String::new())
    }

    pub(super) fn with_identity(runtime: ToolRuntime, identity: String) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            identity,
            active: AtomicUsize::new(0),
            closing: AtomicBool::new(false),
            drained: Notify::new(),
            #[cfg(test)]
            drain_polls: AtomicUsize::new(0),
        })
    }

    pub(super) fn identity(&self) -> &str {
        &self.identity
    }

    /// Acquire an active call lease if this runtime has not begun closing.
    pub(super) fn try_lease(self: &Arc<Self>) -> Option<RuntimeLease> {
        self.active.fetch_add(1, Ordering::AcqRel);
        if self.closing.load(Ordering::Acquire) {
            if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
                self.drained.notify_waiters();
            }
            return None;
        }
        Some(RuntimeLease(Arc::clone(self)))
    }

    #[cfg(test)]
    pub(super) fn active_calls(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn drain_polls(&self) -> usize {
        self.drain_polls.load(Ordering::Acquire)
    }

    /// Mark closing, wait for all active [`RuntimeLease`]s to drop, and close
    /// the underlying [`ToolRuntime`] exactly once.
    pub(super) async fn drain_and_close(self: Arc<Self>) {
        if self.closing.swap(true, Ordering::AcqRel) {
            return;
        }
        loop {
            let notified = self.drained.notified();
            if self.active.load(Ordering::Acquire) == 0 {
                break;
            }
            #[cfg(test)]
            {
                use std::future::Future as _;
                let mut notified = std::pin::pin!(notified);
                std::future::poll_fn(|cx| {
                    self.drain_polls.fetch_add(1, Ordering::AcqRel);
                    notified.as_mut().poll(cx)
                })
                .await;
            }
            #[cfg(not(test))]
            notified.await;
        }
        self.runtime.close().await;
    }
}

/// Active call guard on a [`ManagedRuntime`].
pub(super) struct RuntimeLease(Arc<ManagedRuntime>);

impl RuntimeLease {
    pub(super) fn managed(&self) -> &Arc<ManagedRuntime> {
        &self.0
    }
}

impl Deref for RuntimeLease {
    type Target = ToolRuntime;

    fn deref(&self) -> &Self::Target {
        &self.0.runtime
    }
}

impl Drop for RuntimeLease {
    fn drop(&mut self) {
        if self.0.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.drained.notify_waiters();
        }
    }
}

/// Bind `rooted` as the authoritative workspace root in `env`, stripping any
/// inherited `WORKSPACE_ROOT` or `OCTOCODE_WORKSPACE_ROOT` (case-insensitively)
/// so parent-process environment variables cannot override `req.root` or emit
/// unknown-`OCTOCODE_*` warnings.
pub(super) fn bind_workspace_root_env(env: &mut BTreeMap<String, String>, rooted: &Path) {
    env.retain(|key, _| {
        !key.eq_ignore_ascii_case("WORKSPACE_ROOT")
            && !key.eq_ignore_ascii_case("OCTOCODE_WORKSPACE_ROOT")
    });
    env.insert(
        "WORKSPACE_ROOT".to_owned(),
        rooted.to_string_lossy().into_owned(),
    );
}

#[cfg(test)]
mod tests;
