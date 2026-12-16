//! Keywords with operators: what reaches GitHub, and what is refused with the searches to run.
use super::*;

/// The `q` of each repository search `server` was asked.
async fn searched(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path() == "/api/v3/search/repositories")
        .filter_map(|request| {
            let (_, terms) = request.url.query_pairs().find(|(key, _)| key == "q")?;
            Some(terms.into_owned())
        })
        .collect()
}

/// Alternatives and exclusions are one search GitHub merges, ranks and
/// counts: the operators reach it unquoted beside the search's filters, and
/// a lowercase or quoted operator as text.
#[tokio::test]
async fn operators_are_one_search_github_combines() {
    for (keywords, sent) in [
        (json!(["http OR grpc"]), "http OR grpc"),
        (json!(["http", "OR", "grpc"]), "http OR grpc"),
        (
            json!([r#""http client" OR grpc client"#]),
            r#""http client" OR "grpc client""#,
        ),
        (json!(["http", "NOT client"]), "http NOT client"),
        (json!(["http", "-client"]), "http NOT client"),
        (
            json!(["http OR grpc", "NOT web server"]),
            r#"http OR grpc NOT "web server""#,
        ),
    ] {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/search/repositories",
            200,
            page(vec![repo_item("r", false)]),
        )
        .await;
        let out = run(
            &server,
            json!({"operation": "search", "keywords": keywords}),
        )
        .await;
        assert_eq!(listed(&out.data)[0]["repo"], "r", "{}", out.data);
        assert_eq!(
            searched(&server).await,
            [format!("{sent} archived:false")],
            "{keywords}"
        );
    }
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        page(vec![repo_item("r", false)]),
    )
    .await;
    run(
        &server,
        json!({"operation": "search", "keywords": ["error or warning"]}),
    )
    .await;
    let sent = searched(&server).await;
    assert!(sent[0].contains(r#""error or warning""#), "{sent:?}");
}

/// What GitHub would misread is refused before any request: alternatives
/// beside another term with the searches that ask the question, an operator
/// without its term, and a qualifier inside a keyword.
#[tokio::test]
async fn keywords_github_would_misread_are_refused_with_their_searches() {
    let server = MockServer::builder().start().await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    let refused = |query: Value| {
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        let (provider, context) = (&provider, &context);
        async move {
            let failure = super::super::run(provider, &query, Ok(context), None)
                .await
                .expect_err("refused");
            assert_eq!(
                failure.error.kind,
                octocode_github::ProviderErrorKind::Validation,
                "{failure:?}"
            );
            failure
        }
    };
    let mixed = refused(json!({
        "operation": "search", "keywords": ["client", "http OR grpc"],
        "filters": {"language": "rust"}
    }))
    .await;
    let searches = &mixed.calls.expect("searches")["repair"]["input"]["queries"];
    assert_eq!(
        searches,
        &json!([
            {"operation": "search", "keywords": ["client", "http"], "filters": {"language": "rust"}},
            {"operation": "search", "keywords": ["client", "grpc"], "filters": {"language": "rust"}}
        ])
    );
    let dangling = refused(json!({"operation": "search", "keywords": ["toml", "NOT"]})).await;
    assert!(dangling.message.contains("NOT"), "{dangling:?}");
    assert!(dangling.calls.is_none(), "{dangling:?}");
    let qualified = refused(json!({
        "operation": "search", "keywords": ["http client language:rust"]
    }))
    .await;
    assert!(
        qualified.message.contains("filters.language"),
        "{qualified:?}"
    );
    assert!(
        asked(&server).await.is_empty(),
        "refused before any request"
    );
}
