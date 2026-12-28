//! One exit: while a section the read asked for has more, the row's one
//! linear walk (`next.nextPage`, the reply's top-level `next`) continues it;
//! a row's other `next.*` are branches the read did not ask for.
use super::*;

/// A pull request with `total` discussion comments and `total` inline
/// review comments, each listed like GitHub (100 per batch).
async fn discussed_pull_request(server: &MockServer, total: usize) {
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({
            "number":1,"title":"talk","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD},"base":{"sha":BASE},"changed_files":0,
            "comments":total,"review_comments":total
        }),
    )
    .await;
    let comment = |kind: &str, i: usize| {
        json!({"id":i + 1,"user":{"login":"ada"},"body":format!("{kind} {i}"),
            "created_at":"2024-01-01T00:00:00Z","path":"a.rs","line":1,
            "commit_id":HEAD,"side":"RIGHT"})
    };
    for (route, kind) in [
        ("/api/v3/repos/o/r/issues/1/comments", "said"),
        ("/api/v3/repos/o/r/pulls/1/comments", "inline"),
    ] {
        let items = (0..total).map(|i| comment(kind, i)).collect::<Vec<_>>();
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(paged_like_github(server.uri(), items, Value::Array))
            .mount(server)
            .await;
    }
}

/// The rows the row's one walk continues: `next.nextPage`'s query rows.
fn walk_rows(row: &Value) -> Vec<Value> {
    row.pointer("/next/nextPage/input/queries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn every_open_asked_section_continues_through_the_rows_one_walk() {
    let server = MockServer::builder().start().await;
    discussed_pull_request(&server, 150).await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
            "sections":["comments","reviewComments"]}),
    )
    .await;
    assert_history_page_contract(&out);
    let pr = &out["pullRequests"][0];
    for section in ["comments", "reviewComments", "commentBody"] {
        assert!(pr["next"].get(section).is_none(), "{section}: {pr}");
    }
    let rows = walk_rows(pr);
    let sections = rows
        .iter()
        .map(|row| row["sections"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        sections,
        vec![json!(["comments"]), json!(["reviewComments"])],
        "one walk continues both sections: {pr}"
    );
}

#[tokio::test]
async fn following_only_the_walk_reaches_every_entry_once() {
    let server = MockServer::builder().start().await;
    discussed_pull_request(&server, 150).await;
    let mut queue = vec![json!({"operation":"pullRequest","owner":"o","repo":"r",
        "number":1,"sections":["comments","reviewComments"]})];
    let (mut said, mut inline) = (Vec::new(), Vec::new());
    let mut reads = 0;
    while let Some(query) = queue.pop() {
        reads += 1;
        assert!(reads <= 10, "the walk ends");
        let out = read(&server, query).await;
        let pr = &out["pullRequests"][0];
        for (key, seen) in [("comments", &mut said), ("reviewComments", &mut inline)] {
            seen.extend(
                pr[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|entry| entry["body"].as_str().unwrap_or_default().to_owned()),
            );
        }
        for (name, call) in pr["next"].as_object().into_iter().flatten() {
            assert_eq!(name, "nextPage", "only the walk continues: {pr}");
            let input = octocode_runtime_base::contracts::validate_saved(
                "ghGetHistoryItem",
                call["input"].clone(),
            )
            .expect("executable walk");
            queue.extend(input["queries"].as_array().into_iter().flatten().cloned());
        }
    }
    for (kind, seen) in [("said", said), ("inline", inline)] {
        assert_eq!(
            seen,
            (0..150).map(|i| format!("{kind} {i}")).collect::<Vec<_>>(),
            "{kind}"
        );
    }
}

#[tokio::test]
async fn a_summary_keeps_its_section_reads_as_branches() {
    let server = MockServer::builder().start().await;
    let files = (0..3)
        .map(|i| changed_file(&format!("f{i}.rs")))
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/commits/{HEAD}")))
        .respond_with(paged_like_github(server.uri(), files, |files| {
            let mut raw = commit_raw(HEAD, "three files");
            raw["parents"] = json!([{"sha":BASE}]);
            raw["files"] = json!(files);
            raw
        }))
        .mount(&server)
        .await;
    let out = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD}),
    )
    .await;
    assert!(out["next"].get("nextPage").is_none(), "{out}");
    assert!(out["next"]["files"].is_object(), "{out}");
}
