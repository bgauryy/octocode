//! A search's ANDed terms reach GitHub in one order, so the same search in
//! any order is one request and an identical repeat sends nothing. A code
//! search asks GitHub's largest page whatever the caller's `limit` and page:
//! every one shares its request. A repository, issue or commit search asks
//! for the page its caller needs. Each caller page holds exactly the rows
//! GitHub's own `page`/`per_page` would answer.
use super::*;
use crate::tests::saved_answers::Memory;
use wiremock::Request;

/// Results the mocked search ranks.
const MATCHES: usize = 137;

/// The search kinds that page through the provider: what each asks.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Code,
    Repositories,
    Issues,
    Commits,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Code, Self::Repositories, Self::Issues, Self::Commits];

    fn route(self) -> &'static str {
        match self {
            Self::Code => "/api/v3/search/code",
            Self::Repositories => "/api/v3/search/repositories",
            Self::Issues => "/api/v3/search/issues",
            Self::Commits => "/api/v3/search/commits",
        }
    }

    /// The ids of the rows caller page `page` of `per_page` answers.
    async fn rows(
        self,
        transport: &GitHubTransport,
        query: &str,
        page: usize,
        per_page: usize,
    ) -> Vec<String> {
        let context = with_token("t", Duration::from_secs(5), 1 << 22);
        let history = HistoryRequest {
            query: query.into(),
            advanced: false,
            page,
            per_page,
            sort: None,
            order: None,
        };
        match self {
            Self::Code => transport
                .search_code(
                    &CodeSearchRequest {
                        include_fragments: true,
                        query: query.into(),
                        page,
                        per_page,
                        spelling: crate::Spelling::First,
                    },
                    &context,
                )
                .await
                .expect("code search")
                .items
                .into_iter()
                .map(|item| item.path)
                .collect(),
            Self::Repositories => transport
                .search_repositories(
                    &RepositorySearchRequest {
                        query: query.into(),
                        sort: None,
                        page,
                        per_page,
                    },
                    &context,
                )
                .await
                .expect("repository search")
                .items
                .into_iter()
                .map(|item| item.name)
                .collect(),
            Self::Issues | Self::Commits => {
                let found = if matches!(self, Self::Issues) {
                    transport.search_issues(&history, &context).await
                } else {
                    transport.search_commits(&history, &context).await
                };
                found
                    .expect("history search")
                    .items
                    .iter()
                    .map(|item| item["path"].as_str().expect("path").to_owned())
                    .collect()
            }
        }
    }
}

/// The id of the row ranked at `position`.
fn row(position: usize) -> String {
    format!("r{position:03}")
}

/// GitHub's ranking of [`MATCHES`] rows, served at any `page`/`per_page`
/// (every kind's row shape in one object).
fn ranked(request: &Request) -> ResponseTemplate {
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
    let items = (start..(start + per_page).min(MATCHES))
        .map(|position| {
            serde_json::json!({
                "path": row(position), "name": row(position), "sha": "s",
                "html_url": "h", "full_name": format!("o/{}", row(position)),
                "default_branch": "main",
                "repository": {"full_name": "o/r", "html_url": "h", "url": "u"}
            })
        })
        .collect::<Vec<_>>();
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "total_count": MATCHES, "incomplete_results": false, "items": items
    }))
}

/// Every order of the same ANDed terms and qualifier.
fn orders() -> Vec<String> {
    let terms = ["alpha", "\"beta gamma\"", "repo:o/r"];
    [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ]
    .iter()
    .map(|order| order.map(|at| terms[at]).join(" "))
    .collect()
}

/// A server ranking [`MATCHES`] rows on `kind`'s route, and a transport to
/// it that keeps answers.
async fn ranking(kind: Kind) -> (MockServer, GitHubTransport) {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path(kind.route()))
        .respond_with(ranked)
        .mount(&server)
        .await;
    let (mut transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    transport.set_saved_answers(Some(Arc::new(Memory::default())));
    (server, transport)
}

/// A query parameter of `request`.
fn shape(request: &Request, name: &str) -> Option<String> {
    request
        .url
        .query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

/// A code search reads one provider page size for every `limit`, page and
/// term order: each provider page is asked once.
#[tokio::test]
async fn every_limit_page_and_term_order_of_a_code_search_shares_one_request() {
    let kind = Kind::Code;
    let (server, transport) = ranking(kind).await;
    for query in orders() {
        for per_page in [1, 7, 10, 30, 50, 99, 100] {
            for page in [1, 2] {
                let start = (page - 1) * per_page;
                let expected = (start..(start + per_page).min(MATCHES))
                    .map(row)
                    .collect::<Vec<_>>();
                assert_eq!(
                    kind.rows(&transport, &query, page, per_page).await,
                    expected,
                    "{kind:?} {query} page {page} of {per_page}: GitHub's own rows"
                );
            }
        }
    }
    let asked = server.received_requests().await.expect("recorded");
    let first = &asked[0];
    let mut pages = Vec::new();
    for request in &asked {
        assert_eq!(
            shape(request, "q"),
            shape(first, "q"),
            "{kind:?}: one order of the terms"
        );
        assert_eq!(
            shape(request, "per_page"),
            shape(first, "per_page"),
            "{kind:?}: one provider page size whatever the limit"
        );
        let page = shape(request, "page");
        assert!(
            !pages.contains(&page),
            "{kind:?}: provider page {page:?} asked twice"
        );
        pages.push(page);
    }
}

/// A repository, issue or commit search's first page asks GitHub for the
/// page its caller needs (`per_page` = the limit), in one order of its terms
/// however they came: every order and every identical repeat is answered by
/// that one request. Every kind lists GitHub's own rows.
#[tokio::test]
async fn other_searches_ask_the_page_they_need_once_for_every_term_order() {
    for kind in Kind::ALL {
        for per_page in [7, 30] {
            let (server, transport) = ranking(kind).await;
            for query in orders().iter().chain(orders().iter()) {
                assert_eq!(
                    kind.rows(&transport, query, 1, per_page).await,
                    (0..per_page).map(row).collect::<Vec<_>>(),
                    "{kind:?} {query} at {per_page}: GitHub's own rows"
                );
            }
            let asked = server.received_requests().await.expect("recorded");
            assert_eq!(asked.len(), 1, "{kind:?} at {per_page}: one request");
            if !matches!(kind, Kind::Code) {
                assert_eq!(
                    shape(&asked[0], "per_page"),
                    Some(per_page.to_string()),
                    "{kind:?}: the page its caller needs"
                );
            }
        }
    }
}

/// With nothing kept (`storage.cache = false`), each search asks again.
#[tokio::test]
async fn without_saved_answers_every_search_asks() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path(Kind::Repositories.route()))
        .respond_with(ranked)
        .mount(&server)
        .await;
    let (transport, _) = executor_transport(&server, GitHubBudget::relaxed(), short_retry());
    for per_page in [5, 10] {
        Kind::Repositories
            .rows(&transport, "alpha repo:o/r", 1, per_page)
            .await;
    }
    assert_eq!(server.received_requests().await.expect("recorded").len(), 2);
}
