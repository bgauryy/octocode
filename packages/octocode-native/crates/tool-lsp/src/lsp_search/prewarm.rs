//! Language-server prewarm (`lsp.prewarm`).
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
    by_mem
        .min(octocode_engine::cpu::host().share())
        .clamp(3, 8)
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
    let mut found = None;
    for row in structured["results"].as_array().into_iter().flatten() {
        if found.is_some() || row.get("status").is_some() || row["data"].get("errorCode").is_some()
        {
            continue;
        }
        let one = serde_json::json!({"results": [{"index": 0, "data": row["data"]}]});
        octocode_runtime_base::response::continuations::visit_calls(tool, &one, &mut |call, _| {
            if found.is_some()
                || call["tool"] != octocode_runtime_base::id::ToolId::LspSearch.as_str()
            {
                return;
            }
            found = call["input"]["queries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|query| query["path"].as_str())
                .map(|path| paths.expand_and_resolve(Path::new(&super::render::uri_to_path(path))))
                .find(|path| path.is_file());
        })
        .ok()?;
    }
    found
}

#[derive(Debug, Default)]
pub struct WarmState {
    in_flight: HashSet<String>,
    recent: VecDeque<(String, Instant)>,
}

impl WarmState {
    fn begin(&mut self, key: &str) -> bool {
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

/// A start [`schedule`] makes: an authorized file, the server configuration
/// `lspSearch` would resolve for it, and that server's pool key.
struct Planned {
    file: String,
    key: String,
    config: LspLanguageServerConfig,
}

/// The start for `file` when it is authorized and has a configured server.
fn plan(paths: &PathPolicy, execution: &LspExecutionConfig, file: &Path) -> Option<Planned> {
    let file = paths.validate_read(file).ok()?;
    let file = file.canonical.to_string_lossy().into_owned();
    let discovery = execution.discovery();
    let workspace = workspace_root_for_file(&file, &discovery)
        .ok()
        .and_then(|root| paths.validate(&root).ok())
        .filter(|root| root.canonical.is_dir())
        .map(|root| root.canonical.to_string_lossy().into_owned())?;
    let config = default_server_for_file(&file, &workspace, &discovery)?;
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
    plan(paths, execution, file)
        .is_some_and(|planned| start(handle, pool.shared(), execution, planned))
}

/// Start `config`'s server for `file`, already resolved by a request, under
/// the same bounds as every prewarm. Returns whether a start was scheduled.
pub(super) fn start_resolved(
    pool: &LspClientPool,
    execution: &LspExecutionConfig,
    config: &LspLanguageServerConfig,
    file: &str,
) -> bool {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return false;
    };
    let Ok(key) = canonical_lsp_key(config) else {
        return false;
    };
    let planned = Planned {
        file: file.to_owned(),
        key,
        config: config.clone(),
    };
    start(&handle, pool.shared(), execution, planned)
}

/// Start a planned server unless its key is warm or in flight, or the
/// runtime already runs [`prewarm_capacity`] starts.
fn start(
    handle: &tokio::runtime::Handle,
    pool: LspClientPool,
    execution: &LspExecutionConfig,
    Planned { file, key, config }: Planned,
) -> bool {
    {
        let mut state = execution
            .prewarm_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.begin(&key) {
            return false;
        }
    }
    let state = execution.prewarm_state.clone();
    handle.spawn(async move {
        let success = warm(&pool, config, file).await;
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .finish(&key, success);
    });
    true
}

/// Start (or reuse) `config`'s pooled server and open `file` so its project
/// load starts too. `true` only when the server is ready and the file was
/// opened without a readiness timeout.
pub(super) async fn warm(
    pool: &LspClientPool,
    config: LspLanguageServerConfig,
    file: String,
) -> bool {
    let warmed = async {
        let client = pool.acquire(config).await.ok().flatten()?;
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
