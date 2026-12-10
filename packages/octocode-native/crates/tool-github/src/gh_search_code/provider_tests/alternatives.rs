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
