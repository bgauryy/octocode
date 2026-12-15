//! Code search follows the quota GitHub reports for the `code_search`
//! resource: the room it leaves, the wait once it is spent, and a refusal only
//! when the reset falls past the request's own deadline.
use super::*;
use octocode_test_support::json_fixture;

/// A code-search answer reporting `remaining` left until `reset` (epoch seconds).
fn answer(remaining: u64, reset: u64) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("x-ratelimit-limit", "10")
        .insert_header("x-ratelimit-remaining", remaining.to_string().as_str())
        .insert_header("x-ratelimit-reset", reset.to_string().as_str())
        .insert_header("x-ratelimit-resource", "code_search")
        .set_body_json(json_fixture(
            r#"{"total_count": 0, "incomplete_results": false, "items": []}"#,
        ))
}

async fn search(
    transport: &GitHubTransport,
    context: &RequestContext,
) -> Result<(), ProviderError> {
    transport
        .search_code(
            &CodeSearchRequest {
                query: "q".into(),
                page: 1,
                per_page: 5,
                include_fragments: false,
                spelling: crate::Spelling::First,
            },
            context,
        )
        .await
        .map(|_| ())
}

/// The room follows what GitHub reported (10 a minute assumed before any
/// answer), per credential.
#[tokio::test]
async fn code_search_room_follows_the_reported_quota() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 60;
    let answers = Sequence::new(vec![answer(9, reset), answer(8, reset)]);
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answers)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let context = with_token("t", Duration::from_secs(5), 1 << 20);
    assert_eq!(transport.code_search_room(&context), 10);
    search(&transport, &context).await.expect("first");
    assert_eq!(transport.code_search_room(&context), 9);
    search(&transport, &context).await.expect("second");
    assert_eq!(transport.code_search_room(&context), 8);
    let fresh = with_token("fresh", Duration::from_secs(5), 1 << 20);
    assert_eq!(transport.code_search_room(&fresh), 10);
}

/// Searches the reported quota covers go back-to-back; the one past it waits
/// for the reset, then goes.
#[tokio::test]
async fn a_spent_quota_waits_for_the_reset_and_a_covered_one_does_not() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 2;
    let answers = Sequence::new(vec![
        answer(1, reset),
        answer(0, reset),
        answer(9, reset + 60),
    ]);
    let arrivals = answers.arrivals.clone();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answers)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let context = with_token("t", Duration::from_secs(30), 1 << 20);
    for _ in 0..3 {
        search(&transport, &context).await.expect("search");
    }
    let times = arrivals.times();
    assert_eq!(times.len(), 3);
    assert!(
        times[1].duration_since(times[0]) < Duration::from_millis(500),
        "a covered search waited"
    );
    assert!(
        times[2].duration_since(times[1]) >= Duration::from_secs(1),
        "the search past the quota did not wait for the reset"
    );
}

/// A code search held for the reported quota discloses the wait as quota
/// pacing: it is latency the provider did not cause, not routine spacing.
#[tokio::test]
async fn a_search_held_for_the_spent_quota_discloses_the_wait() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 2;
    let answers = Sequence::new(vec![answer(0, reset), answer(9, reset + 60)]);
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answers)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let first = with_token("t", Duration::from_secs(30), 1 << 20);
    search(&transport, &first).await.expect("first");
    assert!(
        first.client_waits().is_empty(),
        "the first start waits for nothing"
    );
    let held = with_token("t", Duration::from_secs(30), 1 << 20);
    search(&transport, &held).await.expect("held");
    let waits = held.client_waits();
    assert!(
        waits
            .iter()
            .any(|wait| wait.kind == crate::ClientWaitKind::QuotaPacing && wait.ms >= 500),
        "{waits:?}"
    );
}

/// A reset past the request's own deadline is refused at once, with the wait
/// as `retryAfter`, and nothing is sent; a longer deadline waits instead.
#[tokio::test]
async fn a_reset_past_the_deadline_is_refused_without_sending() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 3600;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answer(0, reset))
        .expect(1)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let context = with_token("t", Duration::from_secs(5), 1 << 20);
    search(&transport, &context).await.expect("first");
    let started = std::time::Instant::now();
    let error = search(&transport, &context).await.expect_err("spent quota");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    assert!(started.elapsed() < Duration::from_secs(2));
    let rate = error.rate_limit.expect("metadata");
    assert!(rate.retry_after_seconds.unwrap_or_default() > 3000);
    assert_eq!(rate.resource.as_deref(), Some("code_search"));
}

/// A row of searches that cannot all start before the deadline is refused
/// before the first is sent, once the quota reported says so.
#[tokio::test]
async fn a_batch_the_reported_quota_cannot_cover_in_time_is_refused() {
    let server = MockServer::builder().start().await;
    let reset = epoch_secs() + 3600;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answer(1, reset))
        .expect(1)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let context = with_token("t", Duration::from_secs(5), 1 << 20);
    assert!(transport.code_search_batch_refusal(2, &context).is_none());
    search(&transport, &context).await.expect("first");
    let refusal = transport
        .code_search_batch_refusal(2, &context)
        .expect("one left, the second waits an hour");
    assert_eq!(refusal.kind, ProviderErrorKind::RateLimited);
}

/// A request with a wait bound sooner than its deadline sleeps a quota wait
/// that outlasts the bound only up to the bound, then is refused unsent with
/// the rest as `retryAfter`; its retry, under a bound the rest fits, waits
/// the rest out and is sent. The same wait under the deadline alone is slept
/// whole ([`a_spent_quota_waits_for_the_reset_and_a_covered_one_does_not`]).
#[tokio::test]
async fn a_quota_wait_past_the_wait_bound_is_slept_to_the_bound_and_its_retry_sent() {
    let server = MockServer::builder().start().await;
    let reset_in = Duration::from_secs(2);
    let reset = epoch_secs() + reset_in.as_secs();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answer(0, reset))
        .expect(2)
        .mount(&server)
        .await;
    let config = ExecutorConfig::octokit();
    let budget = Arc::new(GitHubBudget::with_config(config.clone()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let deadline = reset_in * 10;
    let bound = Duration::from_millis(500);
    let context =
        with_token("t", deadline, 1 << 20).with_wait_bound(std::time::Instant::now() + bound);
    search(&transport, &context).await.expect("first");
    let full = config.reset_wait(reset);
    let error = search(&transport, &context).await.expect_err("spent quota");
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    let rate = error.rate_limit.expect("metadata");
    assert_eq!(rate.resource.as_deref(), Some("code_search"));
    let slept: i64 = context.client_waits().iter().map(|wait| wait.ms).sum();
    assert!(
        u128::from(slept.unsigned_abs()) >= bound.as_millis() * 8 / 10,
        "slept {slept} ms"
    );
    let rest = rate.retry_after_seconds.expect("the rest of the wait");
    let unslept = full.saturating_sub(Duration::from_millis(slept.unsigned_abs()));
    assert!(
        rest <= crate::budget::ceil_secs(unslept),
        "{rest}s of {full:?}"
    );

    let retry = with_token("t", deadline, 1 << 20)
        .with_wait_bound(std::time::Instant::now() + full + Duration::from_secs(1));
    search(&transport, &retry)
        .await
        .expect("the rest fits the retry's bound");
    assert!(
        !retry.client_waits().is_empty(),
        "the retry waited the rest"
    );
}

/// A row of searches whose last start falls past the wait bound is refused
/// before the first is sent, though the deadline alone would fit them.
#[tokio::test]
async fn a_batch_past_the_wait_bound_is_refused_before_its_first_search() {
    let server = MockServer::builder().start().await;
    let reset_in = Duration::from_secs(40);
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answer(1, epoch_secs() + reset_in.as_secs()))
        .expect(1)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let unbounded = with_token("t", reset_in * 10, 1 << 20);
    search(&transport, &unbounded).await.expect("first");
    assert!(
        transport.code_search_batch_refusal(2, &unbounded).is_none(),
        "the deadline fits the wait for the reset"
    );
    let bounded = with_token("t", reset_in * 10, 1 << 20)
        .with_wait_bound(std::time::Instant::now() + reset_in / 4);
    let refusal = transport
        .code_search_batch_refusal(2, &bounded)
        .expect("one left, the second waits past the bound");
    assert_eq!(refusal.kind, ProviderErrorKind::RateLimited);
    let rate = refusal.rate_limit.expect("metadata");
    assert!(rate.retry_after_seconds.unwrap_or_default() > 0);
}

/// The wait bound ends only the decision to sleep: past it, a search that
/// needs no wait is still sent and answered within the request's deadline.
#[tokio::test]
async fn a_search_that_needs_no_wait_is_sent_past_the_wait_bound() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(answer(9, epoch_secs() + 60))
        .expect(1)
        .mount(&server)
        .await;
    let budget = Arc::new(GitHubBudget::with_config(ExecutorConfig::octokit()));
    let (transport, _) = executor_transport(&server, budget, short_retry());
    let context = with_token("t", Duration::from_secs(30), 1 << 20)
        .with_wait_bound(std::time::Instant::now());
    search(&transport, &context)
        .await
        .expect("no wait, so sent");
}
