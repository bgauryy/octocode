use super::*;

/// What this request saw resolve is its own fact: a continuation that
/// resumes it re-checks a repository that may have gone since.
#[test]
fn a_resolved_repository_does_not_travel_in_continuation_evidence() {
    let request = RequestContext::with_timeout(Duration::from_secs(5), 1024);
    let url = Url::parse("https://api.github.com/repos/a/b/pulls/1").expect("url");
    request.record_answered(&url);
    assert!(request.repository_resolves("A", "b"));
    let resumed = RequestContext::with_timeout(Duration::from_secs(5), 1024)
        .resuming(Arc::new(request.evidence()));
    assert!(!resumed.repository_resolves("a", "b"));
}

#[test]
fn scoped_answers_share_one_calculation_but_never_cross_api_bases() {
    let request = RequestContext::with_timeout(Duration::from_secs(5), 1024);
    let first = Url::parse("https://example.org/api/v3").unwrap();
    let other = Url::parse("https://example.org/archive/api/v3").unwrap();
    let peer = request.clone();
    assert!(peer.answer_scope.get().is_none());
    let scope = request.answer_scope(first.clone());
    assert_eq!(peer.answer_scope.get().unwrap().1, scope);
    assert_ne!(peer.answer_scope(other.clone()), scope);
    assert_eq!(peer.answer_scope(first), scope);
    let other_request = RequestContext::with_timeout(Duration::from_secs(5), 1024);
    assert_eq!(
        other_request.answer_scope(other.clone()),
        peer.answer_scope(other)
    );
}
