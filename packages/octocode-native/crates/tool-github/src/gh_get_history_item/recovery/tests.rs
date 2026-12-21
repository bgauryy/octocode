use super::*;
use octocode_test_support::json_fixture;

/// A missing pull request, issue, or commit SHA lists the repository's
/// recent ones; another failure kind (rate limit, auth) gets no lead.
#[test]
fn missing_items_list_where_the_right_one_is() {
    for (operation, name) in [
        ("pullRequest", "findPullRequest"),
        ("issue", "findIssue"),
        ("commit", "findCommit"),
    ] {
        let query =
            json!({"operation":operation,"owner":"o","repo":"r","number":9,"ref":"0000000"});
        let next = recovery(ProviderErrorKind::NotFound, None, &query).expect(operation);
        assert_eq!(next[name]["tool"], "ghSearchHistory", "{next}");
        assert_eq!(
            next[name]["input"]["queries"][0],
            json!({"operation":operation,"owner":"o","repo":"r",
                "limit":crate::gh_shared::RECOVERY_LIMIT}),
            "{next}"
        );
        assert!(recovery(ProviderErrorKind::RateLimited, None, &query).is_none());
    }
    let commit = json_fixture(
        r#"{
            "operation": "commit",
            "owner": "o",
            "repo": "r",
            "ref": "0000000000000000000000000000000000000000"
        }"#,
    );
    let next = recovery(
        ProviderErrorKind::NotFound,
        Some(ProviderErrorReason::RefNotFound),
        &commit,
    )
    .expect("commit");
    assert!(next.get("findCommit").is_some(), "{next}");
}

/// [`super::super::run`] states a missing ref exactly as the runtime
/// dispatch did (tests/runtime_gh_default_branch.rs): the message names
/// the default branch and `viewRefs` lists the refs; a commit read offers
/// no read of the default branch's head (another question), a comparison
/// retries there, names its missing side, and offers no retry that would
/// compare the default branch with itself.
#[tokio::test]
async fn a_missing_ref_is_recovered_inside_the_tool() {
    use crate::gh_shared::test_support::{default_context, one_shot_provider};
    use octocode_runtime_base::security::scan::Passthrough;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "default_branch": "master",
                "full_name": "a/b",
                "private": false,
                "archived": false
            }"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json_fixture(
            r#"{"message": "No commit found for SHA: main"}"#,
        )))
        .mount(&server)
        .await;
    for resolved in ["next", "master"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/commits/{resolved}")))
            .respond_with(ResponseTemplate::new(200).set_body_string("a".repeat(40)))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/compare/"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let fail = async |row: Value| {
        let request = super::super::HistoryItemRequest::from_row(&row).expect("row");
        super::super::run(&provider, &request, &row, &default_context(), &Passthrough)
            .await
            .expect_err("missing ref")
    };
    let lead = |failure: &GhFailure, name: &str| {
        failure
            .calls
            .as_deref()
            .and_then(|next| next.get(name))
            .cloned()
            .unwrap_or(Value::Null)
    };

    let commit = fail(json_fixture(
        r#"{
            "operation": "commit",
            "owner": "a",
            "repo": "b",
            "ref": "main"
        }"#,
    ))
    .await;
    assert_eq!(commit.error.kind, ProviderErrorKind::NotFound);
    assert!(commit.message.contains("\"main\""), "{}", commit.message);
    assert!(
        commit
            .message
            .ends_with("; the default branch is \"master\"."),
        "{}",
        commit.message
    );
    assert!(lead(&commit, "atDefaultBranch").is_null());
    assert_eq!(lead(&commit, "viewRefs")["tool"], "ghStructure");

    let compare = fail(json_fixture(
        r#"{
            "operation": "compare",
            "owner": "a",
            "repo": "b",
            "baseRef": "main",
            "headRef": "next"
        }"#,
    ))
    .await;
    assert_eq!(
        compare.message,
        "Cannot compare main...next in a/b: \"main\" (baseRef) not found as a branch, tag, or SHA; the default branch is \"master\"."
    );
    let row = &lead(&compare, "atDefaultBranch")["input"]["queries"][0];
    assert_eq!(
        (&row["baseRef"], &row["headRef"]),
        (&json!("master"), &json!("next"))
    );
    assert_eq!(lead(&compare, "viewRefs")["tool"], "ghStructure");

    let same = fail(json_fixture(
        r#"{
            "operation": "compare",
            "owner": "a",
            "repo": "b",
            "baseRef": "main",
            "headRef": "master"
        }"#,
    ))
    .await;
    // No retry would compare two refs, and the missing side is still named.
    assert_eq!(
        same.message,
        "Cannot compare main...master in a/b: \"main\" (baseRef) not found as a branch, tag, or SHA"
    );
    assert!(lead(&same, "atDefaultBranch").is_null());
    assert!(!lead(&same, "viewRefs").is_null());
}

/// A version tag asked without (or with) its `v` prefix fails as a missing
/// ref; the failure names the spelling that exists and leads to the same
/// call at it, for a commit read and for each missing side of a comparison.
#[tokio::test]
async fn a_missing_version_tag_leads_to_its_other_spelling() {
    use crate::gh_shared::test_support::{default_context, one_shot_provider};
    use octocode_runtime_base::security::scan::Passthrough;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"default_branch": "master", "full_name": "a/b", "private": false, "archived": false}"#,
        )))
        .mount(&server)
        .await;
    for missing in ["5.0.0", "5.1.0"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/commits/{missing}")))
            .respond_with(
                ResponseTemplate::new(422)
                    .set_body_json(json_fixture(r#"{"message": "No commit found for SHA"}"#)),
            )
            .mount(&server)
            .await;
    }
    for resolved in ["v5.0.0", "v5.1.0"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/a/b/commits/{resolved}")))
            .respond_with(ResponseTemplate::new(200).set_body_string("a".repeat(40)))
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/compare/"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let fail = async |row: Value| {
        let request = super::super::HistoryItemRequest::from_row(&row).expect("row");
        super::super::run(&provider, &request, &row, &default_context(), &Passthrough)
            .await
            .expect_err("missing ref")
    };
    let spelled = |failure: &GhFailure| {
        failure.calls.as_deref().expect("leads")["atSpelledRef"]["input"]["queries"][0].clone()
    };

    let commit = fail(json_fixture(
        r#"{"operation": "commit", "owner": "a", "repo": "b", "ref": "5.0.0"}"#,
    ))
    .await;
    assert!(
        commit.message.contains("\"v5.0.0\" exists"),
        "{}",
        commit.message
    );
    assert_eq!(spelled(&commit)["ref"], "v5.0.0");

    let compare = fail(json_fixture(
        r#"{"operation": "compare", "owner": "a", "repo": "b", "baseRef": "5.0.0", "headRef": "5.1.0"}"#,
    ))
    .await;
    assert!(
        compare.message.contains("\"v5.0.0\" and \"v5.1.0\" exist"),
        "{}",
        compare.message
    );
    let row = spelled(&compare);
    assert_eq!(
        (&row["baseRef"], &row["headRef"]),
        (&json!("v5.0.0"), &json!("v5.1.0"))
    );
}

/// A missing ref in a repository GitHub redirected to a new name states
/// the rename once and leads (`viewRefs`) under the canonical name; a
/// repository that was never redirected states none.
#[tokio::test]
async fn a_missing_ref_of_a_renamed_repository_names_the_rename() {
    use crate::gh_shared::test_support::{default_context, one_shot_provider};
    use octocode_runtime_base::security::scan::Passthrough;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/main"))
        .respond_with(ResponseTemplate::new(301).insert_header(
            "location",
            format!("{}/api/v3/repositories/1/commits/main", server.uri()),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repositories/1/commits/main"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json_fixture(
            r#"{"message": "No commit found for SHA: main"}"#,
        )))
        .mount(&server)
        .await;
    for (name, full) in [("a/b", "c/d"), ("c/d", "c/d")] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"default_branch":"master","full_name":full,"private":false,"archived":false}),
            ))
            .mount(&server)
            .await;
    }
    let provider = one_shot_provider(&server);
    let row = json_fixture(
        r#"{
            "operation": "commit",
            "owner": "a",
            "repo": "b",
            "ref": "main"
        }"#,
    );
    let request = super::super::HistoryItemRequest::from_row(&row).expect("row");
    let failure = super::super::run(&provider, &request, &row, &default_context(), &Passthrough)
        .await
        .expect_err("missing ref");
    assert_eq!(
        failure
            .message
            .matches("Repository a/b was renamed to c/d: use that name.")
            .count(),
        1,
        "{}",
        failure.message
    );
    assert!(
        failure
            .message
            .contains("the default branch is \"master\"."),
        "{}",
        failure.message
    );
    let next = failure.calls.as_deref().expect("leads");
    let named = |lead: &str| {
        let query = &next[lead]["input"]["queries"][0];
        (query["owner"].clone(), query["repo"].clone())
    };
    assert!(next.get("atDefaultBranch").is_none(), "{next}");
    assert_eq!(named("viewRefs"), (json!("c"), json!("d")), "{next}");
}

#[test]
fn a_wrong_kind_lead_keeps_the_discussion_search_and_bot_filter() {
    let query = json!({
        "operation":"issue","owner":"o","repo":"r","number":9,"bots":false,
        "matchString":["Token"],"caseMode":"sensitive","regexEngine":"literal",
        "contextLines":{"before":1,"after":2}
    });
    let lead = recovery(
        ProviderErrorKind::NotFound,
        Some(ProviderErrorReason::IssueIsPullRequest),
        &query,
    )
    .expect("pull request lead");
    let row = &lead["readPullRequest"]["input"]["queries"][0];
    let mut expected = query.clone();
    expected["operation"] = json!("pullRequest");
    expected["sections"] = json!(["comments"]);
    assert_eq!(row, &expected);

    let mut mixed = expected;
    mixed["sections"] = json!(["comments", "patches"]);
    mixed["include"] = json!(["a.rs"]);
    let lead = recovery(
        ProviderErrorKind::NotFound,
        Some(ProviderErrorReason::PullRequestIsIssue),
        &mixed,
    )
    .expect("issue lead");
    let mut discussion = query;
    discussion["sections"] = json!(["comments"]);
    assert_eq!(lead["readIssue"]["input"]["queries"][0], discussion);
}

#[test]
fn an_issue_lead_never_turns_a_patch_search_into_a_comment_search() {
    let mut query = json!({
        "operation":"pullRequest","owner":"o","repo":"r","number":9,
        "matchString":["Token"],"caseMode":"sensitive","regexEngine":"literal",
        "contextLines":{"before":1,"after":2}
    });
    for explicit in [false, true] {
        if explicit {
            query["sections"] = json!(["patches"]);
        }
        let lead = recovery(
            ProviderErrorKind::NotFound,
            Some(ProviderErrorReason::PullRequestIsIssue),
            &query,
        )
        .expect("issue summary");
        assert_eq!(
            lead["readIssue"]["input"]["queries"][0],
            json!({
                "operation":"issue","owner":"o","repo":"r","number":9
            })
        );
    }
}

/// Two refs that exist but share no commit: the failure says so in GitHub's
/// words, is one no retry serves, blames neither ref, and leads to what each
/// side holds instead of to the refs listing.
#[tokio::test]
async fn unrelated_histories_are_stated_and_lead_to_each_side() {
    use crate::gh_shared::test_support::{default_context, one_shot_provider};
    use octocode_runtime_base::id::{error_class, error_codes::ErrorClass};
    use octocode_runtime_base::security::scan::Passthrough;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "default_branch": "main", "full_name": "a/b", "private": false, "archived": false
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/commits/"))
        .respond_with(ResponseTemplate::new(200).set_body_string("a".repeat(40)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/compare/"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "message": "No common ancestor between main and orphan."
        })))
        .mount(&server)
        .await;
    let row = json!({"operation": "compare", "owner": "a", "repo": "b",
        "baseRef": "main", "headRef": "orphan"});
    let failure = super::super::run(
        &one_shot_provider(&server),
        &super::super::HistoryItemRequest::from_row(&row).expect("valid row"),
        &row,
        &default_context(),
        &Passthrough,
    )
    .await
    .expect_err("no comparison");
    assert!(
        failure
            .message
            .contains("No common ancestor between main and orphan"),
        "{}",
        failure.message
    );
    assert!(
        !failure.message.contains("not found"),
        "{}",
        failure.message
    );
    assert_eq!(
        error_class(&failure.error.code().to_string()),
        ErrorClass::Unservable
    );
    let calls = failure.calls.as_deref().expect("leads");
    let calls = calls.as_object().expect("calls");
    // Each side's own commits, as runnable rows; no refs listing, no retry.
    let refs = calls
        .values()
        .map(|call| {
            let row = &call["input"]["queries"][0];
            assert_eq!(call["tool"], "ghSearchHistory", "{calls:?}");
            assert_eq!(row["operation"], "commit", "{calls:?}");
            octocode_runtime_base::contracts::validate(
                "ghSearchHistory",
                json!({"queries": [row]}),
            )
            .expect("the lead runs as offered");
            row["ref"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(refs, [json!("orphan"), json!("main")], "{calls:?}");
}
