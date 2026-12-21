//! A pull request's commit list: one headline row per commit (its
//! `commitSha` reads the whole message), GitHub's 250-commit cap stated on
//! page 1, and the comparison of the PR's base and head commits as the walk
//! that reaches every commit.
use super::*;

fn sha(i: usize) -> String {
    format!("{i:040x}")
}

/// A pull request of `total` commits, each with a message body; GitHub's
/// PR commit list holds at most 250 of them and the comparison of its base
/// and head lists them all, in order.
async fn long_pull_request(server: &MockServer, total: usize) {
    mount_json(
        server,
        "/api/v3/repos/o/r/pulls/1",
        200,
        json!({
            "number":1,"title":"long","state":"open","user":{"login":"ada"},
            "head":{"sha":HEAD},"base":{"sha":BASE},"commits":total,"changed_files":0
        }),
    )
    .await;
    let commits = (0..total)
        .map(|i| {
            commit_raw(
                &sha(i),
                &format!("commit {i}\n\nWhy commit {i} exists, at length."),
            )
        })
        .collect::<Vec<_>>();
    // GitHub's PR list holds 250 commits picked from the range, not its
    // first 250: here every 26th commit is left out.
    let listed = if total > 250 {
        commits
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 26 != 0)
            .map(|(_, commit)| commit.clone())
            .take(250)
            .collect::<Vec<_>>()
    } else {
        commits.clone()
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/pulls/1/commits"))
        .respond_with(paged_like_github(server.uri(), listed, Value::Array))
        .mount(server)
        .await;
    let base_url = server.uri();
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/compare/{BASE}...{HEAD}")))
        .respond_with(move |request: &wiremock::Request| {
            let param = |key: &str| {
                request
                    .url
                    .query_pairs()
                    .find(|(name, _)| name == key)
                    .and_then(|(_, value)| value.parse::<usize>().ok())
            };
            let (page, per) = (param("page").unwrap_or(1), param("per_page").unwrap_or(30));
            let start = ((page - 1) * per).min(commits.len());
            let end = (start + per).min(commits.len());
            let mut response = ResponseTemplate::new(200).set_body_json(json!({
                "status":"ahead","ahead_by":total,"behind_by":0,"total_commits":total,
                "merge_base_commit":{"sha":BASE},"commits":commits[start..end],"files":[]
            }));
            if end < commits.len() {
                response = response.insert_header(
                    "Link",
                    format!(
                        "<{base_url}{}?per_page={per}&page={}>; rel=\"next\"",
                        request.url.path(),
                        page + 1
                    ),
                );
            }
            response
        })
        .mount(server)
        .await;
}

/// The commit SHAs a page lists, from a pull request's or a comparison's
/// commit rows.
fn listed_shas(data: &Value) -> Vec<String> {
    data.pointer("/pullRequests/0/commits")
        .or_else(|| data.get("commits"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|commit| {
            octocode_test_support::commit_field(commit, "commitSha")
                .as_str()
                .expect("sha")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn pr_commit_coverage_uses_the_list_before_message_filtering() {
    let commits = [
        commit_raw(HEAD, "Fix parser"),
        commit_raw(BASE, "Add tests"),
    ];
    for missing in [false, true] {
        let server = MockServer::builder().start().await;
        let total = commits.len() + usize::from(missing);
        mount_json(
            &server,
            "/api/v3/repos/o/r/pulls/1",
            200,
            json!({"number":1,"title":"t","state":"open","user":{"login":"ada"},
                "head":{"sha":HEAD},"base":{"sha":BASE},"commits":total,"changed_files":0}),
        )
        .await;
        mount_json(
            &server,
            "/api/v3/repos/o/r/pulls/1/commits",
            200,
            json!(commits),
        )
        .await;
        for (term, kept) in [("parser", 1), ("absent", 0)] {
            let out = read(
                &server,
                json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
                    "sections":["commits"],"matchString":[term]}),
            )
            .await;
            let row = &out["pullRequests"][0];
            assert_eq!(
                row["commits"].as_array().expect("commits").len(),
                kept,
                "{out}"
            );
            assert_eq!(row["terminalLimit"] == true, missing, "{out}");
            assert_eq!(
                row["partialReasons"]
                    .to_string()
                    .contains("providerCommitListLimit"),
                missing,
                "{out}"
            );
            assert!(
                out["warnings"].to_string().contains(&format!(
                    "matchString dropped {} of {} commits",
                    commits.len() - kept,
                    commits.len()
                )),
                "{out}"
            );
        }
    }
}

#[tokio::test]
async fn pull_request_commits_are_headline_rows() {
    let server = MockServer::builder().start().await;
    long_pull_request(&server, 3).await;
    let out = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
            "sections":["commits"]}),
    )
    .await;
    assert_history_page_contract(&out);
    let commits = out["pullRequests"][0]["commits"]
        .as_array()
        .expect("commits");
    assert_eq!(commits.len(), 3, "{out}");
    for commit in commits {
        let line = commit.as_str().expect("a headline row is one line");
        assert!(!line.contains("Why commit"), "no message body: {line}");
    }
}

#[tokio::test]
async fn past_the_commit_cap_page_one_says_so_and_the_walk_reaches_every_commit() {
    let server = MockServer::builder().start().await;
    long_pull_request(&server, 260).await;
    let first = read(
        &server,
        json!({"operation":"pullRequest","owner":"o","repo":"r","number":1,
            "sections":["commits"]}),
    )
    .await;
    assert_history_page_contract(&first);
    let warnings = first["pullRequests"][0]["warnings"]
        .as_array()
        .or_else(|| first["warnings"].as_array())
        .cloned()
        .unwrap_or_default();
    assert!(
        warnings.iter().any(|warning| warning
            .as_str()
            .is_some_and(|text| text.contains("250") && text.contains("260"))),
        "page 1 states the cap and the count: {first}"
    );
    let mut seen = listed_shas(&first);
    let mut next = first.pointer("/pullRequests/0/next/nextPage").cloned();
    let mut reads = 1;
    while let Some(call) = next.take() {
        reads += 1;
        assert!(reads <= 30, "the walk ends");
        let input = octocode_runtime_base::contracts::validate_saved(
            "ghGetHistoryItem",
            call["input"].clone(),
        )
        .expect("executable walk");
        let [row] = input["queries"].as_array().expect("rows").as_slice() else {
            panic!("one commit walk: {input}");
        };
        let data = read(&server, row.clone()).await;
        assert_ne!(
            data["isPartial"], true,
            "a walk page is not partial: {data}"
        );
        seen.extend(listed_shas(&data));
        next = data
            .pointer("/pullRequests/0/next/nextPage")
            .or_else(|| data.pointer("/next/nextPage"))
            .cloned();
    }
    assert_eq!(seen, (0..260).map(sha).collect::<Vec<_>>());
}
