use super::*;
use octocode_test_support::json_fixture;
use octocode_tools_shared::source_view::{FetchCall, LocalFetchResult, NextCalls, ReadStatus};

fn read(fields: Value) -> FetchCall {
    let mut row = json_fixture(r#"{"path": "README.md"}"#);
    for (key, value) in fields.as_object().into_iter().flatten() {
        row[key] = value.clone();
    }
    FetchCall::continued(serde_json::from_value(row).expect("read"))
}

/// A miss at the default branch leads to a code search of the repository
/// for the literal; a miss at a pinned ref gets none, since code search
/// indexes only the default branch. No miss offers history leads.
#[test]
fn empty_match_searches_code_only_at_the_default_branch() {
    let local: LocalFetchQuery = serde_json::from_value(json_fixture(
        r#"{"path": "README.md", "matchString": ["missing literal"]}"#,
    ))
    .expect("local query");
    for reference in [
        None,
        Some("main"),
        Some("0123456789abcdef0123456789abcdef01234567"),
    ] {
        let mut row =
            json!({"owner":"o", "repo":"r", "path":"README.md", "matchString":["missing literal"]});
        if let Some(reference) = reference {
            row["ref"] = json!(reference);
        }
        let source: GhGetFileContentQuery = serde_json::from_value(row).expect("query");
        let leads = empty_match_leads(&source, &local, true);
        let names: Vec<&str> = leads.iter().map(|(name, _)| *name).collect();
        assert!(
            !names.contains(&"listCommits") && !names.contains(&"findPullRequest"),
            "{names:?}"
        );
        let code = leads.iter().find(|(name, _)| *name == "findCode");
        match reference {
            None => {
                let code = &code.expect("code").1;
                assert_eq!(code["kind"], "related");
                let code_query = &code["input"]["queries"][0];
                assert_eq!(code_query["matchString"], json!(["missing literal"]));
                assert!(code_query.get("ref").is_none(), "{code}");
            }
            Some(_) => assert!(code.is_none(), "{reference:?}: {names:?}"),
        }
    }
}

/// A file read treats each entry as an alternative, even when it would
/// spell an exclusion in a code search's keywords.
#[test]
fn a_miss_keeps_all_literals_as_search_alternatives() {
    for terms in [json!(["NOT deprecated"]), json!(["old_name", "new_name"])] {
        let local: LocalFetchQuery =
            serde_json::from_value(json!({"path":"a.rs","matchString":terms})).unwrap();
        let source: GhGetFileContentQuery = serde_json::from_value(
            json!({"owner":"o","repo":"r","path":"a.rs","matchString":terms}),
        )
        .unwrap();
        let leads = empty_match_leads(&source, &local, false);
        let search = &leads
            .iter()
            .find(|(name, _)| *name == "findCode")
            .unwrap()
            .1;
        let input = &search["input"];
        assert_eq!(
            input,
            &json!({"queries":[{"owner":"o","repo":"r","matchString":terms}]})
        );
        octocode_runtime_base::contracts::validate("ghSearchCode", input.clone()).unwrap();
    }
}

/// The whole-source recovery of a whole read keeps that scope
/// on GitHub; range and saved-progress reads retain their bounds, and
/// the unknown-units replay stays a GitHub read.
#[test]
fn a_whole_view_lead_keeps_full_content_and_every_row_is_rewritten() {
    let source: GhGetFileContentQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "o", "repo": "r", "path": "README.md"}"#,
    ))
    .expect("query");
    let mut result = LocalFetchResult::blank(ReadStatus::Success);
    result.next = Some(NextCalls {
        unfiltered: Some(read(json!({}))),
        unfiltered_unknown: Some(read(json_fixture(
            r#"{"ranges": [{"startLine": 3, "endLine": 4}]}"#,
        ))),
        continue_window: Some(read(json_fixture(
            r#"{"readProgress": {"offset": 50, "unit": "lines"}}"#,
        ))),
        ..NextCalls::default()
    });
    let next = rewrite_continuations(&mut result, &source, "abc123").expect("next");
    let whole = &next["unfiltered"];
    assert_eq!(whole["tool"], "ghGetFileContent");
    assert_eq!(
        octocode_tools_shared::test_support::read_view(
            ToolId::GhGetFileContent,
            &whole["input"]["queries"][0]
        ),
        // The read left `view` out: its lead does too, so the smart default
        // serves it: a whole-file read is `auto`, whose candidate is compact.
        octocode_contract_types::ReadView::Compact
    );
    let window = &next["nextPage"]["input"]["queries"][0];
    assert_eq!(window["readProgress"]["offset"], 50);
    let unknown = &next["unfilteredUnknown"]["input"]["queries"][0];
    assert!(unknown["owner"] == "o" && unknown["ref"] == "abc123");
}

/// A related read the row needs (the whole line a long-line match page
/// left out) stays needed on GitHub: the response stage keeps only needed
/// leads on an evidence row, so an unmarked one would vanish and leave the
/// row's warning naming a read it does not carry.
#[test]
fn a_needed_read_stays_needed_on_github() {
    let source: GhGetFileContentQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "o", "repo": "r", "path": "lib.min.js"}"#,
    ))
    .expect("query");
    let line: LocalFetchQuery = serde_json::from_value(json_fixture(
        r#"{"path": "lib.min.js", "ranges": [{"startLine": 6, "endLine": 6}]}"#,
    ))
    .expect("line read");
    let mut result = LocalFetchResult::blank(ReadStatus::Success);
    result.next = Some(NextCalls {
        read: Some(FetchCall::needed(line.clone())),
        read_spans: [1, 2]
            .map(|n| FetchCall::needed(read(json!({"ranges":[{"startLine":n,"endLine":n}]})).query))
            .into(),
        ignore_case: Some(FetchCall::related(line)),
        ..NextCalls::default()
    });
    let next = rewrite_continuations(&mut result, &source, "abc123").expect("next");
    let marked =
        |name: &str| next[name][octocode_runtime_base::response::result::REQUIRED_KEY] == true;
    assert_eq!(next["read"]["tool"], "ghGetFileContent", "{next}");
    assert!(marked("read"), "{next}");
    assert!(!marked("ignoreCase"), "{next}");
    // Unlike saved work, each index lead can be followed on its own.
    for name in ["readSpans", "readSpans2"] {
        assert!(marked(name));
        assert_eq!(next[name]["kind"], "related");
        assert_eq!(next[name]["input"]["queries"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn saved_spans_batch_in_declaration_order_without_losing_a_line() {
    let limit = octocode_runtime_base::contracts::batch_limit(ToolId::GhGetFileContent).unwrap();
    let source: GhGetFileContentQuery =
        serde_json::from_value(json!({"owner":"o","repo":"r","path":"README.md"})).unwrap();
    let mut result = LocalFetchResult::blank(ReadStatus::Success);
    // Enough spans for lexical sorting of the wire names to scramble order.
    let lines = (1..=limit * 2 + 1).rev().collect::<Vec<_>>();
    result.next = Some(NextCalls {
        read_spans: lines
            .iter()
            .map(|n| {
                read(json!({
                    "ranges":[{"startLine":n,"endLine":n}],
                    "readProgress":{"offset":0,"unit":"lines"}
                }))
            })
            .collect(),
        ..NextCalls::default()
    });
    let next = rewrite_continuations(&mut result, &source, "abc123").unwrap();
    let calls = next.as_object().unwrap();
    assert_eq!(calls.len(), lines.len().div_ceil(limit));
    let mut shown = Vec::new();
    for i in 0..calls.len() {
        let call = &calls[&octocode_runtime_base::id::numbered("readSpans", i)];
        assert_eq!(call["kind"], "continue");
        let rows = call["input"]["queries"].as_array().unwrap();
        assert!(rows.len() <= limit);
        for row in rows {
            assert_eq!(row["ref"], "abc123");
            assert!(row["readProgress"].is_object());
            shown.push(row["ranges"][0]["startLine"].clone());
        }
    }
    assert_eq!(json!(shown), json!(lines));
}
