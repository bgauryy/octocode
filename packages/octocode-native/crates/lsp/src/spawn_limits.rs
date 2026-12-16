//! OS-level memory containment for spawned language servers.
//!
//! Every internal buffer in the LSP path is bounded, but internal bounds do
//! not stop a runaway *server* from exhausting host memory. The cap bounds
//! memory the server tree actually uses, never address space it only reserves:
//!
//! - macOS and Linux: a memory watchdog ([`watch_memory`]) samples the memory
//!   the whole server tree holds every [`MEMORY_WATCHDOG_INTERVAL`]; a tree
//!   over the cap is killed and its connection failed with a clear error.
//!   Pages the kernel compressed or swapped out still count (the macOS
//!   physical footprint; Linux resident plus swapped-out memory): under
//!   memory pressure an idle server's resident size falls to almost nothing
//!   within seconds, so a reader of resident pages alone misses a server that
//!   grew past its cap between two samples.
//! - Windows: a Job Object with `JOB_OBJECT_LIMIT_JOB_MEMORY` (committed
//!   memory of the whole job).
//! - Other Unix targets, which have no watchdog: `setrlimit(RLIMIT_AS)` in
//!   `pre_exec`, the only bound available there.
//!
//! `RLIMIT_AS` is not used where the watchdog runs. It limits reserved virtual
//! address space, and servers routinely reserve far more than they touch: a
//! JVM (jdtls) reserves its maximum heap (a quarter of host RAM by default)
//! plus class space and code cache, V8 reserves WebAssembly memory cages, Go
//! and glibc reserve arenas. A 4 GiB address-space cap makes such servers fail
//! to start on large hosts while they use a fraction of it. On macOS it cannot
//! be lowered at all (inherited mappings make every spawn fail with `EINVAL`).

#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::Arc;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::time::Duration;
use tokio::process::Command;

/// How often the memory watchdog samples a language-server tree.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) const MEMORY_WATCHDOG_INTERVAL: Duration = Duration::from_secs(2);

/// Floor of the default cap (4 GiB) on a host that can hold it: large enough
/// for heavyweight servers such as rust-analyzer on sizable workspaces.
pub(crate) const MIN_DEFAULT_LSP_MEMORY_CAP_MB: u32 = 4_096;
/// Ceiling of the default cap (8 GiB): what a huge monorepo's TypeScript
/// program needs on a large host, still bounded for the machine.
pub(crate) const MAX_DEFAULT_LSP_MEMORY_CAP_MB: u32 = 8_192;

/// The default cap: a quarter of the memory this process may use
/// ([`octocode_engine::host::memory_mb`]), within
/// [`MIN_DEFAULT_LSP_MEMORY_CAP_MB`]..=[`MAX_DEFAULT_LSP_MEMORY_CAP_MB`], and
/// never over half of it: a host or container under 8 GiB gets half its
/// memory (2 GiB: 1 GiB) instead of a floor it cannot hold. At least 1 MiB,
/// since 0 means "no cap". A host whose memory cannot be read keeps the
/// floor.
pub(crate) fn default_memory_cap_mb(host_memory_mb: Option<u64>) -> u32 {
    host_memory_mb.map_or(MIN_DEFAULT_LSP_MEMORY_CAP_MB, |host| {
        let mb = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
        mb(host / 4)
            .clamp(MIN_DEFAULT_LSP_MEMORY_CAP_MB, MAX_DEFAULT_LSP_MEMORY_CAP_MB)
            .min(mb(host / 2))
            .max(1)
    })
}

/// The cap in MiB `max_memory_mb` resolves to: unset takes the host-derived
/// default, `Some(0)` disables the cap (`None`).
pub(crate) fn effective_memory_cap_mb(max_memory_mb: Option<u32>) -> Option<u32> {
    match max_memory_mb.unwrap_or_else(|| default_memory_cap_mb(octocode_engine::host::memory_mb()))
    {
        0 => None,
        mb => Some(mb),
    }
}

/// Resolve the configured cap to bytes (see [`effective_memory_cap_mb`]).
pub(crate) fn memory_cap_bytes(max_memory_mb: Option<u32>) -> Option<u64> {
    effective_memory_cap_mb(max_memory_mb).map(|mb| u64::from(mb) * 1024 * 1024)
}

/// What all pooled servers may hold together before the pool stops idle
/// ones (`LspPoolOptions::max_resident_bytes`): half the host's memory,
/// never under one server's default cap (a single server must fit) and
/// never over `max_entries` such caps (more than the pool holds). Since a
/// default cap is at most half the host's memory, so is this budget (a
/// host under 2 MiB aside, which gets its 1 MiB cap). A host whose memory
/// cannot be read keeps one cap. Busy servers are never stopped, so while
/// work runs the budget is a target, not a bound.
pub(crate) fn default_pool_memory_budget_bytes(max_entries: usize) -> u64 {
    pool_memory_budget_bytes(octocode_engine::host::memory_mb(), max_entries)
}

fn pool_memory_budget_bytes(host_memory_mb: Option<u64>, max_entries: usize) -> u64 {
    let per_server = u64::from(default_memory_cap_mb(host_memory_mb)) * 1024 * 1024;
    let ceiling = per_server.saturating_mul(max_entries.max(1) as u64);
    host_memory_mb.map_or(per_server, |host| {
        (host * 1024 * 1024 / 2).clamp(per_server, ceiling)
    })
}

/// Unix targets without the memory watchdog: cap the child's address space
/// before `exec`, the only bound available there. Must be called before
/// `Command::spawn`. macOS and Linux bound the memory in use with
/// [`watch_memory`] instead (see the module docs), so there this is a no-op.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
pub(crate) fn apply_pre_spawn_cap(command: &mut Command, cap_bytes: u64) {
    let rlim = libc::rlim_t::try_from(cap_bytes).unwrap_or(libc::RLIM_INFINITY);
    let limit = libc::rlimit {
        rlim_cur: rlim,
        rlim_max: rlim,
    };
    // SAFETY: the closure runs between fork and exec, so it must be
    // async-signal-safe: it performs no allocation and only calls setrlimit
    // on a value captured by copy before the fork.
    unsafe {
        command.pre_exec(move || {
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(any(not(unix), target_os = "macos", target_os = "linux"))]
pub(crate) fn apply_pre_spawn_cap(_command: &mut Command, _cap_bytes: u64) {}

/// Error text for a server killed by the memory watchdog.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn memory_cap_exceeded_message(used_bytes: u64, cap_bytes: u64) -> String {
    format!(
        "language server exceeded memory cap ({} MiB in use > {} MiB); it was killed.",
        used_bytes / (1024 * 1024),
        cap_bytes / (1024 * 1024)
    )
}

/// Memory watchdog for a spawned server tree (the leader `pid` plus every
/// descendant). Samples every `interval` while `alive()` holds, publishing the
/// latest sample in `resident` for the pool's aggregate budget; when the
/// memory the tree holds exceeds `cap_bytes`, calls `on_exceed(bytes)` (which
/// fails the connection with a clear error) and then SIGKILLs the whole tree.
/// Returns when the leader is gone, `alive()` turns false, or after a kill.
/// The caller aborts the task before reaping the leader, so the pid being
/// sampled can never have been recycled.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) async fn watch_memory<A, E>(
    pid: u32,
    cap_bytes: u64,
    interval: Duration,
    resident: Arc<AtomicU64>,
    alive: A,
    on_exceed: E,
) where
    A: Fn() -> bool,
    E: FnOnce(u64),
{
    use octocode_engine::process;
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        if !alive() {
            return;
        }
        let sample = tokio::task::spawn_blocking(move || process::tree_memory_bytes(pid)).await;
        let Ok(Some(used)) = sample else {
            return;
        };
        resident.store(used, Ordering::Relaxed);
        if used > cap_bytes {
            on_exceed(used);
            process::kill_tree_blocking(pid).await;
            return;
        }
    }
}

/// Aborts the wrapped task when dropped (the watchdog must not outlive the
/// client state it guards).
#[derive(Debug)]
pub(crate) struct AbortOnDrop(pub(crate) tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests;
