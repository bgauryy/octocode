//! Actions and alert reads against mock GitHub servers.
use super::*;
use crate::{CredentialSource, GitHubBudget, GitHubEndpoint, ResolvedCredential, RetryPolicy};
use octocode_io::budget::RequestBudget;
use std::time::Duration;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

fn transport(server: &MockServer) -> GitHubTransport {
    let endpoint =
        GitHubEndpoint::new(url::Url::parse(&format!("{}/api/v3", server.uri())).expect("URL"))
            .expect("endpoint");
    GitHubTransport::new(endpoint, RetryPolicy::default(), GitHubBudget::relaxed())
        .expect("transport")
}

fn with_token() -> RequestContext {
    RequestContext::new(
        RequestBudget::with_timeout(Duration::from_secs(5), 1 << 20),
        Some(ResolvedCredential::new(
            "secret-token",
            CredentialSource::Environment,
        )),
    )
}

/// A job log is a redirect to a signed URL on another host: the log is read
/// there by the byte range asked, and that request carries no token.
#[tokio::test]
async fn a_job_log_range_follows_its_signed_redirect_without_the_token() {
    let api = MockServer::start().await;
    let storage = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/jobs/7/logs"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/logs/7.txt?sig=abc", storage.uri())),
        )
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/logs/7.txt"))
        .and(query_param("sig", "abc"))
        .and(wiremock::matchers::header("range", "bytes=7-21"))
        .respond_with(
            ResponseTemplate::new(206)
                .insert_header("content-range", "bytes 7-21/40")
                .set_body_string("##[error]boom\n"),
        )
        .mount(&storage)
        .await;
    let log = transport(&api)
        .job_log_range("o", "r", 7, 7..22, &with_token())
        .await
        .expect("log");
    assert_eq!(
        (log.start, &log.bytes[..], log.total),
        (7, &b"##[error]boom\n"[..], 40)
    );
    let api_calls = api.received_requests().await.expect("recorded");
    assert!(
        api_calls[0].headers.contains_key("authorization"),
        "the API route is read with the token"
    );
    let storage_calls = storage.received_requests().await.expect("recorded");
    assert_eq!(storage_calls.len(), 1);
    assert!(
        !storage_calls[0].headers.contains_key("authorization"),
        "the signed URL is read without the token: {:?}",
        storage_calls[0].headers
    );
}

/// Only a download route follows a redirect off the API origin: any other
/// read still refuses it, so the token never leaves the origin.
#[tokio::test]
async fn an_api_read_still_refuses_a_redirect_off_its_origin() {
    let api = MockServer::start().await;
    let elsewhere = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/runs/9"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", format!("{}/x", elsewhere.uri())),
        )
        .mount(&api)
        .await;
    let error = transport(&api)
        .workflow_run("o", "r", 9, &with_token())
        .await
        .expect_err("refused");
    assert_eq!(error.kind, ProviderErrorKind::RedirectDenied);
    assert!(
        elsewhere
            .received_requests()
            .await
            .expect("recorded")
            .is_empty()
    );
}

/// A run listing sends each filter under GitHub's own parameter, scopes a
/// workflow by its route, and states GitHub's total and next page.
#[tokio::test]
async fn a_run_listing_sends_its_filters_and_reads_the_next_page() {
    let api = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/actions/workflows/ci.yml/runs"))
        .and(query_param("branch", "main"))
        .and(query_param("status", "failure"))
        .and(query_param("created", ">=2026-01-01"))
        .and(query_param("per_page", "2"))
        .and(query_param("page", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "link",
                    format!(
                        "<{}/api/v3/repositories/1/actions/workflows/ci.yml/runs?per_page=2&page=2>; rel=\"next\"",
                        api.uri()
                    ),
                )
                .set_body_json(serde_json::json!({
                    "total_count": 3,
                    "workflow_runs": [{"id": 1}, {"id": 2}]
                })),
        )
        .mount(&api)
        .await;
    let page = transport(&api)
        .workflow_runs(
            &WorkflowRunRequest {
                owner: "o".into(),
                repo: "r".into(),
                workflow: Some("ci.yml".into()),
                branch: Some("main".into()),
                status: Some("failure".into()),
                created: Some(">=2026-01-01".into()),
                page: 1,
                per_page: 2,
                ..WorkflowRunRequest::default()
            },
            &with_token(),
        )
        .await
        .expect("runs");
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total_count, Some(3));
    assert_eq!(page.next, Some(NextPage::Page(2)));
}

/// Dependabot pages by GitHub's `after` cursor, never a page number: the
/// first page sends none, the next sends the cursor the Link named.
#[tokio::test]
async fn dependabot_alerts_page_by_the_after_cursor() {
    let api = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .and(query_param("after", "Y3Vyc29y"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{"number": 1}])))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/o/r/dependabot/alerts"))
        .and(query_param("state", "open"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "link",
                    format!(
                        "<{}/api/v3/repositories/1/dependabot/alerts?per_page=1&after=Y3Vyc29y>; rel=\"next\"",
                        api.uri()
                    ),
                )
                .set_body_json(serde_json::json!([{"number": 2}])),
        )
        .mount(&api)
        .await;
    let request = AlertRequest {
        owner: "o".into(),
        repo: "r".into(),
        kind: AlertKind::Dependabot,
        state: Some("open".into()),
        severity: None,
        per_page: 1,
        at: None,
    };
    let transport = transport(&api);
    let first = transport
        .security_alerts(&request, &with_token())
        .await
        .expect("first");
    assert_eq!(first.next, Some(NextPage::After("Y3Vyc29y".into())));
    let sent = api.received_requests().await.expect("recorded");
    assert!(
        !sent[0].url.query_pairs().any(|(key, _)| key == "page"),
        "{}",
        sent[0].url
    );
    let second = transport
        .security_alerts(
            &AlertRequest {
                at: first.next,
                ..request
            },
            &with_token(),
        )
        .await
        .expect("second");
    assert_eq!(second.items[0]["number"], 1);
    assert!(!second.has_more);
}
