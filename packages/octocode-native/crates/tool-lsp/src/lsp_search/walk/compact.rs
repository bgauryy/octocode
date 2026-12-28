//! Call edges compacted to per-file call rows, and the page sizes they print as.

use crate::lsp_search::locations::salted_items_payload;
use crate::lsp_search::lsp_search_query;
use crate::lsp_search::render::uri_to_path;
use octocode_contract_types::LspSearchQuery;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Internal key of a compacted outgoing call: the file its sites lie in.
pub(super) const CALLER_PATH: &str = "callerPath";

/// The file a hierarchy node or `via` names.
fn node_path(node: &Value) -> String {
    node.get("path")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| node.get("uri").and_then(Value::as_str).map(uri_to_path))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// `target` as the response spells row paths: relative to the workspace
/// root when inside it, absolute otherwise.
fn display_path(paths: &PathPolicy, target: &str) -> String {
    paths
        .workspace_relative(target)
        .unwrap_or_else(|| target.to_owned())
}

/// Declaration words a signature detail may repeat around the name.
const DETAIL_KEYWORDS: &[&str] = &[
    "pub", "crate", "super", "async", "unsafe", "const", "extern", "static", "fn", "function",
    "def", "func", "export", "default",
];

/// Whether a call-hierarchy `detail` says more than the row already does:
/// a container name, parameters, or a return type. A detail that is only
/// the name, its kind, declaration words (`fn walk()`) and where the node is
/// (gopls: `github.com/org/mod/storage • file.go`) adds nothing: the row's
/// `path` states the place.
fn detail_adds(detail: &str, node: &Value) -> bool {
    let name = node
        .get("symbolName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or_default();
    let file = node_path(node);
    let file_name = std::path::Path::new(&file)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    detail
        .split_whitespace()
        .filter(|word| !names_a_place(word, file_name))
        .flat_map(|word| word.split(|c: char| !octocode_engine::text::is_ident_char(c)))
        .filter(|token| !token.is_empty())
        .any(|token| token != name && token != kind && !DETAIL_KEYWORDS.contains(&token))
}

/// Whether a detail word only says where a node is: the name of the file it
/// is declared in, or a package or file path (a word whose parts `/`
/// separates, with none of a signature's punctuation).
fn names_a_place(word: &str, file_name: &str) -> bool {
    (!file_name.is_empty() && word == file_name)
        || (word.contains('/') && !word.contains(['(', ')', '<', '>', ':', ',']))
}

/// A page of call edges (`callers`, `callees`, any depth) as per-file rows
/// `{path, matches: [call row]}`, filed under the file the call sites lie in
/// A call row is `{symbolName, kind, line, endLine?, path?, sites,
/// detail?, via?, source?}`: for `callers` the caller declared in that file,
/// for `callees` the callee called from it (the anchor, or the `via` node).
/// `line`–`endLine` is the declaration's range from its name line (a
/// `line` for the next hop); `path` names the declaration's file when it
/// differs from the row's; `sites` are the 1-based call sites in the row's
/// file. An edge below level 1 names its parent as `via: {symbolName, line}`
/// (with `path` when another listed node shares that name and line) and
/// its `level`. A
/// caller recovered from references carries its label as `source`. `all` is
/// every edge of the walk (not only this page), for that disambiguation.
pub(in crate::lsp_search) fn compact_calls(row: &mut Value, all: &[Value], paths: &PathPolicy) {
    let Some(items) = row.pointer("/matches").and_then(Value::as_array) else {
        return;
    };
    if items.is_empty() || items.iter().any(|item| call_node(item).is_none()) {
        return;
    }
    let declared = declaring_files(all.iter().chain(items));
    let mut files: Vec<(CallGroup, serde_json::Map<String, Value>)> = Vec::new();
    for item in items {
        let Some((group, call)) = filed_call(item, &declared, paths) else {
            continue;
        };
        // One entry per (direction, file).
        let index = match files.iter().position(|(seen, _)| *seen == group) {
            Some(index) => index,
            None => {
                let mut entry = serde_json::Map::new();
                entry.insert("path".into(), json!(group.1));
                entry.insert("matches".into(), json!([]));
                files.push((group, entry));
                files.len() - 1
            }
        };
        if let Some(calls) = files[index]
            .1
            .get_mut("matches")
            .and_then(Value::as_array_mut)
        {
            calls.push(call);
        }
    }
    if let Some(payload) = row.as_object_mut() {
        payload.remove("matches");
        payload.insert(
            "files".into(),
            Value::Array(
                files
                    .into_iter()
                    .map(|(_, entry)| Value::Object(entry))
                    .collect(),
            ),
        );
    }
}

/// A compact file entry's identity: direction key and file.
type CallGroup = (&'static str, String);

/// The file entry a call item is filed under and its call row (see
/// [`compact_calls`]); `None` for an item that is not a call edge.
fn filed_call(
    item: &Value,
    declared: &HashMap<(String, u64), HashSet<String>>,
    paths: &PathPolicy,
) -> Option<(CallGroup, Value)> {
    let (key, node) = call_node(item)?;
    let declared_in = node_path(node);
    // Call sites lie in the caller: the listed node for incoming calls,
    // the expanded node for outgoing ones.
    let path = match key {
        "to" => item
            .get(CALLER_PATH)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| item.get("via").filter(|via| via.is_object()).map(node_path))
            .unwrap_or_else(|| declared_in.clone()),
        _ => declared_in.clone(),
    };
    let sites = call_sites(item);
    let call = call_row(node, item, &sites, (&path, &declared_in), declared, paths);
    Some(((key, path), call))
}

/// The node of each call edge on `row`'s page (`matches`: `from`, `to` and
/// the `via` parent) whose hierarchy item spans only its name line (clangd's
/// index and gopls name a caller by its name range) given the end line of
/// the declaration its file declares by that name on that line
/// ([`state_end_lines`](crate::lsp_search::locations::state_end_lines)),
/// before the page is compacted to call rows.
pub(in crate::lsp_search) async fn state_call_end_lines(
    row: &mut Value,
    sources: &mut crate::lsp_search::source::SourceCache<'_>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) {
    let Some(items) = row.get_mut("matches").and_then(Value::as_array_mut) else {
        return;
    };
    let mut nodes = Vec::new();
    for (at, item) in items.iter().enumerate() {
        for key in ["from", "to", "via"] {
            if let Some(node) = item.get(key).filter(|node| node.get("endLine").is_none()) {
                nodes.push(((at, key), node.clone()));
            }
        }
    }
    if nodes.is_empty() {
        return;
    }
    let (places, mut rows): (Vec<_>, Vec<_>) = nodes.into_iter().unzip();
    crate::lsp_search::locations::state_end_lines(&mut rows, sources, cancel).await;
    for ((at, key), node) in places.into_iter().zip(rows) {
        if let Some(end) = node.get("endLine") {
            items[at][key]["endLine"] = end.clone();
        }
    }
}

/// One page of hierarchy `items` (see [`salted_items_payload`]), call
/// edges compacted to per-file call rows (see [`compact_calls`]). A page is
/// cut on what its rows print as, so it fills `budget`.
pub(in crate::lsp_search) fn call_items_payload(
    query: &LspSearchQuery,
    items: &[Value],
    salt: Option<&str>,
    budget: usize,
    paths: &PathPolicy,
) -> Value {
    let mut row = call_items_page(query, items, salt, budget, paths);
    compact_calls(&mut row, items, paths);
    row
}

/// The page [`call_items_payload`] compacts: its edges under `matches`, cut
/// on what their compact rows print as.
pub(in crate::lsp_search) fn call_items_page(
    query: &LspSearchQuery,
    items: &[Value],
    salt: Option<&str>,
    budget: usize,
    paths: &PathPolicy,
) -> Value {
    let (sizes, reserve) = compact_call_sizes(items, paths);
    // A page that opens inside a file's run of calls repeats its file entry,
    // which the sizes charge only to the run's first call.
    salted_items_payload(
        query,
        lsp_search_query::operation(query),
        json!(items),
        salt,
        budget.saturating_sub(reserve).max(1),
        |_| sizes,
    )
}

/// Characters each call edge costs a page as the compact row it prints as:
/// its call row, plus its file entry when the edge before it is filed
/// elsewhere; and the largest file entry. Items that are not all call
/// edges print as themselves.
fn compact_call_sizes(items: &[Value], paths: &PathPolicy) -> (Vec<usize>, usize) {
    if items.iter().any(|item| call_node(item).is_none()) {
        return (crate::lsp_search::render::plain_sizes(items), 0);
    }
    let declared = declaring_files(items.iter());
    let mut previous: Option<CallGroup> = None;
    let mut largest = 0;
    let sizes = items
        .iter()
        .map(|item| {
            let Some((group, call)) = filed_call(item, &declared, paths) else {
                return octocode_engine::json_size::utf16_units(item).unwrap_or(0) + 1;
            };
            let entry =
                octocode_engine::json_size::utf16_units(&json!({"path": group.1, "matches": []}))
                    .unwrap_or(0)
                    + 1;
            largest = largest.max(entry);
            let opens = previous.as_ref() != Some(&group);
            previous = Some(group);
            let shown = octocode_runtime_base::response::symbol_outline::hit_text(&call)
                .map(Value::String)
                .unwrap_or(call);
            octocode_engine::json_size::utf16_units(&shown).unwrap_or(0)
                + 1
                + if opens { entry } else { 0 }
        })
        .collect();
    (sizes, largest)
}

/// The direction key (`from` or `to`) and node of a call item.
fn call_node(item: &Value) -> Option<(&'static str, &Value)> {
    ["from", "to"].into_iter().find_map(|key| {
        item.get(key)
            .filter(|node| node.is_object())
            .map(|node| (key, node))
    })
}

/// Files declaring each listed (name, line), over the whole walk.
fn declaring_files<'a>(
    items: impl Iterator<Item = &'a Value>,
) -> HashMap<(String, u64), HashSet<String>> {
    let mut declared: HashMap<(String, u64), HashSet<String>> = HashMap::new();
    for item in items {
        if let Some((_, node)) = call_node(item)
            && let (Some(name), Some(line)) = (
                node.get("symbolName").and_then(Value::as_str),
                node.get("line").and_then(Value::as_u64),
            )
        {
            declared
                .entry((name.to_owned(), line))
                .or_default()
                .insert(node_path(node));
        }
    }
    declared
}

/// One call site of an item: its one-based `line` and `column`, and the
/// declaration it reaches the anchor through ([`crate::lsp_search::through`]).
type CallSite<'a> = (u64, Option<u64>, Option<&'a Value>);

/// The call sites of an item.
fn call_sites(item: &Value) -> Vec<CallSite<'_>> {
    item.get("fromRanges")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|range| {
            let line = range.get("line")?.as_u64()?;
            let column = range.get("column").and_then(Value::as_u64);
            Some((line, column, range.get("through")))
        })
        .collect()
}

/// One call row filed under `path` (see [`compact_calls`]).
fn call_row(
    node: &Value,
    item: &Value,
    sites: &[CallSite<'_>],
    (path, declared_in): (&str, &str),
    declared: &HashMap<(String, u64), HashSet<String>>,
    paths: &PathPolicy,
) -> Value {
    let name = node
        .get("symbolName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("symbol");
    let mut row = serde_json::Map::new();
    // A module or file "caller" is top-level code, named by its file: that
    // name anchors no lspSearch call, so the row carries no `symbolName`.
    if !matches!(kind, "module" | "file") {
        row.insert("symbolName".into(), json!(name));
    }
    row.insert("kind".into(), json!(kind));
    // Every call row states its declaration's span, one line included: the
    // span is what names it a declaration row and not a hit, and its
    // `endLine` is the end of the read that shows it.
    if let Some(start) = node.get("line").and_then(Value::as_u64) {
        row.insert("line".into(), json!(start));
        let end = node.get("endLine").and_then(Value::as_u64).unwrap_or(start);
        row.insert("endLine".into(), json!(end.max(start)));
    }
    // A callee declared in another file names it, so its range is a
    // `line` there.
    if declared_in != path {
        row.insert("path".into(), json!(display_path(paths, declared_in)));
    }
    row.insert(
        "sites".into(),
        Value::Array(
            sites
                .iter()
                .map(|(line, column, through)| {
                    let mut site = json!({"line": line});
                    if let Some(column) = column {
                        site["column"] = json!(column);
                    }
                    if let Some(through) = through {
                        site["through"] = (*through).clone();
                    }
                    site
                })
                .collect(),
        ),
    );
    // A container name (`App`) always helps; a signature only tells apart
    // listed nodes that share a name (the read lead shows it otherwise).
    let shared_name = declared
        .iter()
        .filter(|((listed, _), _)| listed == name)
        .map(|(_, files)| files.len())
        .sum::<usize>()
        > 1;
    let written = node
        .get("detail")
        .and_then(Value::as_str)
        .filter(|detail| detail_adds(detail, node))
        .filter(|detail| shared_name || !detail.contains('('));
    let signature = node
        .get(super::public::SIGNATURE)
        .and_then(Value::as_str)
        .filter(|_| shared_name);
    if let Some(detail) = super::public::signed_detail(written, signature) {
        // One line per call row: a multi-line signature's whitespace runs
        // collapse to single spaces.
        row.insert(
            "detail".into(),
            json!(detail.split_whitespace().collect::<Vec<_>>().join(" ")),
        );
    }
    if let Some(via) = item.get("via").filter(|via| via.is_object()) {
        let via_name = via
            .get("symbolName")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let line = via.get("line").and_then(Value::as_u64).unwrap_or(0);
        let mut public = json!({"symbolName": via_name, "line": line});
        let ambiguous = declared
            .get(&(via_name.to_owned(), line))
            .is_some_and(|files| files.len() > 1);
        if ambiguous {
            public["path"] = json!(display_path(paths, &node_path(via)));
        }
        row.insert("via".into(), public);
        // A row below the first level states how deep it lies.
        if let Some(level) = item.get("level").filter(|level| level.as_u64() > Some(1)) {
            row.insert("level".into(), level.clone());
        }
    }
    if let Some(label) = item.get("source").and_then(Value::as_str) {
        row.insert("source".into(), json!(label));
    }
    Value::Object(row)
}
