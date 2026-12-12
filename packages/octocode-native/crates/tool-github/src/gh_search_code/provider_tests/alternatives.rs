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
