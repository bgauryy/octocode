//! The resolution ladder of one page: which engine answers it.
//!
//! Under adaptive routing (default, `OCTOCODE_LSP_ROUTER=adaptive`),
//! [`super::router::plan`] inspects non-blocking pool readiness, server source
//! (`User`/`Project` custom vs built-in), `opens_fetched_code`, cold outline
//! fast-path (Q1 Option A), and Page 2+ [`continuations::PinnedProvider`] pinning before
//! invoking any IDE bridge or spawning any language server.
//!
//! Setting `OCTOCODE_LSP_ROUTER=legacy` restores the previous fixed ladder
//! (IDE → Server → Syntax → Text).
use super::*;
use router::{RoutePlan, RouterMode};

/// Run one page through the configured router (`adaptive` by default, or
/// `legacy` when `OCTOCODE_LSP_ROUTER=legacy`).
pub(super) async fn run_page(
    query: &LspSearchQuery,
    path: String,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    // A call hierarchy of a name no call names is empty on every rung: the
    // anchor's parse says so before any server starts.
    if let Some(row) = syntax::non_callable(query, &path, || {
        discover_server(query, path.clone(), paths, execution_config).is_ok()
    }) {
        return Ok(row);
    }
    // Allocate one request-scoped `SourceCache` shared across all ladder rungs
    // (`try_saved_outline`, `run_ide`, `run_syntax`, `run_target`) so no file
    // is read twice across fallback transitions.
    let mut sources = SourceCache::new(paths);
    // A later page of a location walk is cut from the answer its first page
    // computed on whichever rung, while that is kept: nothing is asked
    // (`locations::kept`).
    if let Some(row) = locations::later_page(query, &mut sources).await {
        return Ok(with_next(query, row));
    }
    if router::mode(execution_config) == RouterMode::Legacy {
        return Box::pin(run_legacy_page(
            query,
            path,
            &mut sources,
            cancel,
            pool,
            paths,
            execution_config,
            response_window,
        ))
        .await;
    }
    Box::pin(run_adaptive_page(
        query,
        path,
        &mut sources,
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
    ))
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache across every adaptive ladder rung"
)]
async fn run_adaptive_page(
    query: &LspSearchQuery,
    path: String,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    let plan = router::plan(query, &path, pool, paths, execution_config).await;
    let mut answered = match plan {
        RoutePlan::Pinned(continuations::PinnedProvider::Syntax) => {
            run_syntax(
                query,
                &path,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
                router::pinned_syntax_notice(&path),
            )
            .await
        }
        RoutePlan::Pinned(continuations::PinnedProvider::Ide) => {
            match run_ide(
                query,
                &path,
                None,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
            )
            .await
            {
                IdeOutcome::Answered(row) => Ok(row),
                IdeOutcome::Stop(failure) => Err(Exit::Failed(failure)),
                IdeOutcome::Skipped => {
                    run_server_with_syntax(
                        query,
                        &path,
                        sources,
                        cancel,
                        pool,
                        paths,
                        execution_config,
                        response_window,
                        None,
                    )
                    .await
                }
                IdeOutcome::Fallback(reason) => {
                    sources.clear();
                    run_server_with_syntax(
                        query,
                        &path,
                        sources,
                        cancel,
                        pool,
                        paths,
                        execution_config,
                        response_window,
                        Some(reason),
                    )
                    .await
                }
            }
        }
        RoutePlan::Pinned(continuations::PinnedProvider::Server { .. }) => {
            run_server_with_syntax(
                query,
                &path,
                sources,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
                None,
            )
            .await
        }
        RoutePlan::FetchedCodeSyntax(policy_row) => {
            run_syntax(
                query,
                &path,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
                policy_row,
            )
            .await
        }
        RoutePlan::CustomServer(target) => {
            run_target_with_syntax(
                query,
                *target,
                sources,
                false,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
                None,
            )
            .await
        }
        RoutePlan::WarmServer(target) => {
            run_target_with_syntax(
                query,
                *target,
                sources,
                true,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
                None,
            )
            .await
        }
        RoutePlan::ColdOutlineFastPath(target) => {
            if let Some(row) = Box::pin(router::try_saved_outline(
                query,
                &target,
                sources,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
            ))
            .await?
            {
                let mut row = row;
                finalize_ok(&mut row, query, &path, paths);
                return Ok(row);
            }
            // Q1 Option A: schedule async prewarm under Serving (no-op under OneCall)
            // and return immediate tree-sitter syntax outline when a grammar exists.
            prewarm::start_resolved_with_key(
                pool,
                execution_config,
                &target.config,
                &target.path,
                target.pool_key.as_ref().map(|key| key.key.as_str()),
            );
            let notice = router::cold_outline_notice(&path, &target.config);
            match Box::pin(run_syntax(
                query,
                &path,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
                notice,
            ))
            .await
            {
                Ok(row) => Ok(row),
                Err(Exit::Failed(failure)) => Err(Exit::Failed(failure)),
                Err(Exit::Row(_)) => {
                    // No tree-sitter grammar for this file: fall back to IDE → Server.
                    Box::pin(run_ide_then_target(
                        query,
                        *target,
                        octocode_lsp::pool::PoolReadiness::Cold,
                        sources,
                        cancel,
                        pool,
                        paths,
                        execution_config,
                        response_window,
                    ))
                    .await
                }
            }
        }
        RoutePlan::IdeThenServer { target, readiness } => {
            Box::pin(run_ide_then_target(
                query,
                *target,
                readiness,
                sources,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
            ))
            .await
        }
        RoutePlan::IdeThenFailure(exit) => {
            let fell_back = match run_ide(
                query,
                &path,
                None,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
            )
            .await
            {
                IdeOutcome::Answered(mut row) => {
                    finalize_ok(&mut row, query, &path, paths);
                    return Ok(row);
                }
                IdeOutcome::Stop(failure) => return Err(Exit::Failed(failure)),
                IdeOutcome::Skipped => None,
                IdeOutcome::Fallback(reason) => Some(reason),
            };
            if fell_back.is_some() {
                sources.clear();
            }
            let mut outcome = match exit {
                Exit::Row(failed) if syntax::takes_over(&failed) => {
                    run_syntax(
                        query,
                        &path,
                        paths,
                        sources,
                        cancel,
                        execution_config,
                        response_window,
                        failed,
                    )
                    .await
                }
                other => Err(other),
            };
            if let Some(reason) = fell_back
                && let Ok(row) | Err(Exit::Row(row)) = &mut outcome
            {
                ide::stamp_fell_back(row, &reason);
            }
            outcome
        }
    };
    if let Ok(row) = &mut answered {
        finalize_ok(row, query, &path, paths);
    }
    answered
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache across legacy ladder rungs"
)]
async fn run_legacy_page(
    query: &LspSearchQuery,
    path: String,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    let fell_back = match run_ide(
        query,
        &path,
        None,
        paths,
        sources,
        cancel,
        execution_config,
        response_window,
    )
    .await
    {
        IdeOutcome::Answered(mut row) => {
            finalize_ok(&mut row, query, &path, paths);
            return Ok(row);
        }
        IdeOutcome::Stop(failure) => return Err(Exit::Failed(failure)),
        IdeOutcome::Skipped => None,
        IdeOutcome::Fallback(reason) => Some(reason),
    };
    if fell_back.is_some() {
        sources.clear();
    }
    let mut answered = run_server_with_syntax(
        query,
        &path,
        sources,
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
        fell_back,
    )
    .await;
    if let Ok(row) = &mut answered {
        finalize_ok(row, query, &path, paths);
    }
    answered
}

enum IdeOutcome {
    Answered(Value),
    Skipped,
    Fallback(String),
    Stop(LspFailure),
}

#[expect(
    clippy::too_many_arguments,
    reason = "passes optional pre-resolved workspace and shared SourceCache into the IDE rung"
)]
async fn run_ide(
    query: &LspSearchQuery,
    path: &str,
    workspace: Option<&str>,
    paths: &PathPolicy,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> IdeOutcome {
    match Box::pin(
        (ide::Request {
            query,
            path,
            workspace,
            paths,
            sources,
            cancel,
            execution_config,
            response_window,
        })
        .answer(),
    )
    .await
    {
        Ok(Some(row)) => {
            continuations::pin_provider(continuations::PinnedProvider::Ide);
            IdeOutcome::Answered(row)
        }
        Ok(None) => IdeOutcome::Skipped,
        Err(ide::Fault::Stop(failure)) => IdeOutcome::Stop(failure),
        Err(ide::Fault::Fallback(reason)) => IdeOutcome::Fallback(reason),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache across IDE and server rungs"
)]
async fn run_ide_then_target(
    query: &LspSearchQuery,
    target: Target,
    readiness: octocode_lsp::pool::PoolReadiness,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    let fell_back = match run_ide(
        query,
        &target.path,
        Some(&target.fallback.workspace),
        paths,
        sources,
        cancel,
        execution_config,
        response_window,
    )
    .await
    {
        IdeOutcome::Answered(row) => {
            if readiness == octocode_lsp::pool::PoolReadiness::Cold && !target.root_only {
                prewarm::start_resolved_with_key(
                    pool,
                    execution_config,
                    &target.config,
                    &target.path,
                    target.pool_key.as_ref().map(|key| key.key.as_str()),
                );
            }
            return Ok(row);
        }
        IdeOutcome::Stop(failure) => return Err(Exit::Failed(failure)),
        IdeOutcome::Skipped => None,
        IdeOutcome::Fallback(reason) => Some(reason),
    };
    if fell_back.is_some() {
        sources.clear();
    }
    run_target_with_syntax(
        query,
        target,
        sources,
        false,
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
        fell_back,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache across server and syntax fallback"
)]
async fn run_server_with_syntax(
    query: &LspSearchQuery,
    path: &str,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
    fell_back: Option<String>,
) -> Result<Value, Exit> {
    let served = match discover_server(query, path.to_owned(), paths, execution_config) {
        Ok(target) => {
            run_target_with_notes(
                query,
                target,
                sources,
                false,
                cancel,
                pool,
                paths,
                execution_config,
                response_window,
            )
            .await
        }
        Err(exit) => Err(exit),
    };
    finish_server_outcome(
        served,
        query,
        path,
        paths,
        sources,
        cancel,
        execution_config,
        response_window,
        fell_back,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache and warm-probe flag across server and syntax fallback"
)]
async fn run_target_with_syntax(
    query: &LspSearchQuery,
    target: Target,
    sources: &mut SourceCache<'_>,
    known_warm: bool,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
    fell_back: Option<String>,
) -> Result<Value, Exit> {
    let path = target.path.clone();
    let served = run_target_with_notes(
        query,
        target,
        sources,
        known_warm,
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
    )
    .await;
    finish_server_outcome(
        served,
        query,
        &path,
        paths,
        sources,
        cancel,
        execution_config,
        response_window,
        fell_back,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache into syntax fallback"
)]
async fn finish_server_outcome(
    served: Result<Value, Exit>,
    query: &LspSearchQuery,
    path: &str,
    paths: &PathPolicy,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
    fell_back: Option<String>,
) -> Result<Value, Exit> {
    let mut answered = match served {
        Err(Exit::Row(failed)) if syntax::takes_over(&failed) => {
            sources.clear();
            run_syntax(
                query,
                path,
                paths,
                sources,
                cancel,
                execution_config,
                response_window,
                failed,
            )
            .await
        }
        served => served,
    };
    if let Some(reason) = fell_back
        && let Ok(row) | Err(Exit::Row(row)) = &mut answered
    {
        ide::stamp_fell_back(row, &reason);
    }
    answered
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares one request-scoped SourceCache into the syntax rung"
)]
async fn run_syntax(
    query: &LspSearchQuery,
    path: &str,
    paths: &PathPolicy,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
    failed: Value,
) -> Result<Value, Exit> {
    let discovery = execution_config.discovery_for_request();
    Box::pin(
        (syntax::Request {
            query,
            path,
            paths,
            sources,
            cancel,
            budget: octocode_runtime_base::response::page_windows::page_budget(response_window),
            security: &execution_config.security,
            discovery: &discovery,
        })
        .answer(failed),
    )
    .await
}

/// Run an already-discovered server target and attach any root/config notes.
#[expect(
    clippy::too_many_arguments,
    reason = "forwards shared SourceCache and warm-probe flag into run_target"
)]
async fn run_target_with_notes(
    query: &LspSearchQuery,
    target: Target,
    sources: &mut SourceCache<'_>,
    known_warm: bool,
    cancel: &dyn CancellationCheck,
    pool: &LspClientPool,
    paths: &PathPolicy,
    execution_config: &LspExecutionConfig,
    response_window: Option<usize>,
) -> Result<Value, Exit> {
    let outcome = Box::pin(run_target(
        query,
        &target,
        sources,
        known_warm,
        cancel,
        pool,
        paths,
        execution_config,
        response_window,
    ))
    .await;
    let notes = target
        .root_note
        .into_iter()
        .chain(target.config_notes)
        .collect::<Vec<_>>();
    if notes.is_empty() {
        return outcome;
    }
    match outcome {
        Ok(mut row) => {
            octocode_runtime_base::response::paging::push_warnings(&mut row, notes);
            Ok(row)
        }
        Err(Exit::Row(mut row)) => {
            octocode_runtime_base::response::paging::push_warnings(&mut row, notes);
            Err(Exit::Row(row))
        }
        failed => failed,
    }
}

fn finalize_ok(row: &mut Value, query: &LspSearchQuery, path: &str, paths: &PathPolicy) {
    locations::settle_walk(row, &paths.identity());
    state_file(row, query, path);
}

/// Name the file a row is about where its rows carry no path of their own:
/// an outline or a document's diagnostics once on the row (`path`,
/// canonical as every row's path). A hover is of the row's file too: it
/// states no path of its own.
fn state_file(row: &mut Value, query: &LspSearchQuery, path: &str) {
    if matches!(
        lsp_search_query::op(query),
        Op::DocumentSymbols | Op::Diagnostic
    ) && row.get("status").and_then(Value::as_str) != Some("error")
        && let Some(fields) = row.as_object_mut()
    {
        fields.entry("path").or_insert_with(|| json!(path));
    }
}
