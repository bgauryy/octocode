//! One search, one request: whatever the caller's `limit` and page, and in
//! whatever order its ANDed terms come, a search asks GitHub for the same
//! provider page (one fixed size, its terms in one order), so every repeat
//! shares one saved answer; each caller page is cut from it locally and
//! holds exactly the rows GitHub's own `page`/`per_page` would answer.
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

#[tokio::test]
async fn every_limit_page_and_term_order_shares_one_request() {
    for kind in Kind::ALL {
        let server = MockServer::builder().start().await;
        Mock::given(method("GET"))
            .and(path(kind.route()))
            .respond_with(ranked)
            .mount(&server)
            .await;
        let (mut transport, _) =
            executor_transport(&server, GitHubBudget::relaxed(), short_retry());
        transport.set_saved_answers(Some(Arc::new(Memory::default())));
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
        let shape = |request: &Request, name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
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
