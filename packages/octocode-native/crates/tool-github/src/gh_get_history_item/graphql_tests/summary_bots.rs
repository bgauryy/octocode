//! A summary counts what bots wrote in each discussion section: conversation
//! comments and reviews from the summary read itself, and inline review
//! comments by fetching bodies only for bot-written node IDs.
use super::*;
use std::collections::HashMap;
use std::sync::Arc;

fn authored_entry(login: &str, kind: &str, body: &str) -> Value {
    json!({"author": {"login": login, "__typename": kind}, "body": body})
}

fn thread_entry(id: &str, login: &str, kind: &str) -> Value {
    json!({"id": id, "author": {"login": login, "__typename": kind}})
}

fn connection(total: usize, nodes: &[Value]) -> Value {
    json!({"totalCount": total, "nodes": nodes})
}

/// The bot-written entries of `nodes` and their shown bodies' characters.
fn bots_of(nodes: &[Value]) -> (usize, usize) {
    let bots = nodes
        .iter()
        .filter(|node| node["author"]["__typename"] == "Bot");
    (
        bots.clone().count(),
        bots.map(|node| {
            let raw = node["body"].as_str().unwrap_or("");
            crate::gh_get_history_item::text::shown::body(raw)
                .chars()
                .count()
        })
        .sum(),
    )
}

fn assert_no_body_under_review_threads(document: &str) {
    let parts = document.split("reviewThreads(").collect::<Vec<_>>();
    assert!(
        parts.len() > 1,
        "expected reviewThreads selection: {document}"
    );
    assert!(
        parts[0]
            .contains("comments(first:100){ totalCount nodes{ author{ login __typename } body } }"),
        "conversation comments keep body: {document}"
    );
    assert!(
        parts[0]
            .contains("reviews(first:100){ totalCount nodes{ author{ login __typename } body } }"),
        "reviews keep body: {document}"
    );
    for tail in &parts[1..] {
        // Walk balanced braces of `reviewThreads(...) { ... }` so aliased
        // multi-PR documents check each `reviewThreads` block on its own.
        let open = tail.find('{').expect("reviewThreads selection braces");
        let mut depth = 0_usize;
        let mut end = open;
        for (offset, ch) in tail[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        let block = &tail[..end];
        assert!(
            !block.contains("body"),
            "no body under reviewThreads: {block}"
        );
        assert!(
            block.contains("nodes{ id author{ login __typename } }"),
            "thread comments select id + author only: {block}"
        );
    }
}

fn assert_sealed_valid(data: &Value) {
    octocode_runtime_base::test_support::validate_sealed(
        "ghGetHistoryItem",
        &json!({"results": [octocode_runtime_base::response::rows::result_row(
            0,
            data.clone(),
            None,
        )]}),
    )
    .expect("the summary row satisfies the output contract");
}

#[tokio::test]
async fn a_summary_counts_bot_entries_per_section_and_chunks_bot_thread_bodies_by_max_ids() {
    let comments = [
        authored_entry("amy", "User", "why this way?"),
        authored_entry("coderabbitai", "Bot", &"walkthrough ".repeat(40)),
        authored_entry("pkg-pr-new", "Bot", "published é <!-- hidden -->"),
    ];
    let reviews = [
        authored_entry("rev", "User", "LGTM"),
        authored_entry("coderabbitai", "Bot", &"review body ".repeat(9)),
    ];
    // `MAX_NODES_IDS + 5` bot inline comments across two threads (exceeding
    // GitHub's `nodes(ids:)` cap) plus human inline comments whose bodies must
    // never be requested.
    let max_ids = crate::gh_get_history_item::graphql::MAX_NODES_IDS;
    let bot_inline_count = max_ids + 5;
    let mut bot_bodies = HashMap::new();
    let mut expected_inline_chars = 0_usize;
    let mut thread_a = Vec::new();
    let mut thread_b = Vec::new();
    for idx in 0..bot_inline_count {
        let id = format!("PRRC_bot_{idx}");
        let raw_body = format!("inline note {idx} é <!-- internal {idx} -->");
        expected_inline_chars += crate::gh_get_history_item::text::shown::body(&raw_body)
            .chars()
            .count();
        bot_bodies.insert(id.clone(), raw_body);
        let node = thread_entry(&id, "cubic-dev-ai", "Bot");
        if idx < 60 {
            thread_a.push(node);
        } else {
            thread_b.push(node);
        }
    }
    thread_a.push(thread_entry("PRRC_human_a", "rev", "User"));
    thread_b.push(thread_entry("PRRC_human_b", "amy", "User"));

    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 112,
                // The conversation holds more than the page GraphQL listed.
                "comments": connection(comments.len() + 40, &comments),
                "reviews": connection(reviews.len(), &reviews),
                "reviewThreads": connection(2, &[
                    json!({"comments": connection(thread_a.len(), &thread_a)}),
                    json!({"comments": connection(thread_b.len(), &thread_b)}),
                ]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let bodies_for_mock = bot_bodies.clone();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("PullRequestReviewComment"))
        .respond_with(move |request: &wiremock::Request| {
            let sent: Value = serde_json::from_slice(&request.body).expect("GraphQL request");
            let ids = sent["variables"]["ids"].as_array().expect("ids variable");
            let nodes = ids
                .iter()
                .map(|id| {
                    let id = id.as_str().expect("string id");
                    let body = bodies_for_mock
                        .get(id)
                        .unwrap_or_else(|| panic!("requested non-bot or unknown id {id}"));
                    json!({"id": id, "body": body})
                })
                .collect::<Vec<_>>();
            ResponseTemplate::new(200).set_body_json(json!({"data": {"nodes": nodes}}))
        })
        .expect(2)
        .mount(&server)
        .await;

    mount_rest_pr(&server, 1).await;
    let summary = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7, "sections": ["stats"]});
    let out = read(&server, summary).await;

    let requests = server.received_requests().await.expect("recorded requests");
    let mut chunk_sizes = Vec::new();
    for req in &requests {
        if req.url.path() != "/api/graphql" {
            continue;
        }
        let sent: Value = serde_json::from_slice(&req.body).expect("GraphQL body");
        let query = sent["query"].as_str().expect("query");
        if query.contains("totalCommentsCount") {
            assert_no_body_under_review_threads(query);
        } else {
            chunk_sizes.push(sent["variables"]["ids"].as_array().expect("ids").len());
        }
    }
    assert_eq!(chunk_sizes, [max_ids, bot_inline_count - max_ids]);

    let pr = &out.data["pullRequests"][0];
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
    let stated = &pr["botEntries"];
    for (section, nodes, whole) in [
        ("comments", comments.as_slice(), false),
        ("reviews", reviews.as_slice(), true),
    ] {
        let (count, chars) = bots_of(nodes);
        assert_eq!(stated[section]["count"], count, "{section}: {pr}");
        assert_eq!(stated[section]["chars"], chars, "{section}: {pr}");
        let counted = stated[section].get("counted").and_then(Value::as_u64);
        assert_eq!(
            counted,
            (!whole).then_some(nodes.len() as u64),
            "{section}: {pr}"
        );
    }
    assert_eq!(stated["reviewComments"]["count"], bot_inline_count, "{pr}");
    assert_eq!(
        stated["reviewComments"]["chars"], expected_inline_chars,
        "{pr}"
    );
    assert!(stated["reviewComments"].get("counted").is_none(), "{pr}");
    assert_eq!(pr["totalCommentsCount"], 112, "{pr}");
    assert_sealed_valid(&out.data);
}

/// A summary without bot inline comments sends no `nodes(ids:)` follow-up,
/// whether bots wrote nothing at all or wrote only in conversation comments.
#[tokio::test]
async fn a_summary_without_bot_inline_comments_sends_no_body_followup() {
    let people = [authored_entry("amy", "User", "why?")];
    let human_inline = [thread_entry("PRRC_human_1", "rev", "User")];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 2,
                "comments": connection(1, &people),
                "reviews": connection(0, &[]),
                "reviewThreads": connection(1, &[
                    json!({"comments": connection(1, &human_inline)}),
                ]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let summary = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7, "sections": ["stats"]});
    let out = read(&server, summary.clone()).await;
    let pr = &out.data["pullRequests"][0];
    assert!(pr.get("botEntries").is_none(), "{pr}");
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
    assert_eq!(pr["totalCommentsCount"], 2, "{pr}");
    assert_sealed_valid(&out.data);

    // Bot conversation comments + human-only inline thread comments: still one GraphQL request.
    let bot_comments = [authored_entry("coderabbitai", "Bot", "summary note")];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 2,
                "comments": connection(1, &bot_comments),
                "reviews": connection(0, &[]),
                "reviewThreads": connection(1, &[
                    json!({"comments": connection(1, &human_inline)}),
                ]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary).await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(
        pr["botEntries"],
        json!({"comments": {"count": 1, "chars": "summary note".len()}}),
        "{pr}"
    );
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
    assert_sealed_valid(&out.data);
}

/// If the follow-up `nodes(ids:)` read fails or returns a null node,
/// `reviewComments` is dropped (never `chars: 0`) and a warning notes the gap.
#[tokio::test]
async fn a_failed_or_null_bot_thread_body_read_drops_review_comments_and_notes_the_gap() {
    // Case 1: HTTP 500 on follow-up keeps `comments` bot entries, drops `reviewComments`, adds note.
    let comments = [authored_entry("coderabbitai", "Bot", "kept walkthrough")];
    let inline = [thread_entry("PRRC_bot_1", "cubic-dev-ai", "Bot")];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 2,
                "comments": connection(1, &comments),
                "reviews": connection(0, &[]),
                "reviewThreads": connection(1, &[
                    json!({"comments": connection(1, &inline)}),
                ]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("PullRequestReviewComment"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let summary = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7, "sections": ["stats"]});
    let out = read(&server, summary.clone()).await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(
        pr["botEntries"],
        json!({"comments": {"count": 1, "chars": "kept walkthrough".len()}}),
        "{pr}"
    );
    assert!(pr["botEntries"].get("reviewComments").is_none(), "{pr}");
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .is_some_and(|s| s.contains("botEntries.reviewComments unread (GraphQL failed)"))),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);

    // Case 2: one of the requested nodes comes back `null` — never emit partial or zero `chars`.
    let two_bots = [
        thread_entry("PRRC_bot_1", "cubic-dev-ai", "Bot"),
        thread_entry("PRRC_bot_2", "cubic-dev-ai", "Bot"),
    ];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 2,
                "comments": connection(0, &[]),
                "reviews": connection(0, &[]),
                "reviewThreads": connection(1, &[
                    json!({"comments": connection(2, &two_bots)}),
                ]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("PullRequestReviewComment"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"nodes": [
                {"id": "PRRC_bot_1", "body": "present"},
                null
            ]}
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary).await;
    let pr = &out.data["pullRequests"][0];
    assert!(pr.get("botEntries").is_none(), "{pr}");
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .is_some_and(|s| s.contains("botEntries.reviewComments unread (GraphQL failed)"))),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);
}

/// Summary rows answered from `warm_pull_requests`'s aliased batch still run
/// the `nodes(ids:)` follow-up for rows that hold bot inline comments.
#[tokio::test]
async fn warmed_summary_rows_fetch_bot_thread_bodies_from_memo_answers() {
    let bot_inline = [thread_entry("PRRC_7", "coderabbitai", "Bot")];
    let human_inline = [thread_entry("PRRC_8", "amy", "User")];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("r1: repository"))
        .respond_with(move |request: &wiremock::Request| {
            let sent: Value = serde_json::from_slice(&request.body).expect("batch GraphQL");
            assert_no_body_under_review_threads(sent["query"].as_str().expect("query"));
            ResponseTemplate::new(200).set_body_json(json!({
                "data": {
                    "r0": {"pullRequest": {
                        "totalCommentsCount": 1,
                        "comments": connection(0, &[]),
                        "reviews": connection(0, &[]),
                        "reviewThreads": connection(1, &[
                            json!({"comments": connection(1, &bot_inline)}),
                        ]),
                    }},
                    "r1": {"pullRequest": {
                        "totalCommentsCount": 1,
                        "comments": connection(0, &[]),
                        "reviews": connection(0, &[]),
                        "reviewThreads": connection(1, &[
                            json!({"comments": connection(1, &human_inline)}),
                        ]),
                    }}
                }
            }))
        })
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("PullRequestReviewComment"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"nodes": [{"id": "PRRC_7", "body": "bot nit on #7"}]}
        })))
        .expect(1)
        .mount(&server)
        .await;
    for number in [7, 8] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/pulls/{number}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "number": number, "title": "Fix", "state": "open", "body": "",
                "user": {"login": "bob"}, "labels": [], "draft": false,
                "base": {"ref": "main", "sha": BASE}, "head": {"ref": "feat", "sha": HEAD},
                "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-02T00:00:00Z",
                "comments": 0, "review_comments": 1, "commits": 1, "changed_files": 1,
                "additions": 1, "deletions": 0
            })))
            .expect(1)
            .mount(&server)
            .await;
    }

    let provider = one_shot_provider(&server);
    let rows = [7, 8].map(
        |number| json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": number, "sections": ["stats"]}),
    );
    let warms = rows
        .iter()
        .map(|row| super::super::PullRequestWarm::of(row).expect("a summary"))
        .collect::<Vec<_>>();
    let memo = Arc::new(octocode_github::RefMemo::new().warming_pull_requests());
    super::super::warm_pull_requests(&provider.transport, &warms, &memo, &default_context()).await;
    memo.refs_known();

    let mut got = Vec::new();
    for row in rows {
        let request = HistoryItemRequest::from_row(row).expect("valid row");
        let context = default_context().with_ref_memo(memo.clone());
        let out = execute(&provider, &request, &context, &Passthrough)
            .await
            .expect("history item");
        assert!(out.data.get("warnings").is_none(), "{}", out.data);
        assert_sealed_valid(&out.data);
        got.push(out.data["pullRequests"][0].get("botEntries").cloned());
    }
    assert_eq!(
        got,
        [
            Some(json!({"reviewComments": {"count": 1, "chars": "bot nit on #7".len()}})),
            None
        ]
    );
}

/// When GraphQL `errors[]` names selected summary fields (`reviewThreads`,
/// `comments`, `reviews`, `totalCommentsCount`), those fields are dropped
/// rather than counted as empty or partial, and the unread warning names them.
#[tokio::test]
async fn summary_errors_naming_selected_connections_drop_those_counts_and_disclose_unread() {
    let summary = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7, "sections": ["stats"]});

    // Case 1: `reviewThreads` nulled with an error in `errors[]` — keeps `comments` and `reviews`,
    // omits `reviewComments`, sends no follow-up node read, and warns `botEntries.reviewComments unread`.
    let comments = [authored_entry("coderabbitai", "Bot", "kept walkthrough")];
    let reviews = [authored_entry(
        "copilot-pull-request-reviewer",
        "Bot",
        "kept review",
    )];
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 5,
                "comments": connection(1, &comments),
                "reviews": connection(1, &reviews),
                "reviewThreads": null,
            }}},
            "errors": [{
                "message": "Resource not accessible by integration",
                "path": ["repository", "pullRequest", "reviewThreads"]
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary.clone()).await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(pr["totalCommentsCount"], 5, "{pr}");
    assert_eq!(
        pr["botEntries"],
        json!({
            "comments": {"count": 1, "chars": "kept walkthrough".len()},
            "reviews": {"count": 1, "chars": "kept review".len()},
        }),
        "{pr}"
    );
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .is_some_and(|s| s.contains("botEntries.reviewComments unread (GraphQL failed)"))),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);

    // Case 2: `comments` has a node-level error (partial nodes) and `totalCommentsCount` errored;
    // `comments` bot count is dropped (never understated from partial nodes), `reviews` stays,
    // and both `totalCommentsCount` and `botEntries.comments` are disclosed unread.
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": null,
                "comments": {"totalCount": 2, "nodes": [comments[0].clone(), Value::Null]},
                "reviews": connection(1, &reviews),
                "reviewThreads": connection(0, &[]),
            }}},
            "errors": [
                {
                    "message": "Could not resolve comment",
                    "path": ["repository", "pullRequest", "comments", "nodes", 1]
                },
                {
                    "message": "Count unavailable",
                    "path": ["repository", "pullRequest", "totalCommentsCount"]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary.clone()).await;
    let pr = &out.data["pullRequests"][0];
    assert!(pr.get("totalCommentsCount").is_none(), "{pr}");
    assert_eq!(
        pr["botEntries"],
        json!({"reviews": {"count": 1, "chars": "kept review".len()}}),
        "{pr}"
    );
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w.as_str().is_some_and(|s| {
            s.contains("totalCommentsCount and botEntries.comments unread (GraphQL failed)")
                && s.contains("commentsCount counts the conversation only.")
        })),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);

    // Case 3: all three discussion connections and `totalCommentsCount` errored ->
    // collapses to `summary_counts_unread` (`totalCommentsCount and botEntries unread`).
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": null,
                "comments": null,
                "reviews": null,
                "reviewThreads": null,
            }}},
            "errors": [
                {"message": "err", "path": ["repository", "pullRequest", "totalCommentsCount"]},
                {"message": "err", "path": ["repository", "pullRequest", "comments"]},
                {"message": "err", "path": ["repository", "pullRequest", "reviews"]},
                {"message": "err", "path": ["repository", "pullRequest", "reviewThreads"]}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary).await;
    let pr = &out.data["pullRequests"][0];
    assert!(pr.get("totalCommentsCount").is_none(), "{pr}");
    assert!(pr.get("botEntries").is_none(), "{pr}");
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w.as_str().is_some_and(|s| {
            s.contains("totalCommentsCount and botEntries unread (GraphQL failed)")
        })),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);
}

/// Even when `errors[]` is absent, an omitted summary connection key or a
/// connection whose `nodes` is not an array (`{"nodes": null}`) is treated as
/// unread rather than silently counted as zero bot entries.
#[tokio::test]
async fn summary_omitted_or_nodes_null_connections_disclose_unread_without_errors() {
    let summary = json!({"operation": "pullRequest", "owner": "a", "repo": "b", "number": 7, "sections": ["stats"]});
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("totalCommentsCount"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"repository": {"pullRequest": {
                "totalCommentsCount": 4,
                "reviews": {"totalCount": 2, "nodes": null},
                "reviewThreads": connection(0, &[]),
            }}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    mount_rest_pr(&server, 1).await;
    let out = read(&server, summary).await;
    let pr = &out.data["pullRequests"][0];
    assert_eq!(pr["totalCommentsCount"], 4, "{pr}");
    assert!(pr.get("botEntries").is_none(), "{pr}");
    let warnings = out.data["warnings"].as_array().expect("warnings");
    assert!(
        warnings.iter().any(|w| w.as_str().is_some_and(|s| {
            s.contains("botEntries.comments and botEntries.reviews unread (GraphQL failed).")
        })),
        "{warnings:?}"
    );
    assert_sealed_valid(&out.data);
}
