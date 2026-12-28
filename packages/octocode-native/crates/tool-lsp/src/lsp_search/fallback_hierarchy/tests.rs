use super::super::walk::MAX_HIERARCHY_NODES;
use super::super::{LspSearchQuery, locations};
use super::*;
use octocode_test_support::json_fixture;

fn candidates() -> Vec<LspCodeSnippet> {
    (0..MAX_HIERARCHY_NODES + 3)
        .map(|line| {
            serde_json::from_value(json!({
                "uri": "file:///workspace/types.ts",
                "range": {"start":{"line":line,"character":13},"end":{"line":line,"character":21}},
                "value": format!("export class Child{line} extends Base {{}}"),
            }))
            .expect("snippet")
        })
        .collect()
}

fn query() -> LspSearchQuery {
    serde_json::from_value(json_fixture(
        r#"{
            "operation": "subtypes",
            "path": "/workspace/types.ts",
            "line": 1,
            "symbolName": "Base"
        }"#,
    ))
    .expect("query")
}

#[test]
fn candidate_windows_reject_mutation_and_preserve_stable_order() {
    let query = query();
    let first =
        CandidateWindow::cut(&query, candidates(), MAX_HIERARCHY_NODES).expect("first window");
    assert_eq!(first.items.len(), MAX_HIERARCHY_NODES);
    assert!(first.has_more);
    let mut next = lsp_search_query::to_row(&query);
    next["candidatePage"] = json!(2);
    next["snapshot"] = json!(first.digest);
    let next: LspSearchQuery = serde_json::from_value(next).expect("next window");
    let mut reordered = candidates();
    reordered.reverse();
    // Duplicate provider locations must not shift the candidate boundary.
    reordered.push(reordered[0].clone());
    let second =
        CandidateWindow::cut(&next, reordered, MAX_HIERARCHY_NODES).expect("same candidates");
    assert_eq!(second.items.len(), 3);
    assert_eq!(
        second.items[0].range.start.line as usize,
        MAX_HIERARCHY_NODES
    );
    assert!(!second.has_more);
    let mut removed = candidates();
    removed.remove(0);
    assert!(CandidateWindow::cut(&next, removed, MAX_HIERARCHY_NODES).is_none());
    let mut changed = candidates();
    changed[0].content.push_str(" // changed");
    assert!(CandidateWindow::cut(&next, changed, MAX_HIERARCHY_NODES).is_none());
    let mut missing = lsp_search_query::to_row(&next);
    missing
        .as_object_mut()
        .expect("query object")
        .remove("snapshot");
    assert!(
        CandidateWindow::cut(
            &serde_json::from_value(missing).expect("query"),
            candidates(),
            MAX_HIERARCHY_NODES,
        )
        .is_none()
    );
}

#[test]
fn candidate_mutation_stales_later_result_pages_even_when_rows_disappear() {
    let query = query();
    let window = CandidateWindow::cut(&query, candidates(), MAX_HIERARCHY_NODES).expect("window");
    let items = json!([{"name":"first", "value":"a".repeat(1000)},{"name":"second", "value":"b".repeat(1000)}]);
    let first = super::super::failure::with_next(
        &query,
        locations::salted_items_payload(
            &query,
            "subtypes",
            items.clone(),
            Some(&window.digest),
            1400,
            super::super::render::plain_sizes,
        ),
    );
    let next: LspSearchQuery =
        serde_json::from_value(first["next"]["nextPage"]["input"]["queries"][0].clone())
            .expect("next result page");
    let stable = locations::salted_items_payload(
        &next,
        "subtypes",
        items.clone(),
        Some(&window.digest),
        1400,
        super::super::render::plain_sizes,
    );
    assert!(stable.get("errorCode").is_none(), "{stable}");
    let mut changed = candidates();
    changed.remove(0);
    let changed = CandidateWindow::cut(&next, changed, MAX_HIERARCHY_NODES)
        .expect("digest checked by result pagination");
    for rows in [items, json!([])] {
        let stale = locations::salted_items_payload(
            &next,
            "subtypes",
            rows,
            Some(&changed.digest),
            1400,
            super::super::render::plain_sizes,
        );
        assert_eq!(stale["errorCode"], "staleSnapshot", "{stale}");
        octocode_runtime_base::test_support::checks::related_call(&stale, "lspSearch", |_| true);
    }
}
