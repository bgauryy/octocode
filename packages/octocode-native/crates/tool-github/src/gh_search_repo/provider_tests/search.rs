//! Repository search: typed filters, archived exclusion, refused operators, capped counts,
//! ignored languages and failure repairs.
use super::*;
use octocode_github::canonical_terms;
use octocode_test_support::json_fixture;

/// Typed date filters reach GitHub as `pushed:`/`created:` qualifiers; a
/// relative window resolves to an absolute lower bound.
#[tokio::test]
async fn typed_date_filters_reach_the_search_query() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param(
            "q",
            canonical_terms("x stars:>=101 created:2020-01-01T00:00:00Z..2021-01-01T00:00:00Z pushed:>=2025-01-01T00:00:00Z archived:false"),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(page(vec![repo_item("r", false)])))
        .mount(&server)
        .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {
                    "stars": {"min": 101},
                    "pushedAt": {"from": "2025-01-01T00:00:00Z"},
                    "createdAt": {
                        "from": "2020-01-01T00:00:00Z",
                        "to": "2021-01-01T00:00:00Z"
                    }
                }
            }"#,
        ),
    )
    .await;
    assert_eq!(listed(&out.data)[0]["repo"], "r", "{}", out.data);
    // The page states the creation window it read: what tells the parts of
    // a split (`next.split`) apart, each run from a cursor.
    assert_eq!(
        out.data["createdAt"],
        json!({"from": "2020-01-01T00:00:00Z", "to": "2021-01-01T00:00:00Z"}),
        "{}",
        out.data
    );
}

/// The default search excludes archived repositories (`archived:false`) and,
/// knowing no skipped count, offers no `includeArchived` lead (the tool
/// description states the default once); an explicit `archived:true` search
/// drops the qualifier and flags archived rows.
#[tokio::test]
async fn default_archived_search_exclusion_offers_no_lead() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param("q", "x"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page(vec![repo_item("old", true)])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param("q", canonical_terms("x archived:false")))
        .respond_with(octocode_test_support::mock_http::SearchIndex(
            (0..=50)
                .map(|n| repo_item(&format!("live{n}"), false))
                .collect(),
        ))
        .mount(&server)
        .await;

    let first = run(
        &server,
        json_fixture(r#"{"keywords": ["x"], "operation": "search"}"#),
    )
    .await;
    assert!(
        listed(&first.data)[0].get("archived").is_none(),
        "{}",
        first.data
    );
    assert!(
        first.data["next"].get("includeArchived").is_none(),
        "only an owner listing that skipped archived repositories leads to them: {}",
        first.data
    );
    // Repo-discovery words are not code keywords: no code-search lead.
    assert!(
        first.data["next"].get("findCode").is_none(),
        "{}",
        first.data
    );

    // Later pages state nothing more; an explicit filter needs no lead.
    let second = run(
        &server,
        json_fixture(r#"{"keywords": ["x"], "rowOffset": 50, "operation": "search"}"#),
    )
    .await;
    assert!(
        second.data["next"].get("includeArchived").is_none(),
        "{}",
        second.data
    );
    assert!(
        second.data["next"].get("findCode").is_none(),
        "{}",
        second.data
    );
    assert!(second.data.get("related").is_none(), "{}", second.data);
    let excluded = run(
        &server,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {"archive": "exclude"}
            }"#,
        ),
    )
    .await;
    assert!(
        excluded.data["next"].get("includeArchived").is_none(),
        "{}",
        excluded.data
    );

    let archived = run(
        &server,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {"archive": "include"}
            }"#,
        ),
    )
    .await;
    assert_eq!(
        listed(&archived.data)[0]["archived"],
        true,
        "{}",
        archived.data
    );
    assert!(
        archived.data["next"].get("includeArchived").is_none(),
        "{}",
        archived.data
    );
}

/// Keywords are ANDed literals: a bare `OR`/`NOT` would be searched as a
/// word and silently empty the search, so it is refused before any request
/// and the message names the operator; a lowercase word is a plain term.
#[tokio::test]
async fn a_boolean_operator_in_keywords_is_refused() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        page(vec![repo_item("r", false)]),
    )
    .await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    for (keywords, operator) in [
        (json_fixture(r#"["parser OR lexer"]"#), "OR"),
        (json_fixture(r#"["toml", "NOT"]"#), "NOT"),
    ] {
        let query: GhSearchRepoQuery =
            serde_json::from_value(json!({"operation":"search","keywords": keywords}))
                .expect("query");
        let error = execute(&provider, &query, &context, None)
            .await
            .expect_err("refused");
        assert_eq!(
            error.kind,
            octocode_github::ProviderErrorKind::Validation,
            "{error:?}"
        );
        assert!(error.message.contains(operator), "{error:?}");
    }
    assert!(
        server
            .received_requests()
            .await
            .expect("requests")
            .is_empty(),
        "refused before any request"
    );
    let plain = run(
        &server,
        json_fixture(r#"{"keywords": ["error or warning"], "operation": "search"}"#),
    )
    .await;
    assert_eq!(listed(&plain.data)[0]["repo"], "r", "{}", plain.data);
}

/// GitHub matched more repositories than search reaches (1,000): the
/// first page states the provider's full count, not only the reachable
/// `total`, so an org count is never silently 1,000.
#[tokio::test]
async fn capped_search_states_the_full_match_count() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        json!({"total_count": 4156, "incomplete_results": false, "items": [repo_item("r", false)]}),
    )
    .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "o",
                "sort": {"by": "stars", "order": "desc"},
                "operation": "search"
            }"#,
        ),
    )
    .await;
    // The cap is the declared reason every GitHub search states
    // (`providerResultCap`, beside which the response states no bare
    // `isPartial`), the warning carries the full count, and `countScope:
    // "capped"` stays a fact.
    assert_eq!(
        out.data["partialReasons"],
        json!(["providerResultCap"]),
        "{}",
        out.data
    );
    assert_eq!(
        out.data["pagination"]["countScope"],
        json!("capped"),
        "{}",
        out.data
    );
    let warnings = out.data["warnings"].to_string();
    assert!(warnings.contains("4156"), "{}", out.data);
    // One warning: the count. The required split is the route to the rest,
    // and no sentence restates it.
    assert_eq!(
        out.data["warnings"].as_array().map(Vec::len),
        Some(1),
        "{}",
        out.data
    );
    // The row's own next call reaches the rest (here, with no GraphQL
    // count, the range's two halves); no optional lead stands in for it.
    let split = &out.data["next"]["split"];
    assert_eq!(
        split["input"]["queries"].as_array().map(Vec::len),
        Some(2),
        "{}",
        out.data
    );
    assert!(out.data.get("related").is_none(), "{}", out.data);
    assert!(
        split["input"]["queries"][1]["filters"]["createdAt"]["from"].is_string(),
        "{}",
        out.data
    );
    // A page can be read on its own: a later page states the count too.
    let second = run(
        &server,
        json_fixture(
            r#"{
                "owner": "o",
                "sort": {"by": "stars", "order": "desc"},
                "rowOffset": 1,
                "operation": "search"
            }"#,
        ),
    )
    .await;
    assert!(
        second.data["warnings"].to_string().contains("4156"),
        "{}",
        second.data
    );
}

/// GitHub silently drops a `language:` it does not know and returns
/// unfiltered rows. Neither mixed language metadata nor equal totals prove
/// this happened; disclose ambiguity. An alias that narrows the total does
/// not need a warning.
#[tokio::test]
async fn an_ignored_language_filter_is_named() {
    let item = |name: &str, language: &str| {
        let mut item = repo_item(name, false);
        item["language"] = json!(language);
        item
    };
    let ignored = MockServer::builder().start().await;
    mount_json(
        &ignored,
        "/api/v3/search/repositories",
        200,
        page(vec![item("a", "Python"), item("b", "Rust")]),
    )
    .await;
    let out = run(
        &ignored,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {"language": "zz-nolang"}
            }"#,
        ),
    )
    .await;
    // Fact first, naming the field, the value and the fix, in one short
    // sentence: an alias may still explain it, so it says "may".
    assert_eq!(
        out.data["warnings"],
        json!([
            "filters.language `zz-nolang` may be unknown to GitHub: no row has it and the count equals the unfiltered search's; check the language name."
        ]),
        "{}",
        out.data
    );
    let warnings = out.data["warnings"].to_string();
    assert!(
        !warnings.contains("GitHub ignored language"),
        "{}",
        out.data
    );
    let requests = ignored
        .received_requests()
        .await
        .expect("recorded requests");
    let queries = requests
        .iter()
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "q")
                .map(|(_, value)| value.into_owned())
        })
        .collect::<Vec<_>>();
    assert_eq!(queries.len(), 2, "search and advisory probe: {queries:?}");
    assert!(queries[0].contains("language:zz-nolang"), "{queries:?}");
    assert!(!queries[1].contains("language:"), "{queries:?}");
    assert!(queries[1].contains('x'), "{queries:?}");

    // A one-language page with equal totals still discloses the filter
    // ambiguity, without asserting that an alias was ignored.
    let agreeing = MockServer::builder().start().await;
    mount_json(
        &agreeing,
        "/api/v3/search/repositories",
        200,
        page(vec![item("a", "TypeScript"), item("b", "TypeScript")]),
    )
    .await;
    let out = run(
        &agreeing,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {"language": "zz-nolang"}
            }"#,
        ),
    )
    .await;
    assert!(
        out.data["warnings"].to_string().contains("zz-nolang"),
        "{}",
        out.data
    );

    let alias = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(wiremock::matchers::query_param_contains("q", "language:"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page(vec![item("a", "JavaScript"), item("b", "JavaScript")])),
        )
        .with_priority(1)
        .mount(&alias)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "total_count": 99,
                "incomplete_results": false,
                "items": []
            }"#,
        )))
        .mount(&alias)
        .await;
    let out = run(
        &alias,
        json_fixture(
            r#"{
                "keywords": ["x"],
                "operation": "search",
                "filters": {"language": "js"}
            }"#,
        ),
    )
    .await;
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
}

/// A failure's one repair is a lead, not prose: an owner+repo that does not
/// resolve leads to a search for the repository's name.
#[tokio::test]
async fn search_failures_lead_to_their_repair() {
    let server = MockServer::builder().start().await;
    // The owner's login exists: only the repository is missing.
    wiremock::Mock::given(wiremock::matchers::path_regex("/users/[^/]+$"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"login": "owner"})),
        )
        .mount(&server)
        .await;
    mount_json(
        &server,
        "/api/v3/repos/o/missing",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    let fail = |query: Value| {
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        let provider = &provider;
        let context = &context;
        async move {
            super::super::run(provider, &query, Ok(context), None)
                .await
                .expect_err("failure")
        }
    };
    let missing = fail(json_fixture(
        r#"{"owner": "o", "repo": "missing", "operation": "get"}"#,
    ))
    .await;
    // The shared hint labels the name search's rows as candidates under any
    // owner, beside the owner's own listing.
    assert_eq!(
        missing.hints,
        [crate::gh_shared::REPOSITORY_SEARCH_HINT.to_owned()]
    );
    let next = missing.calls.expect("find");
    assert_eq!(
        next["findRepository"]["input"]["queries"][0],
        json!({"keywords":["missing"],"operation":"search",
            "limit":crate::gh_shared::RECOVERY_LIMIT}),
        "{next}"
    );
    assert_eq!(
        next["findRepository2"]["input"]["queries"][0],
        json!({"operation":"list","owner":"o","limit":crate::gh_shared::RECOVERY_LIMIT}),
        "{next}"
    );
}

/// A repository search the token only partly covered (SAML enforcement
/// withheld organizations) says so in `warnings`, as code search does: the
/// page is not a complete answer.
#[tokio::test]
async fn a_partly_withheld_repository_search_warns_to_authorize_the_token() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-github-sso", "partial-results; organizations=21955855")
                .set_body_json(page(vec![repo_item("r", false)])),
        )
        .mount(&server)
        .await;
    let out = run(
        &server,
        json_fixture(r#"{"keywords": ["x"], "operation": "search"}"#),
    )
    .await;
    let warnings = out.data["warnings"].to_string();
    assert!(
        warnings.contains("SAML") && warnings.contains("21955855"),
        "{}",
        out.data
    );
}

/// `sort.by` names the row field it orders by and reaches GitHub as its own
/// sort key; a page ranked by a field a default row leaves to `fields`
/// (`forks`, `updatedAt`) states that field on each row, and no other detail.
/// `relevance`, the default, sends no sort.
#[tokio::test]
async fn a_sorted_search_sends_the_provider_key_and_states_the_sorted_field() {
    let item = |name: &str, forks: u64| {
        let mut item = repo_item(name, false);
        item["stargazers_count"] = json!(5);
        item["forks_count"] = json!(forks);
        item["updated_at"] = json!("2026-03-04T05:06:07Z");
        item["pushed_at"] = json!("2026-03-01T00:00:00Z");
        item["language"] = json!("Rust");
        item
    };
    for (by, order, provider_key, stated) in [
        ("forks", "desc", Some("forks"), Some("forks")),
        ("forks", "asc", Some("forks"), Some("forks")),
        ("updatedAt", "desc", Some("updated"), Some("updatedAt")),
        ("stars", "asc", Some("stars"), None),
        (
            "helpWantedIssueCount",
            "desc",
            Some("help-wanted-issues"),
            None,
        ),
        ("relevance", "desc", None, None),
    ] {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/search/repositories",
            200,
            page(vec![item("big", 90), item("small", 2)]),
        )
        .await;
        let out = run(
            &server,
            json!({"operation":"search","keywords":["x"],"sort":{"by":by,"order":order}}),
        )
        .await;
        let requests = server.received_requests().await.expect("requests");
        let sent = requests
            .iter()
            .find(|request| request.url.path() == "/api/v3/search/repositories")
            .expect("search request");
        let param = |name: &str| {
            sent.url
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        assert_eq!(param("sort").as_deref(), provider_key, "{by} {order}");
        assert_eq!(
            param("order").as_deref(),
            provider_key.map(|_| order),
            "{by} {order}"
        );
        let rows_listed = listed(&out.data);
        let rows = rows_listed.as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{}", out.data);
        for row in rows {
            let keys = row
                .as_object()
                .expect("row")
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>();
            let mut expected = vec!["owner", "repo", "stars"];
            expected.extend(stated);
            assert_eq!(keys, expected, "{by} {order}: {}", out.data);
        }
        if stated == Some("forks") {
            assert_eq!(rows[0]["forks"], 90, "{}", out.data);
        }
    }
}

/// The retired sort spellings are no aliases: the schema refuses them, and
/// `relevance` has one direction.
#[test]
fn retired_sort_keys_and_an_ascending_relevance_are_refused() {
    for sort in [
        json_fixture(r#"{"by": "bestMatch", "order": "desc"}"#),
        json_fixture(r#"{"by": "forkCount", "order": "desc"}"#),
        json_fixture(r#"{"by": "relevance", "order": "asc"}"#),
    ] {
        let row = json!({"operation":"search","keywords":["x"],"sort":sort});
        assert!(
            serde_json::from_value::<GhSearchRepoQuery>(row.clone()).is_err(),
            "{row}"
        );
    }
}

/// Under `archive:"only"` every row is archived, so no row repeats the
/// filter as `archived:true`; a `fields` pick of `archived` states it.
#[tokio::test]
async fn archive_only_rows_leave_the_filter_to_the_request() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param("q", canonical_terms("vite archived:true")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(page(vec![repo_item("old", true), repo_item("older", true)])),
        )
        .mount(&server)
        .await;
    let search = |fields: Value| {
        let mut query = json!({"operation": "search", "keywords": ["vite"],
            "filters": {"archive": "only"}});
        if !fields.is_null() {
            query["fields"] = fields;
        }
        run(&server, query)
    };
    let out = search(Value::Null).await;
    let rows_listed = listed(&out.data);
    let rows = rows_listed.as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{}", out.data);
    assert!(
        rows.iter().all(|row| row.get("archived").is_none()),
        "{}",
        out.data
    );
    // A pick every row answers alike is stated once, on the page.
    let picked = search(json!(["archived"])).await;
    let rows_listed = listed(&picked.data);
    let rows = rows_listed.as_array().expect("rows");
    assert_eq!(picked.data["archived"], true, "{}", picked.data);
    assert!(
        rows.iter().all(|row| row.get("archived").is_none()),
        "{}",
        picked.data
    );
}

/// A repository search asks GitHub for the page its `limit` needs, with its
/// terms in one order: the same search with its keywords in another order is
/// the same request, and an identical repeat within the search window sends
/// nothing.
#[tokio::test]
async fn a_repeat_in_any_term_order_sends_nothing_and_the_page_follows_the_limit() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(octocode_test_support::mock_http::SearchIndex(
            (0..40)
                .map(|n| repo_item(&format!("r{n}"), false))
                .collect(),
        ))
        .mount(&server)
        .await;
    let mut transport = octocode_github::GitHubTransport::new(
        crate::gh_shared::test_support::mock_endpoint(&server),
        octocode_github::RetryPolicy {
            max_attempts: 1,
            ..Default::default()
        },
        octocode_github::GitHubBudget::relaxed(),
    )
    .expect("transport");
    transport.set_saved_answers(Some(std::sync::Arc::new(
        octocode_providers::saved_answers::KeptAnswers::new(None),
    )));
    let provider = octocode_github::GitHubProvider::new(transport);
    let limit = 10;
    for keywords in [["alpha", "beta"], ["beta", "alpha"], ["alpha", "beta"]] {
        let query: GhSearchRepoQuery = serde_json::from_value(json!({
            "operation": "search", "keywords": keywords, "limit": limit
        }))
        .expect("query");
        let out = execute(&provider, &query, &default_context(), None)
            .await
            .expect("search");
        assert_eq!(
            listed(&out.data).as_array().map(Vec::len),
            Some(limit),
            "{}",
            out.data
        );
    }
    let asked = server.received_requests().await.expect("recorded");
    assert_eq!(asked.len(), 1, "one request for every order and repeat");
    let per_page = asked[0]
        .url
        .query_pairs()
        .find(|(key, _)| key == "per_page")
        .map(|(_, value)| value.into_owned());
    assert_eq!(
        per_page,
        Some(limit.to_string()),
        "the page the limit needs"
    );
}

/// A first page without `limit` asks GitHub for the rows its window holds at
/// a typical row's price, not for GitHub's largest page: 100 rows took about
/// 4.2 s cold where 60 took about 2.5 s (live, 2026-12-04). A page of
/// typical rows is then one request, the window (not the provider page)
/// ends it, and a later page still fills across provider pages.
#[tokio::test]
async fn a_first_page_asks_for_the_rows_its_window_holds() {
    let server = MockServer::builder().start().await;
    let items = (0..300)
        .map(|n| {
            let mut item = repo_item(&format!("project-{n:03}"), false);
            item["full_name"] = json!(format!("owner-{n:03}/project-{n:03}"));
            item["stargazers_count"] = json!(1_000 + n);
            item["description"] = json!(format!(
                "A library for parsing and printing things, number {n:03}"
            ));
            item
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(octocode_test_support::mock_http::SearchIndex(items))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let query: GhSearchRepoQuery =
        serde_json::from_value(json!({"operation": "search", "keywords": ["parser"]}))
            .expect("query");
    // A window that holds fewer typical rows than GitHub's largest page.
    let window = 4_000;
    let first = execute(&provider, &query, &default_context(), Some(window))
        .await
        .expect("first page");
    let asked = server.received_requests().await.expect("recorded");
    let per_page = |request: &wiremock::Request| {
        request
            .url
            .query_pairs()
            .find(|(key, _)| key == "per_page")
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .expect("per_page")
    };
    assert_eq!(asked.len(), 1, "a page of typical rows is one request");
    let first_size = per_page(&asked[0]);
    assert!(
        first_size < octocode_github::MAX_PER_PAGE,
        "asked {first_size} rows"
    );
    let shown_listed = listed(&first.data);
    let shown = shown_listed.as_array().map_or(0, Vec::len);
    assert!(
        shown > 0 && shown < first_size,
        "the window ends the page, not the provider page: {shown} of {first_size}"
    );
    // The next page starts after the rows shown and fills its window across
    // provider pages: it reads on past the end of the first one.
    let next: GhSearchRepoQuery = serde_json::from_value(json!({
        "operation": "search", "keywords": ["parser"], "rowOffset": shown
    }))
    .expect("next query");
    let second = execute(&provider, &next, &default_context(), Some(window))
        .await
        .expect("second page");
    let places_listed = listed(&second.data);
    let places = places_listed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            row["repo"]
                .as_str()?
                .strip_prefix("project-")?
                .parse::<usize>()
                .ok()
        })
        .collect::<Vec<_>>();
    assert_eq!(places.first(), Some(&shown), "{}", second.data);
    assert!(
        places.iter().any(|place| *place >= first_size),
        "the page reads on past the first provider page: {}",
        second.data
    );
    assert!(
        places.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "rows in order, none twice: {places:?}"
    );
}
