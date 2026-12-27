//! Native `lspSearch` using the portable engine language-server client.
//!
//! `execute` admits the query (path policy, server discovery), reads the
//! anchor document once, resolves the anchor on that exact text, acquires
//! and leases a pooled client for the whole operation, synchronizes the
//! document, and hands off to the per-operation code:
//!
//! - [`anchor`]: anchor resolution and the `resolvedSymbol` receipt
//! - [`source`]: per-request policy-gated, bounded, cached source reads
//! - [`ops`]: per-operation requests and row shaping
//! - [`recovery`]: definition chains and alias-aware references
//! - [`walk`]: breadth-first call/type-hierarchy walks
//! - [`locations`]: public coordinates, pagination, snapshots
//! - [`failure`](mod@failure): typed failures, empty/partial rows, `next.*`
//! - [`receipt`]: provider capabilities, Rust context, failure receipts
//!
//! Public coordinates, input and output, are one-based lines and one-based
//! UTF-16 columns (see [`locations`]); requests anchor by `symbolName` and
//! `line`.
use octocode_contract_types::{ErrorCode, LspSearchQuery};
use octocode_engine::num::saturating_u32;
use octocode_lsp::client::Readiness;
use octocode_lsp::config::{
    LspDiscoveryOptions, default_server_for_directory, default_server_for_file,
    typescript_server_fallback, typescript_server_fallback_for_directory,
};
use octocode_lsp::pool::LspClientPool;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::num::u32_of_signed;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::future::Future;
use std::path::Path;

mod analysis_context;
mod anchor;
mod answer_memo;
mod build_output;
mod call_sites;
pub mod continuations;
pub mod failure;
mod fallback_hierarchy;
mod file_windows;
mod heritage;
mod ide;
mod import_stop;
mod importers;
mod inferred_project;
mod ladder;
mod level;
pub mod locations;
mod observation;
mod ops;
pub mod output;
mod page;
mod paths;
pub mod prewarm;
mod quoted;
pub mod receipt;
mod recovery;
mod render;
mod responses;
mod router;
pub use continuations::ContinuationAnswers;
mod roles;
pub mod scope;
mod server_coverage;
mod session;
pub mod source;
mod symbol_cache;
pub use symbol_cache::SavedSymbols;
mod syntax;
mod test_scope;
mod through;
mod unanswered;
pub mod walk;
pub mod wire;
mod words;
mod worker_clock;

pub use failure::LspFailure;
use failure::{failure, partial_with_related_rerun, with_next};
use ladder::run_page;
pub use output::Output;
use page::*;
use paths::*;
use render::decode_uri_path;
use responses::*;
use session::*;
use source::{SourceCache, SourceReadError, read_bounded_source_async, snippet_policy};

/// The requested operation, decoded once from whichever shape the query
/// is. The match is exhaustive over the generated operation enums, so an
/// operation the contract adds fails to compile until it is handled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Op {
    Definition,
    References,
    Callers,
    Callees,
    Hover,
    TypeDefinition,
    Implementation,
    Supertypes,
    Subtypes,
    DocumentSymbols,
    Diagnostic,
    WorkspaceSymbol,
}

impl Op {
    /// Every operation, in declaration order.
    pub(crate) const ALL: [Self; 12] = [
        Self::Definition,
        Self::References,
        Self::Callers,
        Self::Callees,
        Self::Hover,
        Self::TypeDefinition,
        Self::Implementation,
        Self::Supertypes,
        Self::Subtypes,
        Self::DocumentSymbols,
        Self::Diagnostic,
        Self::WorkspaceSymbol,
    ];

    /// The wire spelling.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::References => "references",
            Self::Callers => "callers",
            Self::Callees => "callees",
            Self::Hover => "hover",
            Self::TypeDefinition => "typeDefinition",
            Self::Implementation => "implementation",
            Self::Supertypes => "supertypes",
            Self::Subtypes => "subtypes",
            Self::DocumentSymbols => "documentSymbols",
            Self::Diagnostic => "diagnostic",
            Self::WorkspaceSymbol => "workspaceSymbol",
        }
    }
}

/// Shape-independent views over the generated wire query, in LSP `u32`
/// coordinates.
pub mod lsp_search_query;

#[derive(Debug, Default)]
pub struct LspExecutionConfig {
    pub trust_project_config: bool,
    /// Resolved `OCTOCODE_*` settings and the environment variables a call
    /// carries to language servers ([`octocode_engine::process_env::CALL_ENV`]),
    /// from the host's environment and trusted `.env` layers.
    pub env: std::collections::BTreeMap<String, String>,
    pub octocode_home: Option<std::path::PathBuf>,
    /// The runtime's working directory: the invocation directory language
    /// server discovery trusts and searches, whatever the process's is.
    pub invocation_dir: Option<std::path::PathBuf>,
    /// Whether a server may keep an index under the home (`storage.mode`).
    pub index_on_disk: bool,
    /// See [`LspDiscoveryOptions::fetched_code_roots`].
    pub fetched_code_roots: Vec<std::path::PathBuf>,
    /// See [`LspDiscoveryOptions::light_load_roots`].
    pub light_load_roots: Vec<std::path::PathBuf>,
    /// The runtime's one content policy: the view localFetch serves of a
    /// file, which a declaration's byte window resumes in
    /// ([`locations::byte_window`]).
    pub security: octocode_runtime_base::security::ContentSecurity,
    pub prewarm_state: std::sync::Arc<std::sync::Mutex<prewarm::WarmState>>,
    /// Outlines and workspace symbols servers gave for unchanged code, kept
    /// on disk under persistent storage ([`SavedSymbols`]).
    pub saved_symbols: SavedSymbols,
    /// Lazily-built shared [`LspDiscoveryOptions`] so callers borrow instead of
    /// cloning `env: BTreeMap` on every local tool row and `lspSearch` call.
    #[doc(hidden)]
    pub cached_discovery: std::sync::OnceLock<std::sync::Arc<LspDiscoveryOptions>>,
}

impl Clone for LspExecutionConfig {
    fn clone(&self) -> Self {
        Self {
            trust_project_config: self.trust_project_config,
            env: self.env.clone(),
            octocode_home: self.octocode_home.clone(),
            invocation_dir: self.invocation_dir.clone(),
            index_on_disk: self.index_on_disk,
            fetched_code_roots: self.fetched_code_roots.clone(),
            light_load_roots: self.light_load_roots.clone(),
            security: self.security.clone(),
            prewarm_state: self.prewarm_state.clone(),
            saved_symbols: self.saved_symbols.clone(),
            cached_discovery: std::sync::OnceLock::new(),
        }
    }
}

#[cfg(test)]
impl LspExecutionConfig {
    /// The default settings with this test process's `PATH` as the call's:
    /// a fake server written in Node starts under the environment it is
    /// given, and a call carries its own.
    pub(crate) fn with_path() -> Self {
        Self {
            env: std::env::var("PATH")
                .into_iter()
                .map(|path| ("PATH".to_owned(), path))
                .collect(),
            ..Self::default()
        }
    }
}

impl LspExecutionConfig {
    /// Shared pre-built [`LspDiscoveryOptions`] for these settings.
    #[must_use]
    pub fn discovery_arc(&self) -> &std::sync::Arc<LspDiscoveryOptions> {
        let cached = self.cached_discovery.get_or_init(|| {
            std::sync::Arc::new(LspDiscoveryOptions {
                trust_project_config: self.trust_project_config,
                env: self.env.clone(),
                octocode_home: self.octocode_home.clone(),
                invocation_dir: self.invocation_dir.clone(),
                index_on_disk: self.index_on_disk,
                fetched_code_roots: self.fetched_code_roots.clone(),
                light_load_roots: self.light_load_roots.clone(),
                ..LspDiscoveryOptions::default()
            })
        });
        debug_assert!(
            cached.trust_project_config == self.trust_project_config
                && cached.env == self.env
                && cached.octocode_home == self.octocode_home
                && cached.invocation_dir == self.invocation_dir
                && cached.index_on_disk == self.index_on_disk
                && cached.fetched_code_roots == self.fetched_code_roots
                && cached.light_load_roots == self.light_load_roots,
            "LspExecutionConfig fields mutated after discovery_arc() cached LspDiscoveryOptions"
        );
        cached
    }

    /// Borrowed engine discovery options for these settings (zero clones).
    #[must_use]
    pub fn discovery_ref(&self) -> &LspDiscoveryOptions {
        self.discovery_arc().as_ref()
    }

    /// Per-request discovery options: shares the cached `Arc` with zero
    /// `BTreeMap` clones when no fetched/light-load roots need per-request
    /// symlink memoization.
    #[must_use]
    pub(crate) fn discovery_for_request(&self) -> std::sync::Arc<LspDiscoveryOptions> {
        if self.fetched_code_roots.is_empty() && self.light_load_roots.is_empty() {
            std::sync::Arc::clone(self.discovery_arc())
        } else {
            std::sync::Arc::new(self.discovery_ref().clone().for_one_request())
        }
    }

    /// Engine discovery options for these settings.
    #[must_use]
    pub fn discovery(&self) -> LspDiscoveryOptions {
        self.discovery_ref().clone()
    }
}

/// Await `future` until it completes, `cancel`'s signal is raised or its
/// deadline passes, checking `cancel` before and after; a cancelled request
/// drops the future (the engine then abandons the language-server request)
/// and returns [`LspFailure::cancelled`]. Work under a `cancel` with neither
/// a signal nor a deadline is checked only at those two points.
pub(super) async fn cancellable<F: Future>(
    cancel: &dyn CancellationCheck,
    future: F,
) -> Result<F::Output, LspFailure> {
    cancel.check().map_err(LspFailure::cancelled)?;
    let (mut signal, mut deadline) = (cancel.signal(), cancel.deadline());
    let mut future = std::pin::pin!(future);
    loop {
        tokio::select! {
            biased;
            () = async {
                match signal {
                    Some(signal) => signal.cancelled().await,
                    None => std::future::pending().await,
                }
            }, if signal.is_some() => signal = None,
            () = async {
                match deadline {
                    Some(deadline) => {
                        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                    }
                    None => std::future::pending().await,
                }
            }, if deadline.is_some() => deadline = None,
            output = &mut future => {
                cancel.check().map_err(LspFailure::cancelled)?;
                return Ok(output);
            }
        }
        // Woken by the signal or the deadline: the check says whether that
        // cancelled this request; one it does not read leaves the work to end.
        cancel.check().map_err(LspFailure::cancelled)?;
    }
}

/// Run blocking `work` on a worker whose stop callback follows `cancel`
/// live: the request awaits the worker under [`cancellable`], and once that
/// fails, or the request future is dropped, the callback returns true so the
/// worker stops at its next check. `Ok(None)`
/// means the worker itself failed rather than produced a result.
pub(super) async fn blocking_cancellable<T: Send + 'static>(
    cancel: &dyn CancellationCheck,
    work: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> T + Send + 'static,
) -> Result<Option<T>, LspFailure> {
    struct StopOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _stop_worker = StopOnDrop(std::sync::Arc::clone(&stop));
    // A deep-stack parse the work waits on stops with it. The work reads
    // through the request's observation: one stat per path per request.
    let run = observation::carried(worker_clock::carried(move || {
        octocode_engine::deep_stack::while_stoppable(&stop, || {
            work(&|| stop.load(std::sync::atomic::Ordering::Relaxed))
        })
    }));
    let worker = tokio::task::spawn_blocking(run);
    Ok(cancellable(cancel, worker).await?.ok())
}

/// Why a page stopped before its operation ran: a typed failure, or an
/// error row (`status: "error"`) the caller returns as the answer.
enum Exit {
    Failed(LspFailure),
    Row(Value),
}

impl From<LspFailure> for Exit {
    fn from(failure: LspFailure) -> Self {
        Self::Failed(failure)
    }
}

/// Execute one `lspSearch` row. Its rows carry the sources and the server's
/// text as written, so positions are the file's: the runtime masks what they
/// show before anything leaves it
/// ([`octocode_runtime_base::security::JudgedText::mask_row`]).
pub async fn execute(
    query: LspSearchQuery,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
    answers: &ContinuationAnswers,
) -> Result<Value, LspFailure> {
    // A background build of spelling entries yields while a request runs.
    let _in_flight = scope::in_flight();
    let (query, scope, opened) = answers.open(query)?;
    let initial_provider = opened.as_ref().and_then(continuations::Opened::provider);
    let work = octocode_lsp::client::RESPONSE_SCOPE.scope(
        std::cell::RefCell::new(scope),
        continuations::PINNED_PROVIDER.scope(
            std::cell::RefCell::new(initial_provider),
            observation::with_observation(scope::with_canonical_memo(async {
                let mut row = execute_page(
                    query,
                    cancel,
                    pool,
                    paths,
                    execution_config,
                    response_window,
                )
                .await?;
                let selected =
                    octocode_lsp::client::RESPONSE_SCOPE.with(|scope| scope.borrow().clone());
                answers.retain(
                    &mut row,
                    &selected,
                    opened.as_ref(),
                    octocode_runtime_base::execution::cancel::deadline_of(cancel),
                )?;
                Ok(row)
            })),
        ),
    );
    Box::pin(work).await
}

#[cfg(all(test, unix))]
#[expect(
    clippy::expect_used,
    reason = "test module: clippy's allow-expect-in-tests does not see `cfg(all(test, unix))`"
)]
mod process_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
fn test_answers() -> &'static ContinuationAnswers {
    static ANSWERS: std::sync::LazyLock<ContinuationAnswers> = std::sync::LazyLock::new(|| {
        ContinuationAnswers::new(
            octocode_runtime_base::cache::CacheConfig::derived(),
            None,
            "test-policy".into(),
        )
    });
    &ANSWERS
}
