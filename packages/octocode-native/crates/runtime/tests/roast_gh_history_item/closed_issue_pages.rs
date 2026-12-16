//! The first comment page of a closed issue also states what closed it, each
//! close and reopen, and what `bots:false` left out. The comments fill what
//! those leave of the response page, so the page stays one reply, and the
//! walk reads every comment once, in GitHub's order.
use super::Session;
use crate::support::{Run as _, checks};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CLOSED_AT: &str = "2026-11-10T18:28:25Z";
/// A response page that holds several of the short comments.
const PAGE: usize = 8_000;
/// The number the issue's own body counts its words with.
const REPORT: usize = 999;

/// The body of comment `n`: numbered words, so a repeated or skipped stretch
/// never reads as the whole.
fn body(n: usize, size: usize) -> String {
    let mut text = (0..=size / 4)
        .map(|word| format!("{n}-{word} "))
        .collect::<String>();
    text.truncate(size);
    text
}

/// Closed issue #7 of a/b: closed by two pull requests, then reopened and
/// closed by a commit. Its body is `report` characters; its comments have
/// bodies of `sizes` characters, and a bot wrote the second.
async fn mount_closed_issue(server: &MockServer, report: usize, sizes: &[usize]) {
    let closed = |commit: &str, at: &str| {
        json!({"__typename": "ClosedEvent", "createdAt": at, "stateReason": "COMPLETED",
            "actor": {"login": "maintainer"}, "closer": {"__typename": "Commit", "oid": commit,
            "repository": {"nameWithOwner": "a/b"}}})
    };
    let reopened = json!({"__typename": "ReopenedEvent", "createdAt": "2026-11-05T00:00:00Z",
        "actor": {"login": "ann"}});
    let pull = |number: u64| {
        json!({"number": number, "state": "MERGED", "mergedAt": CLOSED_AT, "additions": 900,
            "deletions": 4, "changedFiles": 31, "repository": {"nameWithOwner": "a/b"}})
    };
    let answer = json!({"data": {"repository": {"issue": {
        "timelineItems": {"totalCount": 3, "nodes": [
            closed(&"1".repeat(40), "2026-11-02T00:00:00Z"), reopened, closed(&"2".repeat(40), CLOSED_AT)]},
        "closedByPullRequestsReferences": {"totalCount": 2, "nodes": [pull(8), pull(9)],
            "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}});
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(server)
        .await;
    let issue = json!({"number": 7, "title": "t", "state": "closed", "state_reason": "completed",
        "body": body(REPORT, report), "user": {"login": "ann"}, "labels": [], "comments": sizes.len(),
        "created_at": "2026-11-01T00:00:00Z", "updated_at": CLOSED_AT, "closed_at": CLOSED_AT});
    let comments = sizes
        .iter()
        .enumerate()
        .map(|(n, size)| {
            let kind = if n == 1 { "Bot" } else { "User" };
            json!({"id": n, "user": {"login": "rev", "type": kind}, "body": body(n, *size),
                "created_at": "2026-11-03T00:00:00Z", "updated_at": "2026-11-03T00:00:00Z"})
        })
        .collect::<Vec<_>>();
    for (route, answer) in [("issues/7", issue), ("issues/7/comments", json!(comments))] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/{route}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(server)
            .await;
    }
}

/// What one walk of the issue's body and comments served.
struct Walk {
    /// The issue's body, its windows joined.
    report: String,
    /// Each comment in the order served, its windows joined.
    comments: Vec<(usize, String)>,
    /// Serialized characters of each reply.
    replies: Vec<usize>,
    /// Replies that carry a part of a split row.
    parts: usize,
}

async fn walk(server: &MockServer, bots: bool, response_chars: usize) -> Walk {
    let session = Session::new(server);
    let mut input = Some(
        json!({"queries": [{"operation": "issue", "owner": "a", "repo": "b",
        "number": 7, "sections": ["body", "comments"], "bots": bots}], "responseChars": response_chars}),
    );
    let mut walk = Walk {
        report: String::new(),
        comments: Vec::new(),
        replies: Vec::new(),
        parts: 0,
    };
    while let Some(sent) = input.take() {
        assert!(
            walk.replies.len() < 60,
            "the walk did not end at {response_chars}: {:?}, report {}, comments {:?}",
            walk.replies,
            walk.report.len(),
            walk.comments
                .iter()
                .map(|(id, text)| (*id, text.len()))
                .collect::<Vec<_>>()
        );
        let outcome = session
            .runtime
            .run("walk".into(), "ghGetHistoryItem".into(), sent.clone())
            .await
            .unwrap_or_else(|error| panic!("{sent}: {error:?}"));
        checks::assert_output_contract("ghGetHistoryItem", &outcome.structured_content);
        let reply = outcome.structured_content.into_value();
        walk.replies.push(reply.to_string().chars().count());
        // A call may continue the issue's body and its comments at once.
        for row in reply["results"].as_array().into_iter().flatten() {
            assert!(row["data"].get("error").is_none(), "{sent}: {reply}");
            walk.parts += usize::from(row.get("rowPart").is_some());
            let issue = &row["data"]["issues"][0];
            walk.report
                .push_str(issue["body"].as_str().unwrap_or_default());
            for comment in issue["comments"].as_array().into_iter().flatten() {
                let id = comment["id"].as_str().and_then(|id| id.parse().ok());
                let id: usize = id.unwrap_or_else(|| panic!("a part names its entry: {comment}"));
                let text = comment["body"].as_str().unwrap_or_default();
                match walk.comments.iter_mut().find(|(known, _)| *known == id) {
                    Some((_, read)) => read.push_str(text),
                    None => walk.comments.push((id, text.to_owned())),
                }
            }
        }
        input = reply.pointer("/next/input").cloned();
    }
    session.close().await;
    walk
}

/// The comments GitHub holds, less the bot's with `bots:false`.
fn held(sizes: &[usize], bots: bool) -> Vec<(usize, String)> {
    sizes
        .iter()
        .enumerate()
        .filter(|(n, _)| bots || *n != 1)
        .map(|(n, size)| (n, body(n, *size)))
        .collect()
}

/// Short comments whose sizes move the page boundary a step at a time across
/// everything the first page states beside them.
#[tokio::test]
async fn a_closed_issue_s_first_comment_page_is_one_reply() {
    let mut split = Vec::new();
    for step in 0..24 {
        let mut sizes = vec![400 + step * 40];
        sizes.extend([350; 40]);
        let server = MockServer::builder().start().await;
        mount_closed_issue(&server, 900, &sizes).await;
        for bots in [true, false] {
            let walk = walk(&server, bots, PAGE).await;
            assert_eq!(walk.comments, held(&sizes, bots), "step {step} bots {bots}");
            if walk.parts > 0 {
                split.push((step, bots, walk.parts, walk.replies));
            }
        }
    }
    assert!(split.is_empty(), "split first pages: {split:#?}");
}

/// Comments cut at their text window continue with exactly the comments the
/// first window showed, whatever the first page states beside them: none is
/// skipped and none is read twice.
#[tokio::test]
async fn a_closed_issue_s_cut_comments_continue_the_same_page() {
    for response_chars in [16_000, 30_000] {
        for step in 0..24 {
            let mut sizes = vec![400 + step * 40, 300, 12_900];
            sizes.extend([350; 45]);
            sizes.push(12_500);
            let server = MockServer::builder().start().await;
            mount_closed_issue(&server, 900, &sizes).await;
            for bots in [true, false] {
                let walk = walk(&server, bots, response_chars).await;
                let case = format!(
                    "{response_chars} step {step} bots {bots} {:?}",
                    walk.replies
                );
                assert!(walk.comments == held(&sizes, bots), "{case}");
            }
        }
    }
}

/// While the issue's own long body still continues, its comments share the
/// reply with it, so a page and the hop that continues its cut comment may
/// have different room: on the first page the hop has less, on a later one
/// more once the body has ended. Either way the hop continues the comments
/// its page showed.
#[tokio::test]
async fn cut_comments_continue_their_page_after_the_issue_body_ends() {
    let mut broken = Vec::new();
    for report in [12_100, 24_100, 36_100] {
        for long in [5, 20, 40, 60, 80] {
            let mut sizes = vec![350; 90];
            sizes[long] = 25_000;
            let server = MockServer::builder().start().await;
            mount_closed_issue(&server, report, &sizes).await;
            for response_chars in [16_000, 30_000, 45_000] {
                for bots in [true, false] {
                    let walk = walk(&server, bots, response_chars).await;
                    assert!(walk.report == body(REPORT, report), "{report}");
                    let off = held(&sizes, bots)
                        .into_iter()
                        .filter(|comment| !walk.comments.contains(comment))
                        .map(|(n, _)| n)
                        .collect::<Vec<_>>();
                    if !off.is_empty() {
                        broken.push((report, long, response_chars, bots, off));
                    }
                }
            }
        }
    }
    assert!(broken.is_empty(), "comments not read whole: {broken:?}");
}
