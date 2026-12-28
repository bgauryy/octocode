//! Resolved direct heritage edges for the shared bounded hierarchy walker.

use super::anchor::Position;
use super::cancellable;
use super::failure::LspFailure;
use super::file_windows::FileWindows;
use super::heritage;
use super::recovery::{get_counted_locations, get_locations, resolve_definition_chain};
use super::render::uri_to_path;
use super::source::{ConcurrentSources, SourceCache};
use super::walk::{
    Expansion, HierarchyBounds, HierarchySource, HierarchyWalk, NodeKeys, Resume, Walk,
};
use crate::lsp_search::lsp_search_query;
use octocode_contract_types::LspSearchQuery;
use octocode_lsp::client::{LocationRequest, NativeLspClient, SnippetReadPolicy};
use octocode_lsp::types::LspCodeSnippet;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use serde_json::{Value, json};
use tokio::sync::Mutex;

mod edges;

/// One window of implementation candidates, bound to the whole ordered set.
pub(super) struct CandidateWindow {
    pub(super) items: Vec<LspCodeSnippet>,
    pub(super) digest: String,
    pub(super) has_more: bool,
}

impl CandidateWindow {
    pub(super) fn cut(
        query: &LspSearchQuery,
        mut candidates: Vec<LspCodeSnippet>,
        window_size: usize,
    ) -> Option<Self> {
        let position = |item: &LspCodeSnippet| {
            (
                item.range.start.line,
                item.range.start.character,
                item.range.end.line,
                item.range.end.character,
            )
        };
        candidates.sort_by(|a, b| {
            (&a.uri, position(a), &a.content).cmp(&(&b.uri, position(b), &b.content))
        });
        candidates.dedup_by(|a, b| a.uri == b.uri && position(a) == position(b));
        let mut scope = lsp_search_query::to_row(query);
        if let Some(fields) = scope.as_object_mut() {
            for field in ["page", "candidatePage", "snapshot"] {
                fields.remove(field);
            }
        }
        let identity = octocode_engine::digest::canonical_json(
            json!({
                "query": scope,
                "candidates": candidates,
            }),
            octocode_engine::digest::Nulls::Drop,
        );
        let digest = format!(
            "lsp-candidates:{}",
            octocode_runtime_base::digest::json_sha256(&identity)
        );
        let list = FileWindows::new(candidates, window_size.max(1), digest);
        let page = lsp_search_query::candidate_page(query).max(1);
        // A window's first result page carries the candidate digest. Later
        // result pages carry a result snapshot salted with this same digest.
        let entering = page > 1 && lsp_search_query::page(query).unwrap_or(1) == 1;
        let expected = entering.then(|| lsp_search_query::snapshot(query).unwrap_or_default());
        if !list.admits(page, expected) {
            return None;
        }
        let (has_more, digest) = (list.more_after(page), list.digest().to_owned());
        Some(Self {
            items: list.into_window(page),
            digest,
            has_more,
        })
    }
}

/// One file's type parse, made by the first expansion that needs it.
type DocumentCell =
    tokio::sync::OnceCell<std::sync::Arc<octocode_engine::graph::GraphFactsDocument>>;

pub(super) struct Fallback<'a, 'p> {
    client: &'a NativeLspClient,
    sources: ConcurrentSources<'p>,
    snippet_policy: &'a SnippetReadPolicy,
    cancel: &'a dyn CancellationCheck,
    failures: Mutex<Vec<LspFailure>>,
    keys: Mutex<NodeKeys<'p>>,
    bases: Mutex<foldhash::HashMap<String, Vec<Value>>>,
    /// Each file's type parse, once: concurrent expansions of one file wait
    /// for its parse, other files' parses run beside it.
    documents: Mutex<foldhash::HashMap<String, std::sync::Arc<DocumentCell>>>,
    initial: Mutex<Option<(Value, Vec<LspCodeSnippet>)>>,
    /// Nodes other than the anchor with more implementation candidates than
    /// one window, in the order found: each resumes as the anchor of its own
    /// walk, where its candidates page by window.
    candidate_capped: Mutex<Vec<Value>>,
    /// Bases the source names whose declaration lies outside the read
    /// policy (`Send` in the toolchain's `core`), by name once each.
    withheld: Mutex<Vec<String>>,
    /// Implementation candidates that name no declaration: values of the
    /// type (object literals), counted and left out of the subtypes.
    values: Mutex<usize>,
    bounds: HierarchyBounds,
}

impl<'a, 'p> Fallback<'a, 'p> {
    pub(super) fn with_bounds(
        client: &'a NativeLspClient,
        sources: &'a mut SourceCache<'p>,
        snippet_policy: &'a SnippetReadPolicy,
        cancel: &'a dyn CancellationCheck,
        bounds: HierarchyBounds,
    ) -> Self {
        let keys = NodeKeys::new(sources.policy());
        let concurrent = sources.concurrent_view();
        Self {
            client,
            sources: concurrent,
            snippet_policy,
            cancel,
            failures: Mutex::new(Vec::new()),
            keys: Mutex::new(keys),
            bases: Mutex::new(foldhash::HashMap::default()),
            documents: Mutex::new(foldhash::HashMap::default()),
            initial: Mutex::new(None),
            candidate_capped: Mutex::new(Vec::new()),
            withheld: Mutex::new(Vec::new()),
            values: Mutex::new(0),
            bounds,
        }
    }

    /// A relation the source and the server's answers did not establish.
    async fn fail(&self, message: String) {
        self.fail_from(LspFailure::unestablished(message)).await;
    }

    /// A request or parse that failed, kept with its kind: a transient one
    /// makes the row retryable.
    async fn fail_from(&self, failure: LspFailure) {
        self.failures.lock().await.push(failure);
    }

    async fn source(
        &self,
        path: &str,
    ) -> Result<std::sync::Arc<super::source::Source>, LspFailure> {
        let source = self.sources.get(path).await.ok_or_else(|| {
            LspFailure::invalid_query(format!("Authorized type source unavailable: {path}"))
        })?;
        cancellable(
            self.cancel,
            self.client
                .open_document_stamped(path.to_owned(), &source.content, source.stamp),
        )
        .await??;
        Ok(source)
    }

    async fn document(
        &self,
        path: &str,
    ) -> Result<std::sync::Arc<octocode_engine::graph::GraphFactsDocument>, LspFailure> {
        let cell = std::sync::Arc::clone(
            self.documents
                .lock()
                .await
                .entry(path.to_owned())
                .or_default(),
        );
        cell.get_or_try_init(|| async {
            let source = self.source(path).await?;
            let owned_path = path.to_owned();
            let document = super::blocking_cancellable(self.cancel, move |_| {
                heritage::type_document(&source.content, &owned_path)
            })
            .await?
            .ok_or_else(|| LspFailure::invalid_query("Type parsing worker failed"))?
            .map_err(LspFailure::invalid_query)?;
            Ok(document)
        })
        .await
        .cloned()
    }

    async fn node(&self, path: &str, line: u32, character: u32) -> Result<Value, LspFailure> {
        let document = self.document(path).await?;
        heritage::type_node(&document, path, line, character).map_err(LspFailure::invalid_query)
    }

    /// The trait implementation located at `line:character`, if any: the
    /// subtype a Rust server's implementation answer names.
    async fn impl_node(
        &self,
        path: &str,
        line: u32,
        character: u32,
    ) -> Result<Option<Value>, LspFailure> {
        let document = self.document(path).await?;
        Ok(heritage::impl_node(&document, path, line, character))
    }

    async fn resolved_nodes(
        &self,
        path: &str,
        line: u32,
        character: u32,
        candidate: bool,
    ) -> Result<Vec<Value>, LspFailure> {
        match self.node(path, line, character).await {
            Ok(node) => Ok(vec![node]),
            Err(failure) if failure.is_cancelled() => Err(failure),
            Err(_) => {
                self.definitions(path, line, character, None, candidate)
                    .await
            }
        }
    }

    pub(super) async fn run(
        &self,
        anchor: Position<'_>,
        expansion: Expansion,
        depth: u32,
        initial: Option<Vec<LspCodeSnippet>>,
    ) -> Result<HierarchyWalk, LspFailure> {
        let roots = self
            .resolved_nodes(anchor.path, anchor.line, anchor.character, false)
            .await?;
        if let Some(initial) = initial {
            match roots.as_slice() {
                [root] => *self.initial.lock().await = Some((root.clone(), initial)),
                // No declaration resolved: the failure that says why (an
                // unreadable parse, an unanswered definition) is the answer.
                [] => {
                    let failure = self.failures.lock().await.drain(..).next();
                    return Err(failure.unwrap_or_else(|| {
                        LspFailure::unestablished(format!(
                            "No type declaration resolves at {}:{}:{}",
                            anchor.path,
                            anchor.line + 1,
                            anchor.character + 1
                        ))
                    }));
                }
                _ => {
                    return Err(LspFailure::invalid_query(
                        "Cannot assign implementation candidates to an ambiguous type anchor",
                    ));
                }
            }
        }
        let paths = self.sources.policy();
        let mut walk = Walk::with_bounds(paths, &roots, expansion, depth, self.bounds)
            .finish(self, self.cancel)
            .await?;
        walk.failures.extend(self.failures.lock().await.drain(..));
        let withheld = std::mem::take(&mut *self.withheld.lock().await);
        walk.out_of_policy += withheld.len();
        walk.withheld_names.extend(withheld);
        walk.value_candidates = std::mem::take(&mut *self.values.lock().await);
        let capped = std::mem::take(&mut *self.candidate_capped.lock().await);
        self.resume_candidates(&mut walk, capped, depth).await;
        Ok(walk)
    }

    /// Resume each candidate-capped node (`capped`) as the anchor of its own
    /// walk over the levels left below it: re-anchored, its candidates page
    /// by window, so every one is checked. A node already resuming for a
    /// node or fan-out cap is listed once.
    async fn resume_candidates(&self, walk: &mut HierarchyWalk, capped: Vec<Value>, depth: u32) {
        let depth = depth.max(1);
        let mut keys = self.keys.lock().await;
        let mut resuming = walk
            .resumes
            .iter()
            .map(|resume| keys.key(&resume.node))
            .collect::<std::collections::HashSet<_>>();
        for node in capped {
            let key = keys.key(&node);
            // Expanded one level below the edge that reached it; a root
            // expands first.
            let reached = walk
                .edges
                .iter()
                .find(|edge| keys.key(&edge.node) == key)
                .map_or(0, |edge| edge.level);
            walk.candidate_capped.push(
                node.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned(),
            );
            if resuming.insert(key) {
                walk.resumes.push(Resume {
                    node,
                    depth: depth - reached,
                });
            }
        }
    }
}

impl HierarchySource for Fallback<'_, '_> {
    async fn expand(&self, expansion: Expansion, item: Value) -> Result<Value, LspFailure> {
        let result = match expansion {
            Expansion::Supertypes => self.bases(&item).await,
            Expansion::Subtypes => self.subtypes(&item).await,
            _ => Err(LspFailure::invalid_query(
                "The heritage source expands only type hierarchy edges",
            )),
        };
        result.map(|nodes| json!(nodes))
    }
}

fn node_path(node: &Value) -> Result<String, LspFailure> {
    node.get("uri")
        .and_then(Value::as_str)
        .map(uri_to_path)
        .ok_or_else(|| LspFailure::invalid_query("Type declaration has no local URI"))
}

fn node_position(node: &Value) -> Result<(u32, u32), LspFailure> {
    let point = |field: &str| {
        node.pointer(&format!("/selectionRange/start/{field}"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    match (point("line"), point("character")) {
        (Some(line), Some(character)) => Ok((line, character)),
        _ => Err(LspFailure::invalid_query(
            "Type declaration has no exact anchor",
        )),
    }
}

#[cfg(test)]
mod tests;
