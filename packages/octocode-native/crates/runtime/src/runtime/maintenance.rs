//! Retention sweeps of native caches: once at start, then on a periodic check
//! for as long as the runtime lives. Every run passes through the same 24 h
//! marker gate.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use octocode_io::cancellation::Cancellation;

const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MARKER: &str = ".last-cache-maintenance";
const UNINITIALIZED_CACHE_EPOCH: u64 = u64::MAX;
/// How often a live runtime checks whether the sweep is due. The marker gate
/// still decides; a check that finds it not due reads one small file.
const CHECK_EVERY: Duration = Duration::new(INTERVAL.as_secs() / 24, 0);

/// Source of the current time; tests inject one.
pub(super) type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// The periodic sweep and cross-process cache-epoch tracker of one runtime.
/// Closing or dropping it stops the task.
pub(super) struct Periodic {
    stop: Cancellation,
    task: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    observed_cache_epoch: AtomicU64,
    /// The epoch file's stamp when last read, and the epoch it held: every
    /// call checks the epoch, and an unchanged file (an advance replaces it)
    /// needs no open and read.
    epoch_file: std::sync::Mutex<Option<(octocode_engine::stamp::SourceStamp, u64)>>,
    #[cfg(test)]
    cache_epoch_invalidations: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    epoch_reads: std::sync::atomic::AtomicUsize,
}

impl Default for Periodic {
    fn default() -> Self {
        Self {
            stop: Cancellation::default(),
            task: std::sync::Mutex::new(None),
            observed_cache_epoch: AtomicU64::new(UNINITIALIZED_CACHE_EPOCH),
            epoch_file: std::sync::Mutex::new(None),
            #[cfg(test)]
            cache_epoch_invalidations: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            epoch_reads: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Periodic {
    /// Starts checking every `every` on the current tokio runtime; nothing
    /// starts outside one (a host without a runtime ends with its call).
    #[cfg(test)]
    pub(super) fn start(
        &self,
        home: PathBuf,
        capture_ttl: Duration,
        every: Duration,
        clock: Clock,
    ) {
        self.start_scheduled(home, capture_ttl, every, clock, false);
    }

    fn start_scheduled(
        &self,
        home: PathBuf,
        capture_ttl: Duration,
        every: Duration,
        clock: Clock,
        run_immediately: bool,
    ) {
        let initial = octocode_runtime_base::cache::read_cache_epoch(&home);
        let _ = self.observed_cache_epoch.compare_exchange(
            UNINITIALIZED_CACHE_EPOCH,
            initial,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let stop = self.stop.clone();
        let task = handle.spawn(async move {
            // A fixed schedule: a sweep that runs long does not move the next check.
            let mut check = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            if run_immediately && !stop.is_cancelled() {
                let (home, clock) = (home.clone(), Arc::clone(&clock));
                let _ = tokio::task::spawn_blocking(move || {
                    run_if_due_at(&home, capture_ttl, clock());
                })
                .await;
            }
            loop {
                tokio::select! {
                    () = stop.cancelled() => return,
                    _ = check.tick() => {}
                }
                let (home, clock) = (home.clone(), Arc::clone(&clock));
                let _ = tokio::task::spawn_blocking(move || {
                    run_if_due_at(&home, capture_ttl, clock());
                })
                .await;
            }
        });
        *self
            .task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task);
    }

    /// Starts periodic maintenance with an immediate non-blocking background
    /// sweep, the production period, and the wall clock.
    pub(super) fn start_default(&self, home: PathBuf, capture_ttl: Duration) {
        self.start_scheduled(
            home,
            capture_ttl,
            CHECK_EVERY,
            Arc::new(SystemTime::now),
            true,
        );
    }

    /// Stops the task and waits for a sweep in progress to finish.
    pub(super) async fn close(&self) {
        self.stop.cancel();
        let task = self
            .task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(task) = task {
            let _ = task.await;
        }
    }

    pub(super) fn record_cache_epoch(&self, epoch: u64) {
        self.observed_cache_epoch.store(epoch, Ordering::Release);
    }

    /// The epoch `home`'s epoch file holds, read again only when the file
    /// changed since the last read.
    fn cache_epoch(&self, home: &Path) -> u64 {
        let path = octocode_runtime_base::cache::cache_epoch_path(home);
        let Some(stamp) = fs::symlink_metadata(&path)
            .ok()
            .and_then(|meta| octocode_engine::stamp::SourceStamp::of(&meta))
        else {
            return octocode_runtime_base::cache::read_cache_epoch(home);
        };
        let mut seen = self
            .epoch_file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((read, epoch)) = *seen
            && read == stamp
        {
            return epoch;
        }
        #[cfg(test)]
        self.epoch_reads.fetch_add(1, Ordering::Relaxed);
        // Read after the stamp: a file replaced meanwhile pairs the older
        // stamp with the newer epoch, which the next check reads again.
        let epoch = octocode_runtime_base::cache::read_cache_epoch(home);
        *seen = Some((stamp, epoch));
        epoch
    }

    pub(super) fn advance_cache_epoch(&self, home: &Path, fallback_initial: Option<u64>) -> bool {
        let current = self.cache_epoch(home);
        let mut prev = self.observed_cache_epoch.load(Ordering::Acquire);
        if prev == UNINITIALIZED_CACHE_EPOCH {
            let initial = fallback_initial.unwrap_or(current);
            prev = match self.observed_cache_epoch.compare_exchange(
                UNINITIALIZED_CACHE_EPOCH,
                initial,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => initial,
                Err(actual) => actual,
            };
        }
        if current == prev {
            return false;
        }
        let changed = self.observed_cache_epoch.swap(current, Ordering::AcqRel) != current;
        #[cfg(test)]
        if changed {
            self.cache_epoch_invalidations
                .fetch_add(1, Ordering::Relaxed);
        }
        changed
    }

    #[cfg(test)]
    pub(super) fn observed_cache_epoch(&self) -> u64 {
        self.observed_cache_epoch.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn cache_epoch_invalidations(&self) -> usize {
        self.cache_epoch_invalidations.load(Ordering::Relaxed)
    }

    /// Times [`Self::advance_cache_epoch`] opened and read the epoch file.
    #[cfg(test)]
    pub(super) fn cache_epoch_reads(&self) -> usize {
        self.epoch_reads.load(Ordering::Relaxed)
    }
}

impl Drop for Periodic {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(test)]
type SnapshotLockHook = Box<dyn FnOnce(&Path, &Path)>;

#[cfg(test)]
thread_local! {
    static BEFORE_SNAPSHOT_LOCK: std::cell::RefCell<Option<SnapshotLockHook>> = const {
        std::cell::RefCell::new(None)
    };
}

/// Sweeps existing owned cache directories: when none was ever created
/// (e.g. `storage.mode=memory` on a fresh home), nothing is written. `false`
/// when no sweep is due or it could not be recorded. `capture_ttl` is the URL
/// capture retention, the same value each capture publishes as its `expiresAt`.
#[cfg(test)]
pub(super) fn run_if_due(home: &Path, capture_ttl: Duration) -> bool {
    run_if_due_at(home, capture_ttl, SystemTime::now())
}

const LOCK_FILE: &str = ".last-cache-maintenance.lock";

fn marker_is_fresh(marker: &Path, now: SystemTime) -> bool {
    let Ok(Some(text)) = octocode_io::read::read_string_limited(marker, 1024) else {
        return false;
    };
    let Ok(epoch) = text.trim().parse::<u64>() else {
        return false;
    };
    let last = SystemTime::UNIX_EPOCH + Duration::from_secs(epoch);
    now.duration_since(last)
        .is_ok_and(|elapsed| elapsed < INTERVAL)
}

/// Sweeps existing owned cache directories when due as of `now`.
fn run_if_due_at(home: &Path, capture_ttl: Duration, now: SystemTime) -> bool {
    let tmp = home.join("tmp");
    let scip_roots = candidate_scip_roots(home);
    if !tmp.is_dir()
        && !octocode_runtime_base::cache::Directory::ALL
            .into_iter()
            .map(|directory| directory.path(home))
            .chain(scip_roots.iter().cloned())
            .any(|dir| dir.is_dir())
    {
        return false;
    }
    let marker = home.join(MARKER);
    if marker_is_fresh(&marker, now) {
        return false;
    }
    // Non-blocking cross-process lock: concurrent IDE startups never run
    // duplicate cache sweeps over the same home.
    let lock_path = home.join(LOCK_FILE);
    let Ok(lock_file) = octocode_io::lock::open_lock_file(&lock_path) else {
        return false;
    };
    let Ok(octocode_io::lock::TryLock::Locked(_sweep_lock)) =
        octocode_io::lock::try_lock(lock_file)
    else {
        return false;
    };
    if marker_is_fresh(&marker, now) {
        return false;
    }
    // Clone outputs may contain local edits. Neither current outputs nor
    // older tmp/clone checkouts are cache entries or safe age-sweep targets.
    // Retained-state stores age each entry by the class it was saved under
    // (a file age would drop entries the store keeps): each store removes
    // its own expired entries here with a complete expiration pass.
    for directory in octocode_runtime_base::cache::Directory::ALL {
        let dir = directory.path(home);
        if dir.is_dir() {
            let min_ttl = match directory {
                octocode_runtime_base::cache::Directory::ProviderAnswers
                | octocode_runtime_base::cache::Directory::LocalIndex => None,
                other => other.min_ttl(),
            };
            octocode_runtime_base::cache::Disk::with_min_ttl(dir, min_ttl).prune_expired();
        }
    }
    // `local-index` `.pack` shards are pruned by TTL, live roots, and byte budget.
    let index_max_age = octocode_runtime_base::cache::LocalIndexStore::default_max_age();
    octocode_runtime_base::cache::LocalIndexStore::prune_home(
        home,
        octocode_runtime_base::cache::LocalIndexStore::default_max_bytes(),
        index_max_age,
        now,
    );
    for scip_root in &scip_roots {
        sweep_scip_cache(scip_root, index_max_age, now);
    }
    // `tmp/tree` and `tmp/tree-staging` are written by octocode-mcp 19.x
    // (19.1.0 is still its latest published release), which shares this
    // home; native never reads them, so aged entries are cleared here.
    sweep_dir(&tmp.join("tree"), INTERVAL, now);
    sweep_dir(&tmp.join("tree-staging"), INTERVAL, now);
    // Dead-PID git staging directories left by crashed clone or materialize runs.
    let _ = sweep_dead_pid_stages(
        &octocode_tool_github::gh_git::stage_root(home),
        clone_stage_pid,
        Some((INTERVAL, now)),
    );
    let _ = sweep_dead_pid_stages(
        &tmp.join("materialize-git"),
        materialize_git_pid,
        Some((INTERVAL, now)),
    );
    // Materialized checkouts: each snapshot ages by its last write and is
    // removed only under its own lock, so a materialize in progress keeps
    // it; empty parent directories are pruned afterwards.
    sweep_materialized(
        &octocode_tool_github::gh_structure::materialize::materialize_root(home),
        INTERVAL,
        now,
    );
    prune_empty_dirs(&tmp.join("materialize"));
    // Rate-limit mirrors only hold facts that expire within ~1h.
    sweep_dir(&tmp.join("ratelimit"), INTERVAL, now);
    // URL captures are content-addressed directories, rewritten on every
    // recapture of the same text, so their age is their last capture.
    let captures = octocode_tool_clasify::source_capture::url::capture_root(home);
    sweep_dir(&captures, capture_ttl, now);
    // And their byte budget, URL captures' share of the total disk budget: the oldest go first.
    octocode_runtime_base::cache::cap_entries(
        &captures,
        octocode_runtime_base::cache::CacheConfig::url_captures().disk_bytes,
        None,
    );
    let epoch = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Without the marker the next start sweeps again: say so, and do not
    // report the sweep as recorded.
    if let Err(error) =
        octocode_io::atomic::write_atomic(&marker, epoch.to_string().as_bytes(), false)
    {
        octocode_io::notice::raise(
            "cacheMaintenanceMarker",
            format!(
                "The cache maintenance marker could not be written ({}); the sweep reruns at every start.",
                error.kind()
            ),
        );
        return false;
    }
    true
}

/// Removes each materialized snapshot (`<root>/<owner>/<repo>/<commit>`
/// with its `<commit>.manifest.json`) whose newest write is older than
/// `max_age`, holding its `<commit>.lock` as a materialize does: a snapshot
/// whose lock is held is in use and stays. The lock file stays too, so a
/// writer waiting on it never locks a file another writer recreated.
fn sweep_materialized(root: &Path, max_age: Duration, now: SystemTime) {
    let children = |path: &Path| {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    for repo in children(root).iter().flat_map(|owner| children(owner)) {
        for snapshot in children(&repo) {
            let Some(commit) = snapshot
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            let manifest = repo.join(format!("{commit}.manifest.json"));
            if !materialized_stale(&snapshot, &manifest, max_age, now) {
                continue;
            }
            #[cfg(test)]
            BEFORE_SNAPSHOT_LOCK.with(|hook| {
                if let Some(hook) = hook.take() {
                    hook(&snapshot, &manifest);
                }
            });
            let Ok(file) = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(repo.join(format!("{commit}.lock")))
            else {
                continue;
            };
            let Ok(_lease) = octocode_io::lock::lock_within(file, Duration::ZERO, Duration::ZERO)
            else {
                continue;
            };
            // A writer may have refreshed the snapshot after the unlocked
            // age check. Its lock makes this verdict and deletion one transaction.
            if !materialized_stale(&snapshot, &manifest, max_age, now) {
                continue;
            }
            let _ = fs::remove_dir_all(&snapshot);
            let _ = fs::remove_file(&manifest);
        }
    }
}

fn materialized_stale(
    snapshot: &Path,
    manifest: &Path,
    max_age: Duration,
    now: SystemTime,
) -> bool {
    [snapshot, manifest]
        .into_iter()
        .filter_map(|path| fs::metadata(path).and_then(|meta| meta.modified()).ok())
        .max()
        .and_then(|newest| now.duration_since(newest).ok())
        .is_some_and(|age| age > max_age)
}

fn sweep_dir(path: &PathBuf, max_age: Duration, now: SystemTime) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let stale = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > max_age);
        if stale {
            if metadata.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn candidate_scip_roots(home: &Path) -> [PathBuf; 4] {
    [
        octocode_lsp::scip_run::scip_cache_root(home),
        octocode_lsp::scip_run::scip_cache_root(&home.join("graph")),
        octocode_lsp::scip_run::scip_cache_root(
            &octocode_tool_graph::ast_graph::store::configured_graph_home(home),
        ),
        octocode_lsp::scip_run::scip_cache_root(&home.join(".octocode").join("graph")),
    ]
}

/// Extract the creator PID from a `tmp/clone-tmp/<hash>-<name>-<pid>-<id>` stage name.
pub(super) fn clone_stage_pid(name: &str) -> Option<u32> {
    name.rsplit('-')
        .nth(1)
        .filter(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|part| part.parse::<u32>().ok())
        .filter(|&pid| pid > 0)
}

/// Extract the creator PID from a `tmp/materialize-git/<pid>-<nonce>` store name.
pub(super) fn materialize_git_pid(name: &str) -> Option<u32> {
    let (pid, rest) = name.split_once('-')?;
    (!rest.is_empty() && !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
        .then(|| pid.parse::<u32>().ok())
        .flatten()
        .filter(|&pid| pid > 0)
}

/// Remove staging entries under `dir` whose creating PID has exited, never
/// touching live PIDs; when `unowned_max_age` is supplied, non-PID entries
/// older than `max_age` are also swept.
pub(super) fn sweep_dead_pid_stages(
    dir: &Path,
    parse_pid: fn(&str) -> Option<u32>,
    unowned_max_age: Option<(Duration, SystemTime)>,
) -> std::io::Result<Vec<PathBuf>> {
    if !fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()) {
        return Ok(Vec::new());
    }
    let mut removed = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let should_remove = match parse_pid(&name_str) {
            Some(pid) => {
                pid != std::process::id() && !octocode_runtime_base::process_status::is_alive(pid)
            }
            None => unowned_max_age.is_some_and(|(max_age, now)| {
                fs::symlink_metadata(&path)
                    .ok()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|modified| now.duration_since(modified).ok())
                    .is_some_and(|age| age > max_age)
            }),
        };
        if !should_remove {
            continue;
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        if meta.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
        removed.push(path);
    }
    if !removed.is_empty() || unowned_max_age.is_some() {
        let _ = fs::remove_dir(dir);
    }
    Ok(removed)
}

/// Recursively remove empty directories bottom-up without following symlinks.
pub(super) fn prune_empty_dirs(root: &Path) {
    let Ok(meta) = fs::symlink_metadata(root) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            prune_empty_dirs(&entry.path());
        }
    }
    let _ = fs::remove_dir(root);
}

/// Sweep dead-PID `.tmp` staging files and expired `.scip` indexes under `scip_root`.
pub(super) fn sweep_scip_cache(scip_root: &Path, max_age: Duration, now: SystemTime) {
    if !fs::symlink_metadata(scip_root).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    sweep_scip_dir_inner(scip_root, max_age, now);
    let _ = fs::remove_dir(scip_root);
}

fn sweep_scip_dir_inner(dir: &Path, max_age: Duration, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut lock_candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            sweep_scip_dir_inner(&path, max_age, now);
            let _ = fs::remove_dir(&path);
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let stale = || {
            meta.modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age > max_age)
        };
        if name_str.ends_with(".tmp") {
            let dead_or_stale = match octocode_lsp::scip_run::scip_temp_owner_pid(&name_str) {
                Some(pid) => {
                    pid != std::process::id()
                        && !octocode_runtime_base::process_status::is_alive(pid)
                }
                None => stale(),
            };
            if dead_or_stale {
                let _ = fs::remove_file(&path);
            }
        } else if name_str.ends_with(".scip") {
            if !stale() {
                continue;
            }
            let lock_path = path.with_extension("lock");
            let Ok(lock_file) = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock_path)
            else {
                continue;
            };
            if lock_file.try_lock().is_ok() {
                let _ = fs::remove_file(&path);
                #[cfg(not(unix))]
                drop(lock_file);
                let _ = fs::remove_file(&lock_path);
                #[cfg(unix)]
                drop(lock_file);
            }
        } else if name_str.ends_with(".lock") && stale() {
            lock_candidates.push(path);
        }
    }
    for lock_path in lock_candidates {
        if lock_path.with_extension("scip").exists() {
            continue;
        }
        if let Ok(file) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            && file.try_lock().is_ok()
        {
            #[cfg(not(unix))]
            drop(file);
            let _ = fs::remove_file(&lock_path);
            #[cfg(unix)]
            drop(file);
        }
    }
}

#[cfg(test)]
mod tests;
