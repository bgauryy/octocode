//! Pages of a repository walk: a caller's `limit` sizes the first page,
//! every later page fills the row's window from the next provider page, and
//! the walk lists every row once; an owner listing counts its repositories on
//! its first page; a search past GitHub's window splits by count.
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
        let rows = out.data["repositories"]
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
        .flat_map(|page| {
            page.data["repositories"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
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

/// A `limit` sizes the first page only: the next page fills the window, and
/// the walk lists every repository once, in GitHub's order.
#[tokio::test]
async fn a_limit_sizes_the_first_page_and_later_pages_fill_the_window() {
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
    assert_eq!(pages[0].rows.len(), 5, "{}", pages[0].data);
    assert!(pages[1].rows.len() > 5, "{}", pages[1].data);
    each_page_filled(&pages[1..], window);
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

/// Seconds since the epoch of `2026-01-01T00:00:00Z`.
const YEAR_START: i64 = 1_767_225_600;

/// A GraphQL search index of `created` (creation seconds of each matching
/// repository): each aliased `search` counts those created at or before its
/// query's `created:<=` bound.
struct CreatedCounts(Vec<i64>);

impl Respond for CreatedCounts {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).expect("GraphQL body");
        let mut data = serde_json::Map::new();
        for (name, term) in body["variables"].as_object().into_iter().flatten() {
            let to = term
                .as_str()
                .and_then(|term| term.split("created:<=").nth(1))
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
                .map(|(secs, _)| secs)
                .expect("a created bound");
            let count = self.0.iter().filter(|at| **at <= to).count();
            data.insert(
                format!("p{}", &name[1..]),
                json!({"repositoryCount": count}),
            );
        }
        ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
    }
}

/// A search past GitHub's 1,000-result window leads, as the row's own
/// `next.split`, to the same search cut by creation date into parts of
/// about equal count, each within the window, adjacent at whole seconds,
/// even when the matches crowd the newest days.
#[tokio::test]
async fn a_capped_search_splits_by_count_as_its_next_call() {
    const MATCHED: usize = 2_500;
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        json!({"total_count": MATCHED, "incomplete_results": false, "items": index(3)}),
    )
    .await;
    // Most matches created in the year's last days: a date midpoint would
    // leave nearly all of them in one half.
    let created = (0..MATCHED)
        .map(|n| {
            let n = i64::try_from(n).expect("count");
            if n < 100 {
                YEAR_START - 86_400 * 365 * (n + 1) / 100
            } else {
                YEAR_START + 86_400 * 300 + n * 600
            }
        })
        .collect::<Vec<_>>();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(CreatedCounts(created.clone()))
        .mount(&server)
        .await;
    let query: GhSearchRepoQuery =
        serde_json::from_value(json!({"operation": "search", "keywords": ["mcp"]})).expect("query");
    let out = execute(
        &one_shot_provider(&server),
        &query,
        &default_context(),
        Some(1_000_000),
    )
    .await
    .expect("search");
    assert!(out.data.get("related").is_none(), "{}", out.data);
    let parts = out.data["next"]["split"]["input"]["queries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // At least the parts the window needs, at most one call's batch.
    assert!(
        (MATCHED.div_ceil(1_000)..=5).contains(&parts.len()),
        "{}",
        out.data
    );
    assert!(
        out.data["warnings"].to_string().contains("next.split"),
        "{}",
        out.data
    );
    let bound = |part: &Value, key: &str| {
        part["filters"]["createdAt"][key]
            .as_str()
            .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
            .map(|(secs, _)| secs)
    };
    let mut counted = 0;
    for (at, part) in parts.iter().enumerate() {
        assert_eq!(part["keywords"], json!(["mcp"]), "{part}");
        let from = bound(part, "from");
        let to = bound(part, "to");
        assert_eq!(from.is_none(), at == 0, "{part}");
        assert_eq!(to.is_none(), at + 1 == parts.len(), "{part}");
        if let (Some(from), Some(before)) = (from, at.checked_sub(1).map(|b| &parts[b])) {
            assert_eq!(bound(before, "to").map(|to| to + 1), Some(from), "adjacent");
        }
        let held = created
            .iter()
            .filter(|secs| {
                from.is_none_or(|from| **secs >= from) && to.is_none_or(|to| **secs <= to)
            })
            .count();
        assert!(held <= 1_000, "part {at} holds {held}: {part}");
        counted += held;
    }
    assert_eq!(counted, MATCHED, "the parts hold every match once");
}
