//! Adaptive routing for `lspSearch` (`OCTOCODE_LSP_ROUTER`).
//!
//! Computes a non-blocking [`RoutePlan`] before starting any server or calling
//! any IDE bridge:
//!
//! 1. **Pinned continuation** (`PinnedProvider`): Page 2+ stays on Page 1's
//!    exact provider rung (`Server`, `Ide`, or `Syntax`) without `staleSnapshot`
//!    even when a language server finishes warming between pages.
//! 2. **Fetched / untrusted code** (`opens_fetched_code`): answers directly
//!    from tree-sitter `Syntax` with zero server spawns and zero IDE calls.
//! 3. **Custom server** (`ServerSource::User | ServerSource::Project`):
//!    bypasses the IDE bridge and runs the configured server first, hedged
//!    with `Syntax` on failure.
//! 4. **Cold `documentSymbols` (`locals: false`) — Q1 Option A**: checks
//!    `SavedSymbols` first; on miss, answers immediately from `Syntax`
//!    (`isPartial: true`, `partialReasons: ["languageServerIndexing"]`) and
//!    schedules async `prewarm::start_resolved(..., Cause::Asked)` under
//!    `HostLifetime::Serving` (zero cold spawn under `OneCall` CLI).
//! 5. **Warm ready server** (`PoolReadiness::WarmReady` & `admits(op)`):
//!    bypasses the IDE bridge directly.
//! 6. **Cold / Indexing / BackedOff built-in server**: tries the bounded clean
//!    IDE bridge (`250 ms` connect / `3 s` call / dirty-buffer failover) +
//!    async prewarm, falling back to the built-in server hedged with `Syntax`,
//!    then `Text`.
//!
//! Setting `OCTOCODE_LSP_ROUTER=legacy` restores the previous fixed ladder
//! (IDE → Server → Syntax → Text) for quick rollback.

use super::*;
use octocode_lsp::pool::PoolReadiness;
use octocode_lsp::types::ServerSource;

/// Which routing strategy handles this request (`OCTOCODE_LSP_ROUTER`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RouterMode {
    Adaptive,
    Legacy,
}

/// Resolve `OCTOCODE_LSP_ROUTER` (`adaptive` default; `legacy` opt-out),
/// checking the call's isolated environment first and falling back to a
/// targeted process environment lookup.
pub(super) fn mode(execution_config: &LspExecutionConfig) -> RouterMode {
    if let Some(value) = execution_config.env.get("OCTOCODE_LSP_ROUTER") {
        return if value.trim().eq_ignore_ascii_case("legacy") {
            RouterMode::Legacy
        } else {
            RouterMode::Adaptive
        };
    }
    match std::env::var_os("OCTOCODE_LSP_ROUTER") {
        Some(raw) if raw.to_string_lossy().trim().eq_ignore_ascii_case("legacy") => {
            RouterMode::Legacy
        }
        _ => RouterMode::Adaptive,
    }
}

/// The adaptive provider plan for one `lspSearch` page.
pub(super) enum RoutePlan {
    /// Page 2+ pinned to the provider rung that answered Page 1.
    Pinned(continuations::PinnedProvider),
    /// Fetched/untrusted code root: answer directly from `Syntax` (0 spawns).
    FetchedCodeSyntax(Value),
    /// User- or project-configured server: bypasses IDE, runs custom server
    /// hedged with `Syntax`.
    CustomServer(Box<Target>),
    /// Cold built-in `documentSymbols` (`locals: false`): `SavedSymbols` first,
    /// else immediate `Syntax` (`languageServerIndexing`) + async prewarm.
    ColdOutlineFastPath(Box<Target>),
    /// Warm on-process server that admits the requested operation: bypasses IDE.
    WarmServer(Box<Target>),
    /// Built-in server not ready (or lacking capability): try bounded clean IDE
    /// (+ async prewarm on hit) → built-in server → `Syntax` → `Text`.
    IdeThenServer {
        target: Box<Target>,
        readiness: PoolReadiness,
    },
    /// No server discovered (or non-fetched discovery error): try IDE first
    /// (the editor may have a plugin for this extension), then surface the
    /// discovery failure to `Syntax` / `Text`.
    IdeThenFailure(Exit),
}

/// Compute the adaptive [`RoutePlan`] for `query` at `path` using non-blocking
/// pool readiness checks.
pub(super) async fn plan(
    query: &LspSearchQuery,
    path: &str,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
) -> RoutePlan {
    if let Some(pinned) = continuations::pinned_provider() {
        return RoutePlan::Pinned(pinned);
    }
    let mut target = match discover_server(query, path.to_owned(), paths, execution_config) {
        Ok(target) => target,
        Err(Exit::Row(row))
            if row.get("errorCode") == Some(&json!(ErrorCode::Policy))
                && row.get("error").and_then(Value::as_str)
                    == Some(octocode_lsp::config::FETCHED_CODE_REFUSAL) =>
        {
            return RoutePlan::FetchedCodeSyntax(row);
        }
        Err(exit) => return RoutePlan::IdeThenFailure(exit),
    };
    if matches!(
        target.config.source,
        ServerSource::User | ServerSource::Project
    ) {
        return RoutePlan::CustomServer(Box::new(target));
    }
    let file = (!target.root_only).then_some(target.path.as_str());
    let (readiness, started_client) = match pool.probe(&target.config, file).await {
        Ok((resolved, readiness, client)) => {
            target.pool_key = Some(resolved);
            (readiness, client)
        }
        Err(_) => (PoolReadiness::Cold, None),
    };
    if readiness == PoolReadiness::WarmReady {
        let operation = lsp_search_query::operation(query);
        if let Some(client) = started_client
            && receipt::admits(operation, &|cap| client.has_capability(cap.to_owned()))
        {
            return RoutePlan::WarmServer(Box::new(target));
        }
    }
    if lsp_search_query::op(query) == Op::DocumentSymbols
        && !lsp_search_query::locals(query)
        && !target.root_only
        && (prewarm::is_heavy_server(&target.config)
            || matches!(
                readiness,
                PoolReadiness::Indexing | PoolReadiness::BackedOff
            ))
    {
        return RoutePlan::ColdOutlineFastPath(Box::new(target));
    }
    RoutePlan::IdeThenServer {
        target: Box::new(target),
        readiness,
    }
}

/// Try `SavedSymbols` for a cold `documentSymbols` (`locals: false`) fast-path
/// before falling back to immediate `Syntax`. Returns `Ok(Some(row))` on a
/// saved-symbols hit, `Ok(None)` on miss (or when disabled / unreadable), and
/// `Err(exit)` only on cancellation or hard anchor errors.
#[expect(
    clippy::too_many_arguments,
    reason = "shares request-scoped SourceCache across cold outline lookup and fallback rungs"
)]
pub(super) async fn try_saved_outline(
    query: &LspSearchQuery,
    target: &Target,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Option<Value>, Exit> {
    let saved_symbols = &execution_config.saved_symbols;
    if !saved_symbols.enabled() || lsp_search_query::snapshot(query).is_some() {
        return Ok(None);
    }
    let started = octocode_engine::stamp::settle_clock();
    let language_id = target.config.language_id.as_deref();
    let scope = scope::Scope::resolve(
        &target.path,
        &target.config.workspace_root,
        lsp_search_query::workspace_root(query),
        paths,
        language_id,
        &target.fallback.discovery,
    )
    .serve_with(&target.config);
    let Ok(document) = read_anchor_document(query, target, sources).await else {
        return Ok(None);
    };
    let text = document.as_deref().map(|source| source.content.as_str());
    let Ok(anchor) = anchor::resolve_anchor(query, &target.path, &target.uri, text) else {
        return Ok(None);
    };
    let Some(request) = saved_symbols.request(
        query,
        target.root_only,
        document.as_ref(),
        (anchor.line, anchor.character),
    ) else {
        return Ok(None);
    };
    let mut lookup = symbol_cache::Lookup::start(request, target, &scope);
    let Some(answer) = lookup
        .saved(saved_symbols, pool, &target.config, cancel)
        .await?
    else {
        return Ok(None);
    };
    let key = target
        .pool_key
        .as_ref()
        .map(|resolved| resolved.key.clone())
        .unwrap_or_else(|| {
            octocode_lsp::pool::canonical_lsp_key(&target.config).unwrap_or_default()
        });
    super::prewarm::start_resolved_with_key(
        pool,
        execution_config,
        &target.config,
        &target.path,
        (!key.is_empty()).then_some(key.as_str()),
    );
    continuations::pin_provider(continuations::PinnedProvider::Server { key });
    let row = symbol_cache::Hit {
        query,
        target,
        scope: &scope,
        document: document.as_deref(),
        sources,
        anchor,
        budget: octocode_runtime_base::response::page_windows::page_budget(response_window),
        security: &execution_config.security,
        started,
        cancel,
    }
    .row(answer)
    .await?;
    Ok(Some(row))
}

/// Synthetic indexing failure passed to [`syntax::Request::answer`] on the
/// cold `documentSymbols` (`locals: false`) fast-path so the row carries
/// `lsp.level: "syntax"`, `isPartial: true`, and `partialReasons: ["languageServerIndexing"]`
/// (preserving transient indexing semantics for downstream consumers like
/// `octocode-graph`).
pub(super) fn cold_outline_notice(
    path: &str,
    config: &octocode_lsp::types::LspLanguageServerConfig,
) -> Value {
    json!({
        "status": "empty",
        "category": "languageServerIndexing",
        "reason": format!(
            "The {} language server is not yet warm; answered immediately from tree-sitter syntax while warming in the background.",
            config.display_name()
        ),
        "partialReasons": ["languageServerIndexing"],
        "path": path,
        "lsp": {
            "serverAvailable": false,
            "receipt": receipt::server_receipt(config, false),
        },
    })
}

/// Synthetic failure passed to [`syntax::Request::answer`] when Page 2+ is
/// pinned to [`continuations::PinnedProvider::Syntax`].
pub(super) fn pinned_syntax_notice(path: &str) -> Value {
    json!({
        "status": "error",
        "errorCode": ErrorCode::ServerUnavailable,
        "error": "Continuation pinned to the tree-sitter syntax provider that answered page 1.",
        "path": path,
    })
}

#[cfg(test)]
mod tests;
