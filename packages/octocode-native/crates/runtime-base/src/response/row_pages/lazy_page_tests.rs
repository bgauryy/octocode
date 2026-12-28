//! Lazy row-page planning tests.

use super::*;
use crate::response::result::PAGES_KEY;
mod delivery;
mod split_pages;
mod split_parts;

/// The tool whose declared collections (`/data/files`,
/// `/data/files/*/matches`, `/data/diagnostics`,
/// `/data/skippedPaths/entries`) the [`envelope`] rows split on.
const TOOL: crate::id::ToolId = crate::id::ToolId::StructureSearch;

fn envelope() -> Map<String, Value> {
    envelope_of(400)
}

/// [`envelope`] with `count` matches in each broad file.
fn envelope_of(count: usize) -> Map<String, Value> {
    let matches = (0..count)
        .map(|line| json!({"line": line, "value": format!("fn item_{line}() {{ \u{1F600} }}")}))
        .collect::<Vec<_>>();
    let huge = json!({"line": 9999, "value": "x".repeat(900)});
    json!({"root": "/repo", "results": [
        {"index": 0, "data": {"files": [{"path": "a.rs", "matches": matches.clone()},
                                        {"path": "b.rs", "matches": [huge]}],
                              "related": [{"kind":"related", "tool": "localSearch", "input": {"queries":[{"path":".","matchString":["sidecar"]}]}}]}},
        {"index": 1, "data": {"content": "small"}},
        {"index": 2, "data": {"files": [{"path": "c.rs", "matches": matches}]}}
    ]})
    .as_object()
    .cloned()
    .expect("object")
}

fn options(length: usize, offset: usize, snapshot: Option<String>) -> ResponsePageOptions {
    ResponsePageOptions {
        response_chars: Some(length),
        response_offset: Some(offset),
        response_snapshot: snapshot,
        paging: true,
        saved: None,
        ..ResponsePageOptions::default()
    }
}

/// Every page of `structured` at `length`, following the continuation.
fn walk(
    structured: &Map<String, Value>,
    length: usize,
) -> Vec<(Map<String, Value>, ResponsePagination)> {
    walk_as(TOOL, structured, length)
}

/// [`walk`] with `tool`'s declared collections.
fn walk_as(
    tool: crate::id::ToolId,
    structured: &Map<String, Value>,
    length: usize,
) -> Vec<(Map<String, Value>, ResponsePagination)> {
    let (_, first) = paginate_rows(
        structured.clone(),
        &options(length, 0, None),
        Vec::new(),
        tool,
    );
    (0..first.total_pages)
        .map(|offset| {
            let request = options(length, offset, Some(first.snapshot.clone()));
            paginate_rows(structured.clone(), &request, Vec::new(), tool)
        })
        .collect()
}

/// (row index, file path, line) of every delivered match.
fn delivered(pages: &[(Map<String, Value>, ResponsePagination)]) -> Vec<(u64, String, u64)> {
    let mut seen = Vec::new();
    for (page, _) in pages {
        for row in page["results"].as_array().expect("rows") {
            // A part continuing a string continues the item that holds it:
            // its first item was delivered by the part before.
            let mut continued = row.pointer("/rowPart/text").is_some();
            for file in row["data"]["files"].as_array().into_iter().flatten() {
                for item in file["matches"].as_array().into_iter().flatten() {
                    if std::mem::take(&mut continued) {
                        continue;
                    }
                    seen.push((
                        row["index"].as_u64().expect("index"),
                        file["path"].as_str().expect("path").to_owned(),
                        item["line"].as_u64().expect("line"),
                    ));
                }
            }
        }
    }
    seen.sort();
    seen
}

/// A graphQuery cycle finding row: `files` module paths, `runtime` runtime
/// cycles of `members` paths each as `evidence.members`, and its edge
/// records as `evidence.witness` and `evidence.suggestedCuts`.
fn cycle_row(cycle: usize, files: usize, runtime: usize, members: usize) -> Value {
    let edges = |kind: &str, count: usize| {
        (0..count)
            .map(|n| {
                json!({"from": format!("c{cycle}/{kind}/from_{n}.ts"),
                           "to": format!("c{cycle}/{kind}/to_{n}.ts"),
                           "edgeKinds": ["static-import"]})
            })
            .collect::<Vec<_>>()
    };
    json!({
        "detector": "cycles",
        "subject": format!("c{cycle}"),
        "evidence": {
            "runtime": runtime > 0,
            "members": (0..runtime)
                .flat_map(|r| (0..members)
                    .map(move |n| format!("packages/c{cycle}/runtime_{r}/member_{n:03}.ts")))
                .collect::<Vec<_>>(),
            "witness": edges("cycle", 4),
            "suggestedCuts": edges("runtime", 7),
        },
        "files": (0..files)
            .map(|n| format!("excalidraw-app/c{cycle}/components/Module_{n:04}.tsx"))
            .collect::<Vec<_>>(),
    })
}

/// Every part of row 0 across `pages`, in order: (rowPart, cycles).
fn row_parts(pages: &[(Map<String, Value>, ResponsePagination)]) -> Vec<(Value, Vec<Value>)> {
    pages
        .iter()
        .flat_map(|(page, _)| page["results"].as_array().cloned().unwrap_or_default())
        .filter(|row| row["index"] == 0)
        .map(|row| {
            let cycles = row["data"]["rows"].as_array().cloned().unwrap_or_default();
            (row["rowPart"].clone(), cycles)
        })
        .collect()
}

/// Whether `cycle` holds evidence of cycle number `id`.
fn is_cycle(cycle: &Value, id: usize) -> bool {
    let text = cycle.to_string();
    text.contains(&format!("/c{id}/"))
}
