//! Pages of a repository walk: a caller's `limit` sizes the first page,
//! every later page fills the row's window from the next provider page, and
//! the walk lists every row once; an owner listing counts its repositories on
//! its first page; a search past GitHub's window splits by creation
//! date.
use super::*;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::read_share::published_row_chars;
use wiremock::{Request, Respond};

/// `count` repositories `o/r000`… with descriptions of one length.
fn index(count: usize) -> Vec<Value> {
    (0..count)
        .map(|n| {
            let mut item = repo_item(&format!("r{n:03}"), false);
            item["description"] = json!(format!("repository {n:03} {}", "d".repeat(40)));
            item["stargazers_count"] = json!(n);
            item
        })
        .collect()
}

/// One page as the walk read it: its rows and the chars it publishes.
struct Read {
    rows: Vec<String>,
    chars: usize,
    data: Value,
}

/// Every page of the walk from `first`, each fitted to `window`, following
/// the row's own `next.nextPage` to its end.
async fn walk(server: &MockServer, first: Value, window: usize) -> Vec<Read> {
    let provider = one_shot_provider(server);
    let context = default_context();
    let mut row = first;
    let mut pages = Vec::new();
    for _ in 0..100 {
        let query: GhSearchRepoQuery = serde_json::from_value(row.clone()).expect("query");
        let out = execute(&provider, &query, &context, Some(window))
            .await
            .expect("page");
        let rows_listed = listed(&out.data);
        let rows = rows_listed
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| row["repo"].as_str().unwrap_or_default().to_owned())
            .collect();
        let next = out.data.pointer("/next/nextPage/input/queries/0").cloned();
        pages.push(Read {
            rows,
            chars: served_chars(&out.data),
            data: out.data,
        });
        match next {
            Some(next) => row = next,
            None => return pages,
        }
    }
    panic!("the walk did not end");
}

/// Response chars `data` takes as served: published, its walk as the
/// reply's `next` beside the saved page's expiry and replay facts at their
/// widest.
fn served_chars(data: &Value) -> usize {
    let mut data = data.clone();
    let continues = data
        .get_mut("next")
        .and_then(Value::as_object_mut)
        .and_then(|next| next.shift_remove("nextPage"))
        .is_some();
    if data["next"]
        .as_object()
        .is_some_and(serde_json::Map::is_empty)
        && let Some(data) = data.as_object_mut()
    {
        data.shift_remove("next");
    }
    let block = if continues {
        octocode_runtime_base::response::pager::continuing_block_chars(ToolId::GhSearchRepo)
    } else {
        0
    };
    published_row_chars(ToolId::GhSearchRepo, &data) + block
}

/// The chars one listed row adds to a page at most: its JSON and a comma.
fn widest_row(pages: &[Read]) -> usize {
    pages
        .iter()
        .flat_map(|page| listed(&page.data).as_array().cloned().unwrap_or_default())
        .map(|row| row.to_string().len() + 1)
        .max()
        .unwrap_or(0)
}

/// Every page but the last fits its window and would not hold its next row.
fn each_page_filled(pages: &[Read], window: usize) {
    let widest = widest_row(pages);
    for (at, page) in pages.iter().enumerate() {
        assert!(
            page.chars <= window,
            "page {at} past its window: {}",
            page.data
        );
        if at + 1 < pages.len() {
            assert!(
                page.chars + widest > window,
                "page {at} under-filled ({} of {window}): {}",
                page.chars,
                page.data
            );
        }
    }
}

async fn search_index(server: &MockServer, rows: Vec<Value>) {
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(octocode_test_support::mock_http::SearchIndex(rows))
        .mount(server)
        .await;
}

/// A `limit` sizes every page, a cursor page as the first, and the walk
/// lists every repository once, in GitHub's order.
#[tokio::test]
async fn a_limit_sizes_every_page() {
    const ROWS: usize = 139;
    let server = MockServer::builder().start().await;
    search_index(&server, index(ROWS)).await;
    let window = 4_000;
    let pages = walk(
        &server,
        json!({"operation": "search", "keywords": ["x"], "limit": 5}),
        window,
    )
    .await;
    for page in &pages[..pages.len() - 1] {
        assert_eq!(page.rows.len(), 5, "{}", page.data);
    }
    assert_eq!(pages.len(), ROWS.div_ceil(5));
    let listed = pages
        .iter()
        .flat_map(|page| page.rows.clone())
        .collect::<Vec<_>>();
    let expected = (0..ROWS).map(|n| format!("r{n:03}")).collect::<Vec<_>>();
    assert_eq!(listed, expected);
}

/// Pages cross provider pages: a page that ends a provider page reads on
/// into the next one, so no page is a provider page's short tail, and a walk
/// over 302 rows takes as many calls as its window needs.
#[tokio::test]
async fn pages_fill_across_provider_pages() {
    const ROWS: usize = 302;
    let server = MockServer::builder().start().await;
    search_index(&server, index(ROWS)).await;
    let window = 5_000;
    let pages = walk(
        &server,
        json!({"operation": "search", "keywords": ["x"]}),
        window,
    )
    .await;
    each_page_filled(&pages, window);
    let listed = pages.iter().map(|page| page.rows.len()).sum::<usize>();
    assert_eq!(listed, ROWS);
    // The fewest pages a walk of these rows can take at this window, plus
    // one for a page's own skeleton: no provider-page tails.
    let rows_per_page = pages[0].rows.len();
    assert!(
        pages.len() <= ROWS.div_ceil(rows_per_page) + 1,
        "{} pages of {rows_per_page}",
        pages.len()
    );
    // A window holding every row is one page with no next.
    let whole = walk(
        &server,
        json!({"operation": "search", "keywords": ["x"]}),
        1_000_000,
    )
    .await;
    assert_eq!(whole.len(), 1);
    assert_eq!(whole[0].rows.len(), ROWS);
}

/// A search index that serves every page GitHub's way but leaves one
/// repository out of whichever page holds it: the page comes back one short
/// of its size, as GitHub's sometimes does mid-search.
struct ShortPage {
    rows: Vec<Value>,
    missing: usize,
}

impl Respond for ShortPage {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let number = |name: &str, default: usize| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| value.parse::<usize>().ok())
                .unwrap_or(default)
        };
        let (page, per) = (number("page", 1).max(1), number("per_page", 30));
        let items = (0..self.rows.len())
            .skip((page - 1) * per)
            .take(per)
            .filter(|at| *at != self.missing)
            .map(|at| self.rows[at].clone())
            .collect::<Vec<_>>();
        ResponseTemplate::new(200).set_body_json(json!({
            "total_count": self.rows.len(), "incomplete_results": false, "items": items
        }))
    }
}

/// A provider page short of its size mid-search does not end the walk: the
/// next page reads on, and every repository GitHub serves is listed once.
#[tokio::test]
async fn a_short_page_mid_search_reads_on() {
    const ROWS: usize = 139;
    const MISSING: usize = 75;
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ShortPage {
            rows: index(ROWS),
            missing: MISSING,
        })
        .mount(&server)
        .await;
    let pages = walk(
        &server,
        json!({"operation": "search", "keywords": ["x"]}),
        3_000,
    )
    .await;
    let listed = pages
        .iter()
        .flat_map(|page| page.rows.clone())
        .collect::<Vec<_>>();
    let expected = (0..ROWS)
        .filter(|n| *n != MISSING)
        .map(|n| format!("r{n:03}"))
        .collect::<Vec<_>>();
    assert_eq!(listed, expected);
}

/// GraphQL's count of an owner's repositories, as its listing walks them.
async fn mount_owner_count(server: &MockServer, any: usize, public: usize, kind: &str) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {
            "viewer": {"login": "me"},
            "repositoryOwner": {
                "__typename": kind,
                "any": {"totalCount": any},
                "public": {"totalCount": public}
            }
        }})))
        .mount(server)
        .await;
}

/// An owner listing's first page states how many repositories the listing
/// walks (all of an organization's the token sees, another user's public
/// ones); a later page restates no count and asks GraphQL nothing.
#[tokio::test]
async fn an_owner_listing_counts_its_repositories_on_its_first_page() {
    let server = MockServer::builder().start().await;
    let link = |page: usize| {
        format!(
            "<{}/api/v3/orgs/o/repos?page={page}&per_page=2>; rel=\"next\"",
            server.uri()
        )
    };
    for (page, rows) in [
        (1, json!([repo_item("a", false), repo_item("b", false)])),
        (2, json!([repo_item("c", false)])),
    ] {
        let mut response = ResponseTemplate::new(200).set_body_json(rows);
        if page < 2 {
            response = response.insert_header("link", link(page + 1).as_str());
        }
        Mock::given(method("GET"))
            .and(path("/api/v3/orgs/o/repos"))
            .and(query_param("page", page.to_string()))
            .respond_with(response)
            .mount(&server)
            .await;
    }
    mount_owner_count(&server, 3, 2, "Organization").await;
    let pages = walk(
        &server,
        json!({"operation": "list", "owner": "o", "limit": 2}),
        1_000_000,
    )
    .await;
    assert_eq!(
        pages[0].data["pagination"]["total"],
        json!(3),
        "{}",
        pages[0].data
    );
    let listed = pages
        .iter()
        .flat_map(|page| page.rows.clone())
        .collect::<Vec<_>>();
    assert_eq!(listed, ["a", "b", "c"]);
    for page in &pages[1..] {
        assert!(
            page.data["pagination"].get("total").is_none(),
            "{}",
            page.data
        );
    }
    let asked = server.received_requests().await.expect("recorded");
    assert_eq!(
        asked
            .iter()
            .filter(|request| request.url.path() == "/api/graphql")
            .count(),
        1
    );

    // Another user's listing is public: its count is the public one.
    let user = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/orgs/u/repos"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .mount(&user)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "me"})))
        .mount(&user)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/users/u/repos"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([repo_item("a", false)])))
        .mount(&user)
        .await;
    mount_owner_count(&user, 5, 1, "User").await;
    let theirs = walk(&user, json!({"operation": "list", "owner": "u"}), 1_000_000).await;
    assert_eq!(
        theirs[0].data["pagination"]["total"],
        json!(1),
        "{}",
        theirs[0].data
    );
}

/// GitHub's search index of repositories created at `0` (epoch seconds): a
/// search counts those inside its `created:` range and serves one.
struct CreatedIndex(Vec<i64>);

/// The `created:` range `terms` sets, open ends at the epoch's.
fn created_range(terms: &str) -> std::ops::RangeInclusive<i64> {
    let secs = |bound: &str| {
        octocode_runtime_base::civil_date::parse_rfc3339(bound)
            .map(|(secs, _)| secs)
            .expect("a date")
    };
    let Some(range) = terms
        .split_whitespace()
        .find_map(|term| term.strip_prefix("created:"))
    else {
        return i64::MIN..=i64::MAX;
    };
    match (range.strip_prefix(">="), range.strip_prefix("<=")) {
        (Some(from), _) => secs(from)..=i64::MAX,
        (_, Some(to)) => i64::MIN..=secs(to),
        _ => {
            let (from, to) = range.split_once("..").expect("a range");
            secs(from)..=secs(to)
        }
    }
}

impl Respond for CreatedIndex {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let (_, terms) = request
            .url
            .query_pairs()
            .find(|(key, _)| key == "q")
            .expect("q");
        let range = created_range(&terms);
        let count = self.0.iter().filter(|at| range.contains(at)).count();
        ResponseTemplate::new(200).set_body_json(json!({
            "total_count": count, "incomplete_results": false, "items": index(count.min(1))
        }))
    }
}

/// A search past GitHub's 1,000-result window leads, as the row's own
/// `next.split`, to the same search cut by creation date. A part still past
/// the window leads to its own split, so the parts within it hold every
/// match once, however the matches crowd the newest days.
#[tokio::test]
async fn a_capped_search_splits_until_every_match_is_reached_once() {
    const MATCHED: i64 = 2_500;
    const YEAR_START: i64 = 1_767_225_600;
    let server = MockServer::builder().start().await;
    let created = (0..MATCHED)
        .map(|n| {
            if n < 100 {
                YEAR_START - 86_400 * 365 * (n + 1) / 100
            } else {
                YEAR_START + 86_400 * 300 + n * 600
            }
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(CreatedIndex(created.clone()))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let context = default_context();
    let mut searches = vec![json!({"operation": "search", "keywords": ["mcp"]})];
    let mut held = vec![0; created.len()];
    let mut sent = 0;
    while let Some(search) = searches.pop() {
        let query: GhSearchRepoQuery = serde_json::from_value(search.clone()).expect("query");
        let out = execute(&provider, &query, &context, Some(1_000_000))
            .await
            .expect("search");
        sent += 1;
        assert!(sent < 100, "the split does not converge: {search}");
        assert_eq!(search["keywords"], json!(["mcp"]), "{search}");
        if let Some(parts) = out.data.pointer("/next/split/input/queries") {
            assert!(out.data.get("related").is_none(), "{}", out.data);
            assert!(
                out.data["warnings"].to_string().contains("next.split"),
                "{}",
                out.data
            );
            searches.extend(parts.as_array().expect("parts").iter().cloned());
            continue;
        }
        let range = created_range(&super::super::query::repositories(&query));
        for (at, held) in created.iter().zip(&mut held) {
            *held += usize::from(range.contains(at));
        }
    }
    assert!(held.iter().all(|times| *times == 1), "every match once");
}

/// Only a first page whose answer is past the window carries a split, and no
/// page asks GitHub anything but its search.
#[tokio::test]
async fn only_a_capped_first_page_carries_a_split() {
    let cap = octocode_github::SEARCH_RESULT_CAP;
    for (row, matched, capped) in [
        (json!({"keywords": ["mcp"]}), cap, false),
        (json!({"keywords": ["mcp"], "owner": "o"}), 1, false),
        (json!({"keywords": ["mcp"], "rowOffset": 1}), cap + 1, false),
        (
            json!({"keywords": ["mcp"], "owner": "o", "repo": "r000"}),
            1,
            false,
        ),
        (json!({"keywords": ["mcp"]}), cap + 1, true),
    ] {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/search/repositories",
            200,
            json!({"total_count": matched, "incomplete_results": false, "items": index(1)}),
        )
        .await;
        let mut query = row.clone();
        query["operation"] = json!("search");
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        let out = execute(
            &one_shot_provider(&server),
            &query,
            &default_context(),
            Some(1_000_000),
        )
        .await
        .expect("page");
        assert_eq!(
            out.data.pointer("/next/split").is_some(),
            capped,
            "{row}: {}",
            out.data
        );
        assert!(
            asked(&server)
                .await
                .iter()
                .all(|path| path == "/api/v3/search/repositories"),
            "{row}"
        );
    }
}
