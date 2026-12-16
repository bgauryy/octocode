//! Shared warm-runtime pool, graceful drain, and root-env scrubbing for
//! `octocode-mcp serve --stdio` and `octocode-mcp serve --socket`.

use octocode_native::runtime::ToolRuntime;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Maximum concurrent calls admitted per warm server (`serve --socket` and
/// `serve --stdio`), matching [`octocode_runtime_base::execution::RequestLimits`]
/// default pending capacity (`64`).
pub(super) const MAX_CONNECTIONS: usize = 64;

/// Additional queued/control connections accepted on `serve --socket` while all
/// [`MAX_CONNECTIONS`] execution slots are busy, so burst callers queue instead
/// of stampeding into cold in-process runtimes and `{"stop": true}` control
/// frames are never dropped.
#[cfg(unix)]
pub(super) const MAX_QUEUED_CONNECTIONS: usize = 256;

/// The form two spellings of one directory share (symlinks resolved), or
/// the path as given when it cannot be resolved.
pub(super) fn same_dir_form(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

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
    #[cfg(test)]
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

#[cfg(unix)]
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
/// inherited `WORKSPACE_ROOT` (case-insensitively) so parent-process
/// environment variables cannot override `req.root` on Windows or Unix.
pub(super) fn bind_workspace_root_env(env: &mut BTreeMap<String, String>, rooted: &Path) {
    env.retain(|key, _| !key.eq_ignore_ascii_case("WORKSPACE_ROOT"));
    env.insert(
        "WORKSPACE_ROOT".to_owned(),
        rooted.to_string_lossy().into_owned(),
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LayerStamp {
    link: Option<octocode_engine::stamp::SourceStamp>,
    target: Option<octocode_engine::stamp::SourceStamp>,
    present: bool,
    missing_not_found: bool,
}

impl LayerStamp {
    fn of(path: &Path) -> Self {
        if path.as_os_str().is_empty() {
            return Self {
                link: None,
                target: None,
                present: false,
                missing_not_found: true,
            };
        }
        match std::fs::symlink_metadata(path) {
            Ok(link_meta) => {
                let link = octocode_engine::stamp::SourceStamp::of(&link_meta);
                let target = if link_meta.file_type().is_symlink() {
                    std::fs::metadata(path)
                        .ok()
                        .and_then(|meta| octocode_engine::stamp::SourceStamp::of(&meta))
                } else {
                    link
                };
                Self {
                    link,
                    target,
                    present: true,
                    missing_not_found: false,
                }
            }
            Err(err) => Self {
                link: None,
                target: None,
                present: false,
                missing_not_found: err.kind() == std::io::ErrorKind::NotFound,
            },
        }
    }
}

/// The 4 configuration files (`home/.env`, `cwd/.octocode/.env`,
/// `home/.octocoderc`, `cwd/.octocode/.octocoderc`) and their metadata stamps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ConfigStamps {
    paths: [PathBuf; 4],
    stamps: [LayerStamp; 4],
    invalidated: bool,
}

impl ConfigStamps {
    pub(super) fn capture(home: &Path, cwd: Option<&Path>) -> Self {
        let rc = octocode_runtime_base::config::CONFIG_FILE_NAME;
        let paths = [
            home.join(".env"),
            cwd.map(|dir| dir.join(".octocode").join(".env"))
                .unwrap_or_default(),
            home.join(rc),
            cwd.map(|dir| dir.join(".octocode").join(rc))
                .unwrap_or_default(),
        ];
        let stamps = std::array::from_fn(|i| LayerStamp::of(&paths[i]));
        Self {
            paths,
            stamps,
            invalidated: false,
        }
    }

    pub(super) fn is_fresh(&self) -> bool {
        !self.invalidated
            && self
                .paths
                .iter()
                .zip(&self.stamps)
                .all(|(path, expected)| LayerStamp::of(path) == *expected)
    }

    pub(super) fn refresh(&mut self) {
        self.stamps = std::array::from_fn(|i| LayerStamp::of(&self.paths[i]));
        self.invalidated = false;
    }

    #[cfg(unix)]
    pub(super) fn invalidate(&mut self) {
        self.invalidated = true;
    }

    #[cfg(unix)]
    pub(super) fn paths(&self) -> &[PathBuf; 4] {
        &self.paths
    }

    #[cfg(unix)]
    pub(super) fn missing_not_found(&self, index: usize) -> bool {
        self.stamps[index].missing_not_found
    }
}

#[cfg(test)]
mod tests;
