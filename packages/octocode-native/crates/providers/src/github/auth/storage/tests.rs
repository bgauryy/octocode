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

/// What the Linux store's blocking client does on every call: drive a runtime
/// of its own.
fn drives_its_own_runtime(_: &OwnThread) -> Result<u8, ProviderError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .expect("runtime");
    Ok(runtime.block_on(async { 7 }))
}

/// A login, a refresh and a logout reach the platform store from inside the
/// CLI's runtime, where the Linux store panicked ("Cannot start a runtime from
/// within a runtime", `auth login`, exit 101). A store that panics is
/// unavailable, not a crash.
#[tokio::test(flavor = "current_thread")]
async fn a_store_that_drives_a_runtime_answers_inside_one() {
    assert_eq!(on_own_thread(drives_its_own_runtime), Ok(7));
    let panicked: Result<u8, _> = on_own_thread(|_| panic!("the store failed"));
    assert_eq!(
        panicked.expect_err("no answer").kind,
        ProviderErrorKind::CredentialStoreUnavailable
    );
}

/// The real Linux store from inside a runtime. A machine without a keyring
/// answers with an error or no entry; neither is a panic.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "current_thread")]
async fn the_linux_store_answers_inside_a_runtime() {
    let host = "no-login.storage.test";
    assert!(!matches!(load_platform_password(host), Ok(Some(_))));
    let _ = delete_platform_credential(host);
}
