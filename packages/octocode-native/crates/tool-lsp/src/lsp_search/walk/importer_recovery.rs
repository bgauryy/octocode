//! Importer recovery of an incoming walk: verify the importer window the
//! server's answer misses, root the walk at its call sites, and derive callers
//! from its references.

use super::bfs::Walk;
use super::caller_names::FileFacts;
use super::own_calls::OwnCalls;
use super::public::public_edge;
use super::{Expansion, HierarchyEdge};
use crate::lsp_search::anchor::Position;
use crate::lsp_search::call_sites::callers_from_references;
use crate::lsp_search::cancellable;
use crate::lsp_search::failure::{LspFailure, RequestFailures};
use crate::lsp_search::importers::{
    Anchor, CONCURRENT_FILE_VERIFICATIONS, ImporterSearch, Importers, SiteProof, WindowRequest,
    ordered_concurrently, verified_anchors,
};
use crate::lsp_search::render::items;
use crate::lsp_search::scope::Scope;
use crate::lsp_search::source::{PathGate, SourceCache};
use octocode_lsp::client::{NativeLspClient, SnippetReadPolicy};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Label for caller edges derived from verified importer references.
pub(super) const RECOVERED_FROM_REFERENCES: &str = "recoveredFromReferences";

/// Call-hierarchy items prepared at verified importer call sites (TS/JS
/// recovery); an item prepared there resolves in the importer's program.
/// A server that pipelines requests is asked for several at once; the roots
/// keep call-site order. A call site that fails to prepare is recorded in
/// `failures`.
async fn importer_roots(
    client: &NativeLspClient,
    paths: &PathPolicy,
    importers: &Importers,
    cancel: &dyn CancellationCheck,
    failures: &mut RequestFailures,
) -> Result<Vec<Value>, LspFailure> {
    let prepare = |anchor: &Anchor| {
        let request =
            client.prepare_call_hierarchy(anchor.path.clone(), anchor.line, anchor.character);
        async move { cancellable(cancel, request).await }
    };
    let sites = importers.call_sites();
    let answers = if client.serves_requests_concurrently() {
        ordered_concurrently(sites, CONCURRENT_FILE_VERIFICATIONS, prepare).await?
    } else {
        let mut answers = Vec::with_capacity(sites.len());
        for anchor in sites {
            answers.push(prepare(anchor).await?);
        }
        answers
    };
    let mut roots = Vec::new();
    let mut gate = PathGate::new(paths);
    for answer in answers {
        match answer {
            Ok(more) => roots.extend(items(&more).iter().filter(|root| gate.item(root)).cloned()),
            Err(error) => failures.record_engine(&error)?,
        }
    }
    Ok(roots)
}

/// Importer recovery for an incoming walk: the symbol whose importers are
/// verified, the policy for the snippets the checks read, and the importer
/// window to verify.
pub(in crate::lsp_search) struct ImporterRecovery<'a> {
    pub(in crate::lsp_search) symbol: String,
    pub(in crate::lsp_search) snippet_policy: &'a SnippetReadPolicy,
    pub(in crate::lsp_search) window: WindowRequest<'a>,
    pub(in crate::lsp_search) proof: SiteProof,
}

/// Importer recovery of one incoming walk (see [`hierarchy`](super::hierarchy)).
pub(super) struct IncomingRecovery<'r, 'a> {
    pub(super) anchor: Position<'a>,
    /// The anchor's own call-hierarchy items.
    pub(super) roots: &'a [Value],
    pub(super) scope: &'a Scope,
    pub(super) recovery: &'r ImporterRecovery<'a>,
    pub(super) depth: u32,
    /// [`NativeLspClient::documents_sent`] before the anchor's own level 1
    /// was asked.
    pub(super) sent_before: u64,
}

/// What importer recovery added to an incoming walk.
pub(super) struct Recovered {
    pub(super) importers: Importers,
    /// The anchor's file and every file its own walk answered at level 1.
    pub(super) answered: HashSet<String>,
    /// Caller rows derived from the importers' references.
    pub(super) items: Vec<Value>,
    /// The importers' uses that are no call.
    pub(super) values: Vec<crate::lsp_search::through::Site>,
    /// Importer requests the server did not answer.
    pub(super) failures: RequestFailures,
}

impl IncomingRecovery<'_, '_> {
    /// Verify the importer window the walk's level-1 answer does not cover,
    /// root `walk` at the importers' call sites too, and derive callers from
    /// their references. `None` when the window's snapshot is stale.
    pub(super) async fn run<'p>(
        &self,
        client: &NativeLspClient,
        source: &OwnCalls<'_>,
        sources: &mut SourceCache<'p>,
        cancel: &dyn CancellationCheck,
        walk: &mut Walk<'p>,
        file_facts: &mut FileFacts,
    ) -> Result<Option<Recovered>, LspFailure> {
        let paths = sources.policy();
        let mut answered = walk.answered_files();
        answered.insert(crate::lsp_search::scope::canonical_uri(self.anchor.path));
        let importers = verified_anchors(
            client,
            sources,
            self.recovery.snippet_policy,
            cancel,
            ImporterSearch {
                symbol: &self.recovery.symbol,
                scope: self.scope,
                declaration: self.anchor,
                known_files: &answered,
                window: self.recovery.window,
                proof: self.recovery.proof,
                reads_imports: self.recovery.proof == SiteProof::DefinitionChain,
            },
        )
        .await?;
        if importers.stale {
            return Ok(None);
        }
        let mut importers = importers;
        // Callers must not depend on what the server had loaded: once this
        // request opened files, the anchor's level 1 is asked again, so a
        // first call lists what its identical repeat would. Its importer
        // anchors in files that answer then covers are the server's own.
        if self.recovery.proof == SiteProof::DefinitionChain
            && self.recovery.window.page <= 1
            && client.documents_sent() != self.sent_before
        {
            // Asked of the server again, not read from this response's
            // recorded answers, and prepared again: an item prepared before
            // the opens can stand for the projects the server held then.
            let mut gate = PathGate::new(paths);
            octocode_lsp::client::asked_again(async {
                let prepared = cancellable(
                    cancel,
                    client.prepare_call_hierarchy(
                        self.anchor.path.to_owned(),
                        self.anchor.line,
                        self.anchor.character,
                    ),
                )
                .await?
                .map(|prepared| {
                    items(&prepared)
                        .iter()
                        .filter(|root| gate.item(root))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
                let roots = if prepared.is_empty() {
                    self.roots
                } else {
                    &prepared
                };
                walk.reask_roots(source, roots, cancel).await
            })
            .await?;
            let covered = walk.answered_files();
            importers.anchors.retain(|anchor| {
                !covered.contains(&crate::lsp_search::scope::canonical(&anchor.path))
            });
            answered.extend(covered);
        }
        let mut foreign = importers
            .window
            .iter()
            .flat_map(|window| window.foreign().cloned())
            .collect::<HashSet<_>>();
        // The anchor's direct sites belong to the first window. Before
        // replacing its walk, retain their exact lines for the gap check:
        // another use in the same file can still be missing.
        if self.recovery.window.page > 1 {
            self.scope.answer_lines(
                true,
                walk.first_level_sites().filter_map(|(uri, range)| {
                    let site = crate::lsp_search::through::raw_site(uri, range)?;
                    Some((site.path, site.line))
                }),
            );
        }
        match self.recovery.proof {
            // A later importer page leaves out the anchor's answer (listed on
            // importer page 1): walk from this window's importer roots only.
            SiteProof::DefinitionChain if self.recovery.window.page > 1 => {
                foreign.extend(answered.iter().cloned());
                *walk = Walk::with_bounds(
                    paths,
                    &[],
                    Expansion::IncomingCalls,
                    self.depth,
                    walk.bounds(),
                );
            }
            SiteProof::DefinitionChain => {}
            // An index-backed answer holds every file opened so far, on any
            // page: each page keeps its own window, and the first page the
            // anchor's file and the files no window names.
            SiteProof::AnchorReferences => {
                if self.recovery.window.page > 1 {
                    let own = importers
                        .window
                        .as_ref()
                        .map(|window| window.files().into_iter().collect::<HashSet<_>>())
                        .unwrap_or_default();
                    foreign.extend(answered.iter().filter(|file| !own.contains(*file)).cloned());
                }
                *walk = Walk::with_bounds(
                    paths,
                    &[],
                    Expansion::IncomingCalls,
                    self.depth,
                    walk.bounds(),
                );
            }
        }
        let mut failures = RequestFailures::default();
        let extra = match self.recovery.proof {
            SiteProof::DefinitionChain => {
                importer_roots(client, paths, &importers, cancel, &mut failures).await?
            }
            // The index holds the window before the walk starts, so the anchor's
            // own items answer for it; an item prepared at a call site is another
            // root of the same symbol (clangd prepares the definition from a call
            // and the declaration from a header).
            SiteProof::AnchorReferences => self.roots.to_vec(),
        };
        walk.add_roots(source, extra, foreign, cancel).await?;
        // Reference-derived callers fill in only files the server's call
        // hierarchy did not answer for at level 1.
        let mut skip = walk.answered_files();
        skip.extend(answered.iter().cloned());
        let (derived, values) =
            callers_from_references(client, sources, cancel, &importers, &skip, &mut failures)
                .await?;
        let derived = derived
            .into_iter()
            .map(|(node, sites)| json!({"from": node, "fromRanges": sites}))
            .collect();
        let mut items = Vec::new();
        for mut call in source.own(&Value::Null, derived).await? {
            let edge = HierarchyEdge {
                node: call["from"].take(),
                parent: None,
                level: 1,
                sites: crate::lsp_search::render::into_items(call["fromRanges"].take()),
            };
            let narrowed = file_facts.narrow(&edge, sources).await;
            let mut item = public_edge(Expansion::IncomingCalls, &edge, narrowed.as_ref());
            item["source"] = json!(RECOVERED_FROM_REFERENCES);
            items.push(item);
        }
        Ok(Some(Recovered {
            importers,
            answered,
            items,
            values,
            failures,
        }))
    }
}
