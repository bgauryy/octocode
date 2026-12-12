//! A caller page that spans two provider pages: a short provider page ends
//! the walk only when GitHub says its results are complete. A short page
//! GitHub marks incomplete (it timed out) is not the end, so the next provider
//! page's rows inside the caller page are still read.
use super::*;

/// GitHub's ranking, served at whatever `page`/`per_page` is asked, each item
/// numbered by its position: the provider page holding row 180 answers only
/// its rows before row 185, and the pages after it every row. An
/// `incomplete` short page is GitHub's timed-out answer; a complete one is
/// the last page of 185 results. Caller page 7 of 30 (rows 181-210) spans
/// that page and the next, which starts at row 200 for any provider page
/// size dividing 200.
async fn short_page_server(incomplete: bool) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/issues"))
        .respond_with(move |request: &wiremock::Request| {
            let param = |name: &str| {
                request
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == name)
                    .and_then(|(_, value)| value.parse::<usize>().ok())
                    .expect(name)
            };
            let (page, per_page) = (param("page"), param("per_page"));
            let start = (page - 1) * per_page;
            let short = (start..start + per_page).contains(&180);
            let end = if short { 185 } else { start + per_page };
            let items = (start..end)
                .map(|position| serde_json::json!({"number": position + 1}))
                .collect::<Vec<_>>();
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "total_count": if incomplete { 900 } else { 185 },
                "incomplete_results": short && incomplete,
                "items": items
            }))
        })
        .mount(&server)
        .await;
    server
}

/// Caller page 7 of 30 (rows 181-210), read from the provider pages holding it.
async fn seventh_page_of_thirty(server: &MockServer) -> crate::HistoryPage {
    let (transport, _) = executor_transport(server, GitHubBudget::relaxed(), short_retry());
    transport
        .search_issues(
            &HistoryRequest {
                query: "repo:o/r".into(),
                advanced: false,
                page: 7,
                per_page: 30,
                sort: None,
                order: None,
            },
            &with_token("t", Duration::from_secs(5), 1 << 20),
        )
        .await
        .expect("page 7")
}

fn numbers(page: &crate::HistoryPage) -> Vec<u64> {
    page.items
        .iter()
        .map(|item| item["number"].as_u64().expect("number"))
        .collect()
}

#[tokio::test]
async fn a_short_incomplete_provider_page_does_not_end_the_walk() {
    let server = short_page_server(true).await;
    let page = seventh_page_of_thirty(&server).await;
    assert_eq!(
        numbers(&page),
        (181..=185).chain(201..=210).collect::<Vec<_>>(),
        "the caller page's rows on both provider pages"
    );
    assert!(page.incomplete_results, "the walk read an incomplete page");
    assert_eq!(server.received_requests().await.expect("requests").len(), 2);
}

#[tokio::test]
async fn a_short_complete_provider_page_ends_the_walk() {
    let server = short_page_server(false).await;
    let page = seventh_page_of_thirty(&server).await;
    assert_eq!(numbers(&page), (181..=185).collect::<Vec<_>>());
    assert!(!page.incomplete_results);
    assert_eq!(
        server.received_requests().await.expect("requests").len(),
        1,
        "a complete short page is the end of the results"
    );
}
