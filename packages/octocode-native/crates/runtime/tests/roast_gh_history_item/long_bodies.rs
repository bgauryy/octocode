//! A discussion body longer than one text window (an issue or pull-request
//! comment, an inline comment, a review) pages like every other body: no
//! page is refused, and following each reply's one continuation reads every
//! body of the section once, whole, wherever the long one sits.
use super::Session;
use crate::support::{Run as _, checks};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HEAD: &str = "2222222222222222222222222222222222222222";
/// Characters of each body of a discussion: one past two windows between
/// short ones, the same one last, and several cut bodies on one page.
const DISCUSSIONS: [&[usize]; 3] = [
    &[300, 700, 26_000, 500, 900],
    &[300, 700, 500, 26_000],
    &[300, 12_001, 400, 26_000, 13_000, 12_000, 600],
];
/// Response pages that hold one short body, a few, and several windows.
const PAGES: [u64; 3] = [2_000, 8_000, 45_000];

/// The body of entry `n`: numbered words, so a repeated or skipped stretch
/// never reads as the whole.
fn body(n: usize, size: usize) -> String {
    let mut text = (0..size / 4)
        .map(|word| format!("{n}-{word} "))
        .collect::<String>();
    text.truncate(size);
    assert_eq!(text.len(), size);
    text
}

async fn mount(server: &MockServer, route: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/a/b/{route}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// Each entry's text by id, joined over the walk of `query`'s `section`.
async fn walked(server: &MockServer, query: &Value, section: &str) -> BTreeMap<usize, String> {
    let session = Session::new(server);
    let collection = if query["queries"][0]["operation"] == "issue" {
        "issues"
    } else {
        "pullRequests"
    };
    let mut read = BTreeMap::<usize, String>::new();
    let mut input = Some(query.clone());
    for _ in 0..60 {
        let Some(sent) = input.take() else {
            session.close().await;
            return read;
        };
        let outcome = session
            .runtime
            .run("walk".into(), "ghGetHistoryItem".into(), sent.clone())
            .await
            .unwrap_or_else(|error| panic!("{sent}: {error:?}"));
        checks::assert_output_contract("ghGetHistoryItem", &outcome.structured_content);
        let page = outcome.structured_content.into_value();
        let data = &page["results"][0]["data"];
        assert!(data.get("error").is_none(), "{sent}: {data}");
        for entry in data[collection][0][section]
            .as_array()
            .into_iter()
            .flatten()
        {
            let id = entry["id"].as_str().and_then(|id| id.parse().ok());
            read.entry(id.unwrap_or_else(|| panic!("a part names its entry: {entry}")))
                .or_default()
                .push_str(entry["body"].as_str().unwrap_or_default());
        }
        input = page.pointer("/next/input").cloned();
    }
    panic!("{query}: the walk did not end");
}

/// Walks `section` of every discussion at every page size and compares each
/// body read with the one GitHub holds.
async fn assert_walks_whole(operation: &str, route: &str, section: &str) {
    for sizes in DISCUSSIONS {
        let server = MockServer::builder().start().await;
        let item = json!({
            "number": 7, "title": "t", "state": "open", "body": "", "user": {"login": "ann"},
            "labels": [], "merged_at": null, "closed_at": null,
            "head": {"sha": HEAD, "ref": "topic"}, "base": {"sha": "3".repeat(40), "ref": "main"},
            "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-11-09T00:00:00Z",
            "comments": sizes.len(), "review_comments": sizes.len(), "commits": 1,
            "changed_files": 1, "additions": 1, "deletions": 0
        });
        let item_route = if operation == "issue" {
            "issues/7"
        } else {
            "pulls/7"
        };
        mount(&server, item_route, item).await;
        let entries = sizes
            .iter()
            .enumerate()
            .map(|(n, size)| {
                json!({"id": n + 1, "user": {"login": "rev"}, "body": body(n, *size),
                    "state": "APPROVED", "commit_id": HEAD, "path": "src/a.rs", "line": n + 1,
                    "side": "RIGHT", "submitted_at": "2026-11-03T00:00:00Z",
                    "created_at": "2026-11-03T00:00:00Z", "updated_at": "2026-11-03T00:00:00Z"})
            })
            .collect::<Vec<_>>();
        mount(&server, route, json!(entries)).await;
        for response_chars in PAGES {
            let query = json!({"queries": [{"operation": operation, "owner": "a", "repo": "b",
                "number": 7, "sections": [section]}], "responseChars": response_chars});
            let read = walked(&server, &query, section).await;
            let case = format!("{operation} {section} {sizes:?} at {response_chars}");
            assert_eq!(read.len(), sizes.len(), "{case}");
            for (n, size) in sizes.iter().enumerate() {
                assert!(
                    read[&(n + 1)] == body(n, *size),
                    "{case}: entry {} reads {} chars",
                    n + 1,
                    read[&(n + 1)].len()
                );
            }
        }
    }
}

#[tokio::test]
async fn an_issue_comment_past_one_window_keeps_the_walk_whole() {
    assert_walks_whole("issue", "issues/7/comments", "comments").await;
}

#[tokio::test]
async fn a_pull_request_comment_past_one_window_keeps_the_walk_whole() {
    assert_walks_whole("pullRequest", "issues/7/comments", "comments").await;
}

#[tokio::test]
async fn an_inline_comment_past_one_window_keeps_the_walk_whole() {
    assert_walks_whole("pullRequest", "pulls/7/comments", "reviewComments").await;
}

#[tokio::test]
async fn a_review_past_one_window_keeps_the_walk_whole() {
    assert_walks_whole("pullRequest", "pulls/7/reviews", "reviews").await;
}
