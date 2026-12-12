//! Pages of ghStructure: without `limit`, each page holds as many rows as
//! the row's share of the response page holds, from its row offset; a
//! `limit` caps each page (tree entries, or the refs of each list). Every
//! walk, at any window or limit, lists each entry or ref exactly once.
use super::*;
use octocode_test_support::json_fixture;

/// Each entry a page lists, in order.
fn listed_files(data: &Value) -> Vec<String> {
    listed_paths(data)
}

/// Response chars a row takes as the response publishes it.
fn published(data: &Value) -> usize {
    octocode_runtime_base::response::read_share::published_row_chars(ToolId::GhStructure, data)
}

/// Answer GET `route` with `body` ahead of the routes [`server`] mounts.
async fn mount_first(server: &MockServer, route: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .with_priority(1)
        .mount(server)
        .await;
}

/// Every page of `row` read in `window` response chars, in order.
async fn pages_within(server: &MockServer, mut row: Value, window: usize) -> Vec<Value> {
    let home = tempfile::tempdir().expect("home");
    let provider = mock_provider(server, RetryPolicy::default());
    let mut pages = Vec::new();
    loop {
        // Each page is its own call, with its own request budget.
        let context = default_context();
        let out = execute_within(
            &provider,
            &query(row),
            &context,
            home.path(),
            None,
            Some(window),
        )
        .await
        .expect("page");
        let next = out.data.pointer("/next/nextPage/input/queries/0").cloned();
        pages.push(out.data);
        assert!(pages.len() < 1_000, "nonterminating walk");
        match next {
            Some(next) => row = next,
            None => return pages,
        }
    }
}

/// A root of 5 files at `limit: 2` lists 2, 2 and 1 entries; each
/// `nextPage` carries the limit and the walk lists every file once.
#[tokio::test]
async fn a_small_tree_limit_walk_lists_every_entry_once() {
    let server = server().await;
    let names = (1..=5).map(|n| format!("f{n}.rs")).collect::<Vec<_>>();
    let contents = names
        .iter()
        .map(|name| json!({"name":name,"path":name,"type":"file","size":1}))
        .collect::<Vec<_>>();
    mount_folder_tree(&server, "/api/v3/repos/a/b", SHA, "", &json!(contents)).await;
    mount_json(&server, "/api/v3/repos/a/b/contents", 200, json!(contents)).await;
    let mut row = json_fixture(r#"{"operation": "tree", "owner": "a", "repo": "b", "limit": 2}"#);
    let mut listed = Vec::new();
    let mut sizes = Vec::new();
    for _ in 0..=names.len() {
        let out = list(&server, row.clone()).await.expect("listing");
        let page = listed_files(&out.data);
        sizes.push(page.len());
        listed.extend(page);
        let Some(next) = out.data.pointer("/next/nextPage/input/queries/0") else {
            break;
        };
        assert_eq!(next["limit"], 2, "the cursor carries limit: {}", out.data);
        row = next.clone();
    }
    assert_eq!(sizes, [2, 2, 1]);
    let expected = names
        .iter()
        .map(|name| format!("{name} (1)"))
        .collect::<Vec<_>>();
    assert_eq!(listed, expected);
}

/// Without `limit`, a tree page fills its window: every page fits it, no
/// page but the last could hold its next row, the first states the total,
/// and the walk lists every entry once in order, in as few calls as the
/// window allows. A `limit` caps each page whatever the window.
#[tokio::test]
async fn a_tree_page_fills_its_window_and_limit_caps_it() {
    let server = server().await;
    let total = 700;
    (0..total)
        .fold(
            octocode_test_support::mock_http::GitRepository::new(),
            |repo, n| repo.file(&format!("dir{:02}/file-{n:04}.rs", n % 13), "0123456789"),
        )
        .mount_trees(&server, "a", "b", SHA)
        .await;
    let row = json!({"operation": "tree", "owner": "a", "repo": "b", "maxDepth": 2});
    for window in [2_000, 8_000, 30_000] {
        let pages = pages_within(&server, row.clone(), window).await;
        let listed = pages.iter().flat_map(listed_files).collect::<Vec<_>>();
        let mut unique = listed.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(listed.len(), unique.len(), "a row listed twice at {window}");
        assert_eq!(listed.len(), total + 13, "every row at {window}");
        // A listing its window holds is one page; a longer one states its
        // total on page 1.
        if pages.len() > 1 {
            assert_eq!(pages[0]["pagination"]["total"], total + 13, "{}", pages[0]);
        } else {
            assert!(pages[0].get("pagination").is_none(), "{}", pages[0]);
        }
        for (at, page) in pages.iter().enumerate() {
            let rows = listed_files(page).len();
            assert!(
                published(page) <= window || rows == 1,
                "page {at} at {window}: {} chars",
                published(page)
            );
            if at + 1 < pages.len() {
                // The page with its next row would not fit: it is full.
                let offset = page["pagination"]["offset"].as_u64().expect("offset") as usize;
                assert_eq!(
                    offset,
                    pages[..at]
                        .iter()
                        .map(|page| listed_files(page).len())
                        .sum::<usize>()
                );
            }
        }
        let chars = pages.iter().map(published).sum::<usize>();
        assert!(
            pages.len() <= chars.div_ceil(window) + 1,
            "{} pages for {chars} chars at {window}",
            pages.len()
        );
    }
    let mut limited = row.clone();
    limited["limit"] = json!(50);
    let pages = pages_within(&server, limited, 1_000_000).await;
    let sizes = pages
        .iter()
        .map(|page| listed_files(page).len())
        .collect::<Vec<_>>();
    assert_eq!(sizes.iter().sum::<usize>(), total + 13);
    assert!(
        sizes[..sizes.len() - 1].iter().all(|&rows| rows == 50),
        "{sizes:?}"
    );
}

/// A long directory and a huge entry: 3,000 entries walk in some thirty pages
/// bounded by the window (each page reads the whole tree), and an entry whose name alone is wider than the window is
/// a page of its own (the response pager splits it), with every entry
/// listed once and the pages continuing past it.
#[tokio::test]
async fn a_long_listing_and_an_entry_wider_than_the_window_walk_once() {
    let server = server().await;
    let long = format!("{}.txt", "n".repeat(3_000));
    let total = 3_000;
    let tree = (0..total)
        .map(|n| format!("f{n:05}.rs"))
        .chain([long.clone()])
        // Entries as GitHub types them, without the fields a listing does
        // not read, so the tree stays within one test response.
        .map(|name| json!({"path": name, "type": "blob", "size": 1}))
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(format!(
            "/api/v3/repos/a/b/git/trees/{SHA}(:|%3A)big$"
        )))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"sha": SHA, "truncated": false, "tree": tree})),
        )
        .mount(&server)
        .await;
    let window = 2_000;
    let pages = pages_within(
        &server,
        json!({"operation": "tree", "owner": "a", "repo": "b", "path": "big"}),
        window,
    )
    .await;
    let listed = pages.iter().flat_map(listed_files).collect::<Vec<_>>();
    assert_eq!(listed.len(), total + 1);
    let mut unique = listed.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), total + 1, "a row listed twice");
    assert_eq!(pages[0]["pagination"]["total"], total + 1, "{}", pages[0]);
    assert!(pages.len() > 10, "{} pages", pages.len());
    for page in &pages {
        let rows = listed_files(page);
        assert!(
            published(page) <= window || rows.len() == 1,
            "{} chars",
            published(page)
        );
        if rows.iter().any(|row| row.contains(&long)) {
            assert_eq!(rows.len(), 1, "the wide entry is a page of its own");
        }
    }
}

/// The fit lists the most rows whose page fits: a page that holds every
/// row left is one page, else the largest that fits beside its next
/// call, at least one.
#[test]
fn a_fit_lists_the_most_rows_that_fit() {
    // Each row costs 10 chars, the page 100 more, the next call 50 more.
    let measure =
        |rest: usize| move |shown: usize| 100 + 10 * shown + if shown < rest { 50 } else { 0 };
    assert_eq!(
        super::super::listing::fit_rows(40, 40, 500, measure(40)),
        40
    );
    assert_eq!(
        super::super::listing::fit_rows(40, 40, 499, measure(40)),
        34
    );
    assert_eq!(
        super::super::listing::fit_rows(20, 100, 10_000, measure(100)),
        20
    );
    assert_eq!(super::super::listing::fit_rows(5, 5, 10, measure(5)), 1);
    assert_eq!(super::super::listing::fit_rows(0, 0, 10, measure(0)), 0);
}

/// Branches and tags page at `limit` each, interleaved: the walk lists
/// every branch and tag once, newest tag first, and the first page states
/// how many of each the listing holds.
#[tokio::test]
async fn a_small_refs_limit_walk_lists_every_ref_once() {
    let server = server().await;
    let branches = ["b1", "b2", "b3"];
    mount_first(
        &server,
        "/api/v3/repos/a/b/git/matching-refs/heads",
        json!(
            branches
                .iter()
                .map(|name| json!({"ref": format!("refs/heads/{name}"), "object": {"sha": SHA}}))
                .collect::<Vec<_>>()
        ),
    )
    .await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/git/matching-refs/tags",
        200,
        json!(
            (1..=5)
                .map(|n| json!({"ref": format!("refs/tags/v{n}"), "object": {"sha": SHA}}))
                .collect::<Vec<_>>()
        ),
    )
    .await;
    let mut row = json_fixture(r#"{"operation": "refs", "owner": "a", "repo": "b", "limit": 2}"#);
    let (mut listed_branches, mut listed_tags) = (Vec::new(), Vec::new());
    for at in 0..=5 {
        let out = list(&server, row.clone()).await.expect("refs page");
        let data = &out.data;
        if at == 0 {
            assert_eq!(
                data["summary"],
                json!({"tagCount": 5, "branchCount": 3}),
                "{data}"
            );
        } else {
            assert!(data.get("summary").is_none(), "{data}");
            assert!(data.get("defaultBranch").is_none(), "{data}");
            assert!(data.get("defaultBranchSha").is_none(), "{data}");
            assert_ne!(
                data["branches"],
                json!([]),
                "a later page states no empty list: {data}"
            );
        }
        let tags = tag_names(data);
        assert!(tags.len() <= 2, "{data}");
        listed_tags.extend(tags);
        if let Some(page) = data["branches"].as_array() {
            assert!(page.len() <= 2, "{data}");
            listed_branches.extend(page.iter().map(|branch| super::ref_name(branch).to_owned()));
        }
        let Some(next) = data.pointer("/next/nextPage/input/queries/0") else {
            break;
        };
        assert_eq!(next["limit"], 2, "the cursor carries limit: {data}");
        row = next.clone();
    }
    assert_eq!(listed_branches, branches);
    assert_eq!(listed_tags, ["v5", "v4", "v3", "v2", "v1"]);
}

/// Without `limit`, a refs page fills its window: 980 tags and 53 branches
/// take a few pages at 8,000 chars, not one per 30 names, each page fits,
/// and the walk lists every ref once.
#[tokio::test]
async fn a_refs_page_fills_its_window() {
    let server = server().await;
    let tags = (0..980)
        .map(|n| format!("v{}.{}.{}", n / 100, (n / 10) % 10, n % 10))
        .collect::<Vec<_>>();
    let branches = (0..53)
        .map(|n| format!("v{n}.x-staging"))
        .collect::<Vec<_>>();
    for (namespace, names) in [("tags", &tags), ("heads", &branches)] {
        mount_first(
            &server,
            &format!("/api/v3/repos/a/b/git/matching-refs/{namespace}"),
            json!(
                names
                    .iter()
                    .map(|name| json!({"ref": format!("refs/{namespace}/{name}"), "object": {"sha": SHA}}))
                    .collect::<Vec<_>>()
            ),
        )
        .await;
    }
    let window = 8_000;
    let pages = pages_within(
        &server,
        json!({"operation": "refs", "owner": "a", "repo": "b"}),
        window,
    )
    .await;
    assert_eq!(
        pages[0]["summary"],
        json!({"tagCount": 980, "branchCount": 53}),
        "{}",
        pages[0]
    );
    let listed = pages
        .iter()
        .map(|page| tag_names(page).len() + page["branches"].as_array().map_or(0, Vec::len))
        .collect::<Vec<_>>();
    assert_eq!(listed.iter().sum::<usize>(), 980 + 53);
    let chars = pages.iter().map(published).sum::<usize>();
    assert!(
        pages.len() <= chars.div_ceil(window) + 1,
        "{} pages, {chars} chars",
        pages.len()
    );
    for page in &pages {
        assert!(published(page) <= window, "{} chars", published(page));
    }
    let mut seen = pages.iter().flat_map(tag_names).collect::<Vec<_>>();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 980);
}

/// `limit` has no default and no provider maximum: an omitted one fills the
/// page, a large one is admitted (both lists are read whole), and 0 is no
/// page.
#[test]
fn admission_leaves_limit_to_the_page() {
    let admit = |operation: &str, limit: Option<u64>| {
        let mut row = json!({"operation":operation,"owner":"a","repo":"b"});
        if let Some(limit) = limit {
            row["limit"] = json!(limit);
        }
        octocode_runtime_base::contracts::validate_query("ghStructure", row)
    };
    for operation in ["refs", "tree"] {
        assert!(
            admit(operation, None)
                .expect("default")
                .get("limit")
                .is_none(),
            "{operation}"
        );
        assert!(admit(operation, Some(100_000)).is_ok(), "{operation}");
        assert!(admit(operation, Some(0)).is_err(), "{operation}");
    }
}
