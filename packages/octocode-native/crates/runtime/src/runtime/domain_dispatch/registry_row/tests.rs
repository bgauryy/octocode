use super::*;
use octocode_test_support::json_fixture;

/// B233 (RV-W3 F4): a securityCheck row that is Ok but partial and
/// retryable (OSV did not answer) offers the same row again as
/// `next.retry`; a complete row offers none.
#[test]
fn a_retryable_partial_security_row_offers_next_retry() {
    let query = json_fixture(
        r#"{
            "operation": "package",
            "ecosystem": "npm",
            "packageName": "x"
        }"#,
    );
    let partial = registry_row(
        ToolId::SecurityCheck,
        &query,
        Ok(json_fixture(r#"{"isPartial": true, "retryable": true}"#)),
    );
    assert_eq!(partial.data["next"]["retry"]["tool"], "securityCheck");
    assert_eq!(
        partial.data["next"]["retry"]["input"]["queries"][0], query,
        "{}",
        partial.data
    );
    let complete = registry_row(
        ToolId::SecurityCheck,
        &query,
        Ok(json_fixture(r#"{"status": "ok"}"#)),
    );
    assert!(complete.data.get("next").is_none(), "{}", complete.data);
}

#[test]
fn registry_retry_preserves_the_wait_and_respects_permanent_refusals() {
    use octocode_contract_types::ErrorCode;
    let query = serde_json::json!({"operation":"resolve","ecosystem":"npm","packageName":"zod","version":"3.22.4"});
    let run = |error| registry_row(ToolId::ArtifactSearch, &query, Err(error)).data;
    let mut throttle = ArtifactError::new(ErrorCode::RateLimited, "slow down").with_status(429);
    throttle.retry_after_seconds = Some(120);
    let row = run(throttle);
    assert_eq!(row["rateLimit"]["retryAfterSeconds"], 120);
    assert_eq!(row["next"]["retry"]["tool"], "artifactSearch");
    let mut permanent = ArtifactError::new(ErrorCode::ProviderError, "body limit");
    permanent.retryable = Some(false);
    let row = run(permanent);
    assert_eq!(row["retryable"], false);
    assert!(row.get("next").is_none());
}
