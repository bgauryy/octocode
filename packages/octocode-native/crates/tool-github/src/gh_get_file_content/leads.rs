//! The runnable next steps of a GitHub file read: its own pages rewritten
//! from the shared localFetch read, and the leads of a match that found
//! nothing.
use super::access;
use octocode_contract_types::{GhGetFileContentQuery, LocalFetchQuery};
pub use octocode_tools_shared::source_view::local_fetch_query;
use serde_json::{Value, json};

use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, query_row};

/// The runnable next steps of a match that found nothing: the file's symbols
/// outline when its language has one (the name may be a declaration the
/// literal spells differently), and, for a read at the default branch, a
/// ghSearchCode of the repository for the literals (they may live in another
/// file; code search indexes only the default branch, so a pinned ref gets
/// no such lead). History leads are not offered: agents followed none.
/// A regex has no literal to search. `outline`: the outline is not offered
/// yet (the shared miss offers it as its `read` when it can).
pub(super) fn empty_match_leads(
    query: &GhGetFileContentQuery,
    local: &LocalFetchQuery,
    outline: bool,
) -> Vec<(&'static str, Value)> {
    let literals = local_fetch_query::match_strings(local);
    let Some(first) = literals.first().map(|first| first.trim()) else {
        return Vec::new();
    };
    if local_fetch_query::is_regex(local) || first.is_empty() {
        return Vec::new();
    }
    let (owner, repo) = (access::owner(query), access::repo(query));
    let reference = access::reference(query);
    let mut leads = Vec::new();
    if outline && has_outline(access::path(query)) {
        let mut symbols = json!({
            "owner": owner, "repo": repo, "path": access::path(query), "view": "symbols"
        });
        if let Some(reference) = reference {
            symbols["ref"] = json!(reference);
        }
        leads.push((
            "readSymbols",
            Continuation::related(ToolId::GhGetFileContent, symbols).build(),
        ));
    }
    if reference.is_none() {
        // Preserve alternatives even for one literal. In keywords a leading
        // NOT can turn that literal into a repository-wide exclusion.
        let code = json!({"owner": owner, "repo": repo, "matchString": literals});
        let tool = ToolId::GhSearchCode;
        if octocode_runtime_base::contracts::validate_query(tool.as_str(), code.clone()).is_ok() {
            leads.push(("findCode", Continuation::related(tool, code).build()));
        }
    }
    leads
}

/// Whether the file's language (by extension) has a symbols outline.
fn has_outline(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            octocode_syntax::signatures::languages::find_entry(&extension.to_ascii_lowercase())
                .is_some()
        })
}

/// The runnable repair of a `ranges` read whose every range starts past the
/// end of `text`: the same read of the file's last window, as wide as the
/// widest requested range and no wider than its last page, at the read
/// commit. `None` when any range reaches into the file (that read is
/// served, clamped) or the file has no line.
pub(super) fn last_window_repair(
    query: &GhGetFileContentQuery,
    local: &LocalFetchQuery,
    text: &str,
    sha: &str,
) -> Option<Value> {
    use octocode_tools_shared::source_view::pagination;
    let total_lines = text.lines().count();
    let page_lines = pagination::tail_page_lines(
        text.as_bytes(),
        total_lines,
        pagination::line_page_bytes(None),
    );
    let (start, end) = local_fetch_query::last_window_span(local, total_lines, page_lines)?;
    let mut row = query_row(query, &[]);
    row["ref"] = json!(sha);
    row["ranges"] = json!([{"startLine":start,"endLine":end}]);
    Some(Continuation::related(ToolId::GhGetFileContent, row).build())
}

/// One localFetch continuation row as the same read of the GitHub file at
/// `resolved_ref`, preserving the shared reader's canonical view, ranges,
/// matcher and saved `readProgress`. A whole-source recovery keeps the
/// corresponding whole-source reader variant.
fn github_row(
    query: &mut serde_json::Map<String, Value>,
    source: &GhGetFileContentQuery,
    resolved_ref: &str,
) {
    query.insert(
        "owner".into(),
        Value::String(access::owner(source).to_owned()),
    );
    query.insert(
        "repo".into(),
        Value::String(access::repo(source).to_owned()),
    );
    query.insert("ref".into(), Value::String(resolved_ref.to_owned()));
    query.remove("snapshot");
    // The read states the view it ran in (the runtime stated the minify
    // setting's on a row that left it out), so its continuations carry it.
}

pub(super) fn rewrite_continuations(
    result: &mut octocode_tools_shared::source_view::LocalFetchResult,
    source: &GhGetFileContentQuery,
    resolved_ref: &str,
) -> Option<Value> {
    let next = result.next.take()?;
    let span_count = next.read_spans.len();
    let mut value = serde_json::to_value(next).ok()?;
    let Value::Object(object) = &mut value else {
        return None;
    };
    // Each localFetch call becomes the same read of the GitHub file. A lead
    // to another local tool (the miss's `findText` localSearch of the
    // file's directory) has no GitHub form here and is dropped; the GitHub
    // miss adds its own repository-level lead.
    object.retain(|_, continuation| continuation["tool"] == ToolId::LocalFetch.as_str());
    batch_remainders(object, span_count);
    for continuation in object.values_mut() {
        let Some(rows) = continuation
            .pointer_mut("/input/queries")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            github_row(row, source, resolved_ref);
        }
        let input = continuation["input"].take();
        let call = if continuation["kind"] == "continue" {
            Continuation::continued_input(ToolId::GhGetFileContent, input)
        } else {
            let related = Continuation::related_input(ToolId::GhGetFileContent, input);
            // A read the row needs stays needed: the response stage keeps
            // only those on an evidence row.
            if continuation[octocode_runtime_base::response::result::REQUIRED_KEY] == true {
                related.required()
            } else {
                related
            }
        };
        *continuation = call.build();
    }
    (!object.is_empty()).then_some(value)
}

/// Pack disjoint, saved declaration reads into fewer cursors. Keep their
/// numeric order (the inner block first), separate progress and selection.
/// An index's related reads are independent options, never batched here.
fn batch_remainders(calls: &mut serde_json::Map<String, Value>, count: usize) {
    use octocode_runtime_base::id::numbered;
    if count < 2 {
        return;
    }
    let names: Vec<_> = (0..count).map(|i| numbered("readSpans", i)).collect();
    if !names.iter().all(|name| {
        calls.get(name).is_some_and(|call| {
            call["kind"] == "continue"
                && call["input"]["queries"]
                    .as_array()
                    .is_some_and(|rows| rows.len() == 1)
        })
    }) {
        return;
    }
    let limit = octocode_runtime_base::contracts::batch_limit(ToolId::GhGetFileContent)
        .unwrap_or(count)
        .max(1);
    for (index, group) in names.chunks(limit).enumerate() {
        let mut batch = calls.remove(&group[0]).unwrap_or_default();
        let mut rows = vec![batch["input"]["queries"][0].take()];
        for name in &group[1..] {
            if let Some(mut call) = calls.remove(name) {
                rows.push(call["input"]["queries"][0].take());
            }
        }
        batch["input"]["queries"] = Value::Array(rows);
        calls.insert(names[index].clone(), batch);
    }
}

#[cfg(test)]
mod tests;
