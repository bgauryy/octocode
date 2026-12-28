//! Naming callers the server reports too broadly: a whole module split into
//! its innermost functions, a whole class narrowed to the member holding the calls.

use super::HierarchyEdge;
use crate::lsp_search::call_sites::{enclosing_callable, flatten_symbols};
use crate::lsp_search::cancellable;
use crate::lsp_search::failure::LspFailure;
use crate::lsp_search::render::{decode_uri_path, uri_to_path};
use crate::lsp_search::source::SourceCache;
use octocode_engine::symbol_kind;
use octocode_lsp::client::NativeLspClient;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use serde_json::{Value, json};
use std::collections::HashMap;

/// LSP `SymbolKind`s of a whole file or module caller.
const MODULE_KINDS: [u64; 2] = [symbol_kind::FILE as u64, symbol_kind::MODULE as u64];

/// A caller the server reports as a whole module or file (tsserver does for
/// calls inside a top-level callback: `describe(() => …)`, `it(…)`) split
/// into one edge per innermost function symbol of `symbols` (the file's
/// outline) around its call sites, the way reference-derived
/// callers are named. Sites outside every function stay with the module.
/// Any other edge is returned unchanged.
pub(in crate::lsp_search) fn split_module_callers(
    edge: &HierarchyEdge,
    symbols: &Value,
) -> Vec<HierarchyEdge> {
    let unchanged = || HierarchyEdge {
        node: edge.node.clone(),
        parent: edge.parent.clone(),
        level: edge.level,
        sites: edge.sites.clone(),
    };
    if !edge
        .node
        .get("kind")
        .and_then(Value::as_u64)
        .is_some_and(|kind| MODULE_KINDS.contains(&kind))
    {
        return vec![unchanged()];
    }
    let mut flat = Vec::new();
    flatten_symbols(symbols, &mut flat);
    let mut split: Vec<HierarchyEdge> = Vec::new();
    for site in &edge.sites {
        let point = |field: &str| {
            site.pointer(&format!("/start/{field}"))
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0)
        };
        let node = enclosing_callable(&flat, point("line"), point("character")).map_or_else(
            || edge.node.clone(),
            |symbol| {
                // Callback names quote their call (`it("…") callback`);
                // a multi-line template keeps one line.
                let name = symbol["name"].as_str().map_or(Value::Null, |name| {
                    json!(name.split_whitespace().collect::<Vec<_>>().join(" "))
                });
                json!({
                    "name": name,
                    "kind": symbol["kind"],
                    "uri": edge.node.get("uri"),
                    "range": symbol["range"],
                    "selectionRange": symbol["selectionRange"],
                })
            },
        );
        match split.iter_mut().find(|known| {
            known.node.get("selectionRange") == node.get("selectionRange")
                && known.node.get("name") == node.get("name")
        }) {
            Some(known) => known.sites.push(site.clone()),
            None => split.push(HierarchyEdge {
                node,
                parent: edge.parent.clone(),
                level: edge.level,
                sites: vec![site.clone()],
            }),
        }
    }
    if split.is_empty() {
        split.push(unchanged());
    }
    split
}

/// Whether the server's caller item marks a call site instead of the
/// caller's name: its `selectionRange` is one of the edge's call sites
/// (jdtls selects the first call in the caller's body).
fn selects_a_site(edge: &HierarchyEdge) -> bool {
    edge.node
        .get("selectionRange")
        .is_some_and(|selection| edge.sites.contains(selection))
}

/// The caller `node` with its `selectionRange` moved to the name of the
/// innermost callable of `symbols` (the file's `documentSymbol` answer)
/// around its current selection, the call site [`selects_a_site`] found;
/// `None` when no callable holds that site. The rest of the server's item
/// is kept.
fn named_at_declaration(node: &Value, symbols: &Value) -> Option<Value> {
    let start = node.pointer("/selectionRange/start")?;
    let point = |field: &str| {
        start
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    let mut flat = Vec::new();
    flatten_symbols(symbols, &mut flat);
    let symbol = enclosing_callable(&flat, point("line")?, point("character")?)?;
    let mut named = node.clone();
    named["selectionRange"] = symbol["selectionRange"].clone();
    Some(named)
}

/// Whether `edge` is a caller [`name_callers`] renames from its file's
/// outline: a module caller, or one whose item selects a call site.
fn needs_outline(edge: &HierarchyEdge) -> bool {
    !edge.sites.is_empty() && (is_module(edge) || selects_a_site(edge))
}

/// Whether the server reports `edge`'s caller as a whole module or file.
fn is_module(edge: &HierarchyEdge) -> bool {
    edge.node
        .get("kind")
        .and_then(Value::as_u64)
        .is_some_and(|kind| MODULE_KINDS.contains(&kind))
}

/// Callers named from each file's outline (`outlines`, by URI; a file
/// without one keeps the server's items): a module caller split
/// by [`split_module_callers`], and a caller whose item selects a call site
/// instead of its name ([`selects_a_site`]) moved to that name, the same
/// move applied where that caller is another edge's parent (`via`).
pub(in crate::lsp_search) fn name_callers(
    edges: Vec<HierarchyEdge>,
    outlines: &HashMap<String, std::sync::Arc<Value>>,
) -> Vec<HierarchyEdge> {
    let mut named = Vec::with_capacity(edges.len());
    // The server's node → the node named at its declaration.
    let mut renamed: Vec<(Value, Value)> = Vec::new();
    for mut edge in edges {
        let outline = edge
            .node
            .get("uri")
            .and_then(Value::as_str)
            .filter(|_| needs_outline(&edge))
            .and_then(|uri| outlines.get(uri));
        let Some(outline) = outline else {
            named.push(edge);
            continue;
        };
        if is_module(&edge) {
            named.extend(split_module_callers(&edge, outline));
            continue;
        }
        if let Some(node) = named_at_declaration(&edge.node, outline) {
            renamed.push((edge.node.clone(), node.clone()));
            edge.node = node;
        }
        named.push(edge);
    }
    for edge in &mut named {
        if let Some(parent) = edge.parent.as_mut()
            && let Some((_, node)) = renamed.iter().find(|(server, _)| server == parent)
        {
            *parent = node.clone();
        }
    }
    named
}

/// The callables `facts` declares, as the flat symbol list a server's
/// `documentSymbol` answer is read as.
fn callables(facts: &octocode_engine::graph::GraphFactsDocument) -> Value {
    facts
        .declarations
        .iter()
        .filter_map(|declaration| {
            let kind = match declaration.kind.as_str() {
                "constructor" => symbol_kind::CONSTRUCTOR,
                "method" => symbol_kind::METHOD,
                "function" => symbol_kind::FUNCTION,
                _ => return None,
            };
            Some(json!({
                "name": declaration.name,
                "kind": kind,
                "range": declaration.range,
                "selectionRange": declaration.selection_range,
            }))
        })
        .collect()
}

/// The outlines of the files `edges` need one of, by URI, from our own parse
/// (the one `references` names its rows from), and the URIs of the files it
/// does not cover. tsserver lists no symbol of a file it has not opened, so
/// its answer would name a caller by what earlier queries opened.
pub(in crate::lsp_search) async fn parsed_outlines<'e>(
    edges: &'e [HierarchyEdge],
    facts: &mut FileFacts,
    sources: &mut SourceCache<'_>,
) -> (HashMap<String, std::sync::Arc<Value>>, Vec<&'e str>) {
    let mut seen = std::collections::HashSet::new();
    let mut outlines = HashMap::new();
    let mut unparsed = Vec::new();
    for uri in edges
        .iter()
        .filter(|edge| needs_outline(edge))
        .filter_map(|edge| edge.node.get("uri").and_then(Value::as_str))
        .filter(|uri| seen.insert(*uri))
    {
        match facts.of(uri, sources).await {
            Some(parsed) => {
                outlines.insert(uri.to_owned(), std::sync::Arc::new(callables(parsed)));
            }
            None => unparsed.push(uri),
        }
    }
    (outlines, unparsed)
}

/// [`name_callers`] over a walk's incoming edges, from [`parsed_outlines`];
/// the server is asked for the symbols of a file we do not parse (a failed
/// request keeps its items), several files at once when it answers
/// concurrently.
pub(super) async fn name_module_callers(
    client: &NativeLspClient,
    edges: Vec<HierarchyEdge>,
    facts: &mut FileFacts,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<Vec<HierarchyEdge>, LspFailure> {
    cancel.check().map_err(LspFailure::cancelled)?;
    let (mut outlines, uris) = parsed_outlines(&edges, facts, sources).await;
    let width = if client.serves_requests_concurrently() {
        crate::lsp_search::importers::CONCURRENT_FILE_VERIFICATIONS
    } else {
        1
    };
    let found = crate::lsp_search::importers::ordered_concurrently(uris, width, |uri| async move {
        let found = cancellable(cancel, client.get_document_symbols(uri_to_path(uri)))
            .await?
            .unwrap_or_default();
        Ok((uri.to_owned(), found))
    })
    .await?;
    outlines.extend(found);
    Ok(name_callers(edges, &outlines))
}

/// LSP `SymbolKind` of a class.
const CLASS_KIND: u64 = symbol_kind::CLASS as u64;

/// Declarations of the files callers are named in, per walk: each file is
/// read once through the request's policy-checked, bounded source cache,
/// and parsed off the async worker through the shared declarations cache,
/// however many callers it holds.
#[derive(Default)]
pub(in crate::lsp_search) struct FileFacts(
    HashMap<String, Option<std::sync::Arc<octocode_engine::graph::GraphFactsDocument>>>,
);

impl FileFacts {
    /// The declarations of the file at `uri`; `None` for one the policy
    /// refuses, that cannot be read or parsed, or that is over
    /// [`octocode_lsp::MAX_LSP_SOURCE_BYTES`].
    async fn of(
        &mut self,
        uri: &str,
        sources: &mut SourceCache<'_>,
    ) -> Option<&std::sync::Arc<octocode_engine::graph::GraphFactsDocument>> {
        let path = decode_uri_path(uri).ok()?;
        if !self.0.contains_key(&path) {
            let max_bytes =
                octocode_engine::num::saturating_usize(octocode_lsp::MAX_LSP_SOURCE_BYTES);
            let facts = match sources.get(&path).await {
                Some(source) if source.content.len() <= max_bytes => {
                    let file = path.clone();
                    // The parse is shared with outline pages and search hits:
                    // one parse per file version.
                    tokio::task::spawn_blocking(move || {
                        octocode_tools_shared::declarations::file_document(&source.content, &file)
                    })
                    .await
                    .ok()
                    .flatten()
                }
                _ => None,
            };
            self.0.insert(path.clone(), facts);
        }
        self.0.get(&path)?.as_ref()
    }

    /// [`narrowed_class_caller`] of an incoming `edge`; `None` for any other
    /// edge, or a file without declarations ([`Self::of`]).
    pub(in crate::lsp_search) async fn narrow(
        &mut self,
        edge: &HierarchyEdge,
        sources: &mut SourceCache<'_>,
    ) -> Option<Value> {
        if edge.node.get("kind").and_then(Value::as_u64) != Some(CLASS_KIND) {
            return None;
        }
        let facts = self.of(edge.node.get("uri")?.as_str()?, sources).await?;
        narrowed_class_caller(&edge.node, &edge.sites, facts)
    }
}

/// A caller the server reports as a whole class (tsserver does for calls in
/// a constructor or a field initializer) shown as the innermost member that
/// holds every call site, so its range and read lead fit the call. `facts`
/// are the declarations of the class's file. The walk itself keeps the
/// server's item. `None` when nothing narrower holds them.
fn narrowed_class_caller(
    node: &Value,
    sites: &[Value],
    facts: &octocode_engine::graph::GraphFactsDocument,
) -> Option<Value> {
    if node.get("kind").and_then(Value::as_u64) != Some(CLASS_KIND) {
        return None;
    }
    let site_lines = sites
        .iter()
        .filter_map(|site| site.pointer("/start/line").and_then(Value::as_u64))
        .collect::<Vec<_>>();
    let (first, last) = (*site_lines.iter().min()?, *site_lines.iter().max()?);
    let line = |value: &Value, pointer: &str| value.pointer(pointer).and_then(Value::as_u64);
    let class = (
        line(node, "/range/start/line")?,
        line(node, "/range/end/line")?,
    );
    let member = facts
        .declarations
        .iter()
        .filter_map(|declaration| {
            let kind = match declaration.kind.as_str() {
                "constructor" => 9,
                "method" => 6,
                "property" => 7,
                "function" => 12,
                _ => return None,
            };
            let span = (
                u64::from(declaration.range.start.line),
                u64::from(declaration.range.end.line),
            );
            (span != class
                && class.0 <= span.0
                && span.1 <= class.1
                && span.0 <= first
                && last <= span.1)
                .then_some((span.1 - span.0, kind, declaration))
        })
        .min_by_key(|(size, _, _)| *size)?;
    let (_, kind, declaration) = member;
    Some(json!({
        "name": declaration.name,
        "kind": kind,
        "detail": node.get("name"),
        "uri": node.get("uri"),
        "range": declaration.range,
        "selectionRange": declaration.selection_range,
    }))
}
