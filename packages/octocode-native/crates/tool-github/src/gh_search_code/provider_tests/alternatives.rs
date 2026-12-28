//! `matchString`: literal alternatives, any one of which a file must hold
//! beside every keyword. GitHub code search has no OR, so each alternative
//! is its own search, merged as `extensions` searches are: a file several
//! match is listed once, and their overlap is no shift of the results.
use super::shared_rows::mount_files;
use super::*;
use crate::test_support::backed::run_code;

fn item(path: &str) -> serde_json::Value {
    json!({"name": path, "path": path, "sha": "1", "html_url": "https://x",
           "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
}

/// One search per alternative, each with every keyword; a file both find is
/// listed once, and the page is complete.
#[tokio::test]
async fn each_alternative_is_one_search_with_every_keyword() {
    let server = MockServer::builder().start().await;
    for (term, paths) in [
        // The transport sends a search's terms in one order: each
        // alternative is matched as its own term.
        (" x", ["one.rs", "both.rs"]),
        ("\"y z\"", ["both.rs", "two.rs"]),
    ] {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param_contains("q", term))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": 2, "incomplete_results": false,
                "items": paths.iter().map(|path| item(path)).collect::<Vec<_>>()
            })))
            .mount(&server)
            .await;
    }
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchIn": ["path"],
               "matchString": ["x", "y z"]}),
    )
    .await
    .expect("a page");
    let mut paths = paths_of(&out);
    paths.sort();
    assert_eq!(paths, ["both.rs", "one.rs", "two.rs"], "{}", out.data);
    assert!(out.data.get("isPartial").is_none(), "{}", out.data);
    assert!(
        out.diagnostics.partial_reasons.is_empty(),
        "{:?}",
        out.diagnostics
    );
    let searches = server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path() == "/api/v3/search/code")
        .count();
    assert_eq!(searches, 2);
}

/// Two alternatives return the same first hit. Both second hits are in
/// the provider answers already. Refill without another network request.
#[tokio::test]
async fn overlapping_alternatives_fill_from_already_fetched_results() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 2, "incomplete_results": false,
            "items": [item("one.rs"), item("two.rs")]
        })))
        .expect(4)
        .mount(&server)
        .await;
    let query = serde_json::from_value(json!({"owner":"a","repo":"b","matchIn":["path"],
               "matchString":["x","y"],"limit":2}))
    .expect("query");
    for (provider, expected, more) in [
        (one_shot_provider(&server), vec!["one.rs"], true),
        (
            super::repeat_reads::keeping_provider(&server),
            vec!["one.rs", "two.rs"],
            false,
        ),
    ] {
        let out = execute(
            &provider,
            &query,
            &default_context(),
            &Passthrough,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        )
        .await
        .expect("merged page");
        assert_eq!(paths_of(&out), expected, "{}", out.data);
        assert_eq!(out.data["pagination"]["hasMore"], more);
    }
    server.verify().await;
}

/// The last provider slice holds only files already listed by the
/// other alternative. A full reply can finish without an empty cursor.
#[tokio::test]
async fn overlapping_alternatives_end_on_the_last_distinct_file() {
    let server = MockServer::builder().start().await;
    for (term, paths) in [
        ("alpha", ["one.rs", "two.rs"]),
        ("beta", ["two.rs", "one.rs"]),
    ] {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param_contains("q", term))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": paths.len(), "incomplete_results": false,
                "items": paths.map(item)
            })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let query = serde_json::from_value(json!({"owner":"a","repo":"b","matchIn":["path"],
               "matchString":["alpha","beta"],"limit":2}))
    .expect("query");
    let out = execute(
        &super::repeat_reads::keeping_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("merged page");
    assert_eq!(paths_of(&out).len(), 2);
    assert_eq!(out.data["pagination"]["hasMore"], false, "{}", out.data);
    server.verify().await;
}

/// The excluded file appears on both sides of a refill. It contributes
/// once to the filter disclosure and never advances the listed offset.
#[tokio::test]
async fn overlapping_alternatives_count_each_excluded_file_once() {
    let server = MockServer::builder().start().await;
    for (term, paths) in [
        (" x", ["one.rs", "both.rs", "three.rs"]),
        ("\"y z\"", ["both.rs", "two.rs", "one.rs"]),
    ] {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param_contains("q", term))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count": paths.len(), "incomplete_results": false,
                "items": paths.iter().map(|path| item(path)).collect::<Vec<_>>()
            })))
            .mount(&server)
            .await;
    }
    let first = run_code(
        &server,
        json!({"owner":"a","repo":"b","keywords":["k"],"matchIn":["path"],
               "matchString":["x","y z"],"exclude":["both.rs"],"limit":2}),
    )
    .await
    .expect("first page");
    let mut paths = paths_of(&first);
    paths.sort();
    assert_eq!(paths, ["one.rs", "two.rs"], "{}", first.data);
    assert!(
        first.data["warnings"]
            .to_string()
            .contains("exclude left out 1 file"),
        "{}",
        first.data
    );
    let next = next_page(&first);
    assert_eq!(next.page.get(), 3);
    let last = execute(
        &one_shot_provider(&server),
        &next,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("last page");
    assert_eq!(paths_of(&last), ["three.rs"], "{}", last.data);
    assert_eq!(last.data["pagination"]["offset"], 2);
    assert_eq!(last.data["pagination"]["hasMore"], false);
}

/// A hit line holds a keyword or an alternative.
#[tokio::test]
async fn hit_lines_hold_a_keyword_or_an_alternative() {
    let server = MockServer::builder().start().await;
    mount_files(
        &server,
        &[("one.rs", "let k = 1;\nfoo(x);\nbar();\nyy();\n".to_owned())],
    )
    .await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["k"], "matchString": ["x", "yy"]}),
    )
    .await
    .expect("a page");
    assert_eq!(
        out.data["files"][0]["matches"],
        json!(
            ["1\tlet k = 1;", "2\tfoo(x);", "4\tyy();"]
                .map(octocode_runtime_base::response::numbered::fixture_rows)
        ),
        "{}",
        out.data
    );
}

/// The terms of each code search `server` was sent.
async fn searches(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path() == "/api/v3/search/code")
        .filter_map(|request| {
            let (_, terms) = request.url.query_pairs().find(|(key, _)| key == "q")?;
            Some(terms.into_owned())
        })
        .collect()
}

/// A keyword holding `OR` may be code, so it is searched as text first;
/// where no file holds it, the same call searches its alternatives and says
/// so. `OR` as a keyword of its own is no text: only the alternatives are
/// searched.
#[tokio::test]
async fn a_spelled_or_is_searched_as_its_alternatives() {
    for (keywords, as_text) in [
        (json!(["xa OR yb"]), true),
        (json!(["xa", "OR", "yb"]), false),
    ] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param_contains("q", "OR"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!({"total_count": 0, "incomplete_results": false, "items": []}),
                ),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        // The empty page checks whether the repository was renamed.
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "full_name": "a/b", "default_branch": "main", "archived": false
            })))
            .mount(&server)
            .await;
        for (term, found) in [("xa", "one.rs"), ("yb", "two.rs")] {
            Mock::given(method("GET"))
                .and(path("/api/v3/search/code"))
                .and(query_param_contains("q", term))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "total_count": 1, "incomplete_results": false, "items": [item(found)]
                })))
                .with_priority(2)
                .mount(&server)
                .await;
        }
        let out = run_code(
            &server,
            json!({"owner": "a", "repo": "b", "keywords": keywords, "matchIn": ["path"]}),
        )
        .await
        .expect("a page");
        let mut paths = paths_of(&out);
        paths.sort();
        assert_eq!(paths, ["one.rs", "two.rs"], "{}", out.data);
        let warnings = out.data["warnings"].to_string();
        assert!(
            warnings.contains("matchString") && warnings.contains("OR"),
            "{}",
            out.data
        );
        let sent = searches(&server).await;
        assert_eq!(
            sent.iter().any(|terms| terms.contains("OR")),
            as_text,
            "{sent:?}"
        );
    }
}

/// A file that holds the text answers it: no alternative is searched.
#[tokio::test]
async fn a_held_or_phrase_is_text() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 1, "incomplete_results": false, "items": [item("one.sql")]
        })))
        .mount(&server)
        .await;
    let out = run_code(
        &server,
        json!({"owner": "a", "repo": "b", "keywords": ["xa OR yb"], "matchIn": ["path"]}),
    )
    .await
    .expect("a page");
    assert_eq!(paths_of(&out), ["one.sql"], "{}", out.data);
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
    assert_eq!(searches(&server).await.len(), 1);
}
