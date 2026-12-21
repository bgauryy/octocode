//! Registry status classification and independent fresh reads.
use super::client::response_body;
use super::{ArtifactHttpResponse, JSON, RegistryClient};
use crate::artifact::ArtifactError;
use crate::artifact::test_http::SequenceHttp;
use crate::artifact::test_http::test_budget;
use octocode_contract_types::{ArtifactType, ErrorCode};
use secrecy::SecretString;
use url::Url;

fn classify_with(status: u16, not_found_is_empty: bool) -> Result<Option<Vec<u8>>, ArtifactError> {
    response_body(
        ArtifactType::Npm,
        ArtifactHttpResponse {
            status,
            body: vec![],
            headers: Vec::new(),
        },
        not_found_is_empty,
    )
}

fn classify(status: u16) -> Result<Option<Vec<u8>>, ArtifactError> {
    classify_with(status, true)
}

#[test]
fn malformed_requests_are_invalid_input_with_status() {
    for status in [400u16, 422] {
        let error = classify(status).expect_err("4xx is an error");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(error.status, Some(status));
        assert!(
            error.message.contains(&format!("HTTP {status}")),
            "{}",
            error.message
        );
    }
}

/// A registry answer reports the errorCode a GitHub answer of the same
/// status does: one status table for every provider.
#[test]
fn registry_statuses_map_to_the_codes_github_reports() {
    for (status, code) in [
        (401u16, ErrorCode::Authentication),
        (403, ErrorCode::PermissionDenied),
        (410, ErrorCode::NotFound),
        (400, ErrorCode::InvalidInput),
        (422, ErrorCode::InvalidInput),
        (429, ErrorCode::RateLimited),
        (451, ErrorCode::Unavailable),
        (500, ErrorCode::Server),
        (502, ErrorCode::Server),
        (503, ErrorCode::Server),
        // npm answers exact lookups for malformed names (e.g. non-ASCII
        // coordinates) with 405: an unmapped status, never retryable.
        (405, ErrorCode::HttpStatus),
        (408, ErrorCode::HttpStatus),
    ] {
        let error = classify(status).expect_err("non-2xx is an error");
        assert_eq!(error.code, code, "HTTP {status}");
        assert_eq!(
            error.code,
            octocode_github::ProviderErrorKind::from_status(status).code(),
            "HTTP {status}"
        );
        assert_eq!(error.status, Some(status));
        assert!(
            error.message.contains(&format!("HTTP {status}")),
            "{}",
            error.message
        );
    }
}

/// A missing resource is an empty answer only where the caller asks for
/// that (`not_found_is_empty`); elsewhere it is `notFound`, as on GitHub.
#[test]
fn not_found_is_empty_only_where_asked() {
    assert_eq!(classify(404).expect("404 maps to empty"), None);
    let missing = classify_with(404, false).expect_err("404 is an error");
    assert_eq!(missing.code, ErrorCode::NotFound);
    assert_eq!(missing.status, Some(404));
}

/// A rejected request states the registry's own reason (a per-call
/// fact), not static advice.
#[test]
fn a_rejected_request_states_the_registrys_reason() {
    let detail = "Cannot page beyond the first 1000 results when sorting by relevance.";
    let error = response_body(
        ArtifactType::Crates,
        ArtifactHttpResponse {
            status: 400,
            body: serde_json::to_vec(&serde_json::json!({"errors": [{"detail": detail}]}))
                .expect("body"),
            headers: Vec::new(),
        },
        true,
    )
    .expect_err("400");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains(detail), "{}", error.message);
    let bare = classify(400).expect_err("400");
    octocode_runtime_base::test_support::checks::assert_absent(
        &serde_json::json!(bare.message),
        "Check the",
    );
}

#[test]
fn server_errors_say_retry_later() {
    for status in [500u16, 502, 503] {
        let error = classify(status).expect_err("5xx is an error");
        assert!(error.message.contains("Retry later"), "{}", error.message);
    }
    let limited = classify(429).expect_err("429");
    assert!(
        limited.message.contains("rate limit"),
        "{}",
        limited.message
    );
}

/// Every independent read reaches the registry.
/// and writes: consecutive anonymous calls for the same URL always reach
/// the HTTP layer.
#[tokio::test]
async fn independent_reads_fetch_current_answers() {
    let http = SequenceHttp::new(vec![b"{\"name\":\"test\"}".to_vec()]);
    let budget = test_budget();
    let client = RegistryClient {
        tags: None,
        ..RegistryClient::new(&http, &budget)
    };
    let url = Url::parse("https://cache-disabled-test.invalid/pkg").expect("test URL");
    // First call — must hit HTTP.
    let _ = client
        .json(ArtifactType::Npm, url.clone(), false, None, None, JSON)
        .await;
    assert_eq!(http.calls(), 1, "first call must hit HTTP");
    // The second call with the same URL also reaches HTTP.
    let _ = client
        .json(ArtifactType::Npm, url, false, None, None, JSON)
        .await;
    assert_eq!(http.calls(), 2, "second call must hit HTTP without a cache");
}

/// Every authorized read reaches the provider with its own credential.
#[tokio::test]
async fn every_authorized_read_uses_its_current_credential() {
    let http = SequenceHttp::new(vec![b"{\"name\":\"private\"}".to_vec()]);
    let budget = test_budget();
    let client = RegistryClient {
        tags: None,
        ..RegistryClient::new(&http, &budget)
    };
    let url = Url::parse("https://authorized-cache-test.invalid/pkg").expect("test URL");
    let token = |value: &str| Some(SecretString::from(format!("Bearer {value}")));
    for authorization in [token("a"), token("a"), token("b"), None, token("b")] {
        client
            .json(
                ArtifactType::Npm,
                url.clone(),
                false,
                authorization,
                None,
                JSON,
            )
            .await
            .expect("read");
    }
    assert_eq!(http.calls(), 5, "each independent call reaches HTTP");
}

/// A malformed body fails, and each retry reads the provider again.
#[tokio::test]
async fn a_malformed_body_is_not_cached_and_the_retry_reads_again() {
    let http = SequenceHttp::new(vec![b"{\"name\":".to_vec(), b"{\"name\":\"ok\"}".to_vec()]);
    let budget = test_budget();
    let client = RegistryClient {
        tags: None,
        ..RegistryClient::new(&http, &budget)
    };
    let url = Url::parse("https://malformed-cache-test.invalid/pkg").expect("test URL");
    let read = || client.json(ArtifactType::Npm, url.clone(), false, None, None, JSON);
    assert_eq!(
        read().await.expect_err("malformed").code,
        ErrorCode::ProviderError
    );
    assert_eq!(read().await.expect("retry").expect("body")["name"], "ok");
    assert_eq!(read().await.expect("fresh").expect("body")["name"], "ok");
    assert_eq!(http.calls(), 3, "malformed, retry, independent fresh read");
}

mod kept_answers {
    use super::super::*;
    use octocode_github::{Partition, SavedAnswer, SavedAnswers};
    use octocode_providers::saved_answers::{KeptAnswers, ReusedSince};
    use std::sync::Mutex;

    /// Answers each read with the next scripted answer and records what asked.
    struct Scripted {
        answers: Mutex<std::collections::VecDeque<ArtifactHttpResponse>>,
        validators: Mutex<Vec<Option<String>>>,
    }

    /// One scripted reply: status, body, headers.
    type ScriptedAnswer<'a> = (u16, &'a str, &'a [(&'a str, &'a str)]);

    impl Scripted {
        fn new(answers: Vec<ScriptedAnswer<'_>>) -> Self {
            Self {
                answers: Mutex::new(
                    answers
                        .into_iter()
                        .map(|(status, body, headers)| ArtifactHttpResponse {
                            status,
                            body: body.as_bytes().to_vec(),
                            headers: headers
                                .iter()
                                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                                .collect(),
                        })
                        .collect(),
                ),
                validators: Mutex::default(),
            }
        }

        fn asked(&self) -> Vec<Option<String>> {
            self.validators.lock().unwrap().clone()
        }
    }

    impl ArtifactHttp for Scripted {
        fn get<'a>(
            &'a self,
            request: ArtifactHttpRequest,
            _budget: &'a RequestBudget,
        ) -> ArtifactHttpFuture<'a> {
            self.validators
                .lock()
                .unwrap()
                .push(request.validator.map(|(_, value)| value));
            let answer = self.answers.lock().unwrap().pop_front().expect("scripted");
            Box::pin(async move { Ok(answer) })
        }
    }

    fn budget() -> RequestBudget {
        RequestBudget::with_timeout(std::time::Duration::from_secs(5), 1024 * 1024)
    }

    async fn read(
        http: &Scripted,
        answers: &KeptAnswers,
        reused: &ReusedSince,
        token: Option<&str>,
    ) -> Result<Option<serde_json::Value>, ArtifactError> {
        let budget = budget();
        let client = RegistryClient {
            answers: Some(answers),
            reused,
            ..RegistryClient::new(http, &budget)
        };
        client
            .json(
                octocode_contract_types::ArtifactType::Npm,
                url::Url::parse("https://registry.invalid/zod").unwrap(),
                true,
                token.map(|token| secrecy::SecretString::from(token.to_owned())),
                None,
                JSON,
            )
            .await
    }

    #[tokio::test]
    async fn registry_throttle_preserves_only_a_numeric_retry_delay() {
        for (value, expected) in [("120", Some(120)), ("invalid", None)] {
            let http = Scripted::new(vec![(429, "", &[("retry-after", value)])]);
            let error = read(
                &http,
                &KeptAnswers::new(None),
                &ReusedSince::default(),
                None,
            )
            .await
            .unwrap_err();
            assert_eq!(error.retry_after_seconds, expected);
            match expected {
                Some(seconds) => assert!(
                    error
                        .message
                        .contains(&format!("Retry after {seconds} seconds")),
                    "{}",
                    error.message
                ),
                None => assert!(error.message.contains("Retry later"), "{}", error.message),
            }
        }
    }

    #[tokio::test]
    async fn a_repeat_asks_with_its_validator_and_a_304_answers_the_same_value() {
        let http = Scripted::new(vec![
            (200, "{\"v\":1}", &[("etag", "\"e1\"")]),
            (304, "", &[("etag", "\"e1\"")]),
            (200, "{\"v\":2}", &[("etag", "\"e2\"")]),
            (304, "", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        for version in [1, 1, 2, 2] {
            let value = read(&http, &answers, &reused, None).await.unwrap().unwrap();
            assert_eq!(value["v"], version);
        }
        assert_eq!(
            http.asked(),
            [
                None,
                Some("\"e1\"".to_owned()),
                Some("\"e1\"".to_owned()),
                Some("\"e2\"".to_owned())
            ]
        );
        assert_eq!(
            reused.get(),
            None,
            "confirmed each time: nothing to disclose"
        );
    }

    /// The registry's own `max-age` answers unasked: the origin vouches for it.
    #[tokio::test]
    async fn a_stated_lifetime_answers_with_nothing_sent_and_nothing_to_disclose() {
        let http = Scripted::new(vec![(
            200,
            "{\"v\":1}",
            &[("cache-control", "max-age=300")],
        )]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        read(&http, &answers, &reused, None).await.unwrap();
        assert_eq!(reused.get(), None);
        let value = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(value["v"], 1);
        assert_eq!(http.asked().len(), 1);
        assert_eq!(reused.get(), None);
    }

    #[tokio::test]
    async fn one_tokens_answer_never_reaches_another() {
        let http = Scripted::new(vec![
            (
                200,
                "{\"v\":\"private\"}",
                &[("cache-control", "max-age=300"), ("etag", "\"p\"")],
            ),
            (200, "{\"v\":\"public\"}", &[("etag", "\"q\"")]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        read(&http, &answers, &reused, Some("Bearer one"))
            .await
            .unwrap();
        let other = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(other["v"], "public");
        assert_eq!(
            http.asked(),
            [None, None],
            "no validator crossed credentials"
        );
        assert_eq!(reused.get(), None);
    }

    async fn rate_limit_preserves_revalidation_requirement(cache_control: &str) {
        let http = Scripted::new(vec![
            (
                200,
                "{\"v\":1}",
                &[("etag", "\"e\""), ("cache-control", cache_control)],
            ),
            (429, "{\"message\":\"validation rate limited\"}", &[]),
            (304, "", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        let original = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(original["v"], 1);

        let error = read(&http, &answers, &reused, None)
            .await
            .expect_err("a rate limit cannot confirm an answer requiring validation");
        assert_eq!(error.code, octocode_contract_types::ErrorCode::RateLimited);
        assert_eq!(error.status, Some(429));
        assert!(error.message.contains("validation rate limited"));
        assert_eq!(reused.get(), None, "no stale answer was served");

        let confirmed = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(
            confirmed, original,
            "successful validation can reuse the body"
        );
        assert_eq!(
            http.asked(),
            [None, Some("\"e\"".to_owned()), Some("\"e\"".to_owned())]
        );
        assert_eq!(reused.get(), None, "confirmed reuse is not stale fallback");
    }

    #[tokio::test]
    async fn rate_limit_cannot_bypass_no_cache() {
        rate_limit_preserves_revalidation_requirement("no-cache").await;
    }

    #[tokio::test]
    async fn rate_limit_cannot_bypass_expired_must_revalidate() {
        rate_limit_preserves_revalidation_requirement("max-age=0, must-revalidate").await;
    }

    fn saved_registry_answer(answers: &KeptAnswers) -> Option<SavedAnswer> {
        let partition = Partition::new("https://registry.invalid", None::<&secrecy::SecretString>);
        answers.load(
            partition.identity(),
            &format!("GET https://registry.invalid/zod\n{JSON}"),
        )
    }

    #[tokio::test]
    async fn a_no_store_confirmation_forgets_the_saved_body() {
        let http = Scripted::new(vec![
            (200, "{\"v\":1}", &[("etag", "\"e\"")]),
            (304, "", &[("cache-control", "no-store")]),
            (429, "", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        let original = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert!(saved_registry_answer(&answers).is_some());

        let confirmed = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(
            confirmed, original,
            "this validation still answers the read"
        );
        assert!(
            saved_registry_answer(&answers).is_none(),
            "the origin forbids retaining the confirmed answer"
        );
        let error = read(&http, &answers, &reused, None).await.unwrap_err();
        assert_eq!(error.code, octocode_contract_types::ErrorCode::RateLimited);
        assert_eq!(http.asked(), [None, Some("\"e\"".to_owned()), None]);
        assert_eq!(reused.get(), None);
    }

    #[tokio::test]
    async fn an_uncacheable_replacement_forgets_the_superseded_answer() {
        for cache_control in ["no-store", "no-cache"] {
            let http = Scripted::new(vec![
                (200, "{\"v\":1}", &[("etag", "\"e\"")]),
                (200, "{\"v\":2}", &[("cache-control", cache_control)]),
                (429, "", &[]),
            ]);
            let answers = KeptAnswers::new(None);
            let reused = ReusedSince::default();
            read(&http, &answers, &reused, None).await.unwrap();
            assert!(saved_registry_answer(&answers).is_some());

            let current = read(&http, &answers, &reused, None).await.unwrap().unwrap();
            assert_eq!(current["v"], 2);
            assert!(
                saved_registry_answer(&answers).is_none(),
                "an uncacheable replacement supersedes the old body: {cache_control:?}"
            );
            let error = read(&http, &answers, &reused, None).await.unwrap_err();
            assert_eq!(error.code, octocode_contract_types::ErrorCode::RateLimited);
            assert_eq!(http.asked(), [None, Some("\"e\"".to_owned()), None]);
            assert_eq!(reused.get(), None);
        }
    }

    #[tokio::test]
    async fn a_malformed_replacement_forgets_the_superseded_answer() {
        for cache_control in ["no-store", ""] {
            let http = Scripted::new(vec![
                (200, "{\"v\":1}", &[("etag", "\"e\"")]),
                (200, "not json", &[("cache-control", cache_control)]),
                (429, "", &[]),
                (200, "{\"v\":2}", &[("etag", "\"updated\"")]),
            ]);
            let answers = KeptAnswers::new(None);
            let reused = ReusedSince::default();
            read(&http, &answers, &reused, None).await.unwrap();
            assert!(saved_registry_answer(&answers).is_some());

            let error = read(&http, &answers, &reused, None).await.unwrap_err();
            assert_eq!(
                error.code,
                octocode_contract_types::ErrorCode::ProviderError
            );
            assert!(
                saved_registry_answer(&answers).is_none(),
                "a malformed replacement cannot leave the old answer current: {cache_control:?}"
            );
            let error = read(&http, &answers, &reused, None).await.unwrap_err();
            assert_eq!(error.code, octocode_contract_types::ErrorCode::RateLimited);
            let retry = read(&http, &answers, &reused, None).await.unwrap().unwrap();
            assert_eq!(retry["v"], 2, "a malformed answer does not poison retries");
            assert_eq!(http.asked(), [None, Some("\"e\"".to_owned()), None, None]);
            assert_eq!(reused.get(), None);
        }
    }

    /// An answer that does not decode is not kept, a 404 drops what was kept,
    /// and a rate limit answers with what was kept, disclosed.
    #[tokio::test]
    async fn only_a_decoded_answer_is_kept_and_a_404_drops_it() {
        let http = Scripted::new(vec![
            (200, "not json", &[("etag", "\"bad\"")]),
            (200, "{\"v\":1}", &[("etag", "\"e\"")]),
            (429, "", &[]),
            (404, "{}", &[]),
            (200, "{\"v\":2}", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        assert!(read(&http, &answers, &reused, None).await.is_err());
        read(&http, &answers, &reused, None).await.unwrap();
        let limited = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(limited["v"], 1);
        assert!(
            reused.get().is_some(),
            "served because of a rate limit: said so"
        );
        assert_eq!(read(&http, &answers, &reused, None).await.unwrap(), None);
        read(&http, &answers, &reused, None).await.unwrap();
        assert_eq!(
            http.asked(),
            [
                None,
                None,
                Some("\"e\"".to_owned()),
                Some("\"e\"".to_owned()),
                None
            ],
            "the undecoded answer gave no validator, and the 404 dropped the kept one"
        );
    }

    /// An answer that states no lifetime and no validator (crates.io sends
    /// neither) answers a repeat within the search window, and the reuse is
    /// disclosed: nothing vouches for it but its age.
    #[tokio::test]
    async fn an_answer_stating_no_lifetime_answers_within_the_window_disclosed() {
        let http = Scripted::new(vec![(200, "{\"v\":1}", &[])]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        read(&http, &answers, &reused, None).await.unwrap();
        assert_eq!(reused.get(), None, "sent now: nothing to disclose");
        let again = read(&http, &answers, &reused, None).await.unwrap().unwrap();
        assert_eq!(again["v"], 1);
        assert_eq!(http.asked(), [None], "the repeat sent nothing");
        assert!(reused.get().is_some(), "the window's reuse is disclosed");
    }

    /// A read the kept answer serves counts as reused; the read that went to
    /// the registry does not.
    #[tokio::test]
    async fn only_a_read_that_skips_the_wire_is_counted_reused() {
        let http = Scripted::new(vec![
            (200, "{\"v\":1}", &[("etag", "\"e\"")]),
            (429, "", &[]),
            (200, "{\"v\":2}", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        let stats = std::sync::Arc::new(octocode_io::stats::RequestStats::default());
        let budget = budget().with_stats(stats.clone());
        let read = || async {
            let client = RegistryClient {
                answers: Some(&answers),
                reused: &reused,
                ..RegistryClient::new(&http, &budget)
            };
            client
                .json(
                    octocode_contract_types::ArtifactType::Npm,
                    url::Url::parse("https://registry.invalid/zod").unwrap(),
                    true,
                    None,
                    None,
                    JSON,
                )
                .await
                .unwrap()
        };
        assert_eq!(read().await.unwrap()["v"], 1);
        assert_eq!(read().await.unwrap()["v"], 1);
        assert!(reused.get().is_some(), "rate limit fallback disclosed");
        assert_eq!(
            stats.snapshot().reused,
            0,
            "a fallback still sent a request"
        );
        assert_eq!(read().await.unwrap()["v"], 2);
        assert_eq!(read().await.unwrap()["v"], 2);
        assert_eq!(http.asked().len(), 3);
        assert_eq!(stats.snapshot().reused, 1);
    }

    /// npm's CDN serves download counts with an `Age` past their own
    /// `max-age`: no stated lifetime lets one answer again, and a validator
    /// would ask every call. A count answers within the search window
    /// whatever freshness it states, disclosed; any other read asks.
    #[tokio::test]
    async fn a_count_stale_at_receipt_answers_within_the_window_disclosed() {
        let stale: &[(&str, &str)] = &[
            ("cache-control", "public, max-age=300"),
            ("age", "1660"),
            ("last-modified", "Thu, 10 Dec 2026 10:12:37 GMT"),
        ];
        let http = Scripted::new(vec![(200, "{\"zod\":{\"downloads\":1}}", stale)]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        let budget = budget();
        let client = RegistryClient {
            answers: Some(&answers),
            reused: &reused,
            ..RegistryClient::new(&http, &budget)
        };
        let url = url::Url::parse("https://registry.invalid/zod").unwrap();
        let counts = || client.counts(octocode_contract_types::ArtifactType::Npm, url.clone());
        counts().await.unwrap();
        assert_eq!(reused.get(), None);
        let again = counts().await.unwrap().unwrap();
        assert_eq!(again["zod"]["downloads"], 1);
        assert_eq!(http.asked(), [None], "the repeat sent nothing");
        assert!(reused.get().is_some(), "the window's reuse is disclosed");
    }

    /// A 404 the registry states a lifetime for (npm and deps.dev do) answers
    /// a repeat within it unasked; one it states none for asks again.
    #[tokio::test]
    async fn a_404_the_registry_states_a_lifetime_for_answers_again_unasked() {
        let http = Scripted::new(vec![
            (404, "{}", &[("cache-control", "public, max-age=300")]),
            (404, "{}", &[]),
        ]);
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        for _ in 0..3 {
            assert_eq!(read(&http, &answers, &reused, None).await.unwrap(), None);
        }
        assert_eq!(http.asked(), [None], "the dated 404 answered both repeats");
        assert_eq!(
            reused.get(),
            None,
            "the origin vouched: nothing to disclose"
        );
        let undated = Scripted::new(vec![(404, "{}", &[]), (404, "{}", &[])]);
        let answers = KeptAnswers::new(None);
        for _ in 0..2 {
            assert_eq!(read(&undated, &answers, &reused, None).await.unwrap(), None);
        }
        assert_eq!(
            undated.asked(),
            [None, None],
            "an undated 404 is asked again"
        );
    }
}

mod kept_views {
    use super::super::*;
    use octocode_github::{Partition, SavedAnswers};
    use octocode_providers::saved_answers::{KeptAnswers, ReusedSince};
    use secrecy::SecretString;

    /// Of a document, only its `name`.
    const NAME: View = View {
        name: "name only",
        decode: |body| {
            let document: serde_json::Value = serde_json::from_slice(body).ok()?;
            Some(serde_json::json!({"name": document.get("name")?}))
        },
    };

    fn document() -> serde_json::Value {
        serde_json::json!({"name": "zod", "versions": {"1.0.0": {"dist": "x".repeat(4096)}}})
    }

    /// What is kept of a document read through a view is the view: a
    /// repeat within the document's lifetime is answered by it, unasked and
    /// undecoded again, and it holds none of what the view leaves out.
    #[tokio::test]
    async fn a_document_read_through_a_view_is_kept_as_the_view() {
        let body = document().to_string();
        let http = crate::artifact::test_http::RouteHttp::new()
            .json("/zod", document())
            .header("/zod", "cache-control", "public, max-age=300");
        let answers = KeptAnswers::new(None);
        let reused = ReusedSince::default();
        let budget = crate::artifact::test_http::test_budget();
        let client = RegistryClient {
            answers: Some(&answers),
            reused: &reused,
            ..RegistryClient::new(&http, &budget)
        };
        let url = url::Url::parse("https://registry.invalid/zod").unwrap();
        let read = || {
            client.json_view(
                octocode_contract_types::ArtifactType::Npm,
                url.clone(),
                true,
                None,
                None,
                JSON,
                NAME,
            )
        };
        let first = read().await.unwrap();
        let again = read().await.unwrap();
        assert_eq!(first, Some(serde_json::json!({"name": "zod"})));
        assert_eq!(again, first);
        assert_eq!(http.targets().len(), 1, "the repeat sent nothing");
        let scope = Partition::new(url.origin().ascii_serialization(), None::<&SecretString>)
            .identity()
            .to_owned();
        let identity = format!("GET {url}\n{JSON}\nview {}", NAME.name);
        let kept = SavedAnswers::load(&answers, &scope, &identity).expect("the view is kept");
        assert!(
            kept.answer.body.len() < body.len() / 10,
            "the view, not the document: {} of {} bytes",
            kept.answer.body.len(),
            body.len()
        );
        // The whole document is another read: the view never answers it.
        let whole = client
            .json(
                octocode_contract_types::ArtifactType::Npm,
                url.clone(),
                true,
                None,
                None,
                JSON,
            )
            .await
            .unwrap();
        assert_eq!(whole, Some(document()));
        assert_eq!(http.targets().len(), 2);
    }
}

#[test]
fn rejection_detail_leaves_up_to_200_chars_intact_and_appends_ellipsis_past_200() {
    let body_of = |msg: &str| serde_json::to_vec(&serde_json::json!({ "message": msg })).unwrap();

    let short = "invalid version range";
    assert_eq!(
        super::rejection_detail(&body_of(short)).as_deref(),
        Some(short)
    );

    let exact_200 = "é".repeat(200);
    assert_eq!(exact_200.chars().count(), 200);
    assert_eq!(
        super::rejection_detail(&body_of(&exact_200)).as_deref(),
        Some(exact_200.as_str()),
        "200 chars must not carry an ellipsis"
    );

    let over_200 = format!("{}extra", "λ".repeat(200));
    assert_eq!(over_200.chars().count(), 205);
    let clipped = super::rejection_detail(&body_of(&over_200)).expect("detail");
    assert_eq!(clipped.chars().count(), 201);
    assert!(clipped.ends_with('…'), "{clipped}");
    assert_eq!(clipped, format!("{}…", "λ".repeat(200)));
}
