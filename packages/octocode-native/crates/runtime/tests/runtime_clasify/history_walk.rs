//! A ghGetHistoryItem source is walked page by page only as far as the
//! row's request budget covers: an unbudgeted row judges what its one
//! request holds, never reads the whole item first to price and refuse it,
//! and offers the rest as the row's next page, which bills again.
//! Walking every next page judges every changed file.

use super::{clasify, noul, sent};
use crate::support::{Workspace, clasify_runtime, github_api};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The pull request's changed files: together past what the default request
/// window holds once the prompt is learned, each far within it.
const FILES: usize = 24;
/// Each file's added lines.
const LINES: usize = 400;

fn file(at: usize) -> String {
    format!("src/mod{at:02}.rs")
}

/// A patch of `lines` added lines.
fn patch(at: usize, lines: usize) -> String {
    let mut patch = format!("@@ -1,0 +1,{lines} @@\n");
    for line in 1..=lines {
        patch.push_str(&format!("+let value_{at}_{line} = compute_{at}({line});\n"));
    }
    patch
}

async fn github() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/9"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 9, "title": "Many modules", "state": "open", "draft": false,
            "body": "Adds the modules.", "user": {"login": "alice"}, "labels": [],
            "head": {"sha": "0123456789abcdef0123456789abcdef01234567", "ref": "feat"},
            "base": {"ref": "main"},
            "created_at": "2024-01-01T00:00:00Z", "updated_at": "2024-01-02T00:00:00Z",
            "comments": 0, "review_comments": 0,
            "changed_files": FILES, "additions": FILES * LINES, "deletions": 0
        })))
        .mount(&server)
        .await;
    let files: Vec<Value> = (0..FILES)
        .map(|at| {
            json!({"sha":"1111111111111111111111111111111111111111","filename":file(at),
                "status":"added","additions":LINES,"deletions":0,"changes":LINES,"patch":patch(at, LINES)})
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/9/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Value::Array(files)))
        .mount(&server)
        .await;
    server
}

/// Answers every question no.
async fn provider() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .keys()
                .map(|id| (id.clone(), json!({"type":"noul","noul":0.03})))
                .collect::<serde_json::Map<_, _>>();
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-test","answers":answers,
                "usage":{"input_tokens":40,"output_tokens":4},
            }))
        })
        .mount(&server)
        .await;
    server
}

/// The changed files a units row judged: the path each unit names.
fn judged_files(data: &Value) -> BTreeSet<String> {
    let text = data.to_string();
    (0..FILES)
        .map(file)
        .filter(|path| text.contains(path.as_str()))
        .collect()
}

#[tokio::test]
async fn an_unbudgeted_history_item_judges_what_its_request_covers_and_walks_on() {
    let github = github().await;
    let server = provider().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &github_api(&github));
    let row = json!({"operation":"evaluate",
        "source":{"tool":"ghGetHistoryItem","query":{"operation":"pullRequest",
            "owner":"a","repo":"b","number":9,"sections":["patches"]}},
        "questions":{"q":noul("The change opens a socket.")}});
    let out = clasify(&runtime, vec![row]).await;
    let data = &out["results"][0]["data"];
    assert!(
        data.get("errorCode").is_none(),
        "judged, not refused: {out}"
    );
    // What the one request it names could spend (its window of input
    // tokens, at the price the learned prompt allows), after the request
    // that learned the prompt: the requests planned are the ones sent.
    let calls = data["usage"]["calls"].as_u64().expect("calls");
    assert!(calls >= 2, "{out}");
    assert_eq!(data["usage"]["requestsPlanned"], calls, "{out}");
    assert_eq!(sent(&server).await.len() as u64, calls, "{out}");
    let first = judged_files(data);
    assert!(
        !first.is_empty() && first.len() < FILES,
        "a part of the item: {out}"
    );
    assert!(
        data["warnings"].to_string().contains("budget"),
        "the stop names the budget: {out}"
    );
    // Every next page judges on, until the item is judged whole.
    let mut judged = first;
    let mut next = out["next"].clone();
    let mut pages = 1;
    while next.is_object() {
        pages += 1;
        assert!(pages <= FILES, "the walk ends: {next}");
        let page = crate::support::Run::run(
            &runtime,
            "next".into(),
            next["tool"].as_str().expect("tool").to_owned(),
            next["input"].clone(),
        )
        .await
        .expect("the next page runs")
        .structured_content
        .into_value();
        let data = &page["results"][0]["data"];
        assert!(data.get("errorCode").is_none(), "{page}");
        // What one named request could spend, as planned.
        assert_eq!(
            data["usage"]["calls"], data["usage"]["requestsPlanned"],
            "{page}"
        );
        judged.extend(judged_files(data));
        next = page["next"].clone();
    }
    assert_eq!(judged.len(), FILES, "every changed file is judged");
    runtime.close().await;
}

/// The changed file of pull request 10, the one `include` narrows it to.
const LOCK: &str = "deps/crates/vendor/icu_calendar-v2/Cargo.lock";

/// The hunk starts of [`LOCK`]'s patch, `hunks` of them.
fn lock_starts(hunks: usize) -> Vec<usize> {
    (0..hunks).map(|at| 10 + at * 31).collect()
}

/// A patch of `hunks` hunks, each `lines` changed lines long.
fn lock_patch(hunks: usize, lines: usize) -> String {
    lock_starts(hunks)
        .iter()
        .map(|start| {
            let mut hunk = format!("@@ -{start},{lines} +{start},{lines} @@ [[package]]\n");
            for line in 0..lines {
                hunk.push_str(&format!(
                    "-version = v{start}x{line}a\n+version = v{start}x{line}b\n"
                ));
            }
            hunk
        })
        .collect()
}

/// Pull request 10 as nodejs/node#67070 lists it under `include`: a
/// rename with no patch beside [`LOCK`], whose patch alone is the whole
/// patch stream and spans several pages.
async fn github_one_file(hunks: usize, lines: usize) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 10, "title": "Update the vendored crates", "state": "open", "draft": false,
            "body": "Bumps the lock files.", "user": {"login": "alice"}, "labels": [],
            "head": {"sha": "0123456789abcdef0123456789abcdef01234567", "ref": "feat"},
            "base": {"ref": "main"},
            "created_at": "2024-01-01T00:00:00Z", "updated_at": "2024-01-02T00:00:00Z",
            "comments": 0, "review_comments": 0,
            "changed_files": 2, "additions": hunks * lines, "deletions": hunks * lines
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/pulls/10/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"sha":"2222222222222222222222222222222222222222","filename":"deps/crates/vendor/syn-v3/Cargo.lock",
                "previous_filename":"deps/crates/vendor/syn-v2/Cargo.lock",
                "status":"renamed","additions":0,"deletions":0,"changes":0},
            {"sha":"1111111111111111111111111111111111111111","filename":LOCK,
                "status":"modified","additions":hunks * lines,"deletions":hunks * lines,
                "changes":2 * hunks * lines,"patch":lock_patch(hunks, lines)}
        ])))
        .mount(&server)
        .await;
    server
}

/// Answers every question yes, so every judged unit is shown by its key.
async fn yes_provider() -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/v1/systemone"))
        .respond_with(|request: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&request.body).expect("provider body");
            let answers = body["questions"]
                .as_object()
                .expect("questions")
                .keys()
                .map(|id| (id.clone(), json!({"type":"noul","noul":0.97})))
                .collect::<serde_json::Map<_, _>>();
            ResponseTemplate::new(200).set_body_json(json!({
                "model":"jev-test","answers":answers,
                "usage":{"input_tokens":40,"output_tokens":4},
            }))
        })
        .mount(&server)
        .await;
    server
}

fn lock_row(max_requests: Option<u64>) -> Value {
    let mut row = json!({"operation":"evaluate",
        "source":{"tool":"ghGetHistoryItem","query":{"operation":"pullRequest",
            "owner":"a","repo":"b","number":10,"sections":["patches"],"include":[LOCK]}},
        "questions":{"q":noul("The hunk bumps a crate's version.")}});
    if let Some(max) = max_requests {
        row["maxRequests"] = json!(max);
    }
    row
}

async fn follow(runtime: &octocode_native::runtime::ToolRuntime, next: &Value) -> Value {
    crate::support::Run::run(
        runtime,
        "next".into(),
        next["tool"].as_str().expect("tool").to_owned(),
        next["input"].clone(),
    )
    .await
    .expect("the next call runs")
    .structured_content
    .into_value()
}

fn unit_keys(data: &Value) -> Vec<String> {
    data["units"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.clone())
        .collect()
}

/// `include` narrows the item to one file with a patch, whose cut the tool
/// states only on the item: walking every next still judges each hunk
/// once, whole, keyed by its own line.
#[tokio::test]
async fn a_one_file_item_is_judged_hunk_by_hunk_across_its_pages() {
    let hunks = 400;
    let github = github_one_file(hunks, 1).await;
    let server = yes_provider().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &github_api(&github));
    let mut out = clasify(&runtime, vec![lock_row(None)]).await;
    let mut keys = Vec::new();
    let mut replies = 0;
    loop {
        replies += 1;
        assert!(replies <= hunks, "the walk ends: {out}");
        let data = &out["results"][0]["data"];
        assert!(data.get("errorCode").is_none(), "{out}");
        keys.extend(unit_keys(data));
        let Some(next) = out.get("next").filter(|next| next.is_object()).cloned() else {
            break;
        };
        out = follow(&runtime, &next).await;
    }
    let expected: Vec<String> = lock_starts(hunks)
        .iter()
        .map(|start| format!("10:{LOCK}:{start}"))
        .collect();
    let mut judged = keys.clone();
    judged.sort();
    let mut wanted = expected.clone();
    wanted.sort();
    assert_eq!(judged, wanted, "every hunk once, keyed by its line");
    assert!(replies > 1, "the item spans several replies");
    // Each hunk was sent to the judge whole: its first and last lines in
    // one request.
    let bodies: Vec<String> = sent(&server).await.iter().map(Value::to_string).collect();
    for start in lock_starts(hunks) {
        let (first, last) = (format!("v{start}x0a"), format!("v{start}x0b"));
        assert!(
            bodies
                .iter()
                .any(|body| body.contains(&first) && body.contains(&last)),
            "hunk {start} judged whole"
        );
    }
    runtime.close().await;
}

/// A refusal's price bounds what its confirm sends: `next.confirm` raises
/// `maxRequests` to the stated ceiling, and the walk it runs is the one the
/// refusal priced. Every next of the `maxRequests` walk then does what its
/// warning says, and walking them judges every hunk once.
#[tokio::test]
async fn a_confirmed_walk_sends_no_more_than_its_refusal_quoted() {
    let hunks = 400;
    let github = github_one_file(hunks, 1).await;
    let server = yes_provider().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &github_api(&github));
    let out = clasify(&runtime, vec![lock_row(Some(1))]).await;
    let data = &out["results"][0]["data"];
    assert_eq!(data["errorCode"], "classificationOverBudget", "{out}");
    assert_eq!(
        sent(&server).await.len(),
        0,
        "a refusal sends nothing: {out}"
    );
    let planned = data["usage"]["requestsPlanned"].as_u64().expect("planned");
    let ceiling = data["usage"]["requestsCeiling"].as_u64().expect("ceiling");
    let confirm = data["next"]["confirm"].clone();
    assert!(confirm.is_object(), "{out}");
    let mut out = follow(&runtime, &confirm).await;
    let data = &out["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{out}");
    let calls = data["usage"]["calls"].as_u64().expect("calls");
    assert!(
        calls <= planned && calls <= ceiling,
        "the confirm sent {calls}, quoted {planned} planned, {ceiling} at most: {out}"
    );
    let mut spent = calls;
    let (mut keys, mut note) = (Vec::new(), String::new());
    let (mut replies, mut confirmations) = (1, 0);
    let mut approval = None;
    loop {
        replies += 1;
        assert!(replies <= 4 * hunks, "the walk ends");
        let data = &out["results"][0]["data"];
        keys.extend(unit_keys(data));
        if data["warnings"].to_string().contains("maxRequests") {
            note = data["warnings"].to_string();
        }
        if let Some(confirm) = data.pointer("/next/confirm") {
            approval = Some(confirm.clone());
        }
        let before = sent(&server).await.len();
        assert_eq!(before as u64, spent, "no automatic charges: {out}");
        let part = &out["results"][0]["rowPart"];
        if part["part"].as_u64() < part["of"].as_u64() {
            // An earlier part's next shows the rest of the same page, free.
            out = follow(&runtime, &out["next"]).await;
            assert_eq!(sent(&server).await.len(), before, "{out}");
            continue;
        }
        let (next, raised) = if let Some(confirm) = approval.take() {
            assert!(out.get("next").is_none(), "no automatic paid next: {out}");
            assert!(note.contains("next.confirm"), "{note}");
            let more = note
                .split_once("at most ")
                .and_then(|(_, text)| text.split_whitespace().next()?.parse::<u64>().ok())
                .expect("a quoted increase");
            confirmations += 1;
            (confirm, Some(more))
        } else if let Some(next) = out.get("next").filter(|next| next.is_object()) {
            (next.clone(), None)
        } else {
            break;
        };
        out = follow(&runtime, &next).await;
        let data = &out["results"][0]["data"];
        let sent_now = (sent(&server).await.len() - before) as u64;
        if let Some(more) = raised {
            assert!(sent_now <= more, "confirmed price exceeded: {note} {out}");
        }
        spent += sent_now;
        if data["errorCode"] == "classificationOverBudget" {
            assert_eq!(sent_now, 0, "a refusal sends nothing: {out}");
            assert!(
                raised.is_some() || note.contains("refused with its price"),
                "the warning named the refusal: {note}"
            );
            let quoted = data["usage"]["requestsPlanned"].as_u64().expect("planned");
            let confirm = data["next"]["confirm"].clone();
            out = follow(&runtime, &confirm).await;
            let data = &out["results"][0]["data"];
            assert!(data.get("errorCode").is_none(), "{out}");
            let calls = data["usage"]["calls"].as_u64().expect("calls");
            assert!(
                calls <= quoted,
                "confirm sent {calls}, quoted {quoted}: {out}"
            );
            spent += calls;
        }
        note.clear();
    }
    assert!(
        confirmations > 0,
        "a walk past maxRequests needs a separately priced confirmation"
    );
    assert_eq!(sent(&server).await.len() as u64, spent);
    keys.sort();
    let mut wanted: Vec<String> = lock_starts(hunks)
        .iter()
        .map(|start| format!("10:{LOCK}:{start}"))
        .collect();
    wanted.sort();
    assert_eq!(keys, wanted, "every hunk once, keyed by its line");
    runtime.close().await;
}

/// A history item's yes hunks are opened by `next.read` (D2): a
/// ghGetFileContent read of each yes hunk's file at the item's head commit,
/// its ranges the lines each hunk spans there, as its header states them.
#[tokio::test]
async fn a_history_items_yes_hunks_are_opened_by_next_read() {
    let (hunks, lines) = (3, 2);
    let head = "0123456789abcdef0123456789abcdef01234567";
    let github = github_one_file(hunks, lines).await;
    let file: String = (1..=120)
        .map(|line| format!("line {line} at head\n"))
        .collect();
    octocode_test_support::mock_http::list_in_trees(&github, "a", "b", LOCK).await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/v3/repos/a/b/contents/{}",
            LOCK.replace('/', "%2F")
        )))
        .and(wiremock::matchers::query_param("ref", head))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64",
            "content":base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &file),
            "size":file.len(),"sha":"3333333333333333333333333333333333333333","path":LOCK
        })))
        .mount(&github)
        .await;
    let server = yes_provider().await;
    let workspace = Workspace::new();
    let runtime = clasify_runtime(&workspace, &server, &github_api(&github));
    let out = clasify(&runtime, vec![lock_row(None)]).await;
    let data = &out["results"][0]["data"];
    assert!(data.get("errorCode").is_none(), "{out}");
    let read = &data["next"]["read"];
    assert_eq!(read["tool"], "ghGetFileContent", "{out}");
    let page = follow(&runtime, read).await;
    let read_data = &page["results"][0]["data"];
    assert_eq!(read_data["commitSha"], head, "{page}");
    let content = read_data["content"].as_str().unwrap_or_default();
    let starts = lock_starts(hunks);
    for line in 1..=120 {
        let spanned = starts
            .iter()
            .any(|start| (*start..*start + lines).contains(&line));
        assert_eq!(
            content.contains(&format!("line {line} at head")),
            spanned,
            "line {line}: {page}"
        );
    }
    runtime.close().await;
}
