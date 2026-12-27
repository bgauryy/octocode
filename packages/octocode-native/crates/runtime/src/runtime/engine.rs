mod admission;
mod cache_control;
mod channel;
mod construction;
mod cursors;
mod execute;
mod graph;
mod page_replay;

use octocode_contract_types::ErrorCode;
use octocode_runtime_base::config::{self, ConfigInput, ConfigOutput, RuntimeSurface};
use octocode_runtime_base::contracts;
use octocode_runtime_base::execution::{ExecutionError, RequestRuntime, RuntimeLimits};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::exit::ExitClass;
use octocode_runtime_base::security::ContentSecurity;
use page_replay::PageReplayMemo;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostOptions {
    pub cwd: Option<PathBuf>,
    /// Explicit host environment. Embedders use this to keep configuration
    /// injection deterministic; standalone surfaces fall back to process env.
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub surface: RuntimeSurface,
    /// The caller's per-request budget in seconds; a call past it answers an
    /// honest partial. Default: none, as on every surface (CLI, warm server,
    /// MCP): no deadline, and each layer's own limit and a cancel end the
    /// work ([`octocode_runtime_base::execution::RequestLimits::timeout`]).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// The config files this process already read for this directory, so a
    /// start does not read them again; `env`, `cwd` and `surface` still decide.
    #[serde(skip)]
    pub loaded: Option<config::ConfigInput>,
    /// Whether the host serves later calls or ends with its one call. Never
    /// read from a request: a warm server's runtimes serve later calls
    /// whatever process asked for them.
    #[serde(skip)]
    pub lifetime: HostLifetime,
}

/// How long a runtime's host lives, which decides what a call may leave
/// running after its reply.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HostLifetime {
    /// The host serves later calls (the MCP server, the warm server): work a
    /// reply does not need, starting language servers and writing saved
    /// symbol answers, runs after it.
    #[default]
    Serving,
    /// The host ends with its one call (a one-shot CLI run): nothing starts
    /// in the background, since the process stops every language server
    /// when it exits, and what a call saves is written before it answers.
    OneCall,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<Box<Value>>,
    #[serde(skip)]
    pub validation_issues: Option<Vec<contracts::ValidationIssue>>,
}

const _: () = assert!(std::mem::size_of::<RuntimeError>() <= 64);

impl RuntimeError {
    #[cold]
    #[inline(never)]
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            payload: None,
            validation_issues: None,
        }
    }

    /// A call cancelled before or while it ran elsewhere (a warm server),
    /// ended as a cancelled call in this runtime ends.
    #[cold]
    #[must_use]
    pub fn cancelled() -> Self {
        runtime_execution_error(ExecutionError::Cancelled)
    }

    #[must_use]
    pub fn exit_class(&self) -> ExitClass {
        ExitClass::of(self.code)
    }
}

pub struct ToolRuntime {
    pub requests: RequestRuntime,
    input: Arc<ConfigInput>,
    config: Arc<ConfigOutput>,
    /// Whether the host serves later calls or ends with its one call.
    lifetime: HostLifetime,
    /// Internal limits: code constants ([`RuntimeLimits::DEFAULT`]), never
    /// configuration.
    limits: RuntimeLimits,
    paths: Arc<PathPolicy>,
    security: Arc<ContentSecurity>,
    github_services: Arc<
        std::sync::OnceLock<Result<super::github::GitHubServices, octocode_github::ProviderError>>,
    >,
    /// Provider answers kept across calls and, when persistent, processes;
    /// none with caching off (`storage.cache`).
    provider_answers: Option<Arc<octocode_providers::saved_answers::KeptAnswers>>,
    /// What this runtime asked its providers and answered from saved answers
    /// (the CLI's `--stats`); never part of a reply.
    provider_stats: octocode_io::stats::ProviderStats,
    lsp_pool: Arc<octocode_lsp::pool::LspClientPool>,
    /// Whether this runtime created [`Self::lsp_pool`]: only its creator
    /// stops the servers on close; a runtime given a shared pool leaves them
    /// to the pool's owner and to its other runtimes.
    owns_lsp_pool: bool,
    /// Pre-paging envelopes of recent paged responses (this runtime's config
    /// and workspace only), so a later page skips re-executing the batch.
    page_replays: Arc<PageReplayMemo>,
    cursors: Arc<cursors::Registry>,
    section_sessions: Arc<octocode_tool_clasify::clasify::sections::Sessions>,
    /// Resolved from config and surface without provider requests. Provider
    /// failures are request-local and do not remove an advertised tool.
    availability: Arc<octocode_runtime_base::execution::availability::ToolAvailability>,
    /// Provider settings and clasify availability, resolved once.
    evaluator: octocode_tool_clasify::judgment::Evaluator,
    clasify_available: bool,
    lsp_execution_config: Arc<octocode_tool_lsp::lsp_search::LspExecutionConfig>,
    lsp_answers: Arc<octocode_tool_lsp::lsp_search::ContinuationAnswers>,
    /// Complete graph answer rows its first page retained for continuations.
    graph_rows: Arc<octocode_tool_graph::ast_graph::store::SavedRows>,
    graph_snapshots: Arc<octocode_tool_graph::ast_graph::store::SnapshotReads>,
    /// Source-free persistent trigram and judgment metadata shards (`cache/local-index`).
    local_index: Option<Arc<octocode_runtime_base::cache::LocalIndexStore>>,
    /// Source-free declaration outlines enclosing names read
    /// (`cache/structural-outlines`).
    saved_outlines: Option<Arc<octocode_tool_local::local_search::SavedOutlines>>,
    /// The sandbox workspace root (configured workspaceRoot, else host cwd).
    workspace_root: PathBuf,
    /// The retention sweep a long-lived host repeats; stops on close.
    maintenance: Arc<super::maintenance::Periodic>,
}

/// Who makes one call. Both read the same JSON envelope; they differ in
/// admission (MCP runs only the tools its availability settings enable) and in the saved-page store
/// their continuations name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// The `octocode-mcp` CLI (JSON or its views, printed from the same JSON).
    Cli,
    /// An MCP CallToolResult.
    Mcp,
}

impl ToolRuntime {
    pub fn config(&self) -> &ConfigOutput {
        &self.config
    }
    /// A provider that outlives the immediate call shares this runtime's
    /// immutable configuration, including the resolved credential sources.
    pub(super) fn shared_config(&self) -> Arc<ConfigOutput> {
        Arc::clone(&self.config)
    }

    /// The requests this runtime's providers sent and the reads they
    /// answered from saved answers so far.
    #[must_use]
    pub fn provider_stats(&self) -> &octocode_io::stats::ProviderStats {
        &self.provider_stats
    }
    pub fn begin_close(&self) {
        self.requests.begin_close();
    }
    pub async fn close(&self) {
        self.begin_close();
        self.maintenance.close().await;
        self.requests.close().await;
        // A rate-limit fact a finished request wrote without awaiting must
        // reach the next process: the CLI and the MCP server end right after
        // this close.
        octocode_github::GitHubBudget::flush_detached_writes().await;
        if self.owns_lsp_pool {
            self.lsp_pool.clear_all().await;
        }
        self.clear_runtime_memory_stores();
    }

    pub(super) fn clear_runtime_memory_stores(&self) {
        self.page_replays.store.clear_memory();
        self.cursors.clear_memory();
        self.section_sessions.clear_memory();
        self.evaluator.clear_reused_answers();
        self.lsp_answers.clear_memory();
        self.graph_rows.clear_memory();
        self.graph_snapshots.clear_memory();
    }
    pub fn inspect_config(&self) -> config::ConfigInspectorData {
        config::inspector_data(&self.input, &self.config)
    }

    pub(super) fn clone_for_call(&self) -> Self {
        Self {
            requests: self.requests.clone(),
            input: Arc::clone(&self.input),
            config: Arc::clone(&self.config),
            lifetime: self.lifetime,
            limits: self.limits,
            paths: Arc::clone(&self.paths),
            security: Arc::clone(&self.security),
            github_services: Arc::clone(&self.github_services),
            provider_answers: self.provider_answers.clone(),
            provider_stats: self.provider_stats.clone(),
            lsp_pool: Arc::clone(&self.lsp_pool),
            owns_lsp_pool: self.owns_lsp_pool,
            page_replays: Arc::clone(&self.page_replays),
            cursors: Arc::clone(&self.cursors),
            section_sessions: Arc::clone(&self.section_sessions),
            availability: Arc::clone(&self.availability),
            evaluator: self.evaluator.clone(),
            clasify_available: self.clasify_available,
            lsp_execution_config: Arc::clone(&self.lsp_execution_config),
            lsp_answers: Arc::clone(&self.lsp_answers),
            graph_rows: Arc::clone(&self.graph_rows),
            graph_snapshots: Arc::clone(&self.graph_snapshots),
            local_index: self.local_index.clone(),
            saved_outlines: self.saved_outlines.clone(),
            workspace_root: self.workspace_root.clone(),
            maintenance: Arc::clone(&self.maintenance),
        }
    }
}

impl ToolRuntime {
    pub fn is_available(&self, tool: &str) -> bool {
        self.availability.is_available(tool)
    }

    /// Whether `tool` runs on this runtime and why not; `None` for an unknown
    /// tool.
    pub fn availability(
        &self,
        tool: &str,
    ) -> Option<&octocode_runtime_base::execution::availability::Availability> {
        self.availability.get(tool)
    }

    /// The resolved language-server settings `lspSearch` discovers with.
    pub fn lsp_execution_config(&self) -> &octocode_tool_lsp::lsp_search::LspExecutionConfig {
        &self.lsp_execution_config
    }

    /// Start the language servers of the runtime's workspace in the
    /// background, for a host that serves calls from now on (`octocode-mcp mcp`
    /// after `initialize`): only under `lsp.prewarm` `all`, its top languages,
    /// and only while `lspSearch` is available. Each start is a whole-project
    /// index, up to gigabytes for a session that may never call `lspSearch`,
    /// so `targeted` waits for the session's first lspSearch call.
    /// See [`octocode_tool_lsp::lsp_search::prewarm::workspace::schedule_workspace`].
    pub fn prewarm_lsp_workspace(&self, handle: &tokio::runtime::Handle) {
        let starts = match self.config.resolved.lsp.prewarm {
            octocode_runtime_base::config::LspPrewarm::Off
            | octocode_runtime_base::config::LspPrewarm::Targeted => return,
            octocode_runtime_base::config::LspPrewarm::All => {
                octocode_tool_lsp::lsp_search::prewarm::prewarm_capacity()
            }
        };
        if !self.is_available(ToolId::LspSearch.as_str()) {
            return;
        }
        octocode_tool_lsp::lsp_search::prewarm::workspace::schedule_workspace(
            handle,
            &self.lsp_pool,
            &self.paths,
            &self.lsp_execution_config,
            &self.workspace_root,
            starts,
        );
    }

    /// The root `lspServers` resolve from: the runtime's workspace (host cwd
    /// or configured workspaceRoot), never the process cwd.
    fn lsp_root(&self) -> &std::path::Path {
        &self.workspace_root
    }

    fn lsp_server_languages(&self) -> Vec<&'static str> {
        // Resolving a server can launch a child process. MCP only needs these
        // labels for listed tools, while the CLI exposes the catalog itself.
        if self.input.runtime_surface == RuntimeSurface::Mcp
            && !ToolId::ALL
                .into_iter()
                .any(|id| id.lists_lsp_servers() && self.is_available(id.as_str()))
        {
            return Vec::new();
        }
        octocode_lsp::config::available_server_languages(
            &self.lsp_root().to_string_lossy(),
            self.lsp_execution_config.discovery_ref(),
        )
    }

    /// The MCP listing and routing need the available tools and host facts,
    /// without converting the grammar registry to its wire representation.
    pub fn discovery_catalog(&self) -> Value {
        self.catalog_with(None)
    }

    /// The full machine catalog also reports grammar and source decoding
    /// capabilities. Only this reader needs the contract conversion.
    pub fn catalog(&self) -> Result<Value, RuntimeError> {
        Ok(self.catalog_with(Some(construction::cached_analysis_capabilities()?)))
    }

    fn catalog_with(
        &self,
        analysis: Option<&octocode_contract_types::AnalysisCapabilities>,
    ) -> Value {
        // Generated constants only: the catalog never parses the contract.
        let tools = ToolId::ALL
            .into_iter()
            .map(|id| {
                let name = id.as_str();
                let mut entry = json!({
                    "name": name,
                    "title": id.title(),
                    "section": id.section().as_str(),
                    "available": self.is_available(name),
                });
                if let Some(reason) = self.availability(name).and_then(
                    octocode_runtime_base::execution::availability::Availability::reason_code,
                ) {
                    entry["unavailableReason"] = json!(reason);
                }
                entry
            })
            .collect::<Vec<_>>();
        let mut catalog = json!({
            "fingerprint": octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT,
        });
        if let Some(analysis) = analysis {
            catalog["grammarCapabilities"] = json!(analysis.grammar_capabilities);
            catalog["sourceDecoding"] = json!(analysis.source_decoding);
        }
        catalog["lspServers"] = json!(self.lsp_server_languages());
        catalog["persistentStorage"] =
            Value::Bool(config::is_persistent_storage_enabled(&self.config.resolved));
        catalog["tools"] = Value::Array(tools);
        catalog
    }
}

fn runtime_execution_error(error: ExecutionError) -> RuntimeError {
    let mut served = RuntimeError::new(error.code(), error.to_string());
    // The cause is the environment: its recovery replaces the generic
    // "report a tool failure".
    if matches!(error, ExecutionError::StorageUnavailable(_)) {
        let mut envelope = contracts::tool_error(&served.message, Vec::new());
        octocode_runtime_base::response::result::set_hints(
            &mut envelope,
            [octocode_runtime_base::response::rows::WRITE_ACCESS_HINT],
        );
        served.payload = Some(Box::new(envelope));
    }
    served
}

#[cfg(test)]
mod output_recovery_tests;

#[cfg(test)]
mod security_matrix;

#[cfg(test)]
mod construction_tests;

#[cfg(test)]
mod exit_class_tests;
