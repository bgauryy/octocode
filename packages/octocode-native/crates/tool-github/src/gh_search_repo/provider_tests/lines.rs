//! One line per repository: its identifier, one `<field>=<value>` token per
//! further field, then its description after the first `": "`; the values
//! every listed row shares stated once, on the page; the provider's result
//! cap a declared partial reason.
use super::*;

fn item(full_name: &str, stars: u64, description: &str, language: &str) -> Value {
    let (_, name) = full_name.split_once('/').expect("owner/repo");
    json!({
        "full_name": full_name, "name": name, "html_url": "https://x",
        "default_branch": "main", "stargazers_count": stars,
        "description": description, "language": language
    })
}

async fn searched(items: Vec<Value>, total: usize) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": total, "incomplete_results": false, "items": items
        })))
        .mount(&server)
        .await;
    server
}

/// The line's identifier, its `field=value` tokens and its description.
fn parts(line: &str) -> (&str, Vec<(&str, &str)>, Option<&str>) {
    let (head, description) = match line.split_once(": ") {
        Some((head, description)) => (head, Some(description)),
        None => (line, None),
    };
    let mut words = head.split(' ');
    let id = words.next().unwrap_or_default();
    let tokens = words
        .map(|token| token.split_once('=').expect("a field=value token"))
        .collect();
    (id, tokens, description)
}

/// Each listed repository is one line naming it as `owner/repo`, then each
/// field it states as a token, then its description: the row's facts, each
/// once, readable without the object's key names.
#[tokio::test]
async fn a_search_page_lists_one_line_per_repository() {
    let items = vec![
        item("o/alpha", 5, "First tool", "Rust"),
        item("p/beta", 3, "Second: with a colon", "Go"),
    ];
    let server = searched(items.clone(), items.len()).await;
    let out = run(
        &server,
        json!({"operation": "search", "keywords": ["tool"]}),
    )
    .await;
    let rows = out.data["repositories"].as_array().expect("repositories");
    assert_eq!(rows.len(), items.len(), "{}", out.data);
    for (row, item) in rows.iter().zip(&items) {
        let line = row.as_str().unwrap_or_else(|| panic!("a line: {row}"));
        let (id, tokens, description) = parts(line);
        assert_eq!(id, item["full_name"], "{line}");
        assert_eq!(description, item["description"].as_str(), "{line}");
        let stars = tokens
            .iter()
            .find(|(field, _)| *field == "stars")
            .map(|(_, value)| *value);
        assert_eq!(
            stars,
            Some(item["stargazers_count"].to_string().as_str()),
            "{line}"
        );
    }
}

/// A value every listed row shares (two or more rows) is stated once on the
/// page: the owner, then each picked field such as the default branch and
/// the language; the lines name each repository by its name alone.
#[tokio::test]
async fn values_every_row_shares_are_stated_once() {
    let items = vec![
        item("o/alpha", 5, "First", "Rust"),
        item("o/beta", 3, "Second", "Rust"),
        item("o/gamma", 1, "Third", "Rust"),
    ];
    let server = searched(items.clone(), items.len()).await;
    let out = run(
        &server,
        json!({"operation": "search", "keywords": ["tool"],
            "fields": ["stars", "defaultBranch", "language", "description"]}),
    )
    .await;
    assert_eq!(out.data["owner"], "o", "{}", out.data);
    assert_eq!(out.data["defaultBranch"], "main", "{}", out.data);
    assert_eq!(out.data["language"], "Rust", "{}", out.data);
    for (row, item) in out.data["repositories"]
        .as_array()
        .expect("repositories")
        .iter()
        .zip(&items)
    {
        let line = row.as_str().unwrap_or_else(|| panic!("a line: {row}"));
        let (id, tokens, _) = parts(line);
        assert_eq!(id, item["name"], "{line}");
        assert!(
            tokens
                .iter()
                .all(|(field, _)| !["owner", "defaultBranch", "language"].contains(field)),
            "{line}"
        );
    }
}

/// GitHub's 1,000-result window is a declared partial reason
/// (`providerResultCap`), as every other GitHub search states it, beside
/// the warning that carries the match count (the response then states no
/// bare `isPartial` beside it).
#[tokio::test]
async fn a_capped_search_states_the_provider_result_cap_reason() {
    let items = vec![item("o/alpha", 5, "First", "Rust")];
    let server = searched(items, 5_000).await;
    let out = run(
        &server,
        json!({"operation": "search", "keywords": ["tool"], "limit": 1}),
    )
    .await;
    assert!(
        out.data["partialReasons"]
            .as_array()
            .is_some_and(|reasons| reasons.contains(&json!("providerResultCap"))),
        "{}",
        out.data
    );
    assert!(
        out.data["warnings"].to_string().contains("5000"),
        "the count stays: {}",
        out.data
    );
}
