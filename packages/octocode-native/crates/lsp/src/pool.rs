mod acquire;
mod lifecycle;
mod pool_client;
mod start_guards;
mod state;

pub use state::restart_backoff_delay;

use crate::client::{Launch, LspLease, NativeLspClient, OpenWork, Readiness};
use crate::commands::has_path_separator;
use crate::types::LspLanguageServerConfig;
use acquire::{GenericPool, TimedAcquire};
use octocode_engine::error::{Error, Result};
use octocode_engine::stamp::{Proof, SourceStamp, settle_clock};
use octocode_io::memo::{CostTier, Memo};
use serde_json::Value;
use start_guards::run_cancellation_safe_start;
use state::{SharedResult, shared_error};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LspPoolOptions {
    pub idle_timeout_ms: u64,
    pub max_entries: usize,
    /// Memory all pooled servers may hold together, in bytes: the
    /// pool stops idle least-recently-used servers while the sampled total is
    /// over it, never the one in use or a busy one. `0` means no budget.
    /// Pools that share the budget each keep an equal part
    /// ([`LspClientPool::share_memory_budget`]).
    pub max_resident_bytes: u64,
    /// Options every client the pool starts takes.
    pub client: super::client::LspClientOptions,
}

/// Agent think time between calls often exceeds a minute, and a cold
/// language server costs seconds; an idle server holds only memory.
impl Default for LspPoolOptions {
    fn default() -> Self {
        let max_entries = 4;
        Self {
            idle_timeout_ms: 300_000,
            max_entries,
            max_resident_bytes: super::spawn_limits::default_pool_memory_budget_bytes(max_entries),
            client: super::client::LspClientOptions::default(),
        }
    }
}

/// Start `client`; the pool's factory for both acquire flavors.
/// Installation finishes after the initialize handshake. Callers that depend on
/// a project index wait under their lease.
async fn start_client(client: NativeLspClient) -> SharedResult<NativeLspClient> {
    let starting_client = client.clone();
    let start = run_cancellation_safe_start(client.clone(), |abandoned| async move {
        starting_client.start_until(abandoned.wait()).await
    })
    .await
    .map_err(|error| shared_error(format!("LSP client startup task failed: {error}")))?;
    start.map_err(Arc::new)?;
    Ok(Some(client))
}

/// A prewarm and an explicit call share a pool key. Starting gopls offline
/// with a known empty module cache would leave the later call offline too.
/// Never guess a default cache location or probe a project-supplied path.
async fn may_prewarm(config: &LspLanguageServerConfig) -> bool {
    if !crate::config::is_gopls_command(&config.command) {
        return true;
    }
    // gopls passes its env setting to Go commands over its own environment.
    let options = config.initialization_options.as_ref();
    let settings = options.and_then(|v| v.get("gopls").unwrap_or(v).get("env"));
    let effective = |name: &str| {
        settings
            .and_then(|v| v.get(name)?.as_str())
            .or_else(|| config.env.as_ref()?.get(name).map(String::as_str))
    };
    let Some(cache) = effective("GOMODCACHE").filter(|path| !path.is_empty()) else {
        return true;
    };
    let (proxy, off) = crate::client::NO_MODULE_DOWNLOAD;
    if effective(proxy) == Some(off) {
        return true;
    }
    let path = Path::new(cache);
    if matches!(
        config.source,
        crate::types::ServerSource::Project | crate::types::ServerSource::Workspace
    ) || !path.is_absolute()
        || path.parent().is_none()
        || cache.starts_with("//")
        || cache.starts_with(r"\\")
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return false;
    }
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        // One entry is enough. Missing, unreadable, linked and non-directory
        // caches all defer the optional launch to the first explicit call.
        path.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            && path
                .read_dir()
                .is_ok_and(|mut entries| matches!(entries.next(), Some(Ok(_))))
    })
    .await
    .unwrap_or(false)
}

pub struct LspClientPool {
    /// Shared with the task a deadline-bound acquire runs in
    /// ([`Self::acquire_initialized`]).
    inner: Arc<GenericPool<NativeLspClient>>,
    /// The clients whose start is under way, by pool key.
    starting: Starting,
    /// Cold `spawn_blocking` key resolutions executed on this pool.
    #[cfg(test)]
    blocking_key_lookups: Arc<std::sync::atomic::AtomicUsize>,
}

/// The clients a pool is starting, by pool key: what a caller whose deadline
/// came before the start ended reads the server's work from, whoever began
/// the start.
type Starting = Arc<StdMutex<HashMap<String, NativeLspClient>>>;

/// Keeps `client` in its pool's [`Starting`] under `key` while its start
/// runs; dropping it (the start ended, or was dropped) takes it out, unless a
/// later start of the key replaced it.
struct StartingEntry {
    starting: Starting,
    key: String,
    client: NativeLspClient,
}

impl StartingEntry {
    fn new(starting: &Starting, key: &str, client: &NativeLspClient) -> Self {
        starting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_owned(), client.clone());
        Self {
            starting: Arc::clone(starting),
            key: key.to_owned(),
            client: client.clone(),
        }
    }
}

impl Drop for StartingEntry {
    fn drop(&mut self) {
        let mut starting = self
            .starting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if starting
            .get(&self.key)
            .is_some_and(|client| client.same_client(&self.client))
        {
            starting.remove(&self.key);
        }
    }
}

/// Pre-resolved pool key and sibling-family key for one server configuration,
/// computed once by [`LspClientPool::probe`] and reused across readiness checks,
/// acquire, and continuation pinning without re-running `POOL_KEYS` `Proof::holds()`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPoolKey {
    pub key: String,
    pub family: String,
}

/// Non-blocking snapshot of a pooled server's live state for a configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PoolReadiness {
    /// Started, alive, past any readiness timeout, and either idle (no open
    /// project load) or already loaded the requested file.
    WarmReady,
    /// Starting in-flight, or started and still indexing/loading its project.
    Indexing,
    /// Not started, not starting, and not backed off.
    Cold,
    /// Recent startup failures put this key in restart backoff.
    BackedOff,
}

/// What [`LspClientPool::acquire_initialized`] hands its caller.
pub enum Acquired {
    /// The initialized server, leased for the caller's operation.
    Leased(NativeLspClient, LspLease),
    /// No server: its start was cleared before it finished.
    Cleared,
    /// The caller's deadline came while the server was still starting. The
    /// start goes on in the background and installs the server, which a
    /// later acquire joins or reuses; this is the work the starting server
    /// reports open (see [`NativeLspClient::work_snapshot`]).
    Starting(Vec<OpenWork>),
}

impl From<Option<(NativeLspClient, LspLease)>> for Acquired {
    fn from(leased: Option<(NativeLspClient, LspLease)>) -> Self {
        match leased {
            Some((client, lease)) => Self::Leased(client, lease),
            None => Self::Cleared,
        }
    }
}

/// Acquire a leased client for `key` (the pool key of `config`) on `pool`,
/// registering a client it starts in `starting` while the start runs.
async fn acquire_keyed(
    pool: &GenericPool<NativeLspClient>,
    starting: &Starting,
    (key, family): (String, String),
    config: LspLanguageServerConfig,
    launch: Launch,
) -> Result<Option<(NativeLspClient, LspLease)>> {
    let options = pool.options.client;
    let factory = || {
        let client = NativeLspClient::launched(config.clone(), options, pool.clock.clone(), launch);
        let entry = StartingEntry::new(starting, &key, &client);
        async move {
            let _entry = entry;
            start_client(client).await
        }
    };
    pool.acquire_leased_with_budget(key.clone(), family, factory, |client, over_budget| {
        client.lease().with_pool_over_budget(over_budget)
    })
    .await
    .map_err(Arc::unwrap_or_clone)
}

impl Default for LspClientPool {
    fn default() -> Self {
        Self::new(LspPoolOptions::default())
    }
}

impl LspClientPool {
    pub fn new(options: LspPoolOptions) -> Self {
        Self {
            inner: Arc::new(GenericPool::new(options)),
            starting: Starting::default(),
            #[cfg(test)]
            blocking_key_lookups: Arc::default(),
        }
    }

    pub async fn acquire(
        &self,
        config: LspLanguageServerConfig,
    ) -> Result<Option<NativeLspClient>> {
        Ok(self
            .acquire_leased(config)
            .await?
            .map(|(client, _lease)| client))
    }

    /// Acquire a client already leased: the lease is taken under the pool
    /// lock, so the idle timer cannot stop the server between acquire and the
    /// caller's first request. Hold the lease for the whole operation.
    pub async fn acquire_leased(
        &self,
        config: LspLanguageServerConfig,
    ) -> Result<Option<(NativeLspClient, LspLease)>> {
        self.acquire_launched(config, Launch::Asked).await
    }

    /// [`Self::acquire`] for a background prewarm: a server it starts runs
    /// as [`Launch::Prewarm`] (downloads nothing); a pooled one is reused
    /// as it is.
    pub async fn prewarm(
        &self,
        config: LspLanguageServerConfig,
    ) -> Result<Option<NativeLspClient>> {
        if !may_prewarm(&config).await {
            return Ok(None);
        }
        Ok(self
            .acquire_launched(config, Launch::Prewarm)
            .await?
            .map(|(client, _lease)| client))
    }

    async fn acquire_launched(
        &self,
        config: LspLanguageServerConfig,
        launch: Launch,
    ) -> Result<Option<(NativeLspClient, LspLease)>> {
        let keys = self.keys_of(&config).await?;
        let leased = acquire_keyed(&self.inner, &self.starting, keys, config, launch).await?;
        if let Some((client, _lease)) = &leased {
            client
                .wait_for_project_readiness(client.load_deadline())
                .await;
        }
        Ok(leased)
    }

    /// Lease a server after initialization. A document outline can be requested
    /// immediately, while index-dependent operations still owe their readiness wait.
    ///
    /// `deadline` (none: wait for the start however long it takes) ends the
    /// caller's wait for a server still starting, never the start: the
    /// acquire then runs in a task of its own, which finishes the start and
    /// installs the server whether or not the caller still waits, and the
    /// caller gets [`Acquired::Starting`] with what the server reports it is
    /// doing. With no deadline the acquire runs in the caller's task, and a
    /// start no caller waits for any more is stopped.
    pub async fn acquire_initialized(
        &self,
        config: LspLanguageServerConfig,
        deadline: Option<Instant>,
    ) -> Result<Acquired> {
        let (key, family) = self.keys_of(&config).await?;
        let resolved = ResolvedPoolKey { key, family };
        self.acquire_initialized_with_key(&resolved, config, deadline)
            .await
    }

    /// [`Self::acquire_initialized`] using a [`ResolvedPoolKey`] already
    /// computed by [`Self::probe`], skipping a redundant `POOL_KEYS` lookup.
    pub async fn acquire_initialized_with_key(
        &self,
        resolved: &ResolvedPoolKey,
        config: LspLanguageServerConfig,
        deadline: Option<Instant>,
    ) -> Result<Acquired> {
        let key = resolved.key.clone();
        let family = resolved.family.clone();
        let Some(deadline) = deadline else {
            return acquire_keyed(
                &self.inner,
                &self.starting,
                (key, family),
                config,
                Launch::Asked,
            )
            .await
            .map(Acquired::from);
        };
        let options = self.inner.options.client;
        let starting = &self.starting;
        let clock = &self.inner.clock;
        let factory = || {
            let client =
                NativeLspClient::launched(config.clone(), options, clock.clone(), Launch::Asked);
            let entry = StartingEntry::new(starting, &key, &client);
            async move {
                let _entry = entry;
                start_client(client).await
            }
        };
        match self
            .inner
            .acquire_leased_until(
                key.clone(),
                family,
                factory,
                |client, over_budget| client.lease().with_pool_over_budget(over_budget),
                deadline,
            )
            .await
            .map_err(Arc::unwrap_or_clone)?
        {
            TimedAcquire::Leased(client, lease) => Ok(Acquired::Leased(client, lease)),
            TimedAcquire::Cleared => Ok(Acquired::Cleared),
            TimedAcquire::Starting => Ok(Acquired::Starting(self.starting_work(&key))),
        }
    }

    /// Resolve `config`'s pool key once and snapshot its live readiness and
    /// currently started client (if any) under one state lock. Never starts a
    /// server, waits for an in-flight start, or leases one.
    pub async fn probe(
        &self,
        config: &LspLanguageServerConfig,
        file: Option<&str>,
    ) -> Result<(ResolvedPoolKey, PoolReadiness, Option<NativeLspClient>)> {
        let (key, family) = self.keys_of(config).await?;
        let (entry, inflight_active, backed_off) = {
            let mut state = self.inner.state.lock().await;
            let now = self.inner.clock.now();
            let entry = state.entries.get(&key).map(|entry| entry.client.clone());
            let inflight_active = state
                .inflight
                .get(&key)
                .is_some_and(|inflight| !inflight.is_cancelled());
            let backed_off = state
                .backoff
                .get(&key)
                .is_some_and(|backoff| now < backoff.retry_at);
            (entry, inflight_active, backed_off)
        };
        let readiness = if let Some(client) = &entry {
            let alive = client.is_alive_fast() || client.is_alive().await;
            if !alive {
                if inflight_active {
                    PoolReadiness::Indexing
                } else if backed_off {
                    PoolReadiness::BackedOff
                } else {
                    PoolReadiness::Cold
                }
            } else {
                let warm_ready = client.readiness() != Some(Readiness::Timeout)
                    && (client.answer_state().is_some()
                        || file.is_some_and(|file| client.has_loaded_document(file)));
                if warm_ready {
                    PoolReadiness::WarmReady
                } else {
                    PoolReadiness::Indexing
                }
            }
        } else if inflight_active {
            PoolReadiness::Indexing
        } else if backed_off {
            PoolReadiness::BackedOff
        } else {
            PoolReadiness::Cold
        };
        Ok((ResolvedPoolKey { key, family }, readiness, entry))
    }

    /// Non-blocking snapshot of `config`'s live readiness in this pool: never
    /// starts a server, waits for an in-flight start, or leases one.
    pub async fn readiness(
        &self,
        config: &LspLanguageServerConfig,
        file: Option<&str>,
    ) -> PoolReadiness {
        self.probe(config, file)
            .await
            .map_or(PoolReadiness::Cold, |(_, readiness, _)| readiness)
    }

    /// The work the server starting under `key` reports open; none when no
    /// start of it is under way.
    fn starting_work(&self, key: &str) -> Vec<OpenWork> {
        self.starting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .map(NativeLspClient::work_snapshot)
            .unwrap_or_default()
    }

    pub async fn clear(&self, config: &LspLanguageServerConfig) -> Result<bool> {
        let (key, _) = self.keys_of(config).await?;
        Ok(self.inner.clear(&key).await)
    }

    pub async fn clear_all(&self) {
        self.inner.clear_all().await;
    }

    /// State how many pools share the memory budget, this one included: one
    /// per live server process of the user. Each pool then keeps an equal
    /// part of `max_resident_bytes`, so all of them together hold no more
    /// than one budget; a pool alone keeps the whole. A busy server is stopped
    /// only once its request ends, so a part smaller than one server costs
    /// that server's next cold start, never a request.
    pub fn share_memory_budget(&self, sharers: usize) {
        self.inner.share_memory_budget(sharers);
    }

    /// The servers' sampled bytes and this pool's part of the budget
    /// (`max_resident_bytes` over its sharers) while a busy server other than the
    /// newest keeps them over it. The pool stops that server when its request
    /// ends; a newest server alone over the budget is kept and not reported.
    pub async fn over_budget(&self) -> Option<(u64, u64)> {
        self.inner.over_budget().await
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The started server of `config`, when the pool holds one: never starts
    /// one, waits for a start under way, or leases it.
    pub async fn started(
        &self,
        config: &LspLanguageServerConfig,
    ) -> Result<Option<NativeLspClient>> {
        let (key, _) = self.keys_of(config).await?;
        Ok(self
            .inner
            .state
            .lock()
            .await
            .entries
            .get(&key)
            .map(|entry| entry.client.clone()))
    }

    /// Another handle on this pool: the same servers, starts and budget, for
    /// a task that outlives the caller's borrow (a background start).
    #[must_use]
    pub fn shared(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            starting: Arc::clone(&self.starting),
            #[cfg(test)]
            blocking_key_lookups: Arc::clone(&self.blocking_key_lookups),
        }
    }

    /// The pool key and family of `config`. Warm hits whose settled input
    /// stamps still hold return synchronously from [`POOL_KEYS`] without
    /// spawning a blocking task; cold misses resolve off the async worker
    /// thread and cache the settled result.
    async fn keys_of(&self, config: &LspLanguageServerConfig) -> Result<(String, String)> {
        let question = KeyQuestion::of(config)?;
        if let Some(keys) = cached_keys(&question) {
            return Ok(keys);
        }
        #[cfg(test)]
        self.blocking_key_lookups
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let config = config.clone();
        tokio::task::spawn_blocking(carried_settle_clock(move || {
            compute_and_cache_keys(&config, question)
        }))
        .await
        .map_err(|error| Error::new(format!("LSP pool key task failed: {error}")))?
    }

    #[cfg(test)]
    fn blocking_key_lookups(&self) -> usize {
        self.blocking_key_lookups
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// How long a first request waits for the server's project load, per
/// language. Built-in servers and the languages a user's `lsp-servers.json`
/// commonly adds (sourcekit-lsp for Swift, bash-language-server) are listed.
pub(super) fn readiness_timeout(language_id: Option<&str>) -> Option<u32> {
    use super::family::{is_c_family, is_typescript_family};
    // tsserver/typescript-language-server and pyright/jedi build a project
    // model before they can answer navigation queries; clangd parses the
    // compilation database + preamble; Metals and jdtls import the build.
    // Without a readiness wait a query can race that indexing and return a
    // partial/empty answer stripped of the partiality signal the lifecycle
    // contract promises.
    if is_typescript_family(language_id) {
        return Some(30_000);
    }
    if is_c_family(language_id) {
        return Some(20_000);
    }
    match language_id {
        Some("go" | "python") => Some(15_000),
        Some("rust") => Some(60_000),
        Some("java" | "scala") => Some(120_000),
        Some("csharp" | "swift") => Some(30_000),
        Some("shellscript") => Some(2_000),
        _ => None,
    }
}

/// The language a pool key names. clangd serves C and C++ headers and sources
/// as one project and takes no meaning from a document's language id, so they
/// share one server (CUDA differs by its `initializationOptions`).
fn pool_language(language_id: Option<&str>) -> Option<&str> {
    if super::family::is_c_family(language_id) {
        Some("c")
    } else {
        language_id
    }
}

/// Cascading workspace and toolchain manifests whose appearance or modification
/// in `workspace_root` or an ancestor can alter workspace or launch resolution.
const CASCADING_MANIFESTS: [&str; 8] = [
    "Cargo.toml",
    "package.json",
    "tsconfig.json",
    "jsconfig.json",
    "pnpm-workspace.yaml",
    "go.work",
    "rust-toolchain",
    "rust-toolchain.toml",
];

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct KeyQuestion {
    workspace_root: PathBuf,
    command: String,
    args: Vec<String>,
    language_id: Option<String>,
    document_language_ids: BTreeMap<String, String>,
    initialization_options: String,
    env: BTreeMap<String, String>,
    max_memory_mb: Option<u32>,
    path_var: Option<OsString>,
    home: Option<PathBuf>,
    rustup_home: Option<PathBuf>,
    rustup_toolchain: Option<OsString>,
}

impl KeyQuestion {
    fn of(config: &LspLanguageServerConfig) -> Result<Self> {
        let workspace_root = absolute_workspace_root(&config.workspace_root)?;
        let env: BTreeMap<String, String> = config
            .env
            .as_ref()
            .map(|vars| {
                vars.iter()
                    .map(|(key, val)| (key.clone(), val.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let initialization_options = serde_json::to_string(&canonical_init_options(
            config.initialization_options.clone(),
        ))
        .map_err(|error| {
            Error::new(format!(
                "Failed to serialize LSP initialization options: {error}"
            ))
        })?;
        let sys_home = std::env::home_dir();
        let home = octocode_engine::process_env::call_var(&env, "HOME")
            .map(PathBuf::from)
            .or_else(|| sys_home.clone());
        let rustup_home = octocode_engine::process_env::call_var(&env, "RUSTUP_HOME")
            .map(PathBuf::from)
            .or_else(|| sys_home.map(|dir| dir.join(".rustup")));
        Ok(Self {
            workspace_root,
            command: config.command.clone(),
            args: config.args.clone().unwrap_or_default(),
            language_id: config.language_id.clone(),
            document_language_ids: config.document_language_ids.clone(),
            initialization_options,
            path_var: octocode_engine::process_env::call_var(&env, "PATH"),
            home,
            rustup_home,
            rustup_toolchain: octocode_engine::process_env::call_var(&env, "RUSTUP_TOOLCHAIN"),
            env,
            max_memory_mb: config.max_memory_mb,
        })
    }

    fn byte_weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.workspace_root.as_os_str().len()
            + self.command.len()
            + self.args.iter().map(String::len).sum::<usize>()
            + self.language_id.as_ref().map_or(0, String::len)
            + self
                .document_language_ids
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
            + self.initialization_options.len()
            + self
                .env
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
            + self.path_var.as_ref().map_or(0, |s| s.as_os_str().len())
            + self.home.as_ref().map_or(0, |p| p.as_os_str().len())
            + self.rustup_home.as_ref().map_or(0, |p| p.as_os_str().len())
            + self
                .rustup_toolchain
                .as_ref()
                .map_or(0, |s| s.as_os_str().len())
    }
}

#[derive(Clone, Debug)]
struct KeptKeys {
    inputs: Proof,
    key: String,
    family: String,
}

static POOL_KEYS: Memo<KeyQuestion, KeptKeys> =
    Memo::with_cost_tier(&octocode_engine::memory::MEMORY, CostTier::Expensive).reusable();

#[cfg(test)]
fn carried_settle_clock<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    let through = octocode_engine::stamp::settled_through();
    move || octocode_engine::stamp::with_settled_through(through, work)
}

#[cfg(not(test))]
fn carried_settle_clock<R>(work: impl FnOnce() -> R) -> impl FnOnce() -> R {
    work
}

fn cached_keys(question: &KeyQuestion) -> Option<(String, String)> {
    let hit = POOL_KEYS.get(question)?;
    if !hit.value.inputs.holds() {
        return None;
    }
    if hit.age >= octocode_engine::memory::IDLE / 2 {
        POOL_KEYS.touch(question, octocode_engine::memory::IDLE);
    }
    Some((hit.value.key.clone(), hit.value.family.clone()))
}

fn compute_and_cache_keys(
    config: &LspLanguageServerConfig,
    question: KeyQuestion,
) -> Result<(String, String)> {
    let started = settle_clock();
    let inputs = capture_key_inputs(config, &question);
    let key = compute_lsp_key(config)?;
    let family = compute_lsp_family(config)?;
    if inputs.settled_before(started)
        && !octocode_engine::deep_stack::caller_stopped()
        && !octocode_engine::deep_stack::job_cancelled()
    {
        let weight = question.byte_weight()
            + std::mem::size_of::<KeptKeys>()
            + key.len()
            + family.len()
            + inputs.weight();
        POOL_KEYS.insert(
            question,
            KeptKeys {
                inputs,
                key: key.clone(),
                family: family.clone(),
            },
            weight,
            Some(octocode_engine::memory::IDLE),
        );
    }
    Ok((key, family))
}

#[derive(Default)]
struct ProofBuilder {
    inputs: Proof,
    followed: BTreeSet<PathBuf>,
    linked: BTreeSet<PathBuf>,
}

impl ProofBuilder {
    fn follow(&mut self, path: PathBuf) {
        if self.followed.insert(path.clone()) {
            self.inputs.follow(path);
        }
    }

    fn link(&mut self, path: PathBuf) {
        if self.linked.insert(path.clone()) {
            self.inputs.link(path);
        }
    }

    fn into_proof(self) -> Proof {
        self.inputs
    }
}

fn language_toolchain_binaries(language_id: Option<&str>) -> &'static [&'static str] {
    if super::family::is_typescript_family(language_id) {
        return &["node"];
    }
    if super::family::is_c_family(language_id) {
        return &["cc", "c++"];
    }
    match language_id {
        Some("rust") => &["rustc", "cargo"],
        Some("python") => &["python3", "python"],
        Some("go") => &["go"],
        Some("java" | "scala") => &["java"],
        Some("csharp") => &["dotnet"],
        Some("swift") => &["swift"],
        _ => &[],
    }
}

fn stamp_binary_candidate(proof: &mut ProofBuilder, candidate: PathBuf) {
    #[cfg(windows)]
    if candidate.extension().is_none() {
        let base = candidate.as_os_str().to_owned();
        for ext in [".exe", ".cmd", ".bat"] {
            let mut with_ext = base.clone();
            with_ext.push(ext);
            let path = PathBuf::from(with_ext);
            proof.link(path.clone());
            proof.follow(path);
        }
    }
    proof.link(candidate.clone());
    proof.follow(candidate);
}

fn candidate_exists(candidate: &Path) -> bool {
    #[cfg(windows)]
    if candidate.extension().is_none() {
        let base = candidate.as_os_str().to_owned();
        for ext in [".exe", ".cmd", ".bat"] {
            let mut with_ext = base.clone();
            with_ext.push(ext);
            if octocode_engine::stamp::exists(&PathBuf::from(with_ext)) {
                return true;
            }
        }
    }
    octocode_engine::stamp::exists(candidate)
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct PathLookupKey {
    binary: String,
    path_var: Option<OsString>,
    /// Only populated when `path_var` contains a relative directory entry.
    relative_cwd: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct CachedPathBinary {
    /// Earlier `PATH` entries before the directory holding `found`: must stay
    /// absent for `found` to remain the winning binary, and must be stamped
    /// into each caller's `Proof` so `POOL_KEYS` invalidates on `PATH` shadowing.
    shadow_candidates: Vec<PathBuf>,
    holder_candidate: Option<PathBuf>,
    found: PathBuf,
    stamp: SourceStamp,
}

static PATH_BINARY_CACHE: Memo<PathLookupKey, CachedPathBinary> =
    Memo::new(&octocode_engine::memory::MEMORY).reusable();

fn path_has_relative_entry(path_var: Option<&OsStr>) -> bool {
    path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .any(|dir| !dir.as_os_str().is_empty() && !dir.is_absolute())
}

fn stamp_path_lookup(proof: &mut ProofBuilder, path_var: Option<&OsStr>, cwd: &Path, binary: &str) {
    if Path::new(binary).is_absolute() || has_path_separator(binary) {
        let candidate = if Path::new(binary).is_absolute() {
            PathBuf::from(binary)
        } else {
            cwd.join(binary)
        };
        stamp_binary_candidate(proof, candidate);
        return;
    }
    let key = PathLookupKey {
        binary: binary.to_owned(),
        path_var: path_var.map(OsStr::to_os_string),
        relative_cwd: path_has_relative_entry(path_var).then(|| cwd.to_path_buf()),
    };
    if let Some(hit) = PATH_BINARY_CACHE.get(&key)
        && hit
            .value
            .shadow_candidates
            .iter()
            .all(|candidate| !candidate_exists(candidate))
        && let Ok(meta) = std::fs::metadata(&hit.value.found)
        && meta.file_type().is_file()
        && SourceStamp::of(&meta) == Some(hit.value.stamp)
    {
        for candidate in &hit.value.shadow_candidates {
            stamp_binary_candidate(proof, candidate.clone());
        }
        if let Some(holder_candidate) = &hit.value.holder_candidate {
            stamp_binary_candidate(proof, holder_candidate.clone());
        }
        proof.link(hit.value.found.clone());
        proof.follow(hit.value.found.clone());
        return;
    }
    let found = which::which_in(binary, path_var, cwd).ok();
    let holder = found.as_deref().and_then(Path::parent);
    let mut shadow_candidates = Vec::new();
    let mut holder_candidate = None;
    for dir in path_var.into_iter().flat_map(std::env::split_paths) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let resolved_dir = if dir.is_absolute() {
            dir
        } else {
            cwd.join(dir)
        };
        let last = holder == Some(resolved_dir.as_path());
        let candidate = resolved_dir.join(binary);
        stamp_binary_candidate(proof, candidate.clone());
        if last {
            holder_candidate = Some(candidate);
            break;
        }
        shadow_candidates.push(candidate);
    }
    if let Some(found) = found {
        proof.link(found.clone());
        proof.follow(found.clone());
        if holder_candidate.is_some()
            && let Ok(meta) = std::fs::metadata(&found)
            && meta.file_type().is_file()
            && let Some(stamp) = SourceStamp::of(&meta)
        {
            let candidates_bytes: usize = shadow_candidates
                .iter()
                .chain(holder_candidate.iter())
                .map(|p| p.as_os_str().len() + std::mem::size_of::<PathBuf>())
                .sum();
            let weight = key.binary.len()
                + key.path_var.as_ref().map_or(0, |v| v.len())
                + key.relative_cwd.as_ref().map_or(0, |p| p.as_os_str().len())
                + candidates_bytes
                + found.as_os_str().len()
                + std::mem::size_of::<CachedPathBinary>();
            PATH_BINARY_CACHE.insert(
                key,
                CachedPathBinary {
                    shadow_candidates,
                    holder_candidate,
                    found,
                    stamp,
                },
                weight.max(64),
                Some(octocode_engine::memory::IDLE),
            );
        }
    }
}

fn capture_key_inputs(config: &LspLanguageServerConfig, question: &KeyQuestion) -> Proof {
    let mut proof = ProofBuilder::default();
    let lexical_workspace = octocode_engine::text::lexical(&question.workspace_root);
    let real_workspace = std::fs::canonicalize(&question.workspace_root).ok();

    proof.link(question.workspace_root.clone());
    proof.follow(question.workspace_root.clone());
    if lexical_workspace != question.workspace_root {
        proof.link(lexical_workspace.clone());
        proof.follow(lexical_workspace.clone());
    }
    if let Some(real) = &real_workspace
        && *real != question.workspace_root
    {
        proof.link(real.clone());
        proof.follow(real.clone());
    }
    for ancestor in question.workspace_root.ancestors().skip(1) {
        match std::fs::symlink_metadata(ancestor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                proof.link(ancestor.to_path_buf());
            }
            Err(_) => {
                proof.link(ancestor.to_path_buf());
            }
            Ok(_) => {}
        }
    }

    let workspace_dir = real_workspace.as_deref().unwrap_or(&lexical_workspace);
    for marker in super::config::workspace_root_marker_names() {
        if !marker.contains('*') {
            proof.follow(workspace_dir.join(marker));
        }
    }
    proof.follow(workspace_dir.join("pnpm-workspace.yaml"));
    if let Ok(entries) = std::fs::read_dir(workspace_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| matches!(ext, "sln" | "slnx" | "csproj"))
            {
                proof.follow(path);
            }
        }
    }
    for ancestor in workspace_dir.ancestors() {
        for manifest in CASCADING_MANIFESTS {
            proof.follow(ancestor.join(manifest));
        }
    }

    let path_var = question.path_var.as_deref();
    stamp_path_lookup(
        &mut proof,
        path_var,
        &question.workspace_root,
        &config.command,
    );
    if config.command == "pylsp"
        && let Some(home) = &question.home
    {
        proof.follow(home.join(".local/bin/pylsp"));
        let py_lib = home.join("Library/Python");
        proof.follow(py_lib.clone());
        if let Ok(entries) = std::fs::read_dir(py_lib) {
            for entry in entries.flatten() {
                proof.follow(entry.path().join("bin/pylsp"));
            }
        }
    }
    for tool in language_toolchain_binaries(config.language_id.as_deref()) {
        stamp_path_lookup(&mut proof, path_var, &question.workspace_root, tool);
    }

    let is_rust = config.language_id.as_deref() == Some("rust")
        || super::config::is_rust_analyzer_command(&config.command);
    if is_rust {
        let cargo_home = question
            .env
            .get("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| question.home.as_ref().map(|home| home.join(".cargo")));
        if let Some(cargo_home) = cargo_home {
            proof.link(cargo_home.clone());
            proof.follow(cargo_home);
        }
        if let Some(rustup_home) = &question.rustup_home {
            proof.follow(rustup_home.join("settings.toml"));
            let toolchains = rustup_home.join("toolchains");
            proof.follow(toolchains.clone());
            if let Ok(entries) = std::fs::read_dir(toolchains) {
                for entry in entries.flatten() {
                    let bin = entry.path().join("bin");
                    for binary in ["rust-analyzer", "rustc", "cargo"] {
                        proof.link(bin.join(binary));
                        proof.follow(bin.join(binary));
                    }
                }
            }
        }
    }

    proof.into_proof()
}

fn canonical_init_options(options: Option<Value>) -> Value {
    octocode_engine::digest::canonical_json(
        options
            // `null` options are no options: one server, not two.
            .filter(|options| !options.is_null())
            .unwrap_or_else(|| Value::Object(serde_json::Map::new())),
        octocode_engine::digest::Nulls::Keep,
    )
}

/// Sibling-family key of a pool entry: the workspace root, server binary and
/// pooled language, without the initialization options, arguments or
/// environment that make up the full [`canonical_lsp_key`]. Starting a server
/// retires the idle entries that share its family, so an option change leaves
/// one server per workspace instead of two until the idle timeout.
///
/// The environment is outside the family on purpose, so a call that selects
/// another toolchain for the same workspace (another `RUSTUP_TOOLCHAIN`,
/// `VIRTUAL_ENV`, `GOROOT`) has another key but the same family: its start
/// retires the idle server of the first toolchain, and a client that
/// alternates two toolchains on one workspace restarts a server on every
/// switch. Keeping both would hold two resident servers per workspace for a
/// rare case; the pool's entry and memory budgets (`evict_overflow`) are
/// the bound that keying the family by toolchain would spend.
pub fn canonical_lsp_family(config: &LspLanguageServerConfig) -> Result<String> {
    let question = KeyQuestion::of(config)?;
    if let Some((_, family)) = cached_keys(&question) {
        return Ok(family);
    }
    compute_and_cache_keys(config, question).map(|(_, family)| family)
}

pub fn canonical_lsp_key(config: &LspLanguageServerConfig) -> Result<String> {
    let question = KeyQuestion::of(config)?;
    if let Some((key, _)) = cached_keys(&question) {
        return Ok(key);
    }
    compute_and_cache_keys(config, question).map(|(key, _)| key)
}

fn compute_lsp_family(config: &LspLanguageServerConfig) -> Result<String> {
    serde_json::to_string(&serde_json::json!({
        "workspaceRoot": normalize_workspace_root(&config.workspace_root)?,
        "command": config.command,
        "languageId": pool_language(config.language_id.as_deref()),
    }))
    .map_err(|error| Error::new(format!("Failed to serialize LSP pool family: {error}")))
}

fn compute_lsp_key(config: &LspLanguageServerConfig) -> Result<String> {
    let workspace_root = normalize_workspace_root(&config.workspace_root)?;
    // What the launch resolves to, not the strings of the caller's
    // environment (`config::launch_identity`).
    let launch = super::config::launch_identity(config);
    let initialization_options = canonical_init_options(config.initialization_options.clone());
    serde_json::to_string(&serde_json::json!({
        "workspaceRoot": workspace_root,
        "args": config.args.clone().unwrap_or_default(),
        "launch": launch,
        "languageId": pool_language(config.language_id.as_deref()),
        "initializationOptions": initialization_options,
        "documentLanguageIds": config.document_language_ids,
        "maxMemoryMb": config.max_memory_mb,
    }))
    .map_err(|error| Error::new(format!("Failed to serialize LSP pool key: {error}")))
}

fn absolute_workspace_root(root: &str) -> Result<PathBuf> {
    let path = Path::new(root);
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()
            .map_err(|error| Error::new(format!("Failed to resolve current directory: {error}")))?
            .join(path))
    }
}

/// Pool-key form of a workspace root: the real path (symlinks resolved) when
/// it exists, so a symlinked and a direct path share one server; otherwise the
/// lexical normalization of the absolute path.
fn normalize_workspace_root(root: &str) -> Result<String> {
    let absolute = absolute_workspace_root(root)?;
    if let Ok(real) = std::fs::canonicalize(&absolute) {
        return Ok(real.to_string_lossy().into_owned());
    }
    Ok(octocode_engine::text::lexical(&absolute)
        .to_string_lossy()
        .into_owned())
}

#[cfg(test)]
mod tests;
