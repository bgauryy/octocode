//! npm search windows: restarted windows, terminal limits and page facts.
use super::*;
use octocode_runtime_base::id::ToolId;
use octocode_test_support::json_fixture;

/// An npm search window: rows `p{n}` from `from` (or from 0 once `from`
/// passes `reachable`, as npm silently restarts a deep window), `size`
/// rows at most, out of `total`.
struct NpmWindow {
    total: u64,
    reachable: u64,
}

impl wiremock::Respond for NpmWindow {
    fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| value.parse::<u64>().ok())
        };
        let from = param("from").unwrap_or(0);
        let from = if from > self.reachable { 0 } else { from };
        let end = (from + param("size").unwrap_or(20)).min(self.total);
        let objects: Vec<Value> = (from..end)
            .map(|n| json!({"package": {"name": format!("p{n}"), "version": "1.0.0"}}))
            .collect();
        wiremock::ResponseTemplate::new(200)
            .set_body_json(json!({"objects": objects, "total": self.total}))
    }
}

async fn npm_window(total: u64, reachable: u64) -> wiremock::MockServer {
    let server = wiremock::MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(NpmWindow { total, reachable })
        .mount(&server)
        .await;
    server
}

fn npm_page(server: &wiremock::MockServer, page: u64) -> ArtifactSearchQuery {
    typed(&json!({"operation":"search",
        "ecosystem": "npm",
        "keywords": ["x"],
        "page": page,
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())}))
}

/// npm restarts a window whose `from` passes its undocumented reach,
/// serving earlier rows as if they were the page. A page of repeated
/// rows lists none of them: it keeps the registry's total and states
/// how many rows are reachable, with no next page.
#[tokio::test]
async fn a_repeated_npm_window_is_a_terminal_limit_with_the_reachable_count() {
    let total = 100_000;
    let server = npm_window(total, 50).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    // Pages inside the reach are their own rows and continue.
    for page in [1, 2, 3] {
        let data = execute(npm_page(&server, page), call(deadline, true))
            .await
            .expect("discovery succeeds");
        let first = (page - 1) * 20;
        assert_eq!(
            data["artifacts"][0]["packageName"],
            format!("p{first}"),
            "{data}"
        );
        assert!(data["next"]["nextPage"].is_object(), "{data}");
        assert!(data.get("terminalLimit").is_none(), "{data}");
        assert_eq!(data["pagination"]["total"], total, "{data}");
    }
    // Past the reach, the window repeats from the first row.
    let data = execute(npm_page(&server, 4), call(deadline, true))
        .await
        .expect("discovery succeeds");
    assert_eq!(data["artifacts"], json!([]), "{data}");
    assert_eq!(data["terminalLimit"], true, "{data}");
    assert_eq!(data["pagination"]["total"], total, "{data}");
    assert!(data["next"].get("nextPage").is_none(), "{data}");
    assert_eq!(
        data["partialReasons"],
        json_fixture(r#"["providerResultCap"]"#),
        "{data}"
    );
    let warning = data["warnings"][0].as_str().unwrap_or_default();
    assert!(
        warning.contains(&format!("at most 60 of {total}")),
        "{data}"
    );
    // The boundary page: its probe is still honored, the page is not.
    let server = npm_window(total, 59).await;
    let data = execute(npm_page(&server, 4), call(deadline, true))
        .await
        .expect("discovery succeeds");
    assert_eq!(data["artifacts"], json!([]), "{data}");
    assert_eq!(data["terminalLimit"], true, "{data}");
}

/// The rows npm serves (its reach) and the last page 20-row pages reach.
fn npm_reach() -> (u64, u64) {
    let reach = crate::artifact::reachable_end(ArtifactType::Npm).expect("npm rows end");
    (reach, reach.div_ceil(20))
}

/// A next page the registry cannot serve (its first result past the
/// deepest offset a discovery pages) is no lead either: the last
/// reachable page has no more (`hasMore:false`) and ends the row at the
/// registry's result cap, naming the reach without a hidden field. That
/// page holds the rows up to the reach, a short page when the reach ends
/// inside it.
#[tokio::test]
async fn a_next_page_past_the_registry_reach_states_a_terminal_limit() {
    let (reach, last) = npm_reach();
    let server = npm_window(100_000, 100_000).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let inside = execute(npm_page(&server, last - 1), call(deadline, true))
        .await
        .expect("discovery succeeds");
    assert_eq!(
        inside["next"]["nextPage"]["input"]["queries"][0]["page"], last,
        "{inside}"
    );
    let data = execute(npm_page(&server, last), call(deadline, true))
        .await
        .expect("discovery succeeds");
    let rows = data["artifacts"].as_array().expect("rows");
    assert_eq!(rows.len() as u64, reach - (last - 1) * 20, "{data}");
    assert_eq!(
        rows.last().map(|row| row["packageName"].clone()),
        Some(json!(format!("p{}", reach - 1))),
        "{data}"
    );
    assert!(data["next"].get("nextPage").is_none(), "{data}");
    assert_eq!(data["pagination"]["hasMore"], false, "{data}");
    // The matched total, not the reach: the warning states the reach.
    assert_eq!(data["pagination"]["total"], 100_000, "{data}");
    assert_eq!(data["terminalLimit"], true, "{data}");
    assert_eq!(
        data["partialReasons"],
        json_fixture(r#"["providerResultCap"]"#),
        "{data}"
    );
    assert_eq!(
        data["warnings"],
        json!([format!(
            "npm matched 100000 results; paging reaches only the first {reach}, which end on this page."
        )]),
        "{data}"
    );
    let mut placed = json!({"results": [{"index": 0, "data": data}]});
    octocode_runtime_base::response::notices::place(&mut placed, "results");
    octocode_runtime_base::test_support::validate_sealed(ToolId::ArtifactSearch.as_str(), &placed)
        .expect("contract-valid terminal page");
}

/// A discovery page states the shared page facts: the page, its size,
/// the registry's total (no page count) and whether more exist.
#[tokio::test]
async fn discovery_pagination_states_the_shared_page_facts() {
    let server = wiremock::MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(json_fixture(
                r#"{
                    "objects": [
                        {"package": {"name": "a", "version": "1.0.0"}},
                        {"package": {"name": "b", "version": "1.0.0"}}
                    ],
                    "total": 29
                }"#,
            )),
        )
        .mount(&server)
        .await;
    let query = json!({"operation":"search",
        "ecosystem": "npm",
        "keywords": ["x"],
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())});
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let data = execute(typed(&query), call(deadline, true))
        .await
        .expect("discovery succeeds");
    assert_eq!(
        data["pagination"],
        json_fixture(
            r#"{
                "unit": "items",
                "offset": 0,
                "length": 2,
                "total": 29,
                "hasMore": true
            }"#
        ),
        "{data}"
    );
    assert_eq!(
        data["next"]["nextPage"]["input"]["queries"][0]["page"], 2,
        "{data}"
    );
    // Every row of this total is reachable: nothing is partial.
    assert!(data.get("isPartial").is_none(), "{data}");
}

/// A registry total past the reachable rows is said once: the total
/// stays the registry's, every continuing page keeps the typed
/// `providerResultCap` marker, and the reach is a static notice (the
/// response says it on the first page only).
#[tokio::test]
async fn a_total_past_the_reach_states_the_reachable_window() {
    let (reach, last) = npm_reach();
    let notice = json!([format!(
        "npm matched 146295 results; paging reaches only the first {reach} (through page {last})."
    )]);
    let server = npm_window(146_295, 146_295).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let data = execute(npm_page(&server, 1), call(deadline, true))
        .await
        .expect("discovery succeeds");
    // The matched total whatever the page size; the notice states the reach.
    assert_eq!(data["pagination"]["total"], 146_295, "{data}");
    assert!(data["next"]["nextPage"].is_object(), "{data}");
    assert!(data.get("terminalLimit").is_none(), "{data}");
    assert_eq!(data["isPartial"], true, "{data}");
    assert_eq!(
        data["partialReasons"],
        json_fixture(r#"["providerResultCap"]"#),
        "{data}"
    );
    assert!(data.get("warnings").is_none(), "{data}");
    assert_eq!(
        data[octocode_runtime_base::contracts::envelope::NOTICES],
        notice,
        "{data}"
    );
    // The response stage places the notice (here: in `warnings`).
    let mut placed = json!({"results": [{"index": 0, "data": data}]});
    octocode_runtime_base::response::notices::place(&mut placed, "results");
    assert_eq!(placed["results"][0]["data"]["warnings"], notice);
    octocode_runtime_base::test_support::validate_sealed(ToolId::ArtifactSearch.as_str(), &placed)
        .expect("contract-valid capped page");
}

/// The cap notice states the matched total and the reach beside the
/// `providerResultCap` code, and no response says what the code means: a
/// capped page, continuing or terminal, says the fact once.
#[tokio::test]
async fn a_capped_page_states_the_cap_once() {
    let (_, last) = npm_reach();
    let server = npm_window(146_295, 146_295).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    for page in [1, last] {
        let data = execute(npm_page(&server, page), call(deadline, true))
            .await
            .expect("discovery succeeds");
        assert_eq!(
            data["partialReasons"],
            json_fixture(r#"["providerResultCap"]"#),
            "{data}"
        );
        let mut staged = json!({"results": [{"index": 0, "data": data}]});
        octocode_runtime_base::response::notices::place(&mut staged, "results");
        octocode_runtime_base::test_support::checks::assert_no_reason_meaning(&staged);
        let warnings = staged["results"][0]["data"]["warnings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(warnings.len(), 1, "page {page}: {staged}");
        assert!(
            !warnings[0]
                .as_str()
                .unwrap_or_default()
                .starts_with("providerResultCap:"),
            "page {page}: {staged}"
        );
    }
}

/// npm ranks rows that match one term of several, so 2+ `keywords` keep only
/// rows holding every term in `name`, `description` or `keywords`. Windows
/// stay npm's: `matching` holds the row positions that hold both terms, each
/// through a different field.
struct NpmTerms {
    total: u64,
    matching: &'static [u64],
}

impl wiremock::Respond for NpmTerms {
    fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| value.parse::<u64>().ok())
        };
        let from = param("from").unwrap_or(0);
        let end = (from + param("size").unwrap_or(20)).min(self.total);
        let objects: Vec<Value> = (from..end)
            .map(|n| {
                let package = if !self.matching.contains(&n) {
                    json!({"name": format!("json-only-{n}"), "description": "just the one term", "version": "1.0.0"})
                } else if n % 3 == 0 {
                    json!({"name": format!("@acme/json-parser-{n}"), "version": "1.0.0"})
                } else if n % 3 == 1 {
                    json!({"name": format!("by-keywords-{n}"), "keywords": ["json", "parser"], "version": "1.0.0"})
                } else {
                    json!({"name": format!("by-text-{n}"), "description": "A JSON parser.", "version": "1.0.0"})
                };
                json!({"package": package})
            })
            .collect();
        wiremock::ResponseTemplate::new(200)
            .set_body_json(json!({"objects": objects, "total": self.total}))
    }
}

async fn npm_terms_page(server: &wiremock::MockServer, page: u64) -> Value {
    let query = typed(&json!({"operation":"search",
        "ecosystem": "npm",
        "keywords": ["json", "parser"],
        "page": page,
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())}));
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    execute(query, call(deadline, true))
        .await
        .expect("discovery succeeds")
}

async fn npm_terms(total: u64, matching: &'static [u64]) -> wiremock::MockServer {
    let server = wiremock::MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(NpmTerms { total, matching })
        .mount(&server)
        .await;
    server
}

/// Every page of an ANDed `["json","parser"]` walk from page 1 at `limit`
/// rows, each next page taken from the previous page's `next.nextPage`:
/// the rows' names in order and the number of pages. A page that leads to
/// another holds rows: the walk never answers an empty page with more to come.
async fn npm_terms_walk(server: &wiremock::MockServer, limit: u64) -> (Vec<String>, usize) {
    let mut query = json!({"operation":"search",
        "ecosystem": "npm",
        "keywords": ["json", "parser"],
        "limit": limit,
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())});
    let (mut names, mut pages) = (Vec::new(), 0);
    loop {
        pages += 1;
        let deadline = Instant::now() + std::time::Duration::from_secs(300);
        let data = execute(typed(&query), call(deadline, true))
            .await
            .expect("discovery succeeds");
        for row in data["artifacts"].as_array().expect("rows") {
            names.push(row["packageName"].as_str().expect("name").to_owned());
        }
        let Some(next) = data.pointer("/next/nextPage/input/queries/0") else {
            assert_ne!(data["pagination"]["hasMore"], true, "{data}");
            return (names, pages);
        };
        assert_ne!(
            data["artifacts"],
            json!([]),
            "an empty page leads on: {data}"
        );
        query = next.clone();
    }
}

/// The `size` of every npm search request `server` received, in order.
async fn npm_sizes(server: &wiremock::MockServer) -> Vec<u64> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "size")
                .and_then(|(_, value)| value.parse().ok())
        })
        .collect()
}

/// A window holding no row with every term is not a page: the page reads
/// on to the next window, so the first page already holds matches, and the
/// walk reaches each match exactly once, whichever of `name`, `description`
/// or `keywords` spells the terms.
#[tokio::test]
async fn npm_keywords_are_anded_and_a_window_without_a_match_is_read_past() {
    let server = npm_terms(600, &[321, 325, 545]).await;
    let first = npm_terms_page(&server, 1).await;
    assert_ne!(first["artifacts"], json!([]), "{first}");
    assert!(first.get("status").is_none(), "{first}");
    assert_eq!(first["pagination"]["hasMore"], true, "{first}");
    assert!(first["next"]["nextPage"].is_object(), "{first}");
    assert!(first["pagination"].get("total").is_none(), "{first}");
    let (names, _) = npm_terms_walk(&server, 20).await;
    // 321 % 3 == 0: scoped name; 325 % 3 == 1: keywords; 545 % 3 == 2: description.
    assert_eq!(
        names,
        ["@acme/json-parser-321", "by-keywords-325", "by-text-545"]
    );
}

/// npm's total counts rows holding any keyword, so an ANDed search states no
/// total; npm still serves only its reach of those rows, so page 1 marks the
/// cap and says what npm matched, without a page count.
#[tokio::test]
async fn an_anded_npm_search_past_npms_reach_marks_the_cap_on_page_one() {
    let total = 100_000;
    let server = npm_terms(total, &[3]).await;
    let first = npm_terms_page(&server, 1).await;
    assert!(first["pagination"].get("total").is_none(), "{first}");
    assert!(
        first["partialReasons"]
            .as_array()
            .is_some_and(|reasons| reasons.iter().any(|r| r == "providerResultCap")),
        "{first}"
    );
    let text = first.to_string();
    assert!(
        text.contains(&format!("npm matched {total} rows holding any keyword")),
        "{first}"
    );
    assert!(!text.contains("through page"), "{first}");
}

/// An ANDed search npm's rows end inside its reach has no cap to state.
#[tokio::test]
async fn an_anded_npm_search_within_npms_reach_states_no_cap() {
    let server = npm_terms(600, &[3]).await;
    let first = npm_terms_page(&server, 1).await;
    assert!(first.get("partialReasons").is_none(), "{first}");
}

/// A search whose matches end before npm's rows do ends on a page with no
/// row and no next page: the walk is finite however many windows hold none.
#[tokio::test]
async fn an_anded_npm_walk_with_only_empty_windows_left_ends() {
    let server = npm_terms(2_000, &[3]).await;
    let (names, pages) = npm_terms_walk(&server, 20).await;
    assert_eq!(names.len(), 1, "{names:?}");
    assert_eq!(pages, 2);
}

/// ALL-TOOLS-C D13: npm matches any one keyword, so an ANDed page reads
/// npm's widest window (250 rows) whatever its `limit`, and the walk to
/// the end costs one request per window (plus each later page's 2-row
/// reach probe), not one per `limit` rows: 544 rows at `limit:2` end on
/// page 3, where pages of 2 npm rows would take 272.
#[tokio::test]
async fn an_anded_npm_walk_reads_whole_windows_to_the_end() {
    let server = npm_terms(544, &[7, 300, 543]).await;
    let (names, pages) = npm_terms_walk(&server, 2).await;
    assert_eq!(
        names,
        [
            "by-keywords-7",
            "@acme/json-parser-300",
            "@acme/json-parser-543"
        ]
    );
    assert_eq!(pages, 3);
    assert_eq!(npm_sizes(&server).await, [250, 250, 2, 250, 2]);
}

/// A page the matching rows fill stops right after the row that fills it:
/// the next page starts at the npm row after it, so no match is skipped or
/// shown twice, and no page holds more than `limit` rows.
#[tokio::test]
async fn an_anded_npm_page_filled_early_resumes_after_its_last_row() {
    let server = npm_terms(10, &[1, 2, 3]).await;
    let (names, pages) = npm_terms_walk(&server, 2).await;
    assert_eq!(names, ["by-keywords-1", "by-text-2", "@acme/json-parser-3"]);
    assert_eq!(pages, 2);
}

/// The walk's last window with no match ends it: that is what empty means.
#[tokio::test]
async fn npm_keywords_with_no_match_left_end_the_walk_as_empty() {
    let server = npm_terms(10, &[]).await;
    let data = npm_terms_page(&server, 1).await;
    assert_eq!(data["artifacts"], json!([]), "{data}");
    assert_eq!(data["status"], "empty", "{data}");
    assert!(data["next"].get("nextPage").is_none(), "{data}");
}

/// A description holding both terms keeps its row, and one keyword is npm's
/// own answer: a lone term filters nothing.
#[tokio::test]
async fn npm_description_matches_and_a_lone_keyword_filters_nothing() {
    let server = npm_terms(3, &[2]).await;
    let both = npm_terms_page(&server, 1).await;
    assert_eq!(both["artifacts"][0]["packageName"], "by-text-2", "{both}");
    let lone = typed(
        &json!({"operation":"search", "ecosystem":"npm", "keywords":["json"],
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())}),
    );
    let deadline = Instant::now() + std::time::Duration::from_secs(300);
    let data = execute(lone, call(deadline, true))
        .await
        .expect("discovery");
    assert_eq!(
        data["artifacts"].as_array().expect("rows").len(),
        3,
        "{data}"
    );
}

/// npm's own paging rule (measured 2026-11-24 on registry.npmjs.org):
/// `from` up to 5,000 is served, a deeper `from` restarts at the first
/// rows, and a window holds up to 250 rows. Rows `n % every == 0` hold
/// both `json` and `parser`; `served` records the deepest genuine row end
/// any request was given.
struct NpmRule {
    total: u64,
    every: u64,
    served: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl wiremock::Respond for NpmRule {
    fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| value.parse::<u64>().ok())
        };
        let size = param("size").unwrap_or(20).min(250);
        let from = param("from").unwrap_or(0);
        let from = if from > 5_000 {
            0
        } else {
            let end = (from + size).min(self.total);
            self.served
                .fetch_max(end, std::sync::atomic::Ordering::SeqCst);
            from
        };
        let end = (from + size).min(self.total);
        let objects: Vec<Value> = (from..end)
            .map(|n| {
                let package = if n % self.every == 0 {
                    json!({"name": format!("p{n}"), "keywords": ["json", "parser"], "version": "1.0.0"})
                } else {
                    json!({"name": format!("p{n}"), "description": "just json", "version": "1.0.0"})
                };
                json!({"package": package})
            })
            .collect();
        wiremock::ResponseTemplate::new(200)
            .set_body_json(json!({"objects": objects, "total": self.total}))
    }
}

/// Every page of a `keywords` walk at `limit` rows against [`NpmRule`]:
/// the shown names in order, the first page's notices, the last page's
/// warnings and the deepest genuine npm row end the walk was served.
async fn npm_rule_walk(
    keywords: &[&str],
    limit: u64,
    every: u64,
) -> (Vec<String>, Value, Value, u64) {
    let served = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let server = wiremock::MockServer::builder().start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(NpmRule {
            total: 100_000,
            every,
            served: served.clone(),
        })
        .mount(&server)
        .await;
    let mut query = json!({"operation":"search",
        "ecosystem": "npm",
        "keywords": keywords,
        "limit": limit,
        "registryUrl": format!("http://127.0.0.1:{}", server.address().port())});
    let (mut names, mut notices) = (Vec::new(), Value::Null);
    loop {
        let deadline = Instant::now() + std::time::Duration::from_secs(300);
        let data = execute(typed(&query), call(deadline, true))
            .await
            .expect("discovery succeeds");
        if notices.is_null() {
            notices = data[octocode_runtime_base::contracts::envelope::NOTICES].clone();
        }
        for row in data["artifacts"].as_array().expect("rows") {
            names.push(row["packageName"].as_str().expect("name").to_owned());
        }
        let Some(next) = data.pointer("/next/nextPage/input/queries/0") else {
            let served = served.load(std::sync::atomic::Ordering::SeqCst);
            return (names, notices, data["warnings"].clone(), served);
        };
        query = next.clone();
    }
}

/// The one number a reach statement names: the digits after "first ".
fn stated_reach(text: &Value) -> Option<u64> {
    let text = text.to_string();
    let digits = text.split("first ").nth(1)?;
    digits
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// An ANDed walk reads npm's 250-row windows, so the reach page 1 states
/// is the number of npm rows the walk reads, whatever `limit` is: the same
/// at 3, 12 and 100 rows a page, sparse or dense matches, and the walk's
/// own end names it too.
#[tokio::test]
async fn an_anded_npm_reach_is_the_rows_the_walk_reads_whatever_the_limit() {
    let mut reaches = Vec::new();
    for (limit, every) in [(3, 1_000), (12, 1_000), (100, 1)] {
        let (names, notices, last_warnings, served) =
            npm_rule_walk(&["json", "parser"], limit, every).await;
        let stated = stated_reach(&notices).expect("page 1 states the reach");
        assert_eq!(stated, served, "limit {limit}: {notices}");
        assert_eq!(
            stated_reach(&last_warnings),
            Some(served),
            "limit {limit}: {last_warnings}"
        );
        let unique = names.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), names.len(), "limit {limit}: no row twice");
        assert_eq!(
            names.len() as u64,
            served.div_ceil(every),
            "limit {limit}: every match read"
        );
        reaches.push(stated);
    }
    assert!(
        reaches.windows(2).all(|pair| pair[0] == pair[1]),
        "{reaches:?}"
    );
}

/// A one-keyword walk tiles `limit`-row pages; pages starting past npm's
/// deepest `from` are read from the window that starts there, so every
/// row npm serves is reached once at any `limit`, and the stated reach is
/// those rows.
#[tokio::test]
async fn a_one_keyword_npm_walk_reaches_every_row_npm_serves() {
    for limit in [20, 100] {
        let (names, notices, last_warnings, served) = npm_rule_walk(&["json"], limit, 1).await;
        let expected = (0..served).map(|n| format!("p{n}")).collect::<Vec<_>>();
        assert_eq!(names, expected, "limit {limit}");
        assert_eq!(
            stated_reach(&notices),
            Some(served),
            "limit {limit}: {notices}"
        );
        assert_eq!(
            stated_reach(&last_warnings),
            Some(served),
            "limit {limit}: {last_warnings}"
        );
    }
}

#[tokio::test]
async fn an_anded_npm_sparse_search_prefetches_consecutive_windows_in_parallel() {
    // Match only at row 800 across 1,000 rows: window 0 (0..250) is empty,
    // then wave 1 prefetches windows 250..500, 500..750, 750..1000 concurrently
    // and finds row 800 without sequential window-by-window stalls.
    let server = npm_terms(1_000, &[800]).await;
    let first = npm_terms_page(&server, 1).await;
    assert_eq!(
        first["artifacts"][0]["packageName"], "by-text-800",
        "{first}"
    );
    let (names, pages) = npm_terms_walk(&server, 20).await;
    assert_eq!(names, ["by-text-800"]);
    assert_eq!(pages, 1);
}
