//! GraphQL partial data, semantic errors and their retries.
use super::*;
use octocode_test_support::json_fixture;

#[tokio::test]
async fn preserves_graphql_partial_data_and_errors() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "data": {"repository": {"name": "repo"}},
                "errors": [
                    {
                        "message": "field denied",
                        "path": ["repository", "secret"],
                        "extensions": {"type": "FORBIDDEN"}
                    }
                ]
            }"#,
        )))
        .mount(&server)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let page = transport
        .execute_graphql(
            "query Q { repository { name } }",
            serde_json::json!({}),
            &RequestContext::with_timeout(Duration::from_secs(2), 1024),
        )
        .await
        .expect("graphql");
    assert_eq!(page.data.expect("data")["repository"]["name"], "repo");
    assert_eq!(page.errors[0].message, "field denied");
    assert_eq!(page.errors[0].extensions["type"], "FORBIDDEN");
}

#[tokio::test]
async fn graphql_top_level_rate_limited_type_is_a_primary_limit() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 3600;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-reset", reset.to_string().as_str())
                .set_body_json(json_fixture(
                    r#"{
                        "data": null,
                        "errors": [
                            {
                                "type": "RATE_LIMITED",
                                "message": "API rate limit exceeded for user ID 1."
                            }
                        ]
                    }"#,
                )),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = with_token("t", Duration::from_secs(5), 1024);
    assert!(transport.graphql_available(&context));
    let error = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await
        .expect_err("rate limited");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    let rate = error.rate_limit.expect("metadata");
    assert_eq!(rate.resource.as_deref(), Some("graphql"));
    assert_eq!(rate.reset_epoch_seconds, Some(reset));
    // Cooldown-until-reset for this key only (not a permanent host skip).
    assert!(!transport.graphql_available(&context));
    assert!(transport.graphql_available(&with_token("other", Duration::from_secs(5), 1024)));
}

/// A spent GraphQL quota (an hourly window, like
/// core) is disclosed at once however far the call's deadline lies: one
/// request, no wait announced, the reset carried.
#[tokio::test]
async fn a_spent_graphql_quota_is_disclosed_at_once_however_far_the_deadline() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 3600;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-reset", reset.to_string().as_str())
                .set_body_json(json_fixture(
                    r#"{
                        "data": null,
                        "errors": [
                            {
                                "type": "RATE_LIMITED",
                                "message": "API rate limit exceeded for user ID 1."
                            }
                        ]
                    }"#,
                )),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let mut context = with_token("spent-graphql", Duration::from_secs(5), 1024);
    context.budget.deadline = std::time::Instant::now() + Duration::from_secs(24 * 60 * 60);
    let (scope, heard) = cancel_on_announced_wait(context.budget.cancellation.clone());
    let error = scope
        .run(transport.execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        ))
        .await
        .expect_err("rate limited");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited, "{error:?}");
    let rate = error.rate_limit.expect("metadata");
    assert_eq!(rate.resource.as_deref(), Some("graphql"));
    assert_eq!(rate.reset_epoch_seconds, Some(reset));
    assert!(
        heard.lock().expect("lines").is_empty(),
        "no wait was announced: {:?}",
        heard.lock().expect("lines")
    );
    assert!(
        context.client_waits().is_empty(),
        "{:?}",
        context.client_waits()
    );
}

#[tokio::test]
async fn graphql_something_went_wrong_is_retried_like_a_500() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Sequence::new(vec![
            ResponseTemplate::new(200).set_body_json(json_fixture(r#"{
                "data": null,
                "errors": [
                    {
                        "message": "Something went wrong while executing your query. This may be the result of a timeout."
                    }
                ]
            }"#)),
            ResponseTemplate::new(200)
                .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
        ]))
        .expect(2)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let page = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &with_token("t", Duration::from_secs(5), 1024),
        )
        .await
        .expect("retried");
    assert!(page.errors.is_empty());
    assert_eq!(page.data.expect("data")["viewer"]["login"], "me");
}

/// One logical GraphQL operation spends one physical-attempt budget: HTTP
/// retries and GraphQL semantic retries draw from the same count, so mixed
/// failures never send more than `max_attempts` requests.
#[tokio::test]
async fn graphql_semantic_and_http_retries_share_one_attempt_budget() {
    let transient = || {
        ResponseTemplate::new(200).set_body_json(json_fixture(r#"{
            "data": null,
            "errors": [
                {
                    "message": "Something went wrong while executing your query. This may be the result of a timeout."
                }
            ]
        }"#))
    };
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Sequence::new(vec![
            ResponseTemplate::new(503),
            transient(),
            ResponseTemplate::new(503),
            ResponseTemplate::new(200)
                .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
        ]))
        .mount(&server)
        .await;
    let retry = RetryPolicy {
        max_attempts: 2,
        ..short_retry()
    };
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), retry);
    let page = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &with_token("t", Duration::from_secs(5), 1024),
        )
        .await
        .expect("the last answer is returned");
    assert!(
        !page.errors.is_empty(),
        "the budget ran out on the transient error"
    );
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        2,
        "two physical sends for max_attempts = 2"
    );
}

/// A cancel during a GraphQL semantic-retry backoff stops the operation
/// without another send.
#[tokio::test]
async fn graphql_semantic_retry_backoff_honors_cancellation() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(r#"{
            "data": null,
            "errors": [
                {
                    "message": "Something went wrong while executing your query. This may be the result of a timeout."
                }
            ]
        }"#)))
        .mount(&server)
        .await;
    let retry = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_secs(30),
    };
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), retry);
    let context = with_token("t", Duration::from_secs(60), 1024);
    let cancel = context.budget.cancellation.clone();
    let canceller = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel.cancel();
    });
    let started = std::time::Instant::now();
    let result = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await;
    canceller.await.expect("canceller");
    // A zero full-jitter draw may retry at once; every later wait is cancelled.
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(server.received_requests().await.unwrap_or_default().len() <= 3);
    assert_eq!(
        result.err().map(|error| error.kind),
        Some(ProviderErrorKind::Cancelled)
    );
}

/// GitHub may answer a GraphQL secondary limit with HTTP 200 and the limit in
/// `errors[]`, and warns that continuing can ban the integration. That starts
/// the key's cooldown, honors `retry-after`, and blocks REST too; REST is not a
/// way around it.
#[tokio::test]
async fn a_graphql_secondary_limit_on_http_200_starts_the_cooldown() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("retry-after", "3600")
                .set_body_json(json_fixture(r#"{
                    "data": null,
                    "errors": [
                        {
                            "message": "You have exceeded a secondary rate limit. Please wait a few minutes before you try again."
                        }
                    ]
                }"#)),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(0)
        .mount(&server)
        .await;
    let (transport, endpoint) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = || with_token("t", Duration::from_secs(5), 1024);
    let error = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context(),
        )
        .await
        .expect_err("limited");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    assert_eq!(
        error.rate_limit.and_then(|rate| rate.retry_after_seconds),
        Some(3600)
    );
    assert!(!transport.graphql_available(&context()));
    let rest = transport
        .execute(
            RequestSpec::get(endpoint.rest(&["repos", "a", "b"]).expect("route")),
            &context(),
        )
        .await
        .expect_err("REST waits out the same cooldown");
    assert_eq!(rest.kind, ProviderErrorKind::RateLimited);
    assert!(transport.graphql_available(&with_token("other", Duration::from_secs(5), 1024)));
}

/// A limit whose `type` says RATE_LIMITED but whose message names a secondary
/// limit is the key-wide cooldown, not one exhausted bucket; with no
/// `retry-after` it waits the secondary default.
#[tokio::test]
async fn a_graphql_secondary_limit_is_not_mistaken_for_the_primary_one() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "errors": [
                    {
                        "type": "RATE_LIMITED",
                        "message": "You have exceeded a secondary rate limit."
                    }
                ]
            }"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(0)
        .mount(&server)
        .await;
    let (transport, endpoint) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = || with_token("t", Duration::from_secs(5), 1024);
    let error = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context(),
        )
        .await
        .expect_err("limited");
    let waited = error
        .rate_limit
        .and_then(|rate| rate.retry_after_seconds)
        .expect("the wait");
    assert_eq!(
        waited,
        ExecutorConfig::octokit().secondary_default.as_secs()
    );
    transport
        .execute(
            RequestSpec::get(endpoint.rest(&["repos", "a", "b"]).expect("route")),
            &context(),
        )
        .await
        .expect_err("REST waits out the same cooldown");
}

/// A short `retry-after` is waited out and the read retried: the answer arrives
/// no sooner than GitHub allowed.
#[tokio::test]
async fn a_short_graphql_secondary_limit_is_waited_out() {
    let server = MockServer::builder().start().await;
    let limited = Sequence::new(vec![
        ResponseTemplate::new(200)
            .insert_header("retry-after", "1")
            .set_body_json(json_fixture(
                r#"{
                    "errors": [{"message": "You have exceeded a secondary rate limit."}]
                }"#,
            )),
        ResponseTemplate::new(200)
            .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
    ]);
    let arrivals = limited.arrivals.clone();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(limited)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let page = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &with_token("t", Duration::from_secs(5), 1024),
        )
        .await
        .expect("retried");
    assert_eq!(page.data.expect("data")["viewer"]["login"], "me");
    let times = arrivals.times();
    assert_eq!(times.len(), 2);
    assert!(
        times[1].duration_since(times[0]) >= Duration::from_millis(900),
        "{times:?}"
    );
}

/// GraphQL reads go unspaced because they are reads: a document that mutates is
/// refused before anything is sent, wherever its operation sits.
#[tokio::test]
async fn a_mutating_graphql_document_is_never_sent() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"data": {}}"#)))
        .expect(0)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    for document in [
        "mutation { addStar(input: {}) { clientMutationId } }",
        "  # a comment\n mutation Named($a: ID!) { x(a: $a) }",
        "query A { viewer { login } }\nmutation B { x }",
    ] {
        let error = transport
            .execute_graphql(
                document,
                serde_json::json!({}),
                &with_token("t", Duration::from_secs(5), 1024),
            )
            .await
            .expect_err(document);
        assert_eq!(error.kind, ProviderErrorKind::Validation, "{document}");
    }
}

/// A field, a string or a comment that says "mutation" is still a read.
#[tokio::test]
async fn a_read_that_mentions_mutation_is_sent() {
    let server = MockServer::builder().start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"data": {}}"#)))
        .expect(3)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    for document in [
        "query { viewer { mutation: login } }",
        "query { search(query: \"mutation x\") { codeCount } }",
        "# no mutation here\nquery { viewer { login } }",
    ] {
        transport
            .execute_graphql(
                document,
                serde_json::json!({}),
                &with_token("t", Duration::from_secs(5), 1024),
            )
            .await
            .expect(document);
    }
}

#[tokio::test]
async fn projected_cursor_preserves_denied_access() {
    let server = MockServer::start().await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200).set_body_json(
        serde_json::json!({"data":{"repository":null},"errors":[{"message":"private message","extensions":{"type":"FORBIDDEN"}}]})
    )).expect(1).mount(&server).await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let request = PullListRequest {
        owner: "o".into(),
        repo: "r".into(),
        state: None,
        head: None,
        base: None,
        sort: None,
        order: None,
        page: 2,
        per_page: 1,
    };
    let error = transport
        .projected_pulls(
            &request,
            PullProjection::default(),
            Some("cursor"),
            &with_token("t", Duration::from_secs(5), 1024),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, ProviderErrorKind::Permission);
    assert!(!error.message.contains("private message"));
}

#[tokio::test]
async fn graphql_502_and_504_timeouts_are_not_retried_while_rest_and_500_are() {
    for status in [502_u16, 504] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json_fixture(
                r#"{"message": "We couldn't respond to your request in time"}"#,
            )))
            .expect(1)
            .mount(&server)
            .await;
        let (transport, _) = executor_transport(&server, breaker_budget(1), short_retry());
        let context = with_token("t", Duration::from_secs(5), 1024);
        let error = transport
            .execute_graphql(
                "query { viewer { login } }",
                serde_json::json!({}),
                &context,
            )
            .await
            .expect_err("GraphQL timeout");
        assert_eq!(
            server.received_requests().await.expect("requests").len(),
            1,
            "status {status}: GraphQL timeout must be sent once"
        );
        assert_eq!(error.kind, ProviderErrorKind::Server);
        assert_eq!(error.status, Some(status));
        assert!(!error.retryable, "status {status}: {error:?}");
        assert!(error.is_graphql_timeout(), "status {status}: {error:?}");
        assert!(
            transport.graphql_available(&context),
            "status {status}: a GraphQL timeout must not open the key circuit"
        );
    }

    // Projection falls back to REST (`Ok(None)`) on page 1, and preserves the
    // error on a cursor continuation that cannot switch APIs.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(504).set_body_json(json_fixture(
            r#"{"message": "We couldn't respond to your request in time"}"#,
        )))
        .expect(2)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = with_token("t", Duration::from_secs(5), 1024);
    assert_eq!(
        transport
            .project(
                "query { repository(owner:\"o\",name:\"r\") { nameWithOwner } }",
                serde_json::json!({}),
                true,
                &context,
            )
            .await
            .expect("projection falls back to REST"),
        None
    );
    let cursor_err = transport
        .projected_pulls(
            &PullListRequest {
                owner: "o".into(),
                repo: "r".into(),
                state: None,
                head: None,
                base: None,
                sort: None,
                order: None,
                page: 2,
                per_page: 1,
            },
            PullProjection::default(),
            Some("cursor"),
            &context,
        )
        .await
        .expect_err("cursor continuation cannot switch APIs");
    assert!(cursor_err.is_graphql_timeout(), "{cursor_err:?}");

    // GraphQL 500 and 503 stay retried.
    for status in [500_u16, 503] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(Sequence::new(vec![
                ResponseTemplate::new(status),
                ResponseTemplate::new(200)
                    .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
            ]))
            .expect(2)
            .mount(&server)
            .await;
        let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let page = transport
            .execute_graphql(
                "query { viewer { login } }",
                serde_json::json!({}),
                &with_token("t", Duration::from_secs(5), 1024),
            )
            .await
            .expect("GraphQL 500/503 retried");
        assert_eq!(page.data.expect("data")["viewer"]["login"], "me");
    }

    // REST 502 and 504 stay retried.
    for status in [502_u16, 504] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b"))
            .respond_with(Sequence::new(vec![
                ResponseTemplate::new(status),
                ok_json(),
            ]))
            .expect(2)
            .mount(&server)
            .await;
        let (transport, endpoint) =
            executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let page = transport
            .execute(
                RequestSpec::get(endpoint.rest(&["repos", "a", "b"]).expect("route")),
                &with_token("t", Duration::from_secs(5), 1024),
            )
            .await
            .expect("REST 502/504 retried");
        assert_eq!(page.status, 200);
    }
}

#[tokio::test]
async fn graphql_covers_tracks_reported_remaining_against_planned_batches_while_required_reads_proceed()
 {
    let server = MockServer::start().await;
    let reset = (epoch_secs() + 3600).to_string();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Sequence::new(vec![
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-remaining", "2")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
                .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-remaining", "1")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
                .set_body_json(json_fixture(r#"{"data": {"viewer": {"login": "me"}}}"#)),
        ]))
        .expect(2)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = with_token("t", Duration::from_secs(5), 1024);

    // Unknown quota before any GraphQL answer: covers any planned batch.
    assert!(transport.graphql_covers(&context, 10));

    // First response reports remaining = 2: covers 1 optional request (leaves 1),
    // does not cover 2 (would exhaust the bucket).
    transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await
        .expect("first read");
    assert!(transport.graphql_covers(&context, 1));
    assert!(!transport.graphql_covers(&context, 2));

    // Required GraphQL reads still run down to remaining = 1; once remaining = 1,
    // even a 1-request optional batch goes to REST so the last point stays for
    // required reads.
    transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await
        .expect("required read still runs");
    assert!(transport.graphql_available(&context));
    assert!(!transport.graphql_covers(&context, 1));
}

#[tokio::test]
async fn graphql_mutation_lexer_handles_block_strings_subscriptions_and_read_names() {
    let server = MockServer::start().await;
    let allowed = [
        r#"query mutation { a }"#,
        r#"query subscription { a }"#,
        r#"fragment mutation on User { login } query { viewer { ...mutation } }"#,
        r#"fragment F on mutation { login } query { viewer { ...F } }"#,
        r#"{ viewer { login } }"#,
        r#"query { a(x: """mutation { x }""") }"#,
        r#""desc" query { viewer { login } }"#,
        r#""""desc""" query mutation { a }"#,
    ];
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(r#"{"data": {}}"#)))
        .expect(allowed.len() as u64)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = with_token("t", Duration::from_secs(5), 1024);

    for document in [
        r#"query { a(x: """a"b""") } mutation M { x }"#,
        r#"query { a(x: """a\"""b""") } mutation M { x }"#,
        r#"query { a(x: """""") } mutation M { x }"#,
        r#"{ viewer { login } } mutation M { x }"#,
        r#"subscription { viewer { login } }"#,
        r#"subscription Live($id: ID!) { viewer { login } }"#,
        r#""desc" mutation { x }"#,
        r#""""desc""" subscription { viewer { login } }"#,
        r#"query { a } "desc" mutation M { x }"#,
    ] {
        let error = transport
            .execute_graphql(document, serde_json::json!({}), &context)
            .await
            .expect_err(document);
        assert_eq!(error.kind, ProviderErrorKind::Validation, "{document}");
    }

    for document in allowed {
        transport
            .execute_graphql(document, serde_json::json!({}), &context)
            .await
            .expect(document);
    }
}

#[tokio::test]
async fn graphql_transient_error_with_partial_data_returns_without_retrying_and_empty_data_retries()
{
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Sequence::new(vec![
            ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{
                    "data": {"r0": {"name": "repo"}, "r1": {"pullRequest": null}},
                    "errors": [
                        {
                            "message": "Something went wrong while executing your query. This may be the result of a timeout.",
                            "path": ["r1", "pullRequest"]
                        }
                    ]
                }"#,
            )),
            ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{"data": {"r0": {"name": "repo"}, "r1": {"name": "other"}}}"#,
            )),
        ]))
        .mount(&server)
        .await;
    let (mut transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    transport.set_saved_answers(Some(Arc::new(super::saved_answers::Memory::default())));
    let query = r#"query { r0: repository(owner:"o",name:"r"){name} r1: repository(owner:"o",name:"r2"){name} }"#;
    let context = with_token("t", Duration::from_secs(5), 1024);

    let partial = transport
        .execute_search_graphql(query, serde_json::json!({}), &context)
        .await
        .expect("partial answer returned without retry");
    assert_eq!(partial.data.expect("data")["r0"]["name"], "repo");
    assert_eq!(partial.errors.len(), 1);
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        1,
        "partial data must not re-send the whole document"
    );
    assert!(
        context.evidence().answers.is_empty(),
        "errored partial answer must be forgotten from continuation journal"
    );

    // Not kept in SavedAnswers: a second read asks the origin and gets the clean answer.
    let second = transport
        .execute_search_graphql(query, serde_json::json!({}), &context)
        .await
        .expect("second read");
    assert!(second.errors.is_empty());
    assert_eq!(server.received_requests().await.expect("requests").len(), 2);

    // Empty `{}`, all-null top-level fields, single-root nested nulls on the
    // faulted path, and pathless transient errors all retry.
    for transient_body in [
        r#"{"data": {}, "errors": [{"message": "Something went wrong while executing your query.", "path": ["r0"]}]}"#,
        r#"{"data": {"r0": null}, "errors": [{"message": "Something went wrong while executing your query.", "path": ["r0"]}]}"#,
        r#"{"data": {"repository": {"pullRequest": null}}, "errors": [{"message": "Something went wrong while executing your query.", "path": ["repository", "pullRequest"]}]}"#,
        r#"{"data": {"nodes": [null]}, "errors": [{"message": "Something went wrong while executing your query.", "path": ["nodes", 0]}]}"#,
        r#"{"data": {"r0": {"name": "partial"}}, "errors": [{"message": "Something went wrong while executing your query."}]}"#,
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(Sequence::new(vec![
                ResponseTemplate::new(200).set_body_json(json_fixture(transient_body)),
                ResponseTemplate::new(200)
                    .set_body_json(json_fixture(r#"{"data": {"r0": {"name": "recovered"}}}"#)),
            ]))
            .expect(2)
            .mount(&server)
            .await;
        let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let page = transport
            .execute_graphql(
                "query { r0: viewer { name: login } }",
                serde_json::json!({}),
                &with_token("t", Duration::from_secs(5), 1024),
            )
            .await
            .expect("retried");
        assert!(page.errors.is_empty(), "{transient_body}");
        assert_eq!(page.data.expect("data")["r0"]["name"], "recovered");
    }
}

#[tokio::test]
async fn concurrent_identical_graphql_reads_share_all_not_found_answer_without_keeping_it() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json_fixture(
                    r#"{
                        "data": {"repository": {"pullRequest": null}},
                        "errors": [
                            {
                                "type": "NOT_FOUND",
                                "message": "Could not resolve to a PullRequest with the number of 7.",
                                "path": ["repository", "pullRequest"]
                            }
                        ]
                    }"#,
                ))
                .set_delay(Duration::from_millis(200)),
        )
        .mount(&server)
        .await;
    let (mut transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    transport.set_saved_answers(Some(Arc::new(super::saved_answers::Memory::default())));
    let query =
        r#"query($n:Int!){ repository(owner:"a",name:"b"){ pullRequest(number:$n){ number } } }"#;
    let contexts = [
        with_token("same-token", Duration::from_secs(5), 1024 * 1024),
        with_token("same-token", Duration::from_secs(5), 1024 * 1024),
    ];

    let pages = futures_util::future::join_all(contexts.iter().map(|context| {
        transport.execute_pull_request_graphql(query, serde_json::json!({"n": 7}), context)
    }))
    .await;
    for (index, page) in pages.into_iter().enumerate() {
        let page = page.expect("shared NOT_FOUND answer");
        assert_eq!(page.errors.len(), 1, "caller {index}");
        assert_eq!(page.errors[0].error_type.as_deref(), Some("NOT_FOUND"));
        assert!(
            contexts[index].evidence().answers.is_empty(),
            "caller {index} journal must forget errored answer"
        );
    }
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        1,
        "in-flight identical waiters share an all-NOT_FOUND answer"
    );

    // Not kept beyond the in-flight fill: a subsequent read asks again.
    let later = with_token("same-token", Duration::from_secs(5), 1024 * 1024);
    let page = transport
        .execute_pull_request_graphql(query, serde_json::json!({"n": 7}), &later)
        .await
        .expect("later answer");
    assert_eq!(page.errors.len(), 1);
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        2,
        "NOT_FOUND answer must not be kept after the in-flight fill completes"
    );

    // Non-NOT_FOUND errors (including mixed errors) are NOT shared across concurrent waiters.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json_fixture(
                    r#"{
                        "data": {"repository": {"pullRequest": null}},
                        "errors": [
                            {"type": "NOT_FOUND", "message": "gone"},
                            {"type": "FORBIDDEN", "message": "denied"}
                        ]
                    }"#,
                ))
                .set_delay(Duration::from_millis(200)),
        )
        .mount(&server)
        .await;
    let (mut transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    transport.set_saved_answers(Some(Arc::new(super::saved_answers::Memory::default())));
    let contexts = [
        with_token("same-token", Duration::from_secs(5), 1024 * 1024),
        with_token("same-token", Duration::from_secs(5), 1024 * 1024),
    ];
    let pages = futures_util::future::join_all(contexts.iter().map(|context| {
        transport.execute_pull_request_graphql(query, serde_json::json!({"n": 7}), context)
    }))
    .await;
    assert_eq!(pages.len(), 2);
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        2,
        "mixed errors must not be shared across concurrent waiters"
    );
}

#[tokio::test]
async fn pull_request_memo_propagates_restricted_and_falls_through_on_limit_errors() {
    let query =
        r#"query($n:Int!){ repository(owner:"a",name:"b"){ pullRequest(number:$n){ number } } }"#;
    let variables = serde_json::json!({"n": 7});
    let body = serde_json::json!({ "query": query, "variables": variables });

    // 1. Restricted header on memo page sets `parsed.restricted = true` without hitting origin.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let memo = Arc::new(RefMemo::new().warming_pull_requests());
    let mut no_store_headers = reqwest::header::HeaderMap::new();
    no_store_headers.insert(
        reqwest::header::CACHE_CONTROL,
        reqwest::header::HeaderValue::from_static("no-store"),
    );
    memo.record_pull_request(
        &body,
        ResponsePage {
            status: 200,
            headers: no_store_headers,
            body: r#"{"data":{"repository":{"pullRequest":{"number":7}}}}"#.into(),
            next: None,
            redirected: false,
        },
    );
    memo.refs_known();
    let context = with_token("t", Duration::from_secs(5), 1024).with_ref_memo(memo);
    let page = transport
        .execute_pull_request_graphql(query, variables.clone(), &context)
        .await
        .expect("served from memo");
    assert!(page.restricted, "memo path must propagate forbids_reuse()");

    // 2. RATE_LIMITED or secondary-limit error in memo is not served from memo:
    // falls through to `self.graphql` so normal rate-limit classification runs.
    for memo_error in [
        r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#,
        r#"{"data":null,"errors":[{"type":"SECONDARY_RATE_LIMITED","message":"secondary limit"}]}"#,
    ] {
        let server = MockServer::start().await;
        let reset = (epoch_secs() + 3600).to_string();
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-ratelimit-reset", reset.as_str())
                    .set_body_json(json_fixture(memo_error)),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let memo = Arc::new(RefMemo::new().warming_pull_requests());
        memo.record_pull_request(
            &body,
            ResponsePage {
                status: 200,
                headers: reqwest::header::HeaderMap::new(),
                body: memo_error.into(),
                next: None,
                redirected: false,
            },
        );
        memo.refs_known();
        let context = with_token("t", Duration::from_secs(5), 1024).with_ref_memo(memo);
        let error = transport
            .execute_pull_request_graphql(query, variables.clone(), &context)
            .await
            .expect_err("memo limit error must fall through to normal classification");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited, "{memo_error}");
        assert!(!transport.graphql_available(&context), "{memo_error}");
    }
}

#[tokio::test]
async fn graphql_limit_classification_trusts_error_type_and_extensions_over_echoed_message() {
    // 1. Non-limit error types/codes ignore echoed rate-limit or secondary-limit words in message.
    for body in [
        r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","message":"Could not resolve to a Ref with the name 'RATE_LIMITED' or 'You have exceeded a secondary rate limit'."}]}"#,
        r#"{"data":null,"errors":[{"extensions":{"code":"undefinedField"},"message":"Field 'RATE_LIMITED' or 'abuse detection' doesn't exist on type 'Query'"}]}"#,
        r#"{"data":null,"errors":[{"extensions":{"type":"FORBIDDEN"},"message":"You have exceeded a secondary rate limit: RATE_LIMITED"}]}"#,
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(body)))
            .expect(1)
            .mount(&server)
            .await;
        let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let context = with_token("t", Duration::from_secs(5), 1024);
        let page = transport
            .execute_graphql(
                "query { viewer { login } }",
                serde_json::json!({}),
                &context,
            )
            .await
            .expect("echoed message on typed non-limit error must not classify as rate limit");
        assert_eq!(page.errors.len(), 1, "{body}");
        assert!(transport.graphql_available(&context), "{body}");
    }

    // 2. Typed secondary limit (`type` or `extensions.code`) classifies as secondary without message keywords.
    for body in [
        r#"{"data":null,"errors":[{"type":"SECONDARY_RATE_LIMITED","message":"Please slow down."}]}"#,
        r#"{"data":null,"errors":[{"extensions":{"code":"SECONDARY_RATE_LIMITED"},"message":"Please slow down."}]}"#,
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("retry-after", "3600")
                    .set_body_json(json_fixture(body)),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (transport, endpoint) =
            executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        let context = with_token("t", Duration::from_secs(5), 1024);
        let error = transport
            .execute_graphql(
                "query { viewer { login } }",
                serde_json::json!({}),
                &context,
            )
            .await
            .expect_err("typed secondary limit");
        assert_eq!(error.kind, ProviderErrorKind::RateLimited, "{body}");
        let rest = transport
            .execute(
                RequestSpec::get(endpoint.rest(&["repos", "a", "b"]).expect("route")),
                &context,
            )
            .await
            .expect_err("secondary cooldown blocks REST too");
        assert_eq!(rest.kind, ProviderErrorKind::RateLimited, "{body}");
    }

    // 3. Untyped errors still fall back to message classification.
    let server = MockServer::start().await;
    let reset = (epoch_secs() + 3600).to_string();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-reset", reset.as_str())
                .set_body_json(json_fixture(
                    r#"{"data":null,"errors":[{"message":"RATE_LIMITED"}]}"#,
                )),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = with_token("t", Duration::from_secs(5), 1024);
    let error = transport
        .execute_graphql(
            "query { viewer { login } }",
            serde_json::json!({}),
            &context,
        )
        .await
        .expect_err("untyped message fallback");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
}
