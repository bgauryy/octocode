//! One domain execution path for public tools and Jev's bounded read context.
mod lsp_row;
mod registry_row;
mod source_mask;
mod source_reader;
use super::{dispatch, github};
use octocode_contract_types::{ErrorCode, LspSearchQuery};
use octocode_engine::contain::Phase;
use octocode_github::ProviderError;
use octocode_runtime_base::execution::{ExecutionContext, ExecutionError};
use octocode_runtime_base::{
    config::ConfigOutput,
    id::{SourceMasking, ToolFamily, ToolId},
    policy::path::PathPolicy,
    response::outcome::{DomainResult, Upstream},
    security::{CheckedQuery, ContentSecurity},
};
use octocode_tool_lsp::lsp_search::lsp_search_query;
use octocode_tool_lsp::lsp_search::{LspExecutionConfig, prewarm};
use serde_json::Value;
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

type AnchorTargetKey = (PathBuf, OsString);

/// Batch-scoped deduplication of LSP anchor and manifest prewarm scheduling
/// across sibling rows of one multi-query local call.
#[derive(Default)]
pub(crate) struct BatchPrewarm {
    anchor_targets: Mutex<HashSet<AnchorTargetKey>>,
    manifest_paths: Mutex<HashSet<PathBuf>>,
}

impl BatchPrewarm {
    pub(crate) fn should_schedule_anchor(
        &self,
        file: &Path,
        discovery: &octocode_lsp::config::LspDiscoveryOptions,
    ) -> bool {
        let classifier = file_classifier(file);
        let parent = file.parent().map(Path::to_path_buf);
        if let Some(parent_dir) = &parent {
            let seen = self
                .anchor_targets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&(parent_dir.clone(), classifier.clone()));
            if seen {
                return false;
            }
        }
        let root =
            octocode_lsp::config::workspace_root_for_file(&file.to_string_lossy(), discovery)
                .ok()
                .map(PathBuf::from)
                .or_else(|| parent.clone())
                .unwrap_or_else(|| file.to_path_buf());
        let mut targets = self
            .anchor_targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // A file at the workspace root has the same parent and root.
        // Claim the root before caching any parent shortcut.
        let first = targets.insert((root, classifier.clone()));
        if let Some(parent_dir) = parent {
            targets.insert((parent_dir, classifier));
        }
        first
    }

    pub(crate) fn unseen_manifest_paths(
        &self,
        paths: &PathPolicy,
        query: &Value,
        data: &Value,
    ) -> Vec<Value> {
        let candidates = prewarm::manifest::named_paths(query, data);
        if candidates.is_empty() {
            return Vec::new();
        }
        let mut seen = self
            .manifest_paths
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        candidates
            .into_iter()
            .filter(|candidate| seen.insert(paths.expand_and_resolve(Path::new(candidate))))
            .map(Value::String)
            .collect()
    }
}

fn file_classifier(file: &Path) -> OsString {
    match file.extension() {
        Some(ext) => {
            let mut tag = OsString::from(".");
            tag.push(ext);
            tag
        }
        None => file
            .file_name()
            .map(OsStr::to_os_string)
            .unwrap_or_default(),
    }
}

/// What the rows of one batch share ([`DomainDispatcher::plan_warm`]): the
/// GitHub warm-up of what they name, a package tool's call share, batch-scoped
/// `localFetch` single-flight sharing, and batch-deduplicated LSP prewarming.
#[derive(Default)]
pub(crate) struct RowsShare {
    github: Option<github::BatchWarm>,
    packages: Option<octocode_tool_packages::CallShare>,
    local_fetch: Option<Arc<octocode_tool_local::local_fetch::executor::LocalFetchBatchShare>>,
    local_prewarm: Option<BatchPrewarm>,
}

impl RowsShare {
    /// The GitHub warm-up's memo, for tests that watch what it leaves.
    #[cfg(test)]
    pub(crate) fn memo(&self) -> &Arc<octocode_github::RefMemo> {
        match &self.github {
            Some(github) => github.memo(),
            None => panic!("these rows share no GitHub warm-up"),
        }
    }
}

pub(crate) struct DomainDispatcher {
    pub paths: Arc<PathPolicy>,
    /// [`Self::paths`] with credential file names withheld whatever the setting.
    pub egress_paths: Arc<PathPolicy>,
    pub security: Arc<ContentSecurity>,
    pub(super) github_services: Arc<OnceLock<Result<github::GitHubServices, ProviderError>>>,
    pub(super) provider_answers: Option<Arc<octocode_providers::saved_answers::KeptAnswers>>,
    pub(super) provider_stats: octocode_io::stats::ProviderStats,
    pub(super) github_access: github::ResponseAccess,
    pub config: Arc<ConfigOutput>,
    /// Internal limits: the runtime's code constants.
    pub limits: octocode_runtime_base::execution::RuntimeLimits,
    pub home: PathBuf,
    pub handle: tokio::runtime::Handle,
    pub lsp_pool: Arc<octocode_lsp::pool::LspClientPool>,
    pub lsp_execution_config: Arc<LspExecutionConfig>,
    pub lsp_answers: Arc<octocode_tool_lsp::lsp_search::ContinuationAnswers>,
    /// What a row's waits may take when the caller set no budget: the
    /// channel's default (`RuntimeLimits::mcp_reply_budget` on MCP, none on
    /// the CLI). It bounds an lspSearch row's wait for its server here; the
    /// call's GitHub waits are bounded by the same budget from the call's
    /// start ([`github::ResponseAccess::bound_waits`]).
    pub reply_budget: Option<std::time::Duration>,
    pub graph_rows: Arc<octocode_tool_graph::ast_graph::store::SavedRows>,
    pub graph_snapshots: Arc<octocode_tool_graph::ast_graph::store::SnapshotReads>,
    pub availability: Arc<octocode_runtime_base::execution::availability::ToolAvailability>,
    /// A provider key is configured and clasify is available.
    pub(crate) clasify_available: bool,
    pub(crate) evaluator: octocode_tool_clasify::judgment::Evaluator,
    pub(crate) local_index: Option<Arc<octocode_runtime_base::cache::LocalIndexStore>>,
    pub(crate) saved_outlines: Option<Arc<octocode_tool_local::local_search::SavedOutlines>>,
}

#[cfg(test)]
use source_reader::local_capture_failure;

#[cfg(test)]
mod local_capture_tests;

impl DomainDispatcher {
    /// This runtime's GitHub services, built on first use and shared by
    /// every row, capture and identity check after it.
    fn github_services(&self) -> Result<&github::GitHubServices, &ProviderError> {
        self.github_services
            .get_or_init(|| {
                github::GitHubServices::new(
                    self.config.clone(),
                    &self.limits,
                    self.home.clone(),
                    self.provider_answers.clone(),
                    self.provider_stats.github.clone(),
                )
            })
            .as_ref()
    }

    pub(super) fn github_response_identity(
        &self,
        context: &ExecutionContext,
    ) -> Result<String, ProviderError> {
        self.github_services()
            .map_err(Clone::clone)?
            .response_identity(context, &self.handle, &self.github_access)
    }

    /// Whether saved work bound to `identity` holds only what an anonymous
    /// caller read: public, so any identity may open it.
    pub(super) fn read_anonymously(&self, identity: &str) -> bool {
        (self.github_services()).is_ok_and(|services| services.is_anonymous(identity))
    }

    /// The policy a local row reads under. A graph writes what it reads to disk
    /// and a source reader captures a row for a classification provider
    /// (`egress`), so neither reads credential files.
    fn local_paths(&self, tool: ToolId, egress: bool) -> &PathPolicy {
        if matches!(tool, ToolId::GraphBuild | ToolId::GraphQuery) || egress {
            &self.egress_paths
        } else {
            &self.paths
        }
    }

    /// Every route matches the contract family exhaustively; within a
    /// family only the tools with their own runner are named. The runtime
    /// resolves the wire name once.
    pub(crate) fn execute(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        context: &ExecutionContext,
        warm: Option<&RowsShare>,
    ) -> Result<DomainResult, ExecutionError> {
        let mut result = self.execute_row_under(tool, query, context, false, warm)?;
        // A listing's entries are row paths in the response, its lone and
        // root entries ungrouped, once its checkout was read from and its
        // paths shown as row paths (`execute_row_under`).
        if tool == ToolId::StructureSearch {
            octocode_tool_local::structure_search::publish::named_rows(&mut result.data);
        }
        Ok(result)
    }

    /// What the rows of one batch share, made before they run, or `None` when
    /// they share nothing: GitHub reads to warm, and for a package tool's
    /// rows the call share that makes each upstream read once
    /// ([`octocode_tool_packages::CallShare`]). Run [`Self::run_warm`] beside
    /// the rows; they wait for it only where they read what it warms.
    pub(crate) fn plan_warm(&self, tool: ToolId, queries: &[CheckedQuery]) -> Option<RowsShare> {
        let github = github::BatchWarm::plan(tool, queries, &self.paths);
        let packages = (matches!(tool, ToolId::ArtifactSearch | ToolId::SecurityCheck)
            && queries.len() > 1)
            .then(octocode_tool_packages::CallShare::new);
        let local_fetch = if tool == ToolId::LocalFetch && queries.len() > 1 {
            let canonical = queries.iter().filter_map(|query| {
                let path = Path::new(query.get("path")?.as_str()?);
                Some(self.paths.validate_read(path).ok()?.canonical)
            });
            octocode_tool_local::local_fetch::executor::LocalFetchBatchShare::plan(canonical)
        } else {
            None
        };
        let local_prewarm = (tool.family() == ToolFamily::Local
            && tool != ToolId::LspSearch
            && queries.len() > 1
            && self.config.resolved.lsp.prewarm != octocode_runtime_base::config::LspPrewarm::Off)
            .then(BatchPrewarm::default);
        (github.is_some() || packages.is_some() || local_fetch.is_some() || local_prewarm.is_some())
            .then_some(RowsShare {
                github,
                packages,
                local_fetch,
                local_prewarm,
            })
    }

    /// The GitHub warm-up of [`Self::plan_warm`], to completion; nothing when
    /// the rows share no GitHub read.
    pub(crate) fn run_warm(&self, warm: &RowsShare, context: &ExecutionContext) {
        let Some(warm) = &warm.github else {
            return;
        };
        let _enter = self.handle.enter();
        let _settle = warm.settling();
        let Ok(services) = self.github_services() else {
            return;
        };
        // The warm-up only saves requests: a panic in it leaves each row to
        // ask for itself (the guard above releases any row waiting on it).
        if let Err(panic) = octocode_engine::contain::catch(Phase::Warm, || {
            services.warm(warm, context, &self.handle, &self.github_access);
        }) {
            octocode_io::notice::raise(
                "gitHubWarmUp",
                format!(
                    "The batch's GitHub warm-up failed at {}; each row asked for itself.",
                    panic.site.as_deref().unwrap_or("an unknown site")
                ),
            );
        }
    }

    /// [`Self::execute`]; `egress` when the row's text leaves the local read.
    fn execute_row_under(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        context: &ExecutionContext,
        egress: bool,
        warm: Option<&RowsShare>,
    ) -> Result<DomainResult, ExecutionError> {
        let _enter = self.handle.enter();
        context.check()?;
        let started = std::time::SystemTime::now();
        let packages = warm.and_then(|warm| warm.packages.as_ref());
        let result = execute_row(|| match tool.family() {
            ToolFamily::GitHub => self.execute_github(tool, query, context, egress, warm),
            ToolFamily::Local if tool == ToolId::LspSearch => {
                self.execute_lsp(query, context, egress)
            }
            ToolFamily::Local => self.execute_local(tool, query, context, egress, warm),
            // Clasify runs its own batch, never a domain row.
            ToolFamily::Remote if tool.is_clasify() => Err(ExecutionError::UnroutedTool),
            ToolFamily::Remote if tool == ToolId::SecurityCheck => {
                self.execute_security_check(query, context, packages)
            }
            ToolFamily::Remote => self.execute_artifact(query, context, packages),
        })?;
        Ok(self.finish_row_output(tool, query, result, started))
    }

    pub(super) fn finish_row_output(
        &self,
        tool: ToolId,
        query: &CheckedQuery,
        mut result: DomainResult,
        started: std::time::SystemTime,
    ) -> DomainResult {
        if matches!(tool.family(), ToolFamily::Local) {
            // A graph names its own rows from its snapshot root.
            let graph = matches!(tool, ToolId::GraphBuild | ToolId::GraphQuery);
            // Found from the row's absolute paths, before they are shown.
            let commit = (!graph)
                .then(|| {
                    octocode_runtime_base::response::checkout::checkout_commit(
                        &result.data,
                        &self.paths,
                        query,
                    )
                })
                .flatten();
            octocode_runtime_base::response::paths::shown_paths(
                graph,
                &mut result.data,
                &self.paths,
                query,
            );
            if let (Some(commit), Some(fields)) = (commit, result.data.as_object_mut()) {
                fields
                    .entry("commitSha")
                    .or_insert(serde_json::Value::String(commit));
            }
        }
        let masking = tool.source_masking(query["operation"].as_str());
        if masking == SourceMasking::CitedFiles && result.data.get("errorCode").is_none() {
            source_mask::mask_sources(
                query,
                &mut result.data,
                &self.paths,
                &self.security,
                started,
            );
        }
        result
    }

    fn execute_github(
        &self,
        tool: ToolId,
        query: &Value,
        context: &ExecutionContext,
        egress: bool,
        warm: Option<&RowsShare>,
    ) -> Result<DomainResult, ExecutionError> {
        if tool == ToolId::GhGetFileContent
            && egress
            && let Some(withheld) = source_reader::withheld_github_read(query, &self.paths)
        {
            return Ok(withheld);
        }
        match self.github_services() {
            Ok(services) => services.execute_query(
                tool,
                query,
                github::QueryExecution {
                    context,
                    handle: &self.handle,
                    access: &self.github_access,
                    warm: warm.and_then(|rows| rows.github.as_ref()),
                },
                &self.security,
                &self.paths,
            ),
            Err(error) => Ok(github::provider_error(error.clone())),
        }
    }

    fn execute_local(
        &self,
        tool: ToolId,
        query: &Value,
        context: &ExecutionContext,
        egress: bool,
        warm: Option<&RowsShare>,
    ) -> Result<DomainResult, ExecutionError> {
        let context = ExecutionContext {
            response_window: local_response_window(tool, context, self.limits.auto_page_chars),
            ..context.clone()
        };
        // `lsp.prewarm` warms the file a row names, as an editor starts a
        // server when a file of its language opens: `all` for every local
        // tool, `targeted` for a read or search (localSearch, localFetch, a
        // structureSearch code-shape row) once the session called lspSearch. Both also warm the
        // server of a project manifest any local row names (a
        // structureSearch listing's `Cargo.toml`), and the file of the
        // lspSearch call the settled response serves
        // ([`Self::warm_served_leads`]). The prewarm gate decides
        // (`prewarm::open`, `HostLifetime::OneCall`).
        let prewarm = self.config.resolved.lsp.prewarm;
        let prewarm_query = warms_named_file(prewarm, tool, query).then_some(query);
        // The row already runs on a blocking or scoped worker thread inside
        // the runtime context ([`Self::execute`]): no further thread hop.
        let discovery = self.lsp_execution_config.discovery_ref();
        let env = dispatch::LocalEnv {
            // A graph build's extraction checkpoint (`.facts`) is what a
            // later build reuses: kept only where storage persists and
            // caching is on.
            memory_only: !(octocode_runtime_base::config::is_persistent_storage_enabled(
                &self.config.resolved,
            ) && octocode_runtime_base::config::is_cache_enabled(
                &self.config.resolved,
            )),
            graph_home: self
                .config
                .resolved
                .local
                .graph_home
                .as_deref()
                .map(std::path::Path::new),
            lsp: Some(discovery),
            cargo: self
                .config
                .env_value(octocode_runtime_base::config::environment::OCTOCODE_CARGO),
            paths: self.local_paths(tool, egress),
            security: &self.security,
            clasify: self.clasify_available,
            graph_rows: Some(&self.graph_rows),
            graph_snapshots: Some(&self.graph_snapshots),
            local_index: self.local_index.as_ref(),
            saved_outlines: self.saved_outlines.as_ref(),
        };
        let local_fetch_share = warm.and_then(|share| share.local_fetch.as_ref());
        let result = match local_fetch_share {
            Some(share) => {
                octocode_tool_local::local_fetch::executor::with_batch_share(share, || {
                    dispatch::execute_local(tool, query, &context, &env)
                })?
            }
            None => dispatch::execute_local(tool, query, &context, &env)?,
        };
        if !prewarm::is_open(&self.lsp_execution_config) {
            return Ok(result);
        }
        let batch_prewarm = warm.and_then(|share| share.local_prewarm.as_ref());
        // Start the server of the file the row names in the background, one
        // unique target per batch; a file with no configured server starts
        // none. The pool bounds it: at most three start at once.
        if let Some(file) =
            prewarm_query.and_then(|query| prewarm::anchor_file(&self.paths, query, &result.data))
            && batch_prewarm.is_none_or(|batch| batch.should_schedule_anchor(&file, discovery))
        {
            prewarm::schedule(
                &self.handle,
                &self.lsp_pool,
                &self.paths,
                &self.lsp_execution_config,
                &file,
            );
        }
        if warms_manifests(prewarm, tool) {
            match batch_prewarm {
                Some(batch) => {
                    let unseen = batch.unseen_manifest_paths(&self.paths, query, &result.data);
                    if !unseen.is_empty() {
                        prewarm::manifest::schedule_manifests(
                            &self.handle,
                            &self.lsp_pool,
                            &self.paths,
                            &self.lsp_execution_config,
                            &Value::Null,
                            &serde_json::json!({ "files": unseen }),
                        );
                    }
                }
                None => {
                    prewarm::manifest::schedule_manifests(
                        &self.handle,
                        &self.lsp_pool,
                        &self.paths,
                        &self.lsp_execution_config,
                        query,
                        &result.data,
                    );
                }
            }
        }
        Ok(result)
    }
}

impl DomainDispatcher {
    /// `lsp.prewarm` `targeted` or `all`: start, in the background, the
    /// language server of the file the first lspSearch call served by a
    /// local-family `structured` response names, so the agent's lspSearch
    /// finds it warm. Runs on the settled response only: a lead the stage
    /// dropped starts no server, and a page replay never reaches it.
    pub(crate) fn warm_served_leads(&self, tool: ToolId, structured: &Value) {
        if self.config.resolved.lsp.prewarm == octocode_runtime_base::config::LspPrewarm::Off
            || tool.family() != ToolFamily::Local
            || tool == ToolId::LspSearch
            || !prewarm::is_open(&self.lsp_execution_config)
        {
            return;
        }
        if let Some(file) = prewarm::lead_file(&self.paths, tool, structured) {
            prewarm::schedule(
                &self.handle,
                &self.lsp_pool,
                &self.paths,
                &self.lsp_execution_config,
                &file,
            );
        }
    }
}

/// Whether `prewarm` starts the server of the file a `tool` row names:
/// under `targeted`, a row that reads or searches source (a structureSearch
/// code-shape row, not its listing of names).
fn warms_named_file(
    prewarm: octocode_runtime_base::config::LspPrewarm,
    tool: ToolId,
    row: &Value,
) -> bool {
    use octocode_runtime_base::config::LspPrewarm;
    match prewarm {
        LspPrewarm::Off => false,
        LspPrewarm::Targeted => match tool {
            ToolId::LocalSearch | ToolId::LocalFetch => true,
            ToolId::StructureSearch => !matches!(row["operation"].as_str(), Some("tree" | "files")),
            _ => false,
        },
        LspPrewarm::All => true,
    }
}

/// Whether `prewarm` starts the server of a project manifest a `tool` row
/// names.
/// Any local tool's row may name one (a structureSearch listing of
/// `Cargo.toml`, a search hit, a read): every mode but `off` warms it.
fn warms_manifests(prewarm: octocode_runtime_base::config::LspPrewarm, tool: ToolId) -> bool {
    prewarm != octocode_runtime_base::config::LspPrewarm::Off && tool.family() == ToolFamily::Local
}

#[cfg(test)]
mod prewarm_tests;

/// When the language-server waits of a request end: the caller's deadline,
/// else `reply_budget` from `now` (the channel's default, `None` when it
/// has none).
fn lsp_wait_deadline(
    caller: Option<std::time::Instant>,
    reply_budget: Option<std::time::Duration>,
    now: std::time::Instant,
) -> Option<std::time::Instant> {
    caller.or_else(|| reply_budget.and_then(|budget| now.checked_add(budget)))
}

/// Runs language-server work for the request `context` admits. A starved
/// server may use the time the request still has: its waits extend while it
/// progresses, up to the caller's deadline; with none, up to `reply_budget`
/// from now ([`lsp_wait_deadline`]), and with neither for as long as it
/// progresses. The reply budget ends only the server waits (the row says
/// what it has); it never times the request out. Cancelling the request
/// (the caller's cancel, or the runtime at the deadline) drops `work` at
/// once, which cancels its pending server requests, instead of holding the
/// worker until the wait ends.
async fn within_request<F: Future>(
    context: &ExecutionContext,
    reply_budget: Option<std::time::Duration>,
    work: F,
) -> Result<F::Output, ExecutionError> {
    let deadline = lsp_wait_deadline(context.deadline, reply_budget, std::time::Instant::now())
        .map(tokio::time::Instant::from_std);
    tokio::select! {
        biased;
        () = context.cancellation.cancelled() => {
            Err(context.check().err().unwrap_or(ExecutionError::Cancelled))
        }
        output = octocode_lsp::with_caller_deadline(deadline, work) => Ok(output),
    }
}

#[cfg(test)]
mod within_request_tests;

/// The one page budget of a local row, whichever local tool it is: the
/// window its own pages fill (`None` when the runtime has no window). A tool
/// whose pages continue by offset (its contract policy states
/// `rowPageWindow`, the one list of them) fits the row's share of the
/// response page, the caller's `responseChars` or the automatic
/// ([`ExecutionContext::row_page_chars`], see `response::read_share`), and
/// each row continues by its own `next` offset, whatever window reads it. A
/// local tool without it (lspSearch) numbers pages cut over a snapshot that
/// binds the cut, so it keeps the automatic window every call of a walk
/// shares: a share moves with the batch (its rows, the envelope beside them)
/// and would restart its walks.
fn local_response_window(
    tool: ToolId,
    context: &ExecutionContext,
    auto_page_chars: usize,
) -> Option<usize> {
    let window = if tool.pages_by_row_window() {
        context.row_page_chars(auto_page_chars)
    } else {
        auto_page_chars
    };
    (window > 0).then_some(window)
}

#[cfg(test)]
mod page_chars_tests;

/// A failed engine operation becomes one row; sibling rows keep executing.
/// Worker-thread and FFI boundaries retain their own unwind containment.
/// A panic is a defect: its failure names the source location to report.
fn execute_row(
    work: impl FnOnce() -> Result<DomainResult, ExecutionError>,
) -> Result<DomainResult, ExecutionError> {
    octocode_engine::contain::catch(Phase::Row, work).unwrap_or_else(|panic| {
        let at = panic
            .site
            .map(|site| format!(" at {site}"))
            .unwrap_or_default();
        Ok(DomainResult::failure(
            ErrorCode::ExecutionFailed,
            format!("The tool row panicked{at}; this is a tool defect."),
            Vec::new(),
            None,
        ))
    })
}

#[cfg(test)]
mod row_tests;

#[cfg(test)]
mod tests;
