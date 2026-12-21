//! Security-alert listings against a mock GitHub API: rows, cursor pages,
//! and refusals that never read as "no alerts".
use crate::gh_search_history::runs::tests::search;
use crate::gh_shared::test_support::one_shot_provider;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn dependabot(number: u64) -> Value {
    json!({"number": number, "state": "open",
        "dependency": {"package": {"ecosystem": "npm", "name": "tar"},
                       "manifest_path": "yarn.lock"},
        "security_advisory": {"ghsa_id": "GHSA-jmj2-9c5q-vw73", "cve_id": "CVE-2026-1",
                              "summary": "node-tar: symlink", "severity": "high"},
        "security_vulnerability": {"vulnerable_version_range": "< 7.5.25",
                                   "first_patched_version": {"identifier": "7.5.25"}},
        "created_at": "2026-11-30T10:29:41Z"})
}

/// Dependabot alerts page by GitHub's `after` cursor: the next call carries
/// the cursor the Link header named, and the pages share no row.
#[tokio::test]
async fn dependabot_alerts_page_by_cursor_and_name_the_package() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .and(query_param("after", "Y3Vyc29y"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([dependabot(1)])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .and(query_param("state", "open"))
        .and(query_param("severity", "high"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "link",
                    format!(
                        "<{}/api/v3/repositories/1/dependabot/alerts?per_page=1&after=Y3Vyc29y>; rel=\"next\"",
                        server.uri()
                    ),
                )
                .set_body_json(json!([dependabot(2)])),
        )
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let first = search(
        &provider,
        json!({"operation": "dependabotAlert", "owner": "o", "repo": "r", "limit": 1,
               "filters": {"state": "open", "severity": "high"}}),
    )
    .await
    .expect("page 1");
    let row = &first["alerts"][0];
    assert_eq!(row["number"], 2);
    assert_eq!(row["package"], "tar");
    assert_eq!(row["severity"], "high");
    assert_eq!(row["patchedVersion"], "7.5.25");
    assert_eq!(row["ghsaId"], "GHSA-jmj2-9c5q-vw73");
    let next = first["next"]["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(next["after"], "Y3Vyc29y", "{first}");
    assert!(
        next.get("page").is_none(),
        "Dependabot refuses a page number"
    );
    let second = search(&provider, next).await.expect("page 2");
    assert_eq!(second["alerts"][0]["number"], 1);
    assert!(second.get("next").is_none());
}

/// A code-scanning alert names its rule, tool and where its latest
/// instance is.
#[tokio::test]
async fn a_code_scanning_alert_names_its_rule_and_location() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/code-scanning/alerts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "number": 683, "state": "open", "created_at": "2026-11-30T10:29:41Z",
            "rule": {"id": "js/regex-injection", "description": "Regular expression injection",
                     "severity": "error", "security_severity_level": "high"},
            "tool": {"name": "CodeQL"},
            "most_recent_instance": {"ref": "refs/heads/main",
                "commit_sha": "684c17db9cf8479e36c4b26095fb8b74ac34ac1e",
                "location": {"path": "src/query.mts", "start_line": 51}}
        }])))
        .mount(&server)
        .await;
    let data = search(
        &one_shot_provider(&server),
        json!({"operation": "codeScanningAlert", "owner": "o", "repo": "r"}),
    )
    .await
    .expect("alerts");
    assert_eq!(
        data["alerts"][0],
        json!({"number": 683, "state": "open", "severity": "high",
               "rule": "js/regex-injection", "description": "Regular expression injection",
               "tool": "CodeQL", "path": "src/query.mts", "line": 51, "ref": "refs/heads/main",
               "commitSha": "684c17db9cf8479e36c4b26095fb8b74ac34ac1e",
               "createdAt": "2026-11-30T10:29:41Z"})
    );
}

/// A token GitHub refuses (403) or a repository it hides (404) is a failed
/// row naming the scope, the repository and GitHub's words: never an empty
/// listing.
#[tokio::test]
async fn a_refused_listing_names_the_scope_and_the_repository() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/code-scanning/alerts"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "4999")
                .set_body_json(
                    json!({"message": "You are not authorized to read code scanning alerts."}),
                ),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    for (operation, says) in [
        (
            "codeScanningAlert",
            "You are not authorized to read code scanning alerts.",
        ),
        ("dependabotAlert", "Not Found"),
    ] {
        let failure = search(
            &provider,
            json!({"operation": operation, "owner": "o", "repo": "r"}),
        )
        .await
        .expect_err("refused");
        for fact in ["security_events", "o/r", says, "unknown, not zero"] {
            assert!(
                failure.message.contains(fact),
                "{operation}: {fact}: {}",
                failure.message
            );
        }
        let hint = failure.hints.join(" ");
        assert!(!hint.contains("gh auth"), "{hint}");
        if operation == "dependabotAlert" {
            assert!(hint.contains("enabled"), "{hint}");
        } else {
            assert!(hint.contains("alert permissions"), "{hint}");
        }
    }
}

/// A repository that has the feature off answers 403 too: no token changes
/// that, so the failure says what GitHub said and asks for no access.
#[tokio::test]
async fn a_feature_that_is_off_asks_for_no_token() {
    for (operation, route, said) in [
        (
            "dependabotAlert",
            "dependabot",
            "Dependabot alerts are disabled for this repository.",
        ),
        (
            "codeScanningAlert",
            "code-scanning",
            "Code scanning is not enabled for this repository. Please enable code scanning in the repository settings.",
        ),
        (
            "codeScanningAlert",
            "code-scanning",
            "Advanced Security must be enabled for this repository to use code scanning.",
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/o/r/{route}/alerts")))
            .respond_with(
                ResponseTemplate::new(403)
                    .insert_header("x-ratelimit-remaining", "4999")
                    .set_body_json(json!({"message": said})),
            )
            .mount(&server)
            .await;
        let failure = search(
            &one_shot_provider(&server),
            json!({"operation": operation, "owner": "o", "repo": "r"}),
        )
        .await
        .expect_err("refused");
        for fact in ["o/r", said, "unknown, not zero"] {
            assert!(
                failure.message.contains(fact),
                "{fact}: {}",
                failure.message
            );
        }
        let whole = format!("{} {}", failure.message, failure.hints.join(" "));
        for asks in ["scope", "permission", "account"] {
            assert!(!whole.contains(asks), "{asks}: {whole}");
        }
    }
}

#[tokio::test]
async fn alert_errors_keep_sso_and_authentication_recovery() {
    let server = MockServer::start().await;
    let url = "https://github.com/orgs/o/sso";
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/code-scanning/alerts"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-github-sso", format!("required; url={url}"))
                .set_body_json(json!({"message": "SAML enforcement"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"message": "Bad credentials"})),
        )
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let refused = |operation: &str| {
        search(
            &provider,
            json!({"operation": operation, "owner": "o", "repo": "r"}),
        )
    };
    let sso = refused("codeScanningAlert")
        .await
        .expect_err("SSO required");
    assert_eq!(sso.error.sso_url.as_deref(), Some(url));
    assert_eq!(sso.hints.len(), 1);
    assert!(sso.hints[0].contains("ssoUrl"), "{:?}", sso.hints);
    let auth = refused("dependabotAlert")
        .await
        .expect_err("bad credentials");
    assert_eq!(
        auth.hints,
        [octocode_runtime_base::response::rows::GITHUB_AUTH_RECOVERY_HINT]
    );
}
