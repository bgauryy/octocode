//! One page of an operation: the target it runs on, pinned and unpinned
//! pages, and the per-target run.
use super::*;
use octocode_lsp::client::EmptyAnswer;

/// The request as the server sees it: the canonical file (or root), its
/// URI, and the discovered server configuration.
pub(super) struct Target {
    pub(super) path: String,
    pub(super) uri: String,
    pub(super) root_only: bool,
    pub(super) config: octocode_lsp::types::LspLanguageServerConfig,
    /// Pre-resolved pool key/family computed once during adaptive planning.
    pub(super) pool_key: Option<octocode_lsp::pool::ResolvedPoolKey>,
    /// The server to use when `config` (octocode's native tsgo) fails to
    /// start, routed only when asked: none where there is no substitute.
    pub(super) fallback: Fallback,
    /// Why the server runs at another root than the one inferred for the
    /// file: a warning every row of the request carries.
    pub(super) root_note: Option<String>,
    /// What is wrong with the configuration behind this route.
    pub(super) config_notes: Vec<String>,
}

impl Target {
    pub(super) fn fail(
        &self,
        query: &LspSearchQuery,
        code: ErrorCode,
        message: &str,
        available: bool,
    ) -> Exit {
        Exit::Row(failure(query, &self.uri, code, message, available))
    }

    /// Whether the server (or its fallback) would launch, by resolution
    /// only: a row that fails before any server starts still says whether
    /// one could.
    pub(super) fn server_resolves(&self) -> bool {
        use octocode_lsp::config::server_command_resolves;
        server_command_resolves(&self.config)
            || self.fallback.config().is_some_and(server_command_resolves)
    }
}

/// Where the target's file would route without octocode's native TypeScript
/// server. Routing it resolves the file's server twice, so it runs only on a
/// path that needs it (a start that failed, a row saying whether one could
/// start), once per request.
pub(super) struct Fallback {
    pub(super) path: String,
    pub(super) workspace: String,
    pub(super) root_only: bool,
    pub(super) discovery: std::sync::Arc<octocode_lsp::config::LspDiscoveryOptions>,
    pub(super) routed: std::sync::OnceLock<Option<octocode_lsp::types::LspLanguageServerConfig>>,
}

impl Fallback {
    /// A fallback already routed to `config`.
    #[cfg(test)]
    pub(super) fn known(config: Option<octocode_lsp::types::LspLanguageServerConfig>) -> Self {
        Self {
            path: String::new(),
            workspace: String::new(),
            root_only: false,
            discovery: std::sync::Arc::default(),
            routed: std::sync::OnceLock::from(config),
        }
    }

    pub(super) fn config(&self) -> Option<&octocode_lsp::types::LspLanguageServerConfig> {
        self.routed
            .get_or_init(|| {
                if self.root_only {
                    typescript_server_fallback_for_directory(
                        &self.path,
                        &self.workspace,
                        &self.discovery,
                    )
                } else {
                    typescript_server_fallback(&self.path, &self.workspace, &self.discovery)
                }
            })
            .as_ref()
    }
}

pub(super) async fn execute_page(
    mut query: LspSearchQuery,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, LspFailure> {
    cancel.check().map_err(LspFailure::cancelled)?;
    if unpinned_later_page(&query) {
        return Ok(unpinned_page_row(&query));
    }
    let path = match resolve_paths(&mut query, paths, execution_config.discovery_ref()) {
        Ok(path) => path,
        Err(failure) => return failure::path_failure(&query, paths, failure),
    };
    // A request without `line` becomes the one that sends the line of the
    // name's one declaration, and a name path the one naming its member at
    // that member's line, before any rung reads it. A name declared several
    // times is refused with a related call per candidate.
    match anchor::anchored_by_name(&query, &path) {
        Ok(Some(anchored)) => query = anchored,
        Ok(None) => {}
        Err(error) => {
            return anchor::ambiguous_row(&query, &error)
                .ok_or_else(|| LspFailure::invalid_query(error));
        }
    }
    // Boxed: the ladder's future is large, and this one holds it.
    let answered = Box::pin(run_page(
        &query,
        path.clone(),
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
    ))
    .await;
    // Whichever rung answered, the row is finished here: its served forms,
    // coverage and level.
    match answered {
        Ok(mut row) | Err(Exit::Row(mut row)) => {
            render::served_forms(&mut row);
            failure::stamp_coverage(&mut row);
            level::stamp(&mut row);
            level::omit_healthy_receipt(&mut row);
            inferred_project::compile_database::redact_sources(&mut row, paths);
            Ok(row)
        }
        Err(Exit::Failed(failure)) if failure.lexical_fallback => {
            let mut row = failure.row(&query, lsp_search_query::path(&query).unwrap_or_default());
            failure::stamp_coverage(&mut row);
            level::stamp(&mut row);
            level::omit_healthy_receipt(&mut row);
            Ok(row)
        }
        Err(Exit::Failed(failure)) => Err(failure),
    }
}

/// A saved page requires its source snapshot. Reacquisition is explicit related work.
pub(super) fn unpinned_page_row(query: &LspSearchQuery) -> Value {
    json!({
        "status": "error",
        "errorCode": ErrorCode::InvalidInput,
        "error": "A saved LSP page requires its snapshot; restart the request to acquire a new answer.",
        "related": [octocode_runtime_base::response::result::restart_query(
                octocode_runtime_base::id::ToolId::LspSearch,
                &lsp_search_query::to_row(query),
            )]
    })
}

pub(super) fn unpinned_later_page(query: &LspSearchQuery) -> bool {
    lsp_search_query::page(query).is_some_and(|page| page > 1)
        && lsp_search_query::snapshot(query).is_none()
}

/// The row of an anchor that resolves to nothing, with its recovery.
fn anchor_unresolved(
    query: &LspSearchQuery,
    target: &Target,
    text: Option<&str>,
    error: &str,
) -> Exit {
    // The error is the whole answer: it states the fix, the name and line
    // are located, and no server was asked. Nothing is missing, so the row
    // is an input to correct, with no recovery of a lookup.
    if anchor::misses_only_by_occurrence(query, &target.path, text) {
        return Exit::Row(json!({
            "status": "error",
            "errorCode": ErrorCode::InvalidInput,
            "error": error,
            "path": render::uri_to_path(&target.uri),
        }));
    }
    let mut row = failure(
        query,
        &target.uri,
        ErrorCode::NotFound,
        error,
        target.server_resolves(),
    );
    failure::anchor_recovery(&mut row, query, text);
    Exit::Row(row)
}

/// [`run_page`] once the server is discovered.
#[expect(
    clippy::too_many_arguments,
    reason = "shares request-scoped SourceCache and warm-probe flag across ladder rungs without extra heap allocations"
)]
pub(super) async fn run_target(
    query: &LspSearchQuery,
    target: &Target,
    sources: &mut SourceCache<'_>,
    known_warm: bool,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    let security = &execution_config.security;
    let saved_symbols = &execution_config.saved_symbols;
    // How long this page has waited, for a row that ends on a load.
    let called = tokio::time::Instant::now();
    // Before any read of the request's sources: a file written after it
    // may be read by this page before the write.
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
    // Read the anchor document once (bounded, regular files only). The same
    // text is sent in didOpen, resolves the anchor, and serves same-file
    // context windows; a bad document or anchor costs no server start.
    // One request reads each file once, however many responses name it and
    // whatever reads it (snippets, resolvers, digests).
    let snippet_policy = snippet_policy(paths).shared_reads();
    sources.share_reads_with(&snippet_policy);
    let document = read_anchor_document(query, target, sources).await?;
    let text = document.as_deref().map(|source| source.content.as_str());
    let anchor = anchor::resolve_anchor(query, &target.path, &target.uri, text)
        .map_err(|error| anchor_unresolved(query, target, text, &error.to_string()))?;
    // Every code-use check of the scope (the operation's and the one below)
    // bounds the scanned files by the anchor declaration's reach.
    scope.anchor_site(&target.path, anchor.line, anchor.character);
    scope.asks(scope::Question::of(lsp_search_query::op(query)).at_anchor(
        &target.path,
        text,
        (anchor.line, anchor.character),
        lsp_search_query::symbol_name(query).unwrap_or_default(),
    ));
    // An outline, workspace-symbol, or definition answer the server gave for
    // unchanged code answers at once while that server is not ready, and
    // starts it (`symbol_cache`); a ready server answers live WITHOUT paying
    // for a `workspace_fingerprint` walk on the warm-reply critical path.
    // Only a first page is answered from or saved to the store.
    let first_page = lsp_search_query::snapshot(query).is_none();
    let warm_before_call = known_warm
        || (first_page
            && saved_symbols.enabled()
            && symbol_cache::server_ready(
                pool,
                &target.config,
                (!target.root_only).then_some(target.path.as_str()),
            )
            .await);
    let mut saved = (first_page && saved_symbols.enabled() && !warm_before_call)
        .then(|| {
            symbol_cache::Lookup::start(
                saved_symbols,
                query,
                target,
                &scope,
                document.as_ref(),
                (anchor.line, anchor.character),
            )
        })
        .flatten();
    if let Some(lookup) = saved.as_mut()
        && let Some(answer) = lookup
            .saved(saved_symbols, pool, &target.config, cancel)
            .await?
    {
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
        return symbol_cache::Hit {
            query,
            target,
            scope: &scope,
            document: document.as_deref(),
            sources,
            anchor,
            budget: octocode_runtime_base::response::page_windows::page_budget(response_window),
            security,
            started,
            cancel,
        }
        .row(answer)
        .await;
    }
    let session = open_session(query, target, document.as_deref(), sources, cancel, pool).await?;
    // The revision a continuation pins is proved by the rung that answers it:
    // here, once the server runs. A server that does not start leaves it to
    // the syntax rung, which proves its own.
    if !scope_responses(query, &scope, document.as_deref(), cancel).await? {
        return Ok(locations::snapshot_changed(query));
    }
    // An outline reads only the anchor, which its open synchronized: no other
    // file's change bears on it, so it walks no scope.
    if lsp_search_query::op(query) != Op::DocumentSymbols
        && let Some(walked) = sync_watched_files(&scope, &session.client, cancel).await?
    {
        scope.remember_walk(walked);
    }
    // An identical request of this server over unchanged files repeats its
    // answer (see `answer_memo`): the scope's fingerprint, which the file
    // events just walked, decides it. A server with no file events walks no
    // fingerprint for it.
    let memo = if answer_memo::AnswerKey::wanted(query) && scope.is_walked() {
        let walked = scope.walked(started, cancel).await?;
        answer_memo::AnswerKey::of(query, target, &scope, Some(&walked), paths)
    } else {
        None
    };
    if let Some(row) = memo.as_ref().and_then(|key| key.kept(&session.client)) {
        return Ok(row);
    }
    let load_deadline = session.client.load_deadline();
    // The raw answer the operation receives, for the saved answers.
    let received = symbol_cache::Received::default();
    // Absence needs evidence: an empty answer stands only once the server
    // shows it has finished loading. A later page reads the first page's
    // answers, which were judged when they were asked.
    let mut result = loop {
        let asked = session.client.asked_at().await;
        let operation = ops::Operation {
            client: &session.client,
            query,
            sources,
            snippet_policy: &snippet_policy,
            cancel,
            path: &target.path,
            scope: &scope,
            root_only: target.root_only,
            line: anchor.line,
            character: anchor.character,
            language_id,
            budget: octocode_runtime_base::response::page_windows::page_budget(response_window),
            security,
            anchor_opened: session.open_readiness.is_some(),
        };
        // A cold server may take most of a minute on its first question,
        // and the load an empty answer waits out as long: both say so.
        let mut row = reporting(ASKING, &session.config, received.scope(operation.run()))
            .await
            .map_err(|failure| session_failed(query, target, &session, failure))?;
        if lsp_search_query::snapshot(query).is_some() || !claims_absence(&row) {
            break row;
        }
        match reporting(
            LOADING,
            &session.config,
            cancellable(
                cancel,
                session.client.judge_empty_answer(asked, load_deadline),
            ),
        )
        .await?
        {
            EmptyAnswer::Stands => break row,
            EmptyAnswer::AskAgain => {}
            EmptyAnswer::StillLoading => {
                // Either row names the work the server still has open.
                let working = failure::still_working(
                    &session.config.display_name(),
                    &session.client.work_snapshot(),
                    called.elapsed(),
                );
                // The declarations it can see stay: partial, they claim nothing.
                if row.get("status").and_then(Value::as_str) != Some("empty") {
                    failure::partial_with_related_rerun(
                        &mut row,
                        query,
                        octocode_runtime_base::response::paging::PartialReason::LanguageServerIndexing,
                        &[working],
                    );
                    break row;
                }
                let mut row = failure::still_indexing(query, called.elapsed());
                octocode_runtime_base::response::paging::push_warnings(&mut row, [working]);
                break row;
            }
        }
    };
    // Positions count the decoded text of a file that is not UTF-8.
    if let Some(warning) = document.as_deref().and_then(|source| source.warning) {
        octocode_runtime_base::response::paging::push_warnings(&mut result, [warning.to_owned()]);
    }
    unanswered::check(
        unanswered::Request {
            query,
            target,
            session: &session,
            scope: &scope,
            anchor: &anchor,
            snippet_policy: &snippet_policy,
            paths,
            cancel,
        },
        sources,
        &result,
    )
    .await?;
    // A server registers for file events when it likes, often while this
    // first request ran: the snapshot the request's own sync could not take
    // is recorded now, so the next request names what changed since.
    if lsp_search_query::op(query) != Op::DocumentSymbols && !session.client.has_watched_snapshot()
    {
        // This observation follows provider reads. Keep it for future file
        // events, but let sealing prove whether these already-read rows changed.
        let _ = sync_watched_files(&scope, &session.client, cancel).await?;
    }
    let answers_sites = matches!(lsp_search_query::op(query), Op::References | Op::Callers);
    // A same-spelled site the answer does not list is a missing use only
    // where the server says it names the anchor.
    if answers_sites
        && let Some(name) =
            lsp_search_query::symbol_name(query).filter(|name| !name.trim().is_empty())
    {
        ops::verify_answer_gaps(
            &session.client,
            sources,
            &snippet_policy,
            cancel,
            &scope,
            anchor::Position {
                path: &target.path,
                line: anchor.line,
                character: anchor.character,
            },
            name,
        )
        .await?;
    }
    annotate(
        &mut result,
        query,
        target,
        &session,
        &scope,
        anchor.resolved_symbol,
        &|| cancel.check().is_err(),
    );
    super::anchor::Anchor::disclose(&mut result, anchor.warning, anchor.related);
    if answers_sites {
        failure::flag_answer_gaps(&mut result, query, &scope, paths);
    }
    importers::flag_markup_importers(
        &mut result,
        query,
        language_id,
        (&scope, &target.path, text),
        paths,
        cancel,
    )
    .await?;
    let mut row = with_next(query, result);
    let pinned_key = if session.fell_back_from.is_none()
        && let Some(resolved) = &target.pool_key
    {
        resolved.key.clone()
    } else {
        octocode_lsp::pool::canonical_lsp_key(&session.config).unwrap_or_default()
    };
    continuations::pin_provider(continuations::PinnedProvider::Server { key: pinned_key });
    // A continuation page re-proved the revision its first page pinned. The
    // server answered from the anchor text its session sent.
    if lsp_search_query::snapshot(query).is_none()
        && continuations::declares_continuation(&mut row)?
    {
        seal_scope_revision(
            query,
            &scope,
            document.as_deref(),
            Some(&target.path),
            started,
            cancel,
        )
        .await?;
    }
    if let Some(key) = memo {
        key.keep(&row, &session.client, cancel);
    }
    // A complete first page of the target's own server is saved for a later
    // request that finds the server not ready.
    if session.fell_back_from.is_none() {
        if let Some(lookup) = saved {
            // A write the store does after the reply runs on without it.
            drop(
                lookup
                    .keep(saved_symbols, &row, &session.client, &received, cancel)
                    .await?,
            );
        } else if first_page && saved_symbols.enabled() {
            if saved_symbols.writes_after_reply() {
                // Warm server under a serving host: compute the fingerprint
                // and persist completely off the reply critical path.
                symbol_cache::Lookup::keep_deferred(
                    saved_symbols,
                    query,
                    target,
                    &scope,
                    document.as_ref(),
                    (anchor.line, anchor.character),
                    &row,
                    &session.client,
                    &received,
                );
            } else if let Some(lookup) = symbol_cache::Lookup::start(
                saved_symbols,
                query,
                target,
                &scope,
                document.as_ref(),
                (anchor.line, anchor.character),
            ) {
                drop(
                    lookup
                        .keep(saved_symbols, &row, &session.client, &received, cancel)
                        .await?,
                );
            }
        }
    }
    Ok(row)
}

/// Whether `row` reads as a settled answer that nothing was found: no use
/// listed (empty, or declarations alone), and not already flagged incomplete.
fn claims_absence(row: &Value) -> bool {
    server_coverage::lists_no_use(row)
        && row.get("isPartial").and_then(Value::as_bool) != Some(true)
}

/// A server stopped for its memory cannot answer this scope again: its
/// row leads to a text search and names the server that was stopped. Any
/// other failure stays as it is.
pub(super) fn crashed(
    query: &LspSearchQuery,
    canonical_uri: &str,
    config: &octocode_lsp::types::LspLanguageServerConfig,
    failure: LspFailure,
) -> Exit {
    if !failure.lexical_fallback {
        return Exit::Failed(failure);
    }
    receipt::naming(
        Exit::Row(failure.row(query, canonical_uri)),
        receipt::server_receipt(config, true),
    )
}

/// Whether coverage annotation may flag `row` with a text lead: an incoming,
/// name-anchored, non-error row, in any language: every answer can miss a file.
/// Its `textOnlyFiles` needs the scope's text scan first.
pub(super) fn needs_text_scan(query: &LspSearchQuery, row: &Value) -> bool {
    inferred_project::is_incoming(lsp_search_query::operation(query))
        && lsp_search_query::symbol_name(query).is_some_and(|name| !name.trim().is_empty())
        && row.get("status").and_then(Value::as_str) != Some("error")
}
