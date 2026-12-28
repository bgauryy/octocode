//! The identity check selects as a request would, so what a call saves after
//! GitHub refused a login opens, and what that login read does not.
use super::*;

const HOST: &str = "github.com";

async fn request(auth: &Authentication, backend: &Backend) -> Option<AuthSelection> {
    auth.resolve_with(HOST, AuthMode::Request, &budget(), backend)
        .await
        .expect("selection")
}

fn identity_of(selection: Option<&AuthSelection>) -> String {
    octocode_github::Partition::new(HOST, selection.map(|used| used.credential.secret()))
        .identity()
        .to_owned()
}

/// Each refusal moves the request to the next source, and the identity check
/// with it, without a refresh. `auth status` still reports what is stored.
#[tokio::test]
async fn gh_identity_follows_the_request_past_each_refused_login() {
    let backend = Backend::new(Some(stored(false)));
    let auth = authentication(None);
    let mut seen = Vec::new();
    loop {
        let used = request(&auth, &backend).await;
        let identity = auth
            .inspect_identity_with(HOST, &budget(), &backend)
            .await
            .expect("identity");
        assert_eq!(identity, identity_of(used.as_ref()));
        assert!(!seen.contains(&identity), "a refused login still matches");
        seen.push(identity);
        let Some(used) = used else { break };
        auth.reject(HOST, Some(&used.credential), "Bad credentials");
    }
    assert_eq!(seen.len(), 3, "stored, gh, anonymous");
    assert!(!backend.calls().contains(&"refresh"));
    let status = auth
        .resolve_with(HOST, AuthMode::Inspect, &budget(), &backend)
        .await
        .expect("status")
        .expect("the stored login");
    assert_eq!(status.token(), "stored-token");
}

/// An expired login that cannot be refreshed leaves the request to gh: what
/// gh read is gh's, until a refresh stores another token.
#[tokio::test]
async fn gh_identity_is_the_one_that_read_after_a_failed_refresh() {
    let mut backend = Backend::new(Some(stored(true)));
    backend.refreshed = Err(ProviderError::new(
        ProviderErrorKind::Authentication,
        "bad refresh token",
    ));
    let auth = authentication(None);
    let used = request(&auth, &backend).await;
    assert_eq!(used.as_ref().map(AuthSelection::token), Some("gh-token"));
    let identity = auth
        .inspect_identity_with(HOST, &budget(), &backend)
        .await
        .expect("identity");
    assert_eq!(identity, identity_of(used.as_ref()));
    let refreshes = || backend.calls().iter().filter(|c| **c == "refresh").count();
    assert_eq!(refreshes(), 1, "the check refreshes nothing");
    request(&auth, &backend).await;
    assert_eq!(refreshes(), 2, "a request still tries the refresh");
}

/// An anonymous call says which login GitHub refused, in GitHub's words, once
/// and no longer than the warning of a home with no login at all.
#[tokio::test]
async fn gh_an_anonymous_call_names_the_login_github_refused() {
    for (login, saved, gh) in [
        ("saved", Some(stored(false)), None),
        ("gh", None, Some("gh-token")),
        ("saved", Some(stored(false)), Some("gh-token")),
    ] {
        let mut backend = Backend::new(saved);
        backend.gh = gh;
        let auth = authentication(None);
        while let Some(used) = request(&auth, &backend).await {
            auth.reject(HOST, Some(&used.credential), "Bad credentials");
        }
        let notes = octocode_io::notice::ResultNotes::default();
        let used = {
            let _entered = notes.enter();
            request(&auth, &backend).await
        };
        assert!(used.is_none());
        let said = notes.take();
        let [warning] = said.as_slice() else {
            panic!("one warning: {said:?}");
        };
        assert!(
            warning.starts_with(&format!(
                "GitHub refused the {login} login (Bad credentials)"
            )),
            "{warning}"
        );
        assert!(warning.contains(crate::github::GITHUB_LOGIN_COMMAND));
        assert!(warning.len() <= ANONYMOUS_WARNING.len(), "{warning}");
    }
}

/// A home with no secure store says it has no credential only when it has
/// none: a login GitHub refused is named by the reply alone.
#[tokio::test]
async fn gh_a_refused_login_is_not_also_called_missing() {
    let mut backend = Backend::new(None);
    backend.stored = Err(ProviderError::new(
        ProviderErrorKind::CredentialStoreUnavailable,
        "store unavailable",
    ));
    let auth = authentication(None);
    let used = request(&auth, &backend).await.expect("the gh login");
    auth.reject(HOST, Some(&used.credential), "Bad credentials");
    let notices = async |auth: &Authentication, backend: &Backend| {
        let scope = octocode_io::notice::Scope::default();
        assert!(scope.run(request(auth, backend)).await.is_none());
        scope.notices()
    };
    let said = notices(&auth, &backend).await;
    assert!(
        !said
            .iter()
            .any(|said| said.contains("no GitHub credential")),
        "{said:?}"
    );
    backend.gh = None;
    let said = notices(&authentication(None), &backend).await;
    assert!(
        said.iter()
            .any(|said| said.contains("no GitHub credential")),
        "{said:?}"
    );
}
