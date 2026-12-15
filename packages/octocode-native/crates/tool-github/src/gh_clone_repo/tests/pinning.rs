//! Commit pinning: the commit a ref names now, the default branch and the canonical name key one checkout.
use super::bench::*;
use super::*;
use octocode_test_support::json_fixture;

/// A branch that moved since its checkout is checked out again at its new
/// commit, never served stale; the same commit named by its SHA shares the
/// branch's checkout.
#[tokio::test]
async fn checkouts_are_keyed_by_the_commit_the_ref_names_now() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let provider = one_shot_provider(&server);
    let first = bench.fixture.first_commit.clone();
    answer_commit(&server, "main", ALICE, commit(&first)).await;
    answer_commit(&server, &first, ALICE, commit(&first)).await;
    let before = clone_as(&bench, &provider, &query(), ALICE)
        .await
        .unwrap_or_else(|_| panic!("first clone"));
    let by_sha = clone_as(
        &bench,
        &provider,
        &GhCloneRepoQuery {
            ref_: Some(reference(&first)),
            ..query()
        },
        ALICE,
    )
    .await
    .unwrap_or_else(|_| panic!("clone by SHA"));
    assert_eq!(by_sha.location.path, before.location.path);
    assert_eq!(by_sha.location.ref_, None, "a request's ref is not echoed");

    let second = bench.fixture.push_second();
    server.reset().await;
    answer_commit(&server, "main", ALICE, commit(&second)).await;
    let after = clone_as(&bench, &provider, &query(), ALICE)
        .await
        .unwrap_or_else(|_| panic!("moved branch"));
    assert_eq!(after.location.commit_sha, second);
    assert_ne!(after.location.path, before.location.path);
}

/// An unbranched request pins the default branch the repository names, and
/// a renamed repository is checked out under its canonical name: the old
/// name's request follows GitHub's redirect.
#[tokio::test]
async fn the_default_branch_and_canonical_name_pin_the_checkout() {
    use wiremock::matchers::{method, path};
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::at(mock_endpoint(&server));
    let provider = one_shot_provider(&server);
    let redirect = |to: &str| {
        wiremock::ResponseTemplate::new(301).insert_header(
            "location",
            format!("{}/api/v3/repositories/1{to}", server.uri()),
        )
    };
    for (from, to) in [("", ""), ("/commits/HEAD", "/commits/HEAD")] {
        wiremock::Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/old-owner/fixture-repo{from}")))
            .respond_with(redirect(to))
            .mount(&server)
            .await;
    }
    wiremock::Mock::given(method("GET"))
        .and(path("/api/v3/repositories/1"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{
                    "default_branch": "main",
                    "full_name": "fixture-owner/fixture-repo"
                }"#,
            )),
        )
        .mount(&server)
        .await;
    wiremock::Mock::given(method("GET"))
        .and(path("/api/v3/repositories/1/commits/HEAD"))
        .respond_with(commit(&bench.fixture.first_commit))
        .mount(&server)
        .await;
    let renamed = GhCloneRepoQuery {
        owner: "old-owner".parse().expect("owner"),
        ..unbranched()
    };
    let cloned = clone_as(&bench, &provider, &renamed, ALICE)
        .await
        .unwrap_or_else(|failure| panic!("renamed clone: {failure:?}"));
    assert_eq!(cloned.location.ref_.as_deref(), Some("main"));
    assert_eq!(cloned.location.commit_sha, bench.fixture.first_commit);
    assert!(cloned.location.path.contains("fixture-owner"), "{cloned:?}");
    assert_eq!(
        cloned.warnings,
        [
            "Repository old-owner/fixture-repo was renamed to fixture-owner/fixture-repo: use that name."
        ],
        "the rename is stated, as the other GitHub tools state it"
    );
}

/// GitHub owner and repository names are case-insensitive: a request that
/// spells them in another case shares the checkout of the same commit.
#[tokio::test]
async fn owner_and_repo_case_variants_share_one_checkout() {
    use wiremock::matchers::{method, path};
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::at(mock_endpoint(&server));
    let provider = one_shot_provider(&server);
    let first = bench.fixture.first_commit.clone();
    answer_commit(&server, "main", ALICE, commit(&first)).await;
    wiremock::Mock::given(method("GET"))
        .and(path(
            "/api/v3/repos/Fixture-Owner/FIXTURE-REPO/commits/main",
        ))
        .respond_with(commit(&first))
        .mount(&server)
        .await;
    let lower = clone_as(&bench, &provider, &query(), ALICE)
        .await
        .unwrap_or_else(|failure| panic!("first clone: {failure:?}"));
    let upper = clone_as(
        &bench,
        &provider,
        &GhCloneRepoQuery {
            owner: "Fixture-Owner".parse().expect("owner"),
            repo: "FIXTURE-REPO".parse().expect("repo"),
            ..query()
        },
        ALICE,
    )
    .await
    .unwrap_or_else(|failure| panic!("case variant: {failure:?}"));
    assert_eq!(upper.location.path, lower.location.path);
    assert!(upper.warnings.is_empty(), "{upper:?}");
}

/// Mount `git/trees/{reference}` of the fixture repository answering `entries`
/// (names of the folder's blobs), or 404 when `None`.
async fn answer_tree(server: &wiremock::MockServer, reference: &str, entries: Option<&[&str]>) {
    use wiremock::matchers::{method, path};
    let response = match entries {
        None => not_found(),
        Some(names) => wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "sha": "tree",
            "truncated": false,
            "tree": names
                .iter()
                .map(|name| serde_json::json!({"path": name, "type": "blob", "mode": "100644"}))
                .collect::<Vec<_>>(),
        })),
    };
    wiremock::Mock::given(method("GET"))
        .and(path(format!(
            "/api/v3/repos/fixture-owner/fixture-repo/git/trees/{reference}"
        )))
        .respond_with(response)
        .mount(server)
        .await;
}

/// A scope none of whose paths the pinned commit has is refused from the
/// API's trees before git runs, naming the ref and the commit it resolved to.
#[tokio::test]
async fn a_scope_the_commit_lacks_fails_before_any_fetch() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::at(mock_endpoint(&server));
    let provider = one_shot_provider(&server);
    let first = bench.fixture.first_commit.clone();
    answer_commit(&server, "main", ALICE, commit(&first)).await;
    answer_tree(&server, &first, Some(&["README.md"])).await;
    answer_tree(&server, &format!("{first}:src"), None).await;
    let Err(CloneFailure::Clone(error)) = clone_as(
        &bench,
        &provider,
        &GhCloneRepoQuery {
            paths: many(&["src/compiler", "nope"]),
            ..query()
        },
        ALICE,
    )
    .await
    else {
        panic!("a scope with no existing path must fail");
    };
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(error.message.contains(&first[..7]), "{error:?}");
    assert!(error.message.contains("main"), "{error:?}");
    assert!(
        error
            .calls
            .is_some_and(|calls| calls["viewTree"].is_object())
    );
    assert_eq!(bench.clones_seen(), 0, "git must not have fetched");
}

/// One existing path keeps the clone going: the scope narrows as before.
#[tokio::test]
async fn a_scope_with_an_existing_path_still_clones() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::at(mock_endpoint(&server));
    let provider = one_shot_provider(&server);
    let first = bench.fixture.first_commit.clone();
    answer_commit(&server, "main", ALICE, commit(&first)).await;
    answer_tree(&server, &first, Some(&["src", "other"])).await;
    let cloned = clone_as(
        &bench,
        &provider,
        &GhCloneRepoQuery {
            paths: many(&["src", "nope"]),
            ..query()
        },
        ALICE,
    )
    .await
    .unwrap_or_else(|failure| panic!("clone: {failure:?}"));
    // The scope holds fewer paths than asked: it is stated.
    assert_eq!(cloned.location.paths, Some(vec!["src".to_owned()]));
    let calls = server.received_requests().await.expect("recorded requests");
    let trees = calls
        .iter()
        .filter(|r| r.url.path().contains("/git/trees/"))
        .count();
    assert_eq!(trees, 1, "sibling paths share their parent tree");
}

/// The pin carries what REST said of the repository's visibility to git: a
/// repository its metadata states private is fetched with the credential on
/// git's first request when the git that runs can send it so
/// ([`PROACTIVE_AUTH_FLOOR`]); a public one is fetched as before.
#[tokio::test]
async fn a_repository_rest_reported_private_is_fetched_with_the_credential_first() {
    use wiremock::matchers::{method, path};
    let version = {
        let bench = Bench::new();
        let context = bench.context();
        bench
            .runner
            .assert_available(&crate::gh_git::control(&context))
            .expect("git")
    };
    for private in [true, false] {
        let server = wiremock::MockServer::builder().start().await;
        let bench = Bench::at(mock_endpoint(&server));
        let provider = one_shot_provider(&server);
        wiremock::Mock::given(method("GET"))
            .and(path("/api/v3/repos/fixture-owner/fixture-repo"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({"default_branch": "main", "private": private}),
                ),
            )
            .mount(&server)
            .await;
        answer_commit(&server, "HEAD", ALICE, commit(&bench.fixture.first_commit)).await;
        clone_as(&bench, &provider, &unbranched(), ALICE)
            .await
            .unwrap_or_else(|failure| panic!("clone: {failure:?}"));
        let steps = bench
            .runner
            .steps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sent_first = steps.iter().any(|(_, _, args)| {
            args.iter()
                .any(|argument| argument == "http.proactiveAuth=basic")
        });
        assert_eq!(
            sent_first,
            private && version >= crate::gh_git::PROACTIVE_AUTH_FLOOR,
            "private {private}, git {version:?}: {steps:?}"
        );
    }
}
