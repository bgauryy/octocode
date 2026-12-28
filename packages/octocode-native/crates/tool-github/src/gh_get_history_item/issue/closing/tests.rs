//! What closed an issue and the fix read its closers lead to.

use super::*;
use octocode_test_support::json_fixture;

fn issue_query() -> HistoryItemRequest {
    HistoryItemRequest::from_row(json_fixture(
        r#"{
            "operation": "issue",
            "owner": "o",
            "repo": "r",
            "number": 1
        }"#,
    ))
    .expect("issue query")
}

fn leads(closing: &ClosingReferences, closed: bool) -> Value {
    let mut out = json!({});
    attach_fix_leads(&mut out, &issue_query(), Some(closing), closed);
    out
}

fn out_for(prs: Vec<ClosingPr>) -> Value {
    leads(&ClosingReferences::linked(prs), true)
}

/// A small merged fix is read with its patches in the same call; a large
/// one (or one GitHub sized nothing for) reads its file inventory first.
#[test]
fn read_fix_pr_carries_the_patches_of_a_small_fix() {
    let prs = || {
        map_closing_pull_requests(&[
            json_fixture(
                r#"{
                    "number": 7,
                    "state": "CLOSED",
                    "mergedAt": null,
                    "additions": 1,
                    "deletions": 0,
                    "changedFiles": 1
                }"#,
            ),
            json_fixture(
                r#"{
                    "number": 8,
                    "state": "MERGED",
                    "mergedAt": "2026-09-11T15:55:40Z",
                    "additions": 63,
                    "deletions": 4,
                    "changedFiles": 3
                }"#,
            ),
        ])
    };
    assert_eq!(
        prs().iter().map(|pr| pr.row.clone()).collect::<Vec<_>>(),
        [
            json_fixture(
                r#"{
                    "number": 8,
                    "state": "merged",
                    "mergedAt": "2026-09-11T15:55:40Z"
                }"#
            ),
            json_fixture(r#"{"number": 7, "state": "closed"}"#),
        ]
    );
    let out = out_for(prs());
    let read = &out["calls"]["readPullRequest"]["input"]["queries"][0];
    assert_eq!(read["number"], 8);
    assert_eq!(read["sections"], json_fixture(r#"["patches"]"#));
    assert!(read.get("include").is_none(), "{out}");
    for node in [
        json_fixture(
            r#"{
                "number": 9,
                "state": "MERGED",
                "mergedAt": "x",
                "additions": 900,
                "deletions": 4,
                "changedFiles": 3
            }"#,
        ),
        json_fixture(r#"{"number": 9, "state": "MERGED", "mergedAt": "x"}"#),
    ] {
        let out = out_for(map_closing_pull_requests(&[node]));
        assert_eq!(
            out["calls"]["readPullRequest"]["input"]["queries"][0]["sections"],
            json_fixture(r#"["body", "files"]"#)
        );
    }
}

/// GitHub numbers start at 1: a node numbered 0, or one GitHub nulled, is
/// no pull request, so it is neither listed nor made the fix lead.
#[test]
fn a_node_with_an_invalid_number_is_dropped() {
    let prs = map_closing_pull_requests(&[
        json_fixture(
            r#"{
                "number": 0,
                "state": "MERGED",
                "mergedAt": "2026-09-11T15:55:40Z"
            }"#,
        ),
        Value::Null,
        json_fixture(r#"{"number": 5, "state": "MERGED"}"#),
    ]);
    assert_eq!(
        prs.iter()
            .map(|pr| pr.row["number"].clone())
            .collect::<Vec<_>>(),
        [json!(5)]
    );
    assert_eq!(
        out_for(prs)["calls"]["readPullRequest"]["input"]["queries"][0]["number"],
        5
    );
    let none = out_for(map_closing_pull_requests(&[json_fixture(
        r#"{"number": 0}"#,
    )]));
    assert!(none["calls"]["readPullRequest"].is_null(), "{none}");
}

fn closed_event(closer: Value, reason: &str) -> Value {
    json!({"__typename":"ClosedEvent","createdAt":"2026-11-10T18:28:25Z",
        "stateReason":reason,"actor":{"login":"maintainer"},"closer":closer})
}

fn linked(nodes: &[Value]) -> ClosingReferences {
    ClosingReferences::linked(map_closing_pull_requests(nodes))
}

fn read_number(closing: &ClosingReferences, closed: bool) -> Value {
    leads(closing, closed)["calls"]["readPullRequest"]["input"]["queries"][0]["number"].clone()
}

/// A link states no closer, in whatever state its pull request is. It leads
/// to a read where it may hold the fix: it merged, or the issue is open and
/// it still can; a closed issue whose links hold none leads to the search.
#[test]
fn a_linked_pull_request_is_a_lead_not_a_closer() {
    let closed = json_fixture(r#"{"number": 21, "state": "CLOSED", "mergedAt": null}"#);
    let open = json_fixture(r#"{"number": 22, "state": "OPEN", "mergedAt": null}"#);
    let merged =
        json_fixture(r#"{"number": 23, "state": "MERGED", "mergedAt": "2026-09-11T15:55:40Z"}"#);
    for (nodes, issue_closed, read) in [
        (vec![&closed, &open], true, None),
        (vec![&closed, &open], false, Some(22)),
        (vec![&closed, &merged], true, Some(23)),
        (vec![&closed], false, None),
    ] {
        let nodes = nodes.into_iter().cloned().collect::<Vec<_>>();
        let closing = linked(&nodes).closers(issue_closed);
        assert!(closing.rows().is_empty(), "{nodes:?}");
        let note = closing
            .linked_note(issue_closed)
            .expect("the links are named");
        for node in &nodes {
            assert!(note.contains(&format!("#{} (", node["number"])), "{note}");
        }
        assert_eq!(
            read_number(&closing, issue_closed),
            json!(read),
            "{nodes:?}"
        );
        let searched = leads(&closing, issue_closed)["calls"]["findPullRequest"].is_object();
        assert_eq!(searched, issue_closed && read.is_none(), "{nodes:?}");
    }
}

/// The last close names its closer, in its own repository when that is not
/// the issue's: a commit or a pull request. One made by hand names none, and
/// an issue reopened since has none. A known closer is the fix whatever else
/// is linked.
#[test]
fn the_latest_close_names_its_closer() {
    let commit = |name: &str| json!({"__typename":"Commit","oid":"c".repeat(40),"repository":{"nameWithOwner":name}});
    let pull = |name: &str| {
        json!({"__typename":"PullRequest","number":4,"state":"MERGED",
        "mergedAt":"2026-11-10T18:28:24Z","repository":{"nameWithOwner":name}})
    };
    let with = |event: &Value| {
        let mut closing = linked(&[
            json_fixture(
                r#"{"number": 21, "state": "MERGED", "mergedAt": "2026-09-11T15:55:40Z"}"#,
            ),
            json_fixture(
                r#"{"number": 4, "state": "MERGED", "mergedAt": "2026-11-10T18:28:24Z",
                    "repository": {"nameWithOwner": "o/r"}}"#,
            ),
        ]);
        closing.closer = closer(event, "o", "r");
        closing
    };
    let sha = "c".repeat(40);
    let merged = json!({"number":4,"state":"merged","mergedAt":"2026-11-10T18:28:24Z"});
    let mut elsewhere = merged.clone();
    elsewhere["owner"] = json!("fork");
    elsewhere["repo"] = json!("r");
    for (named, row, read) in [
        // A commit has no pull request to read: the merged link stays the lead.
        (commit("O/R"), json!({"commitSha":sha}), Some(21)),
        (
            commit("fork/r"),
            json!({"commitSha":sha,"owner":"fork","repo":"r"}),
            Some(21),
        ),
        (pull("O/R"), merged, Some(4)),
        (pull("fork/r"), elsewhere, Some(4)),
    ] {
        let closing = with(&closed_event(named.clone(), "COMPLETED")).closers(true);
        assert_eq!(closing.rows(), [row], "{named}");
        assert_eq!(read_number(&closing, true), json!(read), "{named}");
        assert!(leads(&closing, true)["calls"]["findPullRequest"].is_null());
        assert!(
            with(&closed_event(named, "COMPLETED"))
                .closers(false)
                .rows()
                .is_empty()
        );
    }
    for event in [
        closed_event(Value::Null, "NOT_PLANNED"),
        json_fixture(r#"{"__typename": "ReopenedEvent", "createdAt": "t"}"#),
        Value::Null,
    ] {
        assert!(with(&event).closers(true).rows().is_empty(), "{event}");
    }
}

/// Each close and reopen is one row: GitHub's reason lowercased as REST
/// spells it, and the commit or pull request that closed it.
#[test]
fn state_events_name_each_transition_and_its_closer() {
    let pull = json_fixture(r#"{"__typename": "PullRequest", "number": 4}"#);
    let commit = json!({"__typename":"Commit","oid":"d".repeat(40)});
    let events = [
        closed_event(pull, "COMPLETED"),
        json_fixture(
            r#"{
                "__typename": "ReopenedEvent",
                "createdAt": "2026-11-11T00:00:00Z",
                "actor": {"login": "amy"}
            }"#,
        ),
        closed_event(commit, "NOT_PLANNED"),
        Value::Null,
    ];
    let rows = events.iter().filter_map(state_event).collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            json_fixture(
                r#"{
                    "event": "closed",
                    "at": "2026-11-10T18:28:25Z",
                    "by": "maintainer",
                    "stateReason": "completed",
                    "pullRequest": 4
                }"#
            ),
            json_fixture(
                r#"{
                    "event": "reopened",
                    "at": "2026-11-11T00:00:00Z",
                    "by": "amy"
                }"#
            ),
            json!({"event":"closed","at":"2026-11-10T18:28:25Z","by":"maintainer",
                "stateReason":"not_planned","commitSha":"d".repeat(40)}),
        ]
    );
    let mut closing = ClosingReferences::linked(Vec::new());
    closing.events = rows[..1].to_vec();
    assert!(
        closing.state_events().is_some(),
        "one close by hand says who closed it"
    );
    closing.closer = closer(
        &closed_event(
            json_fixture(r#"{"__typename": "PullRequest", "number": 4}"#),
            "COMPLETED",
        ),
        "o",
        "r",
    );
    assert!(
        closing.state_events().is_none(),
        "one close with a closer lists no events"
    );
    closing.events = rows;
    assert_eq!(
        closing
            .state_events()
            .map(|events| events.as_array().map(Vec::len)),
        Some(Some(3))
    );
}

/// The first page reads the events beside the references in one request;
/// a later page of references reads the references alone.
#[test]
fn the_first_page_reads_the_events_in_the_same_request() {
    assert!(
        CLOSING_FIRST_DOCUMENT.contains("timelineItems(itemTypes:[CLOSED_EVENT,REOPENED_EVENT]")
    );
    assert!(!CLOSING_REFERENCES_DOCUMENT.contains("timelineItems"));
    let references = CLOSING_REFERENCES_DOCUMENT
        .split_once("closedByPullRequestsReferences")
        .map(|(_, rest)| rest);
    assert_eq!(
        CLOSING_FIRST_DOCUMENT
            .split_once("closedByPullRequestsReferences")
            .map(|(_, rest)| rest),
        references
    );
}

/// What GitHub withheld is one warning per kind, and a withheld closer
/// leads to the search beside the read of the closer it did show.
#[test]
fn a_withheld_closer_is_disclosed_and_searched_for() {
    let mut closing = ClosingReferences::linked(map_closing_pull_requests(&[json_fixture(
        r#"{
            "number": 5,
            "state": "MERGED",
            "mergedAt": "2026-11-10T18:28:24Z"
        }"#,
    )]));
    assert!(closing.withheld_warnings().is_empty());
    closing.withheld.pull_requests = 1;
    closing.withheld.events = true;
    let warnings = closing.withheld_warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("related"), "{warnings:?}");
    let lead = leads(&closing.closers(true), true);
    let names = lead["calls"]
        .as_object()
        .map(|calls| calls.keys().cloned().collect::<Vec<_>>());
    assert_eq!(
        names,
        Some(vec![
            "readPullRequest".to_owned(),
            "findPullRequest".to_owned()
        ])
    );
}
