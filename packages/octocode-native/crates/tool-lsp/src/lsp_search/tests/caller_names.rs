//! Callers named at their declaration when the server's item selects a call
//! site.

use super::*;

/// jdtls selects a caller item at its first call site, not at its name: the
/// row would give the call line as the caller's line (main at 5, declared at
/// 4). The caller is named at the declaration its file's outline gives, and
/// so is the `via` of every edge below it; other callers stay as the server
/// named them.
#[test]
fn a_caller_selected_at_its_call_site_is_named_at_its_declaration() {
    let at = |line: u64, start: u64, end: u64| serde_json::json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}});
    let span = |from: u64, to: u64| serde_json::json!({"start": {"line": from, "character": 4}, "end": {"line": to, "character": 5}});
    let uri = "file:///w/src/main/java/demo/App.java";
    // `main` (lines 3-5, name at 3:23) calls `four` at 4:27.
    let main = serde_json::json!({"name": "main(String[]) : void", "kind": 6, "detail": "demo.App",
        "uri": uri, "range": span(3, 5), "selectionRange": at(4, 27, 33)});
    // `four` (lines 6-8, name at 6:15) calls `two` at 7:15 and 7:23.
    let four = serde_json::json!({"name": "four() : int", "kind": 6, "uri": uri,
        "range": span(6, 8), "selectionRange": at(7, 15, 18)});
    // A caller its server names at its name stays.
    let named = serde_json::json!({"name": "other", "kind": 6, "uri": uri,
        "range": span(10, 12), "selectionRange": at(10, 15, 20)});
    let edges = vec![
        HierarchyEdge {
            node: four.clone(),
            parent: None,
            level: 1,
            sites: vec![at(7, 15, 18), at(7, 23, 26)],
        },
        HierarchyEdge {
            node: main.clone(),
            parent: Some(four.clone()),
            level: 2,
            sites: vec![at(4, 27, 33)],
        },
        HierarchyEdge {
            node: named.clone(),
            parent: None,
            level: 1,
            sites: vec![at(11, 8, 11)],
        },
    ];
    let outline = serde_json::json!([{"name": "App", "kind": 5, "range": span(2, 13), "selectionRange": at(2, 13, 16),
    "children": [
        {"name": "main(String[])", "kind": 6, "range": span(3, 5), "selectionRange": at(3, 23, 27)},
        {"name": "four()", "kind": 6, "range": span(6, 8), "selectionRange": at(6, 15, 19)},
        {"name": "other()", "kind": 6, "range": span(10, 12), "selectionRange": at(10, 15, 20)}
    ]}]);
    let outlines =
        std::collections::HashMap::from([(uri.to_owned(), std::sync::Arc::new(outline))]);
    let renamed = name_callers(edges, &outlines);
    assert_eq!(renamed[0].node["selectionRange"], at(6, 15, 19));
    assert_eq!(
        renamed[0].node["name"], "four() : int",
        "the server's item is kept"
    );
    assert_eq!(renamed[1].node["selectionRange"], at(3, 23, 27));
    assert_eq!(
        renamed[1]
            .parent
            .as_ref()
            .map(|parent| &parent["selectionRange"]),
        Some(&at(6, 15, 19)),
        "the via names the renamed parent"
    );
    assert_eq!(renamed[2].node, named);
    let public = public_edge(Expansion::IncomingCalls, &renamed[1], None);
    assert_eq!(public["from"]["line"], 4, "{public}");
    assert_eq!(public["via"]["line"], 7, "{public}");
    // Without an outline the server's items stay.
    let kept = name_callers(renamed, &std::collections::HashMap::new());
    assert_eq!(kept[1].node["selectionRange"], at(3, 23, 27));
}

/// A module caller's sites are named from our own parse of its file: no
/// server request, so the answer is the same whatever the server has open.
/// A file we do not parse is left for the server.
#[tokio::test(flavor = "current_thread")]
async fn a_module_caller_is_named_by_the_test_that_holds_the_call() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("canonical root");
    let module = |name: &str, sites: &[u64]| {
        let end = serde_json::json!({"line": 9, "character": 0});
        let range = serde_json::json!({"start": {"line": 0, "character": 0}, "end": end});
        HierarchyEdge {
            node: serde_json::json!({"name": name, "kind": 2,
                "uri": format!("file://{}", root.join(name).display()),
                "range": range, "selectionRange": range}),
            parent: None,
            level: 1,
            sites: sites
                .iter()
                .map(|line| serde_json::json!({"start": {"line": line, "character": 4}, "end": {"line": line, "character": 7}}))
                .collect(),
        }
    };
    std::fs::write(
        root.join("add.test.ts"),
        "describe('adding', () => {\n  it('adds two numbers', () => {\n    add(1, 2);\n  });\n  it('adds negatives', () => {\n    add(-1, -2);\n  });\n});\nif (x) add(3, 4);\n",
    )
    .expect("source");
    std::fs::write(root.join("notes.unknown"), "add\n").expect("source");
    let edges = vec![
        module("add.test.ts", &[2, 5, 8]),
        module("notes.unknown", &[0]),
    ];
    let policy = octocode_runtime_base::test_support::workspace_policy(&root);
    let mut sources = crate::lsp_search::source::SourceCache::new(&policy);
    let mut facts = FileFacts::default();
    let (outlines, unparsed) = parsed_outlines(&edges, &mut facts, &mut sources).await;
    assert_eq!(unparsed.len(), 1, "{unparsed:?}");
    assert!(unparsed[0].ends_with("notes.unknown"), "{unparsed:?}");
    let named = name_callers(edges, &outlines)
        .iter()
        .map(|edge| {
            (
                edge.node["name"].as_str().unwrap_or_default().to_owned(),
                edge.sites.len(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        named,
        [
            ("adds two numbers".to_owned(), 1),
            ("adds negatives".to_owned(), 1),
            ("add.test.ts".to_owned(), 1),
            ("notes.unknown".to_owned(), 1),
        ]
    );
}
