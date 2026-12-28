//! An empty code search is asked once more with its terms in the other
//! order: GitHub answers one spelling of a search with nothing where the
//! other finds the file.
use super::*;
use octocode_runtime_base::response::result::ToolData;

/// A search of `a/b` whose `first` spelling finds nothing; the other finds
/// `src/hit.ts` when `second` holds it. With the searches GitHub was sent.
async fn search(second: bool) -> (ToolData, Vec<String>) {
    search_for(&[KEYWORD], second).await
}

const KEYWORD: &str = "AbstractService";

/// [`search`] for `keywords`, the first of them [`KEYWORD`].
async fn search_for(keywords: &[&str], second: bool) -> (ToolData, Vec<String>) {
    let server = MockServer::builder().start().await;
    let page = |names: &[&str]| {
        let items = names
            .iter()
            .map(|name| {
                json!({"name":name,"path":format!("src/{name}"),"sha":"1",
                 "html_url":format!("https://github.com/a/b/blob/{SHA}/src/{name}"),
                 "repository":{"full_name":"a/b","html_url":"https://x","url":"https://x"}})
            })
            .collect::<Vec<_>>();
        ResponseTemplate::new(200).set_body_json(
            json!({"total_count":items.len(),"incomplete_results":false,"items":items}),
        )
    };
    let opens_with_keyword = |request: &wiremock::Request| {
        request
            .url
            .query_pairs()
            .any(|(name, value)| name == "q" && value.starts_with(KEYWORD))
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .and(opens_with_keyword)
        .respond_with(page(&[]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(page(if second { &["hit.ts"] } else { &[] }))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"full_name":"a/b","default_branch":"main","archived":false})),
        )
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "src/hit.ts").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/src%2Fhit.ts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64","content":STANDARD.encode("abstract class AbstractService {}\n")
        })))
        .mount(&server)
        .await;
    let query: GhSearchCodeQuery = serde_json::from_value(
        json!({"owner":"a","repo":"b","keywords":keywords,"extensions":["ts"]}),
    )
    .expect("query");
    let out = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    let sent = server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|request| request.url.path().ends_with("/search/code"))
        .filter_map(|request| {
            let mut pairs = request.url.query_pairs();
            pairs
                .find(|(name, _)| name == "q")
                .map(|(_, q)| q.into_owned())
        })
        .collect();
    (out, sent)
}

#[tokio::test]
async fn an_empty_search_is_asked_in_its_other_spelling() {
    let (out, sent) = search(true).await;
    assert_ne!(out.status, Some("empty"), "{}", out.data);
    assert!(out.data.to_string().contains("hit.ts"), "{}", out.data);
    let [first, second] = sent.as_slice() else {
        panic!("two searches: {sent:?}");
    };
    assert_ne!(first, second);
    let terms = |query: &str| {
        let mut terms: Vec<String> = query.split(' ').map(str::to_owned).collect();
        terms.sort();
        terms
    };
    assert_eq!(terms(first), terms(second), "the same search");
}

/// Both spellings are asked before a search is empty, and even then the
/// index proves no absence: the coverage is partial and says so.
#[tokio::test]
async fn an_empty_answer_both_spellings_give_proves_no_absence() {
    let (out, sent) = search(false).await;
    assert_eq!(out.status, Some("empty"), "{}", out.data);
    assert_eq!(out.data["coverage"]["state"], "partial", "{}", out.data);
    assert_eq!(
        out.data["coverage"]["reason"],
        super::super::page_facts::INDEX_RETURNED_NOTHING,
        "{}",
        out.data
    );
    assert_eq!(sent.len(), 2, "{sent:?}");
}

/// `NOT x` is one exclusion GitHub is asked for, in both spellings, never the
/// text "NOT x"; the rows list the wanted term's lines, and the answer says
/// how the keyword was read.
#[tokio::test]
async fn an_excluded_keyword_is_asked_as_not() {
    let (out, sent) = search_for(&[KEYWORD, "NOT legacy mode"], true).await;
    assert!(out.data.to_string().contains("hit.ts"), "{}", out.data);
    assert_eq!(sent.len(), 2, "{sent:?}");
    for search in &sent {
        assert!(search.contains(r#"NOT "legacy mode""#), "{search}");
        assert!(search.contains("repo:a/b"), "{search}");
    }
    let warnings = out.data["warnings"].to_string();
    assert!(
        warnings.contains("leaving out files that hold"),
        "{warnings}"
    );
}

/// An empty answer leads to the search without the exclusion, not to the
/// exclusion alone.
#[tokio::test]
async fn an_empty_search_with_an_exclusion_leads_to_the_one_without_it() {
    let (out, _) = search_for(&[KEYWORD, "NOT", "legacy"], false).await;
    assert_eq!(out.status, Some("empty"), "{}", out.data);
    let shown = out.data.to_string();
    assert!(
        shown.contains(r#""keywords":["AbstractService"]"#),
        "{shown}"
    );
    assert!(!shown.contains(r#""keywords":["NOT"#), "{shown}");
}

/// A different spelling cannot authorize the token. The gap may be on
/// the first page used only to calculate a later merged page.
#[tokio::test]
async fn a_provider_gap_from_sso_survives_even_when_no_items_were_visible() {
    for (query, sends) in [
        (json!({"owner":"a","keywords":["needle"]}), 1),
        (json!({"owner":"a","keywords":["needle OR other"]}), 1),
        (
            json!({"owner":"a","matchString":["needle","other"],"page":2}),
            2,
        ),
    ] {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-github-sso", "partial-results; organizations=21955855")
                    .set_body_json(json!({"total_count":0,"incomplete_results":false,"items":[]})),
            )
            .mount(&server)
            .await;
        let out = crate::test_support::backed::run_code(&server, query.clone())
            .await
            .expect("page");
        assert_eq!(
            out.data["coverage"]["state"], "partial",
            "{query} {}",
            out.data
        );
        assert_eq!(out.data["isPartial"], true);
        assert!(
            out.data["warnings"].to_string().contains("21955855"),
            "{}",
            out.data
        );
        assert!(out.data.pointer("/next/retry").is_none(), "{}", out.data);
        assert_eq!(
            server.received_requests().await.expect("requests").len(),
            sends,
            "{query}"
        );
    }
}
