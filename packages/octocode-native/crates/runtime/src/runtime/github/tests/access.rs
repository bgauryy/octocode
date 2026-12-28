//! Saved-response access: at most one identity read something per batch.
use super::*;

const HOST: &str = "github.com";

#[test]
fn saved_response_access_requires_at_most_one_identity_that_read() {
    let access = ResponseAccess::default();
    assert_eq!(access.identity(), Ok(None));
    let request = |token: &str| {
        RequestContext::new(
            RequestBudget::with_timeout(Duration::from_secs(5), 1024),
            Some(ResolvedCredential::new(token, CredentialSource::Home)),
        )
    };
    let (one, two) = (request("one"), request("two"));
    access.observe(HOST, &one);
    let first = access.identity().expect("one identity");
    assert!(first.is_some());
    access.observe(HOST, &request("one"));
    assert_eq!(access.identity(), Ok(first.clone()));
    access.observe(HOST, &two);
    assert_eq!(access.identity(), Err(()));
    // GitHub refused the second token before it answered anything: only the
    // first read what the call says.
    access.refused(HOST, &two);
    assert_eq!(access.identity(), Ok(first));
    // One of its two requests was refused; the other may have read.
    access.refused(HOST, &one);
    assert!(access.identity().expect("one identity").is_some());
}
