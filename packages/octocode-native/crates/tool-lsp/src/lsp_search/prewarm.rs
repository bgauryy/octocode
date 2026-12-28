//! Language-server prewarm (`lsp.prewarm`).
//!
//! When prewarm may start a server ([`Gate`]): under `targeted` (the
//! default) only once the runtime served its first `lspSearch` call, since
//! each start indexes a whole project (measured: 1.1-1.4 GB for tsgo) for a
//! session that may never ask; under `all` from the start; never in a
//! runtime that ends with its call (a one-shot CLI run), whose servers stop
//! when the process exits. A prewarm start downloads nothing
//! ([`octocode_lsp::client::Launch::Prewarm`]).
//!
//! A local read or search names a source file, and a response that serves an
//! lspSearch call names one, before the agent asks for its identity. When
//! enabled, that file's server is started in the shared pool
//! in the background, under exactly the configuration `lspSearch` would
//! resolve for the same file (same workspace root, same discovery options,
//! so rust-analyzer keeps its no-build-scripts / no-proc-macros defaults),
//! and the file is opened so a project load starts too. The later `lspSearch` then acquires the warm pooled client.
//!
//! Under `all`, a host that knows its workspace before any call (`octocode-mcp
//! mcp` after `initialize`) also warms the workspace's servers
//! ([`workspace::schedule_workspace`]).
//!
//! Bounded: at most [`prewarm_capacity`] simultaneous starts per runtime,
//! one in-flight start per server, and nothing is awaited by the caller.

use super::LspExecutionConfig;
use octocode_lsp::MAX_LSP_SOURCE_BYTES;
use octocode_lsp::client::Readiness;
use octocode_lsp::config::default_server_for_file;
use octocode_lsp::config::workspace_root_for_file;
use octocode_lsp::pool::{LspClientPool, canonical_lsp_key};
use octocode_lsp::types::LspLanguageServerConfig;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Simultaneous starts per runtime, scaled from the process memory ceiling
/// and CPU share (`[3, 8]`) rather than a fixed literal.
#[must_use]
pub fn prewarm_capacity() -> usize {
    let by_mem = octocode_engine::memory::MEMORY.limit() / (64 * 1024 * 1024);
    by_mem.min(octocode_engine::cpu::host().share()).clamp(3, 8)
}

/// A pooled server may have exited or been evicted; retry its prewarm after
/// this interval instead of treating a former success as permanent.
const PREWARM_COOLDOWN: Duration = Duration::from_secs(30);
/// Bound on the background open's project-load wait: longer than a
/// request's own (nobody waits on it), so the load it starts can finish.
const PREWARM_READY_TIMEOUT_MS: u32 = 20_000;

/// The source file a local tool row points at: the top search hit, else the
/// row's or query's own `path` when it is a file. A local tool states its hits
/// workspace-relative, so a relative path resolves against the workspace, as
/// the call itself would.
#[must_use]
pub fn anchor_file(paths: &PathPolicy, query: &Value, data: &Value) -> Option<PathBuf> {
    let hit = data
        .get("files")
        .and_then(Value::as_array)
        .and_then(|files| files.first())
        .and_then(|file| file.get("path"))
        .and_then(Value::as_str);
    hit.into_iter()
        .chain(data.get("path").and_then(Value::as_str))
        .chain(query.get("path").and_then(Value::as_str))
        .map(|path| paths.expand_and_resolve(Path::new(path)))
        .find(|path| path.is_file())
}

/// The file of the first lspSearch call a settled response serves: its
/// first query's `path`, on a row that answered (no `status`, no error).
/// A served path is workspace-relative (the response stage ran), so it
/// resolves against the workspace as the call itself would. Provider data
/// resembling a call is not executable, and a lead the stage dropped is not
/// in `structured`.
#[must_use]
pub fn lead_file(
    paths: &PathPolicy,
    tool: octocode_runtime_base::id::ToolId,
    structured: &Value,
) -> Option<PathBuf> {
    let results = structured.get("results").and_then(Value::as_array)?;
    if results.is_empty() {
        return None;
    }
    let mut found = None;
    octocode_runtime_base::response::continuations::visit_calls(
        tool,
        structured,
        &mut |call, path| {
            if found.is_some()
                || call["tool"] != octocode_runtime_base::id::ToolId::LspSearch.as_str()
            {
                return;
            }
            let [first, idx, third, ..] = path else {
                return;
            };
            if first != "results" || third != "data" {
                return;
            }
            let Ok(row_idx) = idx.parse::<usize>() else {
                return;
            };
            let Some(row) = results.get(row_idx) else {
                return;
            };
            if row.get("status").is_some() || row["data"].get("errorCode").is_some() {
                return;
            }
            found = call["input"]["queries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|query| query["path"].as_str())
                .map(|path| paths.expand_and_resolve(Path::new(&super::render::uri_to_path(path))))
                .find(|path| path.is_file());
        },
    )
    .ok()?;
    found
}

/// When prewarm may start a server in a runtime.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Gate {
    /// The runtime has served no `lspSearch` call yet: a lead starts nothing.
    #[default]
    Waiting,
    /// The runtime served an `lspSearch` call, or `lsp.prewarm` is `all`.
    Open,
    /// The runtime ends with its call: nothing starts in the background.
    Closed,
}

/// Why a start is asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cause {
    /// A row or the workspace names a file or manifest no call asked about.
    Lead,
    /// An `lspSearch` call starts its own server in the background (it
    /// answered from saved symbols): it opens a waiting gate.
    Asked,
}

#[derive(Debug, Default)]
pub struct WarmState {
    in_flight: HashSet<String>,
    recent: VecDeque<(String, Instant)>,
    gate: Gate,
    /// Starts admitted in this runtime.
    admitted: usize,
}

impl WarmState {
    /// The state of a runtime under `lsp.prewarm` `all`: open from the start.
    #[must_use]
    pub fn eager() -> Self {
        Self {
            gate: Gate::Open,
            ..Self::default()
        }
    }

    /// The state of a runtime that ends with its call (a one-shot CLI run):
    /// nothing ever starts in the background, since the process stops every
    /// server when it exits.
    #[must_use]
    pub fn ending_with_call() -> Self {
        Self {
            gate: Gate::Closed,
            ..Self::default()
        }
    }

    /// The runtime served an `lspSearch` call: leads may start servers,
    /// unless the runtime ends with its call.
    pub(crate) fn open(&mut self) {
        if self.gate == Gate::Waiting {
            self.gate = Gate::Open;
        }
    }

    /// Starts admitted in this runtime.
    pub(crate) fn admitted(&self) -> usize {
        self.admitted
    }

    fn begin(&mut self, key: &str, cause: Cause) -> bool {
        match (self.gate, cause) {
            (Gate::Closed, _) | (Gate::Waiting, Cause::Lead) => return false,
            (Gate::Waiting, Cause::Asked) => self.gate = Gate::Open,
            (Gate::Open, _) => {}
        }
        let cap = prewarm_capacity();
        self.recent
            .retain(|(_, warmed)| warmed.elapsed() < PREWARM_COOLDOWN);
        if self.in_flight.len() >= cap
            || self.in_flight.contains(key)
            || self.recent.iter().any(|(recent, _)| recent == key)
        {
            return false;
        }
        self.in_flight.insert(key.to_owned());
        self.admitted += 1;
        true
    }

    /// Whether `key` is warming or was warmed within the cooldown: the
    /// bounds every start goes through.
    #[cfg(test)]
    pub(crate) fn tracks(&self, key: &str) -> bool {
        self.in_flight.contains(key) || self.recent.iter().any(|(recent, _)| recent == key)
    }

    fn finish(&mut self, key: &str, success: bool) {
        self.in_flight.remove(key);
        if success {
            let recent_cap = prewarm_capacity().saturating_mul(4);
            self.recent.push_back((key.to_owned(), Instant::now()));
            while self.recent.len() > recent_cap {
                self.recent.pop_front();
            }
        }
    }
}

/// Lock `execution`'s prewarm state.
fn state(execution: &LspExecutionConfig) -> std::sync::MutexGuard<'_, WarmState> {
    execution
        .prewarm_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The runtime of `execution` served an `lspSearch` call: from now on a lead
/// starts its server (see [`Gate`]).
pub fn open(execution: &LspExecutionConfig) {
    state(execution).open();
}

/// Skip discovery and candidate collection until the runtime accepts leads.
/// Scheduling rechecks admission under the state lock.
#[must_use]
pub fn is_open(execution: &LspExecutionConfig) -> bool {
    state(execution).gate == Gate::Open
}

/// The starts the runtime of `execution` admitted.
#[must_use]
pub fn admitted(execution: &LspExecutionConfig) -> usize {
    state(execution).admitted()
}

/// A start [`schedule`] makes: an authorized file, the server configuration
/// `lspSearch` would resolve for it, and that server's pool key.
struct Planned {
    file: String,
    key: String,
    config: LspLanguageServerConfig,
}

/// The start for an ambient lead with an authorized file and an eligible server.
fn plan(paths: &PathPolicy, execution: &LspExecutionConfig, file: &Path) -> Option<Planned> {
    let file = paths.validate_read(file).ok()?;
    let file = file.canonical.to_string_lossy().into_owned();
    let discovery = execution.discovery_ref();
    let workspace = workspace_root_for_file(&file, discovery)
        .ok()
        .and_then(|root| paths.validate(&root).ok())
        .filter(|root| root.canonical.is_dir())
        .map(|root| root.canonical.to_string_lossy().into_owned())?;
    let config = default_server_for_file(&file, &workspace, discovery)?;
    // Filter before resolving toolchain identity and before workspace or
    // manifest ranking can spend a slot on a server a lead cannot start.
    // Explicit requests use `start_resolved_with_key` directly.
    if is_heavy_server(&config) {
        return None;
    }
    let key = canonical_lsp_key(&config).ok()?;
    Some(Planned { file, key, config })
}

/// Start `file`'s language server in the background when it is authorized,
/// has a configured server, and its key was not prewarmed yet. Returns
/// whether a start was scheduled.
pub fn schedule(
    handle: &tokio::runtime::Handle,
    pool: &Arc<LspClientPool>,
    paths: &PathPolicy,
    execution: &LspExecutionConfig,
    file: &Path,
) -> bool {
    // A waiting or closed gate plans nothing: no workspace-root walk.
    if state(execution).gate != Gate::Open {
        return false;
    }
    plan(paths, execution, file)
        .is_some_and(|planned| start(handle, pool.shared(), execution, planned, Cause::Lead))
}

/// Start `config`'s server for `file`, already resolved by a request, under
/// the same bounds as every prewarm, reusing a pre-resolved pool key when
/// available. Returns whether a start was scheduled.
pub(super) fn start_resolved_with_key(
    pool: &LspClientPool,
    execution: &LspExecutionConfig,
    config: &LspLanguageServerConfig,
    file: &str,
    known_key: Option<&str>,
) -> bool {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return false;
    };
    let key = match known_key {
        Some(key) => key.to_owned(),
        None => match canonical_lsp_key(config) {
            Ok(key) => key,
            Err(_) => return false,
        },
    };
    let planned = Planned {
        file: file.to_owned(),
        key,
        config: config.clone(),
    };
    start(&handle, pool.shared(), execution, planned, Cause::Asked)
}

/// Servers whose cold start + full-workspace analysis consumes substantial
/// memory and CPU (e.g. Cargo check, JVM/Gradle/SBT indexing, MSBuild).
/// Ambient `Cause::Lead` signals (file reads, text searches, manifest/workspace
/// walks) never prewarm Tier-2 heavy servers; explicit `Cause::Asked` signals
/// (e.g. cold `lspSearch` fast-path, saved-symbol hits, `warmLanguageServers`
/// under `HostLifetime::Serving`) still warm them.
pub(crate) fn is_heavy_server(config: &LspLanguageServerConfig) -> bool {
    let name = Path::new(&config.command)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(&config.command)
        .to_ascii_lowercase();
    let stem = name
        .strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".cmd"))
        .or_else(|| name.strip_suffix(".bat"))
        .unwrap_or(&name);
    if stem == "rust-analyzer" || stem.starts_with("rust-analyzer-") {
        return true;
    }
    matches!(
        stem,
        "jdtls"
            | "metals"
            | "csharp-ls"
            | "omnisharp"
            | "sourcekit-lsp"
            | "kotlin-language-server"
            | "elixir-ls"
            | "solargraph"
    )
}

/// RAII guard guaranteeing that a prewarm's `in_flight` slot is always
/// released when the spawned task finishes, is aborted, or unwinds from a
/// panic.
pub(crate) struct InFlightPrewarmGuard {
    state: Arc<std::sync::Mutex<WarmState>>,
    key: String,
    finished: bool,
}

impl InFlightPrewarmGuard {
    pub(crate) fn new(state: Arc<std::sync::Mutex<WarmState>>, key: String) -> Self {
        Self {
            state,
            key,
            finished: false,
        }
    }

    pub(crate) fn finish(mut self, success: bool) {
        self.finished = true;
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .finish(&self.key, success);
    }
}

impl Drop for InFlightPrewarmGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .finish(&self.key, false);
        }
    }
}

/// Start a planned server unless the gate refuses `cause`, its key is warm or in flight,
/// or the runtime already runs [`prewarm_capacity`] starts.
fn start(
    handle: &tokio::runtime::Handle,
    pool: LspClientPool,
    execution: &LspExecutionConfig,
    Planned { file, key, config }: Planned,
    cause: Cause,
) -> bool {
    if !state(execution).begin(&key, cause) {
        return false;
    }
    let guard = InFlightPrewarmGuard::new(execution.prewarm_state.clone(), key);
    handle.spawn(async move {
        let success = warm(&pool, config, file).await;
        guard.finish(success);
    });
    true
}

/// Start (or reuse) `config`'s pooled server and open `file` so its project
/// load starts too. A server it starts downloads nothing
/// ([`LspClientPool::prewarm`]). `true` only when the server is ready and the
/// file was opened without a readiness timeout.
pub(super) async fn warm(
    pool: &LspClientPool,
    config: LspLanguageServerConfig,
    file: String,
) -> bool {
    let warmed = async {
        let client = pool.prewarm(config).await.ok().flatten()?;
        // Still indexing at its readiness budget: not warm yet. The pooled
        // server keeps indexing, and its next acquire waits again.
        if client.readiness() == Some(Readiness::Timeout) {
            return None;
        }
        // One bounded read of a regular file. A file over the open cap (or
        // unreadable) warmed only the server.
        let path = PathBuf::from(&file);
        let bytes = tokio::task::spawn_blocking(move || {
            octocode_engine::text::read_source(&path, MAX_LSP_SOURCE_BYTES)
                .ok()
                .map(|source| source.bytes)
        })
        .await
        .ok()??;
        let content = super::source::admitted_text(&bytes).ok()?.text;
        let readiness = client
            .open_document_and_wait(file, &content, None, Some(PREWARM_READY_TIMEOUT_MS))
            .await
            .ok()?;
        (readiness != Some(Readiness::Timeout)).then_some(())
    };
    warmed.await.is_some()
}

pub mod manifest;
pub mod workspace;

#[cfg(test)]
mod tests;
