use super::*;

#[tokio::test]
async fn credential_rotation_is_observed_on_the_next_request() {
    let mut backend = Backend::new(None);
    let auth = authentication(None);
    let first = auth
        .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.token(), "gh-token");
    backend.gh = Some("rotated-token");
    let next = auth
        .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.token(), "rotated-token");
}

#[tokio::test]
async fn absent_credentials_allow_anonymous_access_but_storage_errors_remain_visible() {
    let mut backend = Backend::new(None);
    backend.gh = None;
    let auth = authentication(None);
    assert!(
        auth.resolve_with("github.com", AuthMode::Request, &budget(), &backend)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(backend.calls(), ["load", "gh"]);
    backend.calls.lock().unwrap().clear();
    backend.stored = Err(ProviderError::new(
        ProviderErrorKind::CredentialStoreUnavailable,
        "store unavailable",
    ));
    // Requests run anonymously when there is no token and no usable store.
    let auth = authentication(None);
    assert!(
        auth.resolve_with("github.com", AuthMode::Request, &budget(), &backend)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(backend.calls(), ["load", "gh"]);
    // Inspection still reports the store failure.
    let error = auth
        .resolve_with("github.com", AuthMode::Inspect, &budget(), &backend)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, ProviderErrorKind::CredentialStoreUnavailable);
}

#[tokio::test]
async fn request_credentials_resolve_afresh_for_each_host_and_call() {
    let backend = Backend::new(None);
    let auth = authentication(None);
    for _ in 0..3 {
        let selection = auth
            .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(selection.token(), "gh-token");
    }
    assert_eq!(
        backend.calls(),
        ["load", "gh", "load", "gh", "load", "gh"],
        "one fresh resolution per request"
    );
    auth.resolve_with("ghe.example", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap();
    assert_eq!(backend.calls().len(), 8, "hosts resolve separately");
    auth.reject("github.com", None, "Bad credentials");
    auth.resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap();
    assert_eq!(
        backend.calls().len(),
        10,
        "a rejected credential re-resolves"
    );
    auth.resolve_with("github.com", AuthMode::Inspect, &budget(), &backend)
        .await
        .unwrap();
    assert_eq!(
        backend.calls().len(),
        12,
        "inspection reads current sources"
    );
}

/// Independent requests resolve current credentials even when concurrent.
#[tokio::test]
async fn concurrent_requests_resolve_independently() {
    let backend = Backend::new(None);
    let auth = authentication(None);
    let budget = budget();
    let row = || auth.resolve_with("github.com", AuthMode::Request, &budget, &backend);
    let (a, b, c) = tokio::join!(row(), row(), row());
    for selection in [a, b, c] {
        assert_eq!(selection.unwrap().unwrap().token(), "gh-token");
    }
    let calls = backend.calls();
    assert_eq!(calls.iter().filter(|call| **call == "load").count(), 3);
    assert_eq!(calls.iter().filter(|call| **call == "gh").count(), 3);
}

/// Switching accounts and logging out take effect on the very next request.
#[tokio::test]
async fn account_switch_and_logout_are_observed_without_expiry() {
    let mut backend = Backend::new(None);
    let auth = authentication(None);
    let request = async |backend: &Backend| {
        auth.resolve_with("github.com", AuthMode::Request, &budget(), backend)
            .await
            .unwrap()
    };
    assert_eq!(request(&backend).await.unwrap().token(), "gh-token");
    backend.gh = Some("switched-token");
    assert_eq!(request(&backend).await.unwrap().token(), "switched-token");
    backend.gh = None;
    assert!(request(&backend).await.is_none());
    assert_eq!(backend.calls(), ["load", "gh", "load", "gh", "load", "gh"]);
}

#[tokio::test]
async fn environment_is_lazy_and_host_scoped() {
    let auth = authentication(Some("env-token"));
    let backend = Backend::new(None);
    let selected = auth
        .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(selected.token(), "env-token");
    assert_eq!(selected.source_label(), "env");
    assert!(backend.calls().is_empty());
    let selected = auth
        .resolve_with("enterprise.example", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(selected.token(), "gh-token");
}

#[tokio::test]
async fn rejected_environment_token_fails_before_a_request_or_ambient_fallback() {
    let auth = authentication(Some("env-token"));
    let backend = Backend::new(Some(stored(false)));
    let first_call = CallSelection::default();
    let selected = auth
        .resolve_shared_with(&first_call, "github.com", &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    auth.reject_shared(
        &first_call,
        "github.com",
        Some(&selected.credential),
        "Bad credentials",
    );

    // Both another row and a new tool call must report authentication before
    // issuing provider requests or borrowing another account's credential.
    let next_call = CallSelection::default();
    for call in [&first_call, &next_call] {
        let result = auth
            .resolve_shared_with(call, "github.com", &budget(), &backend)
            .await;
        let error = result.err().expect("refused");
        assert_eq!(error.kind, ProviderErrorKind::Authentication);
        // The token is not sent again, so this call repeats GitHub's reason.
        assert_eq!(error.status, Some(401));
        assert!(error.message.starts_with("Bad credentials"), "{error:?}");
        let identity = auth
            .identity_shared_with(call, "github.com", &budget(), &backend)
            .await;
        assert!(matches!(identity, Err(error) if error.kind == ProviderErrorKind::Authentication));
    }
    assert!(
        backend.calls().is_empty(),
        "explicit environment credentials never fall back"
    );

    // Rejection remains scoped to the host; another host still selects normally.
    let other = auth
        .resolve_with("enterprise.example", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(other.token(), "stored-token");
}

#[test]
fn the_anonymous_notice_links_the_token_guide() {
    let notice = anonymous_notice("github.com");
    assert!(
        notice.contains(
            "Set GITHUB_TOKEN or run npx -y @octocodeai/octocode-mcp auth login for a higher limit."
        ),
        "{notice}"
    );
    assert_eq!(notice.matches("auth login").count(), 1, "{notice}");
    assert!(
        notice.contains(crate::github::GITHUB_TOKEN_GUIDE),
        "{notice}"
    );
}

/// Every anonymous call tells the agent, in that call's warnings, how the
/// user adds a token, once however many rows it sends: a runtime the warm
/// server shares between sessions, or a call whose notes were never stated,
/// cannot use the warning up. Inspection (`auth status`) never says it.
#[tokio::test]
async fn every_anonymous_call_tells_the_agent_how_to_add_a_token() {
    let mut backend = Backend::new(None);
    backend.gh = None;
    let auth = authentication(None);
    for _ in 0..2 {
        let notes = octocode_io::notice::ResultNotes::default();
        let _entered = notes.enter();
        for _ in 0..2 {
            let selection = auth
                .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
                .await
                .unwrap();
            assert!(selection.is_none());
        }
        let said = notes.take();
        assert_eq!(said.len(), 1, "once per call: {said:?}");
        assert!(
            said[0].contains(
                "Tell the user once: `npx -y @octocodeai/octocode-mcp auth login`, or GITHUB_TOKEN in the MCP server's env, then restart."
            ),
            "{}",
            said[0]
        );
        assert_eq!(said[0].matches("auth login").count(), 1, "{}", said[0]);
        assert!(said[0].contains("GITHUB_TOKEN"), "{}", said[0]);
        // What anonymous access lacks, all of it: a caller plans by this.
        for lacking in ["code search", "job logs", "alerts"] {
            assert!(said[0].contains(lacking), "{lacking}: {}", said[0]);
        }
        assert!(
            said[0].contains(crate::github::GITHUB_TOKEN_GUIDE),
            "{}",
            said[0]
        );
    }

    backend.stored = Err(ProviderError::new(
        ProviderErrorKind::CredentialStoreUnavailable,
        "store unavailable",
    ));
    let notes = octocode_io::notice::ResultNotes::default();
    let _entered = notes.enter();
    let selection = authentication(None)
        .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap();
    assert!(selection.is_none());
    assert_eq!(notes.take().len(), 1, "a headless runtime says it too");

    let _ = authentication(None)
        .resolve_with(
            "github.com",
            AuthMode::Inspect,
            &budget(),
            &Backend {
                gh: None,
                ..Backend::new(None)
            },
        )
        .await;
    assert!(notes.take().is_empty(), "inspection says nothing");
}

/// A request with a token says nothing about tokens.
#[tokio::test]
async fn a_request_with_a_token_says_nothing_about_tokens() {
    let notes = octocode_io::notice::ResultNotes::default();
    let _entered = notes.enter();
    let backend = Backend::new(None);
    let selection = authentication(None)
        .resolve_with("github.com", AuthMode::Request, &budget(), &backend)
        .await
        .unwrap();
    assert!(selection.is_some(), "the gh token");
    assert!(notes.take().is_empty());
}
