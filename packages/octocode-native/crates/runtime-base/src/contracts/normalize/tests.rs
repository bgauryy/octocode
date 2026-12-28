//! The rule of lenient input, held for every tool: a request is read in
//! another form only where its schema alone gives one typed reading, each
//! reading is said once, and nothing else is read. The requests are core's
//! own examples, one per form of each tool's rows, so a field or tool added
//! to the contract is covered without a line here.
use super::*;
use crate::contracts::text_query::Caller;
use crate::contracts::validate::{checked_by, validate_batch};
use crate::contracts::{format_input_error, prepare_rows};
use octocode_test_support::json_fixture;
use serde_json::json;
use std::collections::BTreeSet;

mod beside_cursor;
mod ignored;
mod misplaced;
mod narrowing;
mod one_item;
mod readings;
mod repairs;
mod shared_scope;
mod strictness;

/// Core's example row of each form of each tool's rows.
/// Runs `check` on each tool's `items` at once, and returns what each gave, by
/// tool in order. A check that fails fails the test with its own message.
fn on_each_tool<T: Send, R: Send>(
    items: Vec<T>,
    tool: impl Fn(&T) -> ToolId,
    check: impl Fn(Vec<T>) -> R + Sync,
) -> Vec<R> {
    let mut by_tool: Vec<(ToolId, Vec<T>)> = Vec::new();
    for item in items {
        let tool = tool(&item);
        match by_tool.iter_mut().find(|(known, _)| *known == tool) {
            Some((_, items)) => items.push(item),
            None => by_tool.push((tool, vec![item])),
        }
    }
    std::thread::scope(|scope| {
        let check = &check;
        let running: Vec<_> = by_tool
            .into_iter()
            .map(|(_, items)| scope.spawn(move || check(items)))
            .collect();
        running
            .into_iter()
            .map(|tool| {
                tool.join()
                    .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
            })
            .collect()
    })
}

fn examples() -> Vec<(ToolId, Value)> {
    let presentation = crate::contracts::cli_presentation().expect("presentation");
    let mut rows: Vec<(ToolId, Value)> = presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .flat_map(|entry| {
            let id = ToolId::from_name(entry["name"].as_str().expect("name")).expect("tool");
            entry["views"]["variants"]["variants"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(move |variant| Some((id, variant.get("example")?.clone())))
        })
        .collect();
    for tool in ToolId::ALL {
        assert!(
            rows.iter().any(|(id, _)| *id == tool),
            "{tool:?} has examples"
        );
    }
    // The registry example cannot exercise release, which is valid only
    // for versioned distributions. Cover both shapes in the same matrices.
    rows.push((
        ToolId::SecurityCheck,
        json!({
            "operation":"package", "ecosystem":"Debian", "packageName":"zlib", "release":"12"
        }),
    ));
    rows
}

/// The request holding `row` alone, as the contract declares it.
fn request(row: &Value) -> Value {
    json!({ "queries": [row] })
}

/// Reading a call, and writing its refusal, each try many requests (a field in
/// another place, under another operation, left out) and validate each one
/// once: no reply costs the same check twice.
#[test]
fn no_request_is_validated_twice_for_one_call() {
    let sent = [
        (
            "ghSearchHistory",
            json!({"state": "merged", "queries": [{"operation": "pullRequest", "owner": "a", "repo": "b"}]}),
        ),
        (
            "ghSearchHistory",
            json!({"labels": ["x"], "author": "z", "queries": [
                {"operation": "commit", "owner": "a", "repo": "b"},
                {"operation": "release", "owner": "a", "repo": "b"}]}),
        ),
        (
            "ghGetFileContent",
            json!({"queries": [{"owner": "a", "repo": "b", "path": "c", "startLine": "x"}]}),
        ),
        (
            "structureSearch",
            json!({"queries": [{"path": ".", "pattern": "x", "symbolKind": "y"}]}),
        ),
    ];
    let once = |checked: &[String], of: &str| {
        let distinct: BTreeSet<_> = checked.iter().collect();
        assert_eq!(checked.len(), distinct.len(), "{of}: {checked:#?}");
        assert!(!distinct.is_empty(), "{of}");
    };
    for (tool, call) in sent {
        let ((read, _), checked) = checked_by(|| normalized_input(tool, call.clone()));
        once(&checked, &format!("reading {call}"));
        let error = crate::contracts::validate(tool, read.clone()).expect_err("refused");
        let (_, checked) = checked_by(|| format_input_error(tool, &error, &read));
        once(&checked, &format!("refusing {call}"));
    }
}

/// The issues of the one row of `request`, and of its envelope.
fn issues(tool: ToolId, request: &Value) -> Vec<ValidationIssue> {
    let (_, batch) =
        validate_batch(tool.as_str(), request.clone(), Caller::Internal).expect("contract");
    batch
        .rows
        .into_iter()
        .flatten()
        .chain(batch.envelope)
        .collect()
}

/// What `tool` answers a refused `request` with; `None` when it runs.
fn refusal(tool: ToolId, request: &Value) -> Option<String> {
    let error = match prepare_rows(tool.as_str(), request.clone()) {
        Err(error) => error,
        Ok(rows) => rows.into_iter().find_map(Result::err)?,
    };
    let shown = format_input_error(tool.as_str(), &error, request);
    Some(shown["error"].as_str().expect("an error line").to_owned())
}

/// Whether `tool` runs `request` as it is: [`refusal`] without writing one.
fn runs(tool: ToolId, request: &Value) -> bool {
    prepare_rows(tool.as_str(), request.clone()).is_ok_and(|rows| rows.iter().all(Result::is_ok))
}

/// `row` with `field` set to `value`.
fn with(row: &Value, field: &str, value: Value) -> Value {
    let mut row = row.clone();
    row[field] = value;
    row
}

/// Every example is valid as sent, and a valid call is untouched and says
/// nothing.
#[test]
fn a_valid_call_is_untouched() {
    for (tool, row) in examples() {
        let sent = request(&row);
        assert_eq!(refusal(tool, &sent), None, "{tool:?} {row}");
        assert_eq!(
            normalized_readings(tool.as_str(), sent.clone()),
            (sent, Vec::new()),
            "{tool:?}"
        );
    }
}

/// A list or scalar in place of a row is reported as what was sent.
#[test]
fn a_non_object_row_is_reported_as_sent() {
    for sent in [
        json_fixture(r#"{"queries": [["a", "b"]]}"#),
        json_fixture(r#"{"queries": ["a"]}"#),
    ] {
        assert_eq!(
            normalized_readings("localSearch", sent.clone()),
            (sent, Vec::new())
        );
    }
}

/// An empty `cursor` beside the request's own rows asks for no saved page:
/// the rows run. Alone, or beside a page size, it stays as sent, to be refused.
#[test]
fn an_empty_cursor_beside_the_rows_is_no_cursor() {
    let rows = json_fixture(r#"{"queries": [{"path": "README.md"}]}"#);
    let bare = json_fixture(r#"{"path": "README.md"}"#);
    for cursor in [json!(null), json!(""), json!(" ")] {
        for sent in [
            with(&rows, "cursor", cursor.clone()),
            with(&bare, "cursor", cursor.clone()),
        ] {
            let (input, notes) = normalized_readings("localFetch", sent.clone());
            assert_eq!(input, rows, "{sent}");
            assert!(
                normalized_input("localFetch", sent.clone()).1.is_empty(),
                "{sent}: {notes:?}"
            );
            crate::contracts::validate("localFetch", input).expect("the rows run");
        }
        for sent in [
            json!({ "cursor": cursor }),
            json!({ "cursor": cursor, "responseChars": 900 }),
        ] {
            assert_eq!(normalized_readings("localFetch", sent.clone()).0, sent);
        }
    }
}

/// A page size beside a cursor stays through normalization: the cursor's
/// saved walk, once opened, decides whether it needs a note
/// ([`read_beside_cursor`]); any other field beside a cursor has no reading
/// and stays for validation to refuse.
#[test]
fn a_page_size_beside_a_cursor_is_left_for_the_opened_cursor() {
    for size in [json!(60_000), json!("60000"), json!(null)] {
        let sent = json!({"cursor":"issued","responseChars":size});
        let (input, notes) = normalized_readings("localSearch", sent.clone());
        assert_eq!(input, sent);
        assert!(notes.is_empty(), "{sent}: {notes:?}");
        let mut unopened = input;
        let note = drop_unopened_page_size(&mut unopened).expect("said");
        assert!(
            note.contains("`responseChars`") && note.contains("page size it was issued with"),
            "{note}"
        );
        assert_eq!(unopened, json_fixture(r#"{"cursor": "issued"}"#));
        crate::contracts::validate("localSearch", unopened).expect("the cursor alone is valid");
    }
    for sent in [
        json_fixture(r#"{"cursor": "issued", "path": "."}"#),
        json_fixture(r#"{"cursor": "issued", "responseChars": 900, "path": "."}"#),
        json_fixture(
            r#"{
                "cursor": "issued",
                "queries": [{"path": ".", "matchString": ["x"]}],
                "responseChars": 900
            }"#,
        ),
    ] {
        let (input, notes) = normalized_readings("localSearch", sent.clone());
        assert!(notes.is_empty(), "{sent}: {notes:?}");
        assert_eq!(input, sent);
        crate::contracts::validate("localSearch", input).expect_err("refused");
    }
}

#[test]
fn history_item_bots_applies_to_implicit_review_path() {
    for extra in [
        json!({}),
        json!({"matchString":["needle"]}),
        json!({"include":["*.rs"]}),
    ] {
        let mut request = json!({"queries":[{
            "operation":"pullRequest","owner":"o","repo":"r","number":1,
            "reviewPath":"src/a.rs","bots":false
        }]});
        request["queries"][0]
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (kept, notes) = normalized_readings("ghGetHistoryItem", request.clone());
        assert_eq!(kept, request, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(refusal(ToolId::GhGetHistoryItem, &kept), None);
    }
}

#[test]
fn history_item_bots_drops_without_discussion_and_stays_when_comments_apply() {
    let summary = json!({
        "queries": [{
            "operation": "pullRequest",
            "owner": "o",
            "repo": "r",
            "number": 1,
            "bots": false
        }]
    });
    let (cleaned, notes) = normalized_readings("ghGetHistoryItem", summary.clone());
    assert!(cleaned["queries"][0].get("bots").is_none(), "{cleaned}");
    assert!(
        notes.iter().any(|msg| msg.contains("bots dropped")),
        "{notes:?}"
    );
    // One section sent as text is read before the filter is judged.
    let mut discussed = summary;
    discussed["queries"][0]["sections"] = json!("comments");
    let (kept, _) = normalized_readings("ghGetHistoryItem", discussed);
    assert_eq!(kept["queries"][0]["sections"], json!(["comments"]));
    assert_eq!(kept["queries"][0]["bots"], false);
    assert_eq!(refusal(ToolId::GhGetHistoryItem, &kept), None);

    let issue_match = json!({
        "queries": [{
            "operation": "issue",
            "owner": "o",
            "repo": "r",
            "number": 7,
            "matchString": ["needle"],
            "bots": false
        }]
    });
    let (kept, notes) = normalized_readings("ghGetHistoryItem", issue_match.clone());
    assert_eq!(kept, issue_match);
    assert!(notes.is_empty(), "{notes:?}");
}

/// A caller's `-m` is read without its cap; the note says the cap was
/// dropped, never that the caller left it out.
#[test]
fn a_dropped_cap_is_said_as_dropped() {
    let sent = json!({"queries":[{"rgCommand":"rg -n -m 3 x src"}]});
    let (_, notes) = normalized_readings("localSearch", sent);
    let said = format!("{notes:?}");
    assert!(said.contains("-m dropped"), "{said}");
    assert!(!said.contains("without -m"), "{said}");
}
