use super::*;
use octocode_test_support::json_fixture;

#[test]
fn stored_credentials_debug_never_exposes_access_or_refresh_tokens() {
    let stored: StoredCredentials = serde_json::from_value(json_fixture(
        r#"{
            "hostname": "example.test",
            "username": "fixture-user",
            "token": {
                "token": "synthetic-access-secret",
                "tokenType": "oauth",
                "refreshToken": "synthetic-refresh-secret"
            },
            "gitProtocol": "https",
            "createdAt": "",
            "updatedAt": ""
        }"#,
    ))
    .unwrap();
    assert!(!format!("{stored:?}").contains("synthetic-"));
    assert!(!format!("{:?}", stored.token).contains("synthetic-"));
}

#[test]
fn only_a_json_record_parses_as_stored_credentials() {
    let stored = StoredCredentials {
        hostname: "example.test".into(),
        username: "fixture-user".into(),
        token: OAuthToken {
            token: "synthetic-token".into(),
            token_type: "oauth".into(),
            scopes: Some(vec!["repo".into()]),
            refresh_token: None,
            expires_at: None,
            refresh_token_expires_at: None,
        },
        git_protocol: "ssh".into(),
        created_at: "2026-01-01".into(),
        updated_at: "2026-01-02".into(),
    };
    let blob = serde_json::to_string(&stored).unwrap();
    assert_eq!(parse_stored_blob(&blob), Some(stored));
    assert_eq!(parse_stored_blob("  gho_x \n"), None);
    assert_eq!(parse_stored_blob("   "), None);
}

/// A missing platform entry is asked once per process: no login writes one
/// now. An error is no answer and is asked again; once this process writes
/// the entry (which takes it off the record), the next request asks again.
#[test]
fn a_missing_platform_entry_is_asked_once() {
    // A host no other test names: the record of missing entries is the process's.
    let host = "missing-once.storage.test";
    let asked = std::cell::Cell::new(0);
    let ask = |answer: Result<Option<String>, ProviderError>| {
        let asked = &asked;
        move |_: &str| {
            asked.set(asked.get() + 1);
            answer
        }
    };
    let locked = || {
        Err(ProviderError::new(
            ProviderErrorKind::CredentialStoreUnavailable,
            "locked",
        ))
    };
    assert!(unless_missing(host, ask(locked())).is_err());
    for _ in 0..3 {
        assert!(unless_missing(host, ask(Ok(None))).unwrap().is_none());
    }
    assert_eq!(asked.get(), 2);
    missing().remove(host);
    assert!(unless_missing(host, ask(Ok(None))).unwrap().is_none());
    assert_eq!(asked.get(), 3);
}
