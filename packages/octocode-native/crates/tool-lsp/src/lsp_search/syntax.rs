//! The syntax rung of the resolution ladder ([`super::ladder::run_page`]):
//! when no language server was found or started for a file with a grammar,
//! every operation answers from tree-sitter facts (declarations, calls,
//! heritage clauses, error lines) and the scope's text scan, matched by
//! name and unverified. Rows are shaped and paged by the same payload
//! builders as server answers, then labelled `level: syntax`, `source:
//! native-graph-facts`, partial (`serverUnanswered`), with the server's
//! failure, its install hint and the text-search leads of the failed row.
//!
//! Diagnostics are the parse's error line spans (`error_lines` of the graph
//! facts: each run of lines the recovered parse skipped, whole lines from
//! column 0), one `severity: error`, `source: tree-sitter` row per span, not
//! one row per tree-sitter `ERROR` or `MISSING` node.
use super::level::{Level, install_hint};
use super::locations::{items_payload, locations, public_hover, public_workspace_symbol};
use super::scope::Scope;
use super::*;
use octocode_lsp::types::LspCodeSnippet;
use std::collections::BTreeSet;

mod callable;
mod expansion;
mod facts;
mod hierarchy;
pub(super) use callable::non_callable;
use facts::File;

/// Whether the syntax rung answers for `failed`:
/// - `ServerUnavailable` (no server found, start failed, repo toolchain refused)
/// - `CapabilityUnavailable` (server lacks the requested provider, e.g. `pylsp`)
/// - `MissingConfiguration` (no compile database / project config)
/// - `ServerCrashed` (server exited or hit memory cap)
/// - `Timeout` or `still_indexing` (`category == "languageServerIndexing"`)
/// - `Policy` ONLY for fetched-code roots (`FETCHED_CODE_REFUSAL`)
///
/// NEVER takes over on `Cancelled`, `InvalidInput`, `WorkspaceRootInvalid`,
/// `FileTooLarge`, `BinaryFileUnsupported`, `FileReadFailed`, `NotFound`, or
/// general `PathPolicy` denials.
pub(super) fn takes_over(failed: &Value) -> bool {
    if failed.get("category").and_then(Value::as_str) == Some("languageServerIndexing") {
        return true;
    }
    let Some(code) = failed.get("errorCode") else {
        return false;
    };
    if *code == json!(ErrorCode::ServerUnavailable)
        || *code == json!(ErrorCode::CapabilityUnavailable)
        || *code == json!(ErrorCode::MissingConfiguration)
        || *code == json!(ErrorCode::ServerCrashed)
        || *code == json!(ErrorCode::Timeout)
    {
        return true;
    }
    *code == json!(ErrorCode::Policy)
        && failed.get("error").and_then(Value::as_str)
            == Some(octocode_lsp::config::FETCHED_CODE_REFUSAL)
}

/// One request the server rung could not answer.
pub(super) struct Request<'a, 'p> {
    pub(super) query: &'a LspSearchQuery,
    pub(super) path: &'a str,
    pub(super) paths: &'a PathPolicy,
    pub(super) sources: &'a mut SourceCache<'p>,
    pub(super) cancel: &'a dyn CancellationCheck,
    pub(super) budget: usize,
    pub(super) security: &'a octocode_runtime_base::security::ContentSecurity,
    /// The request's language server discovery, which roots the anchor's project.
    pub(super) discovery: &'a std::sync::Arc<octocode_lsp::config::LspDiscoveryOptions>,
}

/// The anchor file and the scope the syntax answer reads.
struct Site {
    file: File,
    document: std::sync::Arc<source::Source>,
    scope: Scope,
    line: u32,
    resolved_symbol: Option<Value>,
    warning: Option<String>,
    related: Vec<Value>,
}

impl Request<'_, '_> {
    /// The syntax row for `failed`, or `failed` itself (the text rung) when
    /// the file has no grammar or the request names a directory.
    ///
    /// This rung proves the revision a continuation pins, as the server and
    /// IDE rungs do: a later page re-derives the answer from the source, and
    /// a scope that changed since the first page answers `staleSnapshot`.
    pub(super) async fn answer(mut self, failed: Value) -> Result<Value, Exit> {
        // Before any read of the request's sources: a file written after it
        // may be read by this page before the write.
        let started = octocode_engine::stamp::settle_clock();
        let Some(site) = self.site().await else {
            return Err(Exit::Row(failed));
        };
        let query = self.query;
        if !scope_responses(query, &site.scope, Some(&site.document), self.cancel).await? {
            return Ok(locations::snapshot_changed(query));
        }
        let mut row = self.row(&site).await?;
        if let Some(symbol) = site.resolved_symbol
            && row.get("status").and_then(Value::as_str) != Some("empty")
            && row.get("status").and_then(Value::as_str) != Some("error")
        {
            row["resolvedSymbol"] = symbol;
        }
        let mut row = label(row, &failed);
        super::anchor::Anchor::disclose(&mut row, site.warning, site.related);
        let mut row = with_next(query, row);
        continuations::pin_provider(continuations::PinnedProvider::Syntax);
        if lsp_search_query::snapshot(query).is_none()
            && continuations::declares_continuation(&mut row)?
        {
            // The syntax answer parsed this very text.
            seal_scope_revision(
                query,
                &site.scope,
                Some(&site.document),
                Some(&site.file.path),
                started,
                self.cancel,
            )
            .await?;
        }
        Ok(row)
    }

    async fn site(&mut self) -> Option<Site> {
        let probe_path = if Path::new(self.path).is_dir() {
            if lsp_search_query::op(self.query) != Op::WorkspaceSymbol {
                return None;
            }
            let workspace = lsp_search_query::workspace_root(self.query).unwrap_or(self.path);
            octocode_lsp::config::directory_representative(self.path, workspace)?
        } else {
            self.path.to_owned()
        };
        let document = if let Some(cached) = self.sources.cached(&probe_path) {
            cached
        } else {
            let read = read_bounded_source_async(probe_path.clone().into())
                .await
                .ok()?;
            self.sources.insert(&probe_path, read)
        };
        let file = File {
            path: probe_path.clone(),
            uri: octocode_lsp::uri::path_to_uri(&probe_path).ok()?,
            content: document.content.clone(),
            language_id: octocode_lsp::config::detect_language_id(&probe_path),
        };
        file.outline()?;
        let anchor =
            anchor::resolve_anchor(self.query, &file.path, &file.uri, Some(&file.content)).ok()?;
        let (workspace, _) =
            resolve_workspace(self.query, self.path, self.paths, self.discovery).ok()?;
        let scope = Scope::resolve(
            &probe_path,
            &workspace,
            lsp_search_query::workspace_root(self.query),
            self.paths,
            file.language_id.as_deref(),
            self.discovery,
        );
        scope.anchor_site(&probe_path, anchor.line, anchor.character);
        scope.asks(
            scope::Question::of(lsp_search_query::op(self.query)).at_anchor(
                &probe_path,
                Some(&file.content),
                (anchor.line, anchor.character),
                lsp_search_query::symbol_name(self.query).unwrap_or_default(),
            ),
        );
        Some(Site {
            file,
            document,
            scope,
            line: anchor.line,
            resolved_symbol: anchor.resolved_symbol,
            warning: anchor.warning,
            related: anchor.related,
        })
    }

    /// The files of the scope that spell `name`, the anchor file among them.
    async fn spelling(&self, site: &Site, name: &str) -> Result<BTreeSet<String>, Exit> {
        let name = site.file.canonical_name(name);
        let mut files = site
            .scope
            .text_files(name, self.paths, self.cancel)
            .await?
            .map(|files| (*files).clone())
            .unwrap_or_default();
        files.insert(site.file.path.clone());
        Ok(files)
    }

    /// `work` off the async workers, stopped with the request.
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> T + Send + 'static,
    ) -> Result<T, Exit> {
        blocking_cancellable(self.cancel, work)
            .await?
            .ok_or_else(|| {
                Exit::Failed(LspFailure::unestablished(
                    "The tree-sitter scan stopped before it finished.",
                ))
            })
    }

    async fn row(&mut self, site: &Site) -> Result<Value, Exit> {
        let query = self.query;
        let name = lsp_search_query::symbol_name(query)
            .unwrap_or_default()
            .to_owned();
        let op = lsp_search_query::op(query);
        match op {
            Op::DocumentSymbols => {
                let outline = site
                    .file
                    .outline()
                    .map_or(Value::Null, |o| facts::outline(&o));
                Ok(items_payload(
                    query,
                    "documentSymbols",
                    outline,
                    self.budget,
                ))
            }
            Op::Diagnostic => {
                let errors = site
                    .file
                    .facts()
                    .map_or(json!([]), |f| facts::syntax_errors(&f));
                let items = super::ops::diagnostic_items(Some(errors));
                Ok(items_payload(query, "diagnostics", items, self.budget))
            }
            Op::Hover => Ok(self.hover(site, &name)),
            Op::WorkspaceSymbol => {
                let wanted = lsp_search_query::symbol_fuzzy(query)
                    .unwrap_or_default()
                    .to_owned();
                let files = self.spelling(site, &wanted).await?;
                let (symbols, _) = self
                    .blocking(move |stopped| facts::symbols(&files, &wanted, stopped))
                    .await?;
                let symbols = symbols
                    .iter()
                    .map(public_workspace_symbol)
                    .collect::<Vec<_>>();
                Ok(items_payload(query, "symbols", json!(symbols), self.budget))
            }
            Op::Definition | Op::TypeDefinition | Op::References | Op::Implementation => {
                let files = self.spelling(site, &name).await?;
                let searched = name.clone();
                let (found, unread) = self
                    .blocking(move |stopped| match op {
                        Op::References => facts::occurrences(&files, &name, stopped),
                        Op::Implementation => heritage::scan_subtypes(&files, &name, stopped),
                        _ => facts::declared(&files, &name, stopped),
                    })
                    .await?;
                let mut row = self.locations(op, found).await?;
                if !unread.is_empty() {
                    let warnings = unread.iter().map(|path| format!(
                        "Syntax scan unread source: {path}. Its code occurrences could not be established; the related text search reads it."
                    )).collect::<Vec<_>>();
                    octocode_runtime_base::response::paging::mark_partial(
                        &mut row,
                        octocode_runtime_base::response::paging::PartialReason::ServerUnanswered,
                        &warnings,
                    );
                    // The scan read none of these files: the row needs
                    // the text search that does.
                    for files in unread.chunks(super::failure::LISTED_TEXT_FILES) {
                        if let Some(lead) = super::failure::text_search_lead(
                            &searched,
                            &site.scope.root,
                            &[],
                            Some(files),
                        ) {
                            octocode_runtime_base::response::result::attach_related(
                                &mut row,
                                lead.required().build(),
                            );
                        }
                    }
                }
                Ok(row)
            }
            Op::Callers | Op::Callees | Op::Supertypes | Op::Subtypes => {
                self.hierarchy(site, op, &name).await
            }
        }
    }

    /// Location rows of `found`; references rows carry each site's `role`, as
    /// a server's do, so the declaration occurrence reads `declaration`, and
    /// `includeDeclaration: false` leaves those rows out, as a server does.
    async fn locations(&mut self, op: Op, found: Vec<LspCodeSnippet>) -> Result<Value, Exit> {
        let provider = receipt::provider_for_operation(op.name()).unwrap_or_default();
        let mut found = found
            .into_iter()
            .map(|snippet| serde_json::to_value(snippet).unwrap_or(Value::Null))
            .collect::<Vec<_>>();
        if op == Op::References {
            super::roles::assign_roles(&mut found, self.sources, self.cancel, None).await?;
            if lsp_search_query::include_declaration(self.query) == Some(false) {
                found.retain(|row| row["role"] != "declaration");
            }
        }
        Ok(locations(
            self.query,
            self.sources,
            op.name(),
            provider,
            found,
            self.budget,
            self.security,
            self.cancel,
        )
        .await)
    }

    /// The anchor declaration's heading: its first line.
    fn hover(&self, site: &Site, name: &str) -> Value {
        let declaration = hierarchy::anchor_declaration(&site.file, name, site.line);
        let Some(range) = declaration
            .as_ref()
            .map(|found| found.node["range"].clone())
        else {
            return failure::no_answer(
                self.query,
                "noHover",
                "No declaration of this name holds the anchor line.",
            );
        };
        let line = range
            .pointer("/start/line")
            .and_then(Value::as_u64)
            .and_then(|line| usize::try_from(line).ok())
            .unwrap_or(0);
        let heading = site
            .file
            .content
            .lines()
            .nth(line)
            .unwrap_or_default()
            .trim();
        json!({
            "lsp": {"serverAvailable": false},
            "operation": "hover",
            "hover": public_hover(json!({
                "contents": {"kind": "plaintext", "value": heading},
                "range": range,
            })),
        })
    }
}

/// Choose the cause-specific `PartialReason` for a syntax takeover row so
/// downstream consumers (such as `octocode-graph`'s `SYSTEMIC` detector) can
/// distinguish transient indexing (`languageServerIndexing`) and missing
/// compile databases (`noCompileDatabase`) from hard server failures
/// (`serverUnanswered`).
fn partial_reason_for(failed: &Value) -> octocode_runtime_base::response::paging::PartialReason {
    use octocode_runtime_base::response::paging::PartialReason;
    let is_indexing = failed.get("category").and_then(Value::as_str)
        == Some("languageServerIndexing")
        || failed
            .get("partialReasons")
            .and_then(Value::as_array)
            .is_some_and(|reasons| {
                reasons
                    .iter()
                    .any(|reason| reason.as_str() == Some("languageServerIndexing"))
            });
    if is_indexing {
        return PartialReason::LanguageServerIndexing;
    }
    if failed.get("errorCode") == Some(&json!(ErrorCode::MissingConfiguration)) {
        return PartialReason::NoCompileDatabase;
    }
    if failed.get("errorCode") == Some(&json!(ErrorCode::Timeout)) {
        return PartialReason::Deadline;
    }
    PartialReason::ServerUnanswered
}

/// `row` labelled as the syntax rung's answer to the request `failed`
/// could not get from a server: level, source and what the server rung
/// said, partial with the cause-specific `PartialReason` and start failure
/// (and install hint) as its warning, and the failed row's leads. A
/// stale-snapshot row passes unchanged.
fn label(mut row: Value, failed: &Value) -> Value {
    let Some(fields) = row.as_object_mut() else {
        return row;
    };
    if !fields.contains_key("lsp") {
        return row;
    }
    let reason = failed
        .get("error")
        .or_else(|| failed.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let receipt = failed.pointer("/lsp/receipt");
    let mut lsp = json!({
        "serverAvailable": false,
        "level": Level::Syntax.name(),
        "source": "native-graph-facts",
        "fellBackFrom": {"level": Level::Server.name(), "reason": reason},
    });
    if let Some(receipt) = receipt {
        lsp["receipt"] = receipt.clone();
    }
    fields.insert("lsp".into(), lsp);
    if let Some(path) = failed.get("path") {
        fields.entry("path").or_insert_with(|| path.clone());
    }
    let partial_reason = partial_reason_for(failed);
    // The failure is stated once, at `lsp.fellBackFrom.reason`.
    let mut warnings = vec![
        "No language server answered (the failure is at lsp.fellBackFrom.reason); these rows are tree-sitter declarations and name matches, unverified.".to_owned(),
    ];
    if let Some(carried) = failed.get("warnings").and_then(Value::as_array) {
        for warning in carried {
            if let Some(text) = warning.as_str()
                && !warnings.iter().any(|existing| existing == text)
            {
                warnings.push(text.to_owned());
            }
        }
    }
    if failed.get("errorCode") == Some(&json!(ErrorCode::ServerUnavailable))
        && !matches!(
            partial_reason,
            octocode_runtime_base::response::paging::PartialReason::LanguageServerIndexing
        )
        && let Some(hint) = install_hint(receipt, reason)
        && !warnings.contains(&hint)
    {
        warnings.push(hint);
    }
    octocode_runtime_base::response::paging::mark_partial(&mut row, partial_reason, &warnings);
    for lead in failed
        .get("related")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        octocode_runtime_base::response::result::attach_related(
            &mut row,
            octocode_runtime_base::response::result::required_call(lead.clone()),
        );
    }
    row
}

#[cfg(test)]
mod tests;
