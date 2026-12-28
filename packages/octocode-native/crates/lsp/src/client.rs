use crate::clock::LspClock;
use crate::project_config::ProjectConfigWatch;
use crate::spawn_limits;
use crate::transport::{JsonRpcConnection, ProgressTracker};
use crate::types::LspLanguageServerConfig;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    Arc, Mutex as StdMutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use tokio::process::Child;
use tokio::sync::Mutex;
use tokio::time::Duration;

mod absence;
mod lifecycle;
mod open_documents;
mod parse_waits;
mod project_loads;
mod requests;
mod rust_start;
mod server_process;
pub use server_process::{
    LSP_SERVER_ENV_ALLOWLIST, Launch, NO_MODULE_DOWNLOAD, NO_TOOLCHAIN_INSTALL,
};
mod snippets;
mod status;
mod stderr;
mod sync;
#[cfg(test)]
mod tests;
mod watch_queue;
mod watched;
pub use watch_queue::{WatchBatch, WatchCapture, WatchFingerprint, WatchInputs, WatchQueue};

pub use crate::transport::{HealthLevel, NOT_QUIESCENT, OpenWork, Readiness, ServerHealth};
pub use absence::{AskedAt, EmptyAnswer};
use open_documents::{MAX_OPEN_DOCUMENTS, OpenDocuments};
pub use requests::LocationRequest;
pub use snippets::{
    SNIPPET_CONTENT_WITHHELD, SharedText, SnippetPathAuthorizer, SnippetReadPolicy,
};
pub use watched::{WatchSync, WatchedFileUpdate, WatchedSnapshot};

/// Owned shared-access guard on a client's open-document set. Multiple
/// concurrent queries (references, definition, callers, hover) hold this
/// simultaneously; [`NativeLspClient::exclusive_document_set`] waits for all
/// active shared guards to drop before tearing down the document set.
#[must_use = "holds shared access to the client's open document set"]
pub struct DocumentSetReadGuard(
    #[expect(dead_code, reason = "RAII guard held solely for its Drop unlock")]
    tokio::sync::OwnedRwLockReadGuard<()>,
);

/// Owned exclusive-access guard on a client's open-document set. Required
/// before calling [`NativeLspClient::close_all_documents_exclusive`] so
/// `workspaceSymbol` never closes documents out from under sibling concurrent
/// batch rows.
#[must_use = "holds exclusive access to the client's open document set"]
pub struct DocumentSetWriteGuard(
    #[expect(dead_code, reason = "RAII guard held solely for its Drop unlock")]
    tokio::sync::OwnedRwLockWriteGuard<()>,
);

/// 16-slot ring buffer of [`CallId`]s whose open documents were already
/// checked against disk, avoiding ping-pong re-reads across concurrent batch
/// rows.
struct CheckedCalls {
    slots: [AtomicU64; 16],
    cursor: AtomicUsize,
}

impl CheckedCalls {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| AtomicU64::new(0)),
            cursor: AtomicUsize::new(0),
        }
    }

    fn contains(&self, id: u64) -> bool {
        id != 0
            && self
                .slots
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == id)
    }

    fn record(&self, id: u64) {
        if id == 0 || self.contains(id) {
            return;
        }
        let idx = self.cursor.fetch_add(1, Ordering::Relaxed) % self.slots.len();
        self.slots[idx].store(id, Ordering::Release);
    }

    fn clear(&self) {
        for slot in &self.slots {
            slot.store(0, Ordering::Release);
        }
    }
}

pub(super) const REQUEST_TIMEOUT_MS: u32 = 30_000;
/// After the first `didOpen` of a document, how long
/// [`NativeLspClient::open_document_and_wait`] waits by default for a
/// project load the open triggers to START (tsserver begins ~100 ms after
/// didOpen).
pub const OPEN_SETTLE_MS: u32 = 400;
/// Default bound on the whole post-open wait.
pub const OPEN_READY_TIMEOUT_MS: u32 = 15_000;

/// Options a client takes once, at construction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LspClientOptions {
    /// Longest any settle may last: the wait for a server that reports no
    /// progress to start (startup and first open) and a settled request's
    /// delay. Progress a server does report is still drained. `None` keeps
    /// each settle's own length; a harness whose fake servers answer at once
    /// sets zero.
    pub settle_cap: Option<Duration>,
}
/// Attempts after the first for a request the server answers
/// `ContentModified` or `ServerCancelled`; each waits for the server's open
/// work to end (see `requests.rs`), not for a fixed pause.
pub(super) const CONTENT_MODIFIED_RETRIES: u8 = 3;

#[derive(Clone)]
pub struct NativeLspClient {
    inner: Arc<NativeLspClientInner>,
}

/// The digest of `config` as its JSON with every object's keys in order: the
/// environment is a `HashMap`, whose iteration order differs between two
/// maps of the same entries, and JSON objects keep insertion order here.
fn config_digest(config: &LspLanguageServerConfig) -> String {
    let mut value = serde_json::to_value(config).unwrap_or(Value::Null);
    value.sort_all_objects();
    octocode_engine::digest::sha256(value.to_string().as_bytes())
}

/// The next [`NativeLspClientInner::instance`].
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

/// Lock order: `child` → `connection` → `stderr_task`. `start` and `stop`
/// both take `child` first and hold it for their whole run, so a `stop` that
/// overlaps a `start` waits for it and then tears down exactly what it
/// published (never a half-started server, and never a deadlock). Other
/// methods take `connection` alone and never while holding it acquire
/// `child`. The `StdMutex` fields are leaf locks held only for a copy.
struct NativeLspClientInner {
    /// This client's number in the process, never reused: what a kept answer
    /// names as the server it came from.
    instance: u64,
    config: LspLanguageServerConfig,
    /// The digest of `config` with every map in key order
    /// ([`config_digest`]): what each recorded answer's key names of the
    /// server, the same for every client of one configuration.
    config_digest: String,
    child: Mutex<Option<Child>>,
    // Stored behind an `Arc` so callers can clone a handle out from under the
    // lock and then release the guard BEFORE awaiting the (potentially
    // multi-second) request, instead of serializing all LSP traffic on this
    // mutex. `JsonRpcConnection` is internally `Send + Sync` and supports
    // concurrent `request`/`notify` (its writer + pending map are each
    // `Arc<Mutex<..>>`), so cloned handles are safe to use in parallel.
    connection: Mutex<Option<Arc<JsonRpcConnection>>>,
    /// Lock-free mirror of whether `connection` is installed and open; updated
    /// on connection start, failure (`Shared::fail_with`), and stop.
    alive: Arc<AtomicBool>,
    rust_start: Option<rust_start::RustStart>,
    stderr_task: Mutex<Option<stderr::StderrDrain>>,
    stderr_lines: Arc<StdMutex<VecDeque<String>>>,
    capabilities: StdMutex<Option<Value>>,
    server_info: StdMutex<Option<Value>>,
    readiness: StdMutex<Option<Readiness>>,
    readiness_wait: Mutex<()>,
    progress: Arc<ProgressTracker>,
    /// When this server started: a file changed since is not what it indexed.
    started_at: std::sync::OnceLock<std::time::SystemTime>,
    /// The files its compilation database lists, as they were at the start.
    listed_files:
        std::sync::OnceLock<std::collections::HashMap<String, crate::clangd_database::FileState>>,
    /// One more than the progress begun when the server was last shown idle
    /// (`0`: never), see `absence.rs`.
    idle_at_begin: AtomicU64,
    /// Projects whose first open already waited (see `project_loads.rs`).
    project_loads: StdMutex<project_loads::ProjectLoads>,
    /// In-flight requests, document syncs, diagnostic waits, and caller
    /// [`LspLease`]s. Non-zero means busy: the pool never idles out or evicts
    /// a busy client.
    activity: Arc<AtomicUsize>,
    /// Serializes document syncs (and closes) from version reservation
    /// through the notification write, so `didOpen v1` always reaches the
    /// server before `didChange v2` of the same document.
    sync_lock: Mutex<()>,
    /// Number of in-flight `close_document` calls; gates the lock-free warm
    /// fast-path in `sync_document_with_stamp` so a concurrent close never
    /// races with a fast-path unchanged return.
    in_flight_closes: AtomicUsize,
    /// Serializes `workspace/didChangeWatchedFiles` captures and notifications
    /// independently of `sync_lock` so blocking watched-file walks never stall
    /// concurrent `open_document` / `didChange` calls.
    watched_lock: Mutex<()>,
    watch_queue: Arc<WatchQueue>,
    /// Coordinates concurrent operations that depend on the open-document set
    /// (shared read guard) against workspace-wide operations that reset it via
    /// `close_all_documents` (exclusive write guard). Outermost operation lock:
    /// always acquired before `sync_lock` / `connection` / `child`.
    document_set_mode: Arc<tokio::sync::RwLock<()>>,
    /// Open-document lifecycle state: `uri -> last sent version`, bounded by an
    /// LRU cap. Drives the LSP `didOpen` (once) → `didChange` (incrementing
    /// version) → `didClose` protocol so servers never see a second `didOpen`
    /// for the same document, and evicts the least-recently-synced document
    /// (with a `didClose`) once the cap is exceeded so the set cannot grow
    /// without bound over a long session.
    open_docs: StdMutex<OpenDocuments>,
    /// Recent [`CallId`]s whose first request brought the open documents in
    /// line with their files (16-slot ring buffer so concurrent batch rows do
    /// not ping-pong).
    documents_checked_for: CheckedCalls,
    /// The project config files (compile database, `.clangd`) of every
    /// directory this server resolved a document through, as they were when
    /// it first looked. The server never re-reads them for a document it
    /// holds, so a change replaces the server (see
    /// [`NativeLspClient::project_config_changed`]).
    project_config: StdMutex<ProjectConfigWatch>,
    /// Constant mirror of `project_config.is_active()` for lock-free warm-pool
    /// fast-path checks.
    has_project_config_watch: bool,
    /// Windows: owns the Job Object enforcing the server's memory cap; must
    /// outlive the child and be released only after the child is reaped
    /// (closing a kill-on-close job hard-kills the tree). Unit on Unix, where
    /// the watchdog (or `pre_exec` on other Unix targets) applies the cap.
    memory_cap_guard: StdMutex<Option<octocode_engine::process::Job>>,
    /// macOS and Linux: the memory watchdog enforcing `max_memory_mb` on the
    /// server tree. Dropped (aborted) by `stop` before the child is reaped.
    memory_watchdog: StdMutex<Option<spawn_limits::AbortOnDrop>>,
    /// The bytes the server tree held at the watchdog's last sample; `0`
    /// before the first one or without a watchdog.
    resident_bytes: Arc<AtomicU64>,
    /// The scope's files (relative path → stamp) as of the last request,
    /// for a server that registered for `workspace/didChangeWatchedFiles`:
    /// the next request sends it the difference (see `watched.rs`).
    watched_files: StdMutex<Option<Arc<watched::WatchedSnapshot>>>,
    options: LspClientOptions,
    /// Who starts its process: a prewarm start downloads nothing.
    launch: Launch,
    /// The time this client and its connection set deadlines and record
    /// waits on.
    clock: LspClock,
}

/// One tool call's identity, unique within the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallId(std::num::NonZeroU64);

impl CallId {
    /// An id no earlier call had.
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(std::num::NonZeroU64::new(id).unwrap_or(std::num::NonZeroU64::MIN))
    }

    fn get(self) -> u64 {
        self.0.get()
    }
}

mod answers;
pub use answers::ProviderAnswers;

/// A single tool call's selected provider evidence and document synchronization.
/// A fresh call owns an empty transcript. Only an issued continuation restores one.
#[derive(Clone, Debug)]
pub struct ResponseScope {
    pub generation: String,
    pub call: Option<CallId>,
    pub answers: Option<Arc<StdMutex<ProviderAnswers>>>,
}

impl Default for ResponseScope {
    fn default() -> Self {
        Self {
            generation: String::new(),
            call: Some(CallId::next()),
            answers: Some(Arc::default()),
        }
    }
}

tokio::task_local! {
    pub static RESPONSE_SCOPE: std::cell::RefCell<ResponseScope>;
    /// Set while [`asked_again`] runs: requests go to the server even when
    /// the response scope recorded an answer for them.
    static ASKING_AGAIN: ();
}

/// Run `work` with its requests asked of the server again, not read from
/// the answers the response scope recorded: a request whose first answer
/// predates documents it then opened. Each fresh answer replaces the
/// recorded one, so a later page of the response reads it.
pub async fn asked_again<F: std::future::Future>(work: F) -> F::Output {
    ASKING_AGAIN.scope((), work).await
}

impl NativeLspClient {
    pub fn new(config: LspLanguageServerConfig) -> Self {
        Self::with_options(config, LspClientOptions::default())
    }

    pub fn with_options(config: LspLanguageServerConfig, options: LspClientOptions) -> Self {
        Self::with_clock(config, options, LspClock::default())
    }

    /// [`Self::with_options`] on `clock`: the pool passes its own, so a
    /// pool and its clients read one time.
    pub(crate) fn with_clock(
        config: LspLanguageServerConfig,
        options: LspClientOptions,
        clock: LspClock,
    ) -> Self {
        Self::launched(config, options, clock, Launch::Asked)
    }

    /// [`Self::with_clock`] for a process `launch` starts.
    pub(crate) fn launched(
        config: LspLanguageServerConfig,
        options: LspClientOptions,
        clock: LspClock,
        launch: Launch,
    ) -> Self {
        Self::launched_with_pressure(
            config,
            options,
            clock,
            launch,
            server_process::oversubscribed,
        )
    }

    fn launched_with_pressure(
        config: LspLanguageServerConfig,
        options: LspClientOptions,
        clock: LspClock,
        launch: Launch,
        oversubscribed: fn() -> bool,
    ) -> Self {
        // Every launch path (discovery, runtime) gets the per-server
        // safe defaults; user-supplied options still win key by key.
        let mut config = config;
        crate::config::apply_server_default_options(&mut config, None, None);
        // Launch scheduling must not change the identity of continuation evidence.
        let config_digest = config_digest(&config);
        let rust_start = if launch == Launch::Asked && !crate::config::is_as_is_launch(&config) {
            let busy = oversubscribed();
            if busy {
                crate::config::share_go_cpu(&mut config);
            }
            rust_start::RustStart::configure(&mut config, busy)
        } else {
            None
        };
        let (project_config, has_project_config_watch) = {
            let names = crate::config::project_config_files(&config.command);
            let active = !names.is_empty();
            let fixed = if active {
                crate::clangd_database::fixed_database_files(&config)
            } else {
                Vec::new()
            };
            (ProjectConfigWatch::new(names).with_files(fixed), active)
        };
        Self {
            inner: Arc::new(NativeLspClientInner {
                config_digest,
                rust_start,
                config,
                instance: NEXT_INSTANCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                child: Mutex::new(None),
                connection: Mutex::new(None),
                alive: Arc::new(AtomicBool::new(false)),
                stderr_task: Mutex::new(None),
                stderr_lines: Arc::new(StdMutex::new(VecDeque::new())),
                capabilities: StdMutex::new(None),
                server_info: StdMutex::new(None),
                readiness: StdMutex::new(None),
                readiness_wait: Mutex::new(()),
                progress: ProgressTracker::new(clock.clone()),
                started_at: std::sync::OnceLock::new(),
                listed_files: std::sync::OnceLock::new(),
                idle_at_begin: AtomicU64::new(0),
                project_loads: StdMutex::default(),
                activity: Arc::new(AtomicUsize::new(0)),
                sync_lock: Mutex::new(()),
                in_flight_closes: AtomicUsize::new(0),
                watched_lock: Mutex::new(()),
                watch_queue: Arc::default(),
                document_set_mode: Arc::new(tokio::sync::RwLock::new(())),
                open_docs: StdMutex::new(OpenDocuments::new(MAX_OPEN_DOCUMENTS)),
                documents_checked_for: CheckedCalls::new(),
                project_config: StdMutex::new(project_config),
                has_project_config_watch,
                memory_cap_guard: StdMutex::new(None),
                memory_watchdog: StdMutex::new(None),
                resident_bytes: Arc::new(AtomicU64::new(0)),
                watched_files: StdMutex::new(None),
                options,
                launch,
                clock,
            }),
        }
    }

    /// Acquire shared access to this client's open-document set so concurrent
    /// `close_all_documents()` calls wait until this operation finishes.
    pub async fn shared_document_set(&self) -> DocumentSetReadGuard {
        DocumentSetReadGuard(Arc::clone(&self.inner.document_set_mode).read_owned().await)
    }

    /// Acquire exclusive access to this client's open-document set before
    /// closing all open documents (e.g., per-member `workspaceSymbol`).
    pub async fn exclusive_document_set(&self) -> DocumentSetWriteGuard {
        DocumentSetWriteGuard(
            Arc::clone(&self.inner.document_set_mode)
                .write_owned()
                .await,
        )
    }

    /// Who starts this client's process.
    #[must_use]
    pub fn launch(&self) -> Launch {
        self.inner.launch
    }

    /// Forget everything learned from the previous server process.
    fn reset_session_state(&self) {
        self.inner.alive.store(false, Ordering::Release);
        {
            let mut capabilities = self
                .inner
                .capabilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *capabilities = None;
        }
        {
            // A new process indexes the disk afresh: no file events are owed.
            let mut watched = self
                .inner
                .watched_files
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *watched = None;
        }
        {
            let mut server_info = self
                .inner
                .server_info
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *server_info = None;
        }
        {
            let mut readiness = self
                .inner
                .readiness
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *readiness = None;
        }
        self.inner.idle_at_begin.store(0, Ordering::Release);
        self.inner
            .project_loads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        {
            let mut open_docs = self
                .inner
                .open_docs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            open_docs.clear();
        }
        self.inner.documents_checked_for.clear();
        {
            let mut project_config = self
                .inner
                .project_config
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            project_config.clear();
            // Baseline taken before the server exists, so nothing it could
            // read is missing from it.
            project_config.observe(Path::new(&self.inner.config.workspace_root));
        }
    }
}

impl Drop for NativeLspClientInner {
    fn drop(&mut self) {
        // Abort the memory watchdog before reaping the child so it cannot
        // sample a recycled PID.
        {
            let mut watchdog = self
                .memory_watchdog
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *watchdog = None;
        }
        self.connection.get_mut().take();
        if let Some(drain) = self.stderr_task.get_mut().take() {
            drain.abort();
        }
        if let Some(mut child) = self.child.get_mut().take() {
            // Signal the child to die, then opportunistically reap it so a killed
            // server does not linger as a zombie. `try_wait` collects the exit
            // status if it has already terminated; if it has not yet, `kill_on_drop`
            // on the spawn command remains the backstop when `child` is dropped
            // here (it registers the pid with tokio's orphan reaper).
            if let Some(pid) = child.id() {
                octocode_engine::process::kill_tree(pid);
            }
            let _ = child.start_kill();
            let _ = child.try_wait();
        }
        {
            let mut capabilities = self
                .capabilities
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *capabilities = None;
        }
        {
            let mut server_info = self
                .server_info
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *server_info = None;
        }
    }
}

/// RAII "this client is in use" guard from [`NativeLspClient::lease`].
/// Owned and `'static`, so it can be held across awaits and moved between
/// tasks; dropping it (including on cancellation) releases it. Deliberately
/// not `Clone`: each lease is one count.
#[must_use = "a lease marks the client busy only while it is held"]
pub struct LspLease {
    activity: Arc<AtomicUsize>,
    pool_over_budget: Option<(u64, u64)>,
}

impl LspLease {
    fn new(activity: &Arc<AtomicUsize>) -> Self {
        activity.fetch_add(1, Ordering::AcqRel);
        Self {
            activity: Arc::clone(activity),
            pool_over_budget: None,
        }
    }

    pub(crate) fn with_pool_over_budget(mut self, over_budget: Option<(u64, u64)>) -> Self {
        self.pool_over_budget = over_budget;
        self
    }

    /// Pool resident bytes and budget captured inline under the pool lock
    /// when this lease was acquired, if a busy server other than the newest
    /// held the pool over budget.
    #[must_use]
    pub fn pool_over_budget(&self) -> Option<(u64, u64)> {
        self.pool_over_budget
    }
}

impl Drop for LspLease {
    fn drop(&mut self) {
        self.activity.fetch_sub(1, Ordering::AcqRel);
    }
}
