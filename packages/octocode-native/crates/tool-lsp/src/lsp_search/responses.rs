//! The source revision each page proves (the anchor text and, for a scoped
//! operation, the scope as of one instant), and the project-load and
//! provider annotations on a result. The scope is walked for a revision
//! only by a page that proves one: a continuation re-proving its first
//! page's, or a page that issues one ([`seal_scope_revision`]); a fresh
//! answer that issues none walks it for nothing.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

use octocode_lsp::client::WatchBatch;

/// Flag a non-error row partial when the open wait that preceded it timed
/// out: the server was still loading the project. The note reads the same on
/// every row so flagged: a notice, said once per response, while each such
/// row keeps its own reason and rerun.
pub(super) fn flag_still_loading(
    result: &mut Value,
    query: &LspSearchQuery,
    readiness: Option<Readiness>,
) {
    if readiness == Some(Readiness::Timeout) && result.get("status") != Some(&"error".into()) {
        let reason = octocode_runtime_base::response::paging::PartialReason::LanguageServerIndexing;
        partial_with_related_rerun(result, query, reason, &[]);
        octocode_runtime_base::response::paging::push_notice(result, still_loading_notice());
    }
}

/// What a row answered while the project was still loading says.
fn still_loading_notice() -> String {
    format!(
        "The language server was still loading the project after {} ms; results may be incomplete.",
        octocode_lsp::client::OPEN_READY_TIMEOUT_MS
    )
}

#[cfg(test)]
mod still_loading_tests;

/// What an answer from a server that loaded its fetched checkout light says.
pub(super) const LIGHT_LOAD_NOTICE: &str = "This fetched checkout was loaded without its dependencies; names defined in other packages may have no location.";

/// Say that the answering server loaded its workspace light
/// ([`LspLanguageServerConfig::light_load`]).
///
/// [`LspLanguageServerConfig::light_load`]: octocode_lsp::types::LspLanguageServerConfig::light_load
pub(super) fn flag_light_load(
    result: &mut Value,
    config: &octocode_lsp::types::LspLanguageServerConfig,
) {
    if config.light_load && result.get("status") != Some(&"error".into()) {
        octocode_runtime_base::response::paging::push_notice(result, LIGHT_LOAD_NOTICE);
    }
}

#[cfg(test)]
mod light_load_tests;

/// Call walks depend on the scope as well as the anchor: a continuation
/// re-proves both. A references page pins the rows it has not yet served
/// instead (`locations::snapshots`), so only the anchor's text and those
/// rows decide whether its walk goes on.
pub(super) const SCOPED_OPERATIONS: [Op; 2] = [Op::Callers, Op::Callees];

/// Separates a scoped revision's instant (Unix nanoseconds) from its digest;
/// an unscoped revision (the anchor digest, hex) never holds it.
const OBSERVED_AT: char = '@';

/// A fresh operation owns its provider answers. The revision only proves
/// whether an issued continuation still describes the same source scope:
/// the anchor digest and, for a scoped operation, the scope fingerprint as
/// of `observed` (none when that walk proved none), with that instant, so a
/// later page observes the scope in the same shape at the same instant.
pub(super) fn response_scope(
    query: &LspSearchQuery,
    content_digest: String,
    observed: SystemTime,
    fingerprint: Option<&str>,
) -> octocode_lsp::client::ResponseScope {
    let generation = if SCOPED_OPERATIONS.contains(&lsp_search_query::op(query)) {
        let nanos = observed
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let digest = fingerprint.map_or(content_digest.clone(), |fingerprint| {
            octocode_engine::digest::sha256(
                format!("{content_digest}\u{0}{fingerprint}").as_bytes(),
            )
        });
        format!("{nanos}{OBSERVED_AT}{digest}")
    } else {
        content_digest
    };
    octocode_lsp::client::ResponseScope {
        generation,
        ..Default::default()
    }
}

pub(super) async fn scope_responses(
    query: &LspSearchQuery,
    scope: &scope::Scope,
    document: Option<&source::Source>,
    cancel: &dyn CancellationCheck,
) -> Result<bool, LspFailure> {
    let Some(document) = document else {
        return Ok(true);
    };
    let digest = octocode_engine::digest::sha256(document.content.as_bytes());
    // A continuation observes the scope as of its first page: the
    // fingerprint digests a recently modified file's content, so observing
    // it at another instant would change the revision of an unchanged scope
    // once that file ages.
    let pinned_observed = octocode_lsp::client::RESPONSE_SCOPE
        .try_with(|scope| observed_at(&scope.borrow().generation))
        .ok()
        .flatten();
    let observed = pinned_observed.unwrap_or_else(SystemTime::now);
    // Only a continuation (a generation that names its instant) re-proves
    // the scope here; a fresh page seals it when it issues one.
    let fingerprint =
        if SCOPED_OPERATIONS.contains(&lsp_search_query::op(query)) && pinned_observed.is_some() {
            scope
                .walked(observed, cancel)
                .await?
                .fingerprint
                .map(|(digest, _)| digest)
        } else {
            None
        };
    let next = response_scope(query, digest, observed, fingerprint.as_deref());
    Ok(octocode_lsp::client::RESPONSE_SCOPE
        .try_with(|scope| {
            let mut scope = scope.borrow_mut();
            if !scope.generation.is_empty() && scope.generation != next.generation {
                return false;
            }
            scope.generation = next.generation;
            true
        })
        .unwrap_or(true))
}

/// A sealed revision no later page can match: the scope changed while the
/// page that sealed it ran, so its rows may not describe the source it pins.
/// A digest is hex, never this.
const UNSETTLED: &str = "unsettled";

/// Pin the revision a fresh page that issues a continuation proves: the
/// anchor text and the scope fingerprint, from the request's one scope walk
/// ([`scope::Scope::walked`]). A walk made before the page's reads (a
/// watching server's) proves it. A walk made now, after them, proves it only
/// if no file it covers was written since `started`, the instant the page
/// began ([`scope::written_since`]); otherwise the revision is
/// [`UNSETTLED`], and the next page answers `staleSnapshot` with its restart
/// lead, the refusal of any changed scope. A file the answer cites that was
/// removed since `started` ([`scope::Scope::cited_removed`]) leaves no
/// stamp, so it unsettles the revision too.
///
/// `answered_from` names the anchor file when the answering engine read its
/// text from `document` itself (the server rung sends that text as
/// `didOpen`/`didChange`, the syntax rung parses it). The revision digests
/// that text, so a write to the anchor is either what the page read or a
/// digest the next page does not match: its write time proves nothing more,
/// and an anchor written just before the page began (inside the settle
/// window, as when a page follows an edit by milliseconds) keeps the
/// continuation.
pub(super) async fn seal_scope_revision(
    query: &LspSearchQuery,
    scope: &scope::Scope,
    document: Option<&source::Source>,
    answered_from: Option<&str>,
    started: SystemTime,
    cancel: &dyn CancellationCheck,
) -> Result<(), LspFailure> {
    let Some(document) = document else {
        return Ok(());
    };
    if !SCOPED_OPERATIONS.contains(&lsp_search_query::op(query)) {
        return Ok(());
    }
    let before_reads = scope.is_walked();
    let walked = scope.walked(SystemTime::now(), cancel).await?;
    let digest = octocode_engine::digest::sha256(document.content.as_bytes());
    let mut sealed = response_scope(
        query,
        digest,
        walked.observed,
        walked
            .fingerprint
            .as_ref()
            .map(|(digest, _)| digest.as_str()),
    );
    let digested = answered_from.map(|path| scope.entry_key(path));
    if !before_reads
        && (walked.fingerprint.as_ref().is_some_and(|(_, entries)| {
            let settle_proved = entries
                .iter()
                .filter(|(path, _)| digested.as_ref() != Some(*path))
                .map(|(_, stamp)| stamp.as_str());
            scope::written_since(settle_proved, started)
        }) || scope.cited_removed(started, cancel).await?)
    {
        let nanos = walked
            .observed
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        sealed.generation = format!("{nanos}{OBSERVED_AT}{UNSETTLED}");
    }
    let _ = octocode_lsp::client::RESPONSE_SCOPE.try_with(|scope| {
        scope.borrow_mut().generation = sealed.generation;
    });
    Ok(())
}

/// The instant a scoped revision observed its scope at; `None` for a
/// fresh request or an unscoped revision (the anchor digest alone).
fn observed_at(generation: &str) -> Option<SystemTime> {
    let (nanos, _) = generation.split_once(OBSERVED_AT)?;
    let nanos = u64::try_from(nanos.parse::<u128>().ok()?).ok()?;
    UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(nanos))
}

/// Disclose an unfinished project load, the inferred-project and compile
/// database context, and the answering provider.
pub(super) fn annotate(
    result: &mut Value,
    query: &LspSearchQuery,
    target: &Target,
    session: &Session,
    scope: &scope::Scope,
    resolved_symbol: Option<Value>,
    stopped: &dyn Fn() -> bool,
) {
    flag_still_loading(result, query, session.open_readiness);
    flag_light_load(result, &session.config);
    server_coverage::flag_server_health(
        result,
        query,
        session.client.health(),
        &target.path,
        scope,
    );
    if let Some(reason) = &session.fell_back_from {
        octocode_runtime_base::response::paging::push_warnings(
            result,
            [format!(
                "The native TypeScript server (tsgo) did not start ({reason}); typescript-language-server (tsserver) answered."
            )],
        );
    }
    if let Some((resident, budget)) = session.pool_over_budget {
        octocode_runtime_base::response::paging::push_warnings(
            result,
            [super::session::disclose_pool_overflow(resident, budget)],
        );
    }
    annotate_target(
        result,
        query,
        target,
        &session.config,
        scope,
        resolved_symbol,
        stopped,
    );
}

/// What [`annotate`] discloses from the target and the configuration of the
/// server that answered (`config`), not from its live session: the
/// inferred-project and compile database context and the answering provider.
/// A saved answer, which no session served, discloses these too
/// ([`super::symbol_cache`]).
pub(super) fn annotate_target(
    result: &mut Value,
    query: &LspSearchQuery,
    target: &Target,
    config: &octocode_lsp::types::LspLanguageServerConfig,
    scope: &scope::Scope,
    resolved_symbol: Option<Value>,
    stopped: &dyn Fn() -> bool,
) {
    let language_id = target.config.language_id.as_deref();
    inferred_project::annotate(result, query, language_id, &target.path, scope);
    inferred_project::compile_database::annotate_compile_database(
        result,
        query,
        &target.config,
        &target.path,
        scope,
    );
    let rust = receipt::RustAnalysis::of(config);
    failure::annotate_empty_includes(result, query, rust, scope.anchor_resolved(), stopped);
    server_coverage::annotate(
        result,
        query,
        language_id,
        server_coverage::Server {
            anchor: &target.path,
            root: &target.config.workspace_root,
        },
        scope,
        rust,
        stopped,
    );
    receipt::attach_provider_context(result, query, &target.uri, resolved_symbol, config);
}

/// Tell a server that registered for `workspace/didChangeWatchedFiles`
/// which scope files changed since this process's last request to it:
/// without a watcher of its own, a file no request opened (a new
/// importer, a deleted module, regenerated output) would never reach its
/// index. The first request records the disk the server initially indexed.
/// Capture and comparison run on blocking workers after taking the client's
/// synchronization lock; a continuation's older observation is not reused.
/// Readers queued for the exact same scope before capture starts may
/// share that proof once the server has been notified successfully.
/// The returned observation proves a page only if captured before its reads;
/// the caller owns that phase. A late registration still synchronizes the server,
/// but its post-read observation cannot bypass the seal's change checks.
/// A server that registers for no file events makes no synchronization walk.
pub(super) async fn sync_watched_files(
    scope: &scope::Scope,
    client: &octocode_lsp::client::NativeLspClient,
    cancel: &dyn CancellationCheck,
    mode: octocode_lsp::client::WatchSync,
) -> Result<Option<scope::Walked>, LspFailure> {
    if !client.watches_files().await {
        return Ok(None);
    }
    // Every waiter leaves behind any earlier proof. Only the leader
    // checks the disk, and only after it has acquired the watch lock.
    observation::begin_capture();
    let batch = (mode == octocode_lsp::client::WatchSync::BeforeRead)
        .then(|| client.watch_queue().join(scope.walk_inputs()));
    cancellable(cancel, async {
        let sync = capture_watched_files(scope, client, cancel, mode, batch.as_deref());
        match &batch {
            // A dropped or failed leader leaves the cell uninitialized.
            // Each remaining waiter can retry with its own cancellation.
            Some(batch) => batch.committed.get_or_try_init(|| sync).await.cloned(),
            None => sync.await,
        }
    })
    .await?
}

async fn capture_watched_files(
    scope: &scope::Scope,
    client: &octocode_lsp::client::NativeLspClient,
    cancel: &dyn CancellationCheck,
    mode: octocode_lsp::client::WatchSync,
    batch: Option<&WatchBatch>,
) -> Result<Option<scope::Walked>, LspFailure> {
    let mut captured = None;
    client
        .sync_watched_files(mode, |previous| {
            if let Some(batch) = batch {
                batch.close();
            }
            let captured = &mut captured;
            async move {
                // Always capture after acquiring the client's sync lock, never
                // reuse a continuation's cached historical observation.
                let observed = SystemTime::now();
                let Some(fingerprint) = scope.walk_fingerprint(observed, cancel).await? else {
                    cancel.check().map_err(LspFailure::cancelled)?;
                    return Err(watched_snapshot_failed());
                };
                // The fingerprint's entries are shared, not copied: a capture
                // whose digest the stored snapshot came from is not compared.
                let (digest, entries) =
                    (fingerprint.0.clone(), std::sync::Arc::clone(&fingerprint.1));
                let root = std::path::PathBuf::from(&scope.root);
                let covered = scope.fingerprint_roots();
                let update = blocking_cancellable(cancel, move |stopped| {
                    octocode_lsp::client::WatchedFileUpdate::of_shared_capture(
                        &root,
                        &covered,
                        previous.as_deref(),
                        entries,
                        &digest,
                        |relative, before, after| {
                            scope::same_file(&root.join(relative), before, after, stopped)
                        },
                    )
                })
                .await?
                .ok_or_else(watched_snapshot_failed)??;
                cancel.check().map_err(LspFailure::cancelled)?;
                *captured = Some(scope::Walked {
                    observed,
                    fingerprint: Some(fingerprint),
                });
                Ok::<_, LspFailure>(update)
            }
        })
        .await?;
    cancel.check().map_err(LspFailure::cancelled)?;
    Ok(captured)
}

fn watched_snapshot_failed() -> LspFailure {
    LspFailure {
        code: ErrorCode::DocumentSyncFailed,
        message: "Could not establish a complete source snapshot for language-server file events. A source or directory could not be read consistently. Retry when the source files are stable and readable.".to_owned(),
        retryable: true,
        lexical_fallback: false,
    }
}

#[cfg(test)]
mod tests;
