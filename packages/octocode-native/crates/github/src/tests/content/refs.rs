//! Ref resolution: the default branch, fresh SHAs, missing refs and tag refs.
use super::*;
use octocode_test_support::json_fixture;

#[tokio::test]
async fn default_branch_resolves_with_one_sha_request_per_read() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    // No repository-metadata round trip: HEAD resolves the default branch.
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/repo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/repo/commits/HEAD"))
        .and(header("accept", "application/vnd.github.sha"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sha))
        .expect(3)
        .mount(&server)
        .await;
    for name in ["a.rs", "b.rs"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/acme/repo/contents/{name}")))
            .and(query_param("ref", sha))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "type":"file","encoding":"base64","content":STANDARD.encode("x\n")
            })))
            .expect(if name == "a.rs" { 2 } else { 1 })
            .mount(&server)
            .await;
    }
    mount_trees(&server, "acme", "repo", sha, &["a.rs", "b.rs"]).await;
    let base = provider(&server).await;
    let provider = GitHubProvider::new(base.transport);
    let context = with_token("secret", Duration::from_secs(2), 1024);
    for name in ["a.rs", "b.rs", "a.rs"] {
        let result = provider
            .get_file_bytes(
                &ContentRequest {
                    owner: "acme".into(),
                    repo: "repo".into(),
                    path: name.into(),
                    reference: None,
                },
                &context,
            )
            .await
            .expect("content");
        assert_eq!(result.resolved_ref, sha);
        assert_eq!(result.bytes, &b"x\n"[..]);
    }
}

#[tokio::test]
async fn a_full_sha_access_check_uses_each_requests_credential() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    Mock::given(method("GET"))
        .and(path(format!("/api/v3/repos/o/r/commits/{sha}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(sha))
        .expect(3)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    let context = |token: &str| {
        RequestContext::new(
            RequestBudget::with_timeout(Duration::from_secs(5), 1 << 20),
            Some(ResolvedCredential::new(token, CredentialSource::Storage)),
        )
    };
    // Every call checks access, including repeat credentials.
    for token in ["alice", "alice", "bob"] {
        let resolved = transport
            .commit_sha("o", "r", sha, &context(token))
            .await
            .expect("resolved");
        assert_eq!(resolved, sha);
    }
}

/// A ref GitHub cannot resolve (422 "No commit found") is not-found input
/// with a typed reason, not a malformed request; a 404 stays the repository.
#[tokio::test]
async fn missing_ref_is_not_found_with_a_ref_reason() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/o/r/commits/nope",
        422,
        json_fixture(r#"{"message": "No commit found for SHA: nope"}"#),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/o/gone/commits/main",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let provider = provider(&server).await;
    let context = with_token("secret", Duration::from_secs(5), 1 << 20);
    let error = provider
        .transport
        .commit_sha("o", "r", "nope", &context)
        .await
        .expect_err("missing ref");
    assert_eq!(error.kind, ProviderErrorKind::NotFound, "{error:?}");
    assert_eq!(error.reason, Some(ProviderErrorReason::RefNotFound));
    assert_eq!(error.status, Some(422));
    let error = provider
        .transport
        .commit_sha("o", "gone", "main", &context)
        .await
        .expect_err("missing repository");
    assert_eq!(error.reason, Some(ProviderErrorReason::RepositoryNotFound));
}

/// A release tag is a tag ref: a branch of the same name (which
/// `commits/{name}` would resolve) is not one, and a tag name keeps its
/// `/` as path segments.
#[tokio::test]
async fn a_tag_exists_only_as_a_tag_ref() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/ref/tags/pkg/v1.2.3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "ref": "refs/tags/pkg/v1.2.3", "object": {"sha": "1".repeat(40), "type": "tag"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/ref/tags/1.2.3"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .mount(&server)
        .await;
    // The branch `1.2.3` resolves as a commit, but is no tag.
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/1.2.3"))
        .respond_with(ResponseTemplate::new(200).set_body_string("2".repeat(40)))
        .mount(&server)
        .await;
    let transport = anonymous_transport(&mock_endpoint(&server));
    let context = RequestContext::with_timeout(Duration::from_secs(5), 1 << 20);
    // An annotated tag's ref names the tag object; the tag names the commit.
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/v3/repos/a/b/git/tags/{}",
            "1".repeat(40)
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "object": {"sha": "3".repeat(40), "type": "commit"}
        })))
        .mount(&server)
        .await;
    assert_eq!(
        transport
            .tag_commit("a", "b", "pkg/v1.2.3", None, &context)
            .await
            .expect("tag read"),
        Some("3".repeat(40))
    );
    assert_eq!(
        transport
            .tag_commit("a", "b", "1.2.3", None, &context)
            .await
            .expect("tag read"),
        None
    );
}

/// A missing tag its caller keeps for a lifetime (the registry answer that
/// named the version) is asked once within it, with nothing sent for a
/// repeat; past it GitHub is asked again, so a tag pushed since is found.
/// A replay of the kept answer does not extend it. A caller that names no
/// lifetime asks every time.
#[tokio::test]
async fn a_missing_tag_is_kept_for_the_lifetime_its_caller_names() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/ref/tags/1.2.3"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json_fixture(r#"{"message": "Not Found"}"#)),
        )
        .mount(&server)
        .await;
    let mut transport = anonymous_transport(&mock_endpoint(&server));
    let memory = Arc::new(crate::tests::saved_answers::Memory::default());
    transport.set_saved_answers(Some(memory.clone()));
    let context = || with_token("t", Duration::from_secs(5), 1 << 20);
    let lifetime = Duration::from_secs(300);
    let asked = || async { server.received_requests().await.expect("recorded").len() };
    for _ in 0..3 {
        let found = transport
            .tag_commit("a", "b", "1.2.3", Some(lifetime), &context())
            .await
            .expect("tag read");
        assert_eq!(found, None);
    }
    assert_eq!(asked().await, 1, "kept within its lifetime");
    memory.age_all(lifetime);
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/ref/tags/1.2.3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "ref": "refs/tags/1.2.3", "object": {"sha": "4".repeat(40), "type": "commit"}
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    let pushed = transport
        .tag_commit("a", "b", "1.2.3", Some(lifetime), &context())
        .await
        .expect("tag read");
    assert_eq!(pushed, Some("4".repeat(40)), "past the lifetime, found");
    assert_eq!(asked().await, 2);
    for _ in 0..2 {
        let missing = transport
            .tag_commit("a", "b", "9.9.9", None, &context())
            .await
            .expect("tag read");
        assert_eq!(missing, None);
    }
    assert_eq!(asked().await, 4, "no lifetime, nothing kept");
}
