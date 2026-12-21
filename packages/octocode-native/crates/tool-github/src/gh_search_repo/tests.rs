//! Repository rows, empty pages and their wider searches, and a capped search's split.
use super::*;
use octocode_test_support::json_fixture;

/// The wider searches an empty `query` leads to, as its page lists them.
fn widened(query: &GhSearchRepoQuery, counts: &[Option<usize>]) -> serde_json::Value {
    let widening = leads::widening(leads::wider_searches(query), counts);
    let output = repository_output(
        json_fixture(r#"{"repositories": []}"#),
        widening.as_ref(),
        true,
        (false, None),
    );
    assert_eq!(output.status, Some("empty"));
    octocode_runtime_base::test_support::checks::assert_leads_valid(&output.data);
    output.data
}

fn related_queries(data: &serde_json::Value) -> Vec<serde_json::Value> {
    octocode_runtime_base::test_support::checks::related_call(data, "ghSearchRepo", |_| true)["input"]
        ["queries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// An empty search leads to the wider ones that match something, archived
/// repositories and forks first, each by its count; one GitHub counts at zero is no
/// lead, and with none left the hint says the route ends.
#[test]
fn an_empty_search_leads_only_to_wider_searches_that_match() {
    let query: GhSearchRepoQuery = serde_json::from_value(json_fixture(
        r#"{
            "keywords": ["x", "zebra"],
            "operation": "search",
            "filters": {"language": "rust", "stars": {"min": 10}}
        }"#,
    ))
    .expect("query");
    let labels = [
        "with archived repositories and forks",
        "without filters.language",
        "without filters.stars",
        "without `zebra`",
        "without `x`",
    ];
    let uncounted = widened(&query, &[]);
    assert_eq!(related_queries(&uncounted).len(), labels.len());
    let hint = uncounted["hints"][0].as_str().expect("hint");
    let mut from = 0;
    for label in labels {
        let at = hint[from..].find(label).expect(label);
        from += at + label.len();
    }
    let counted = widened(&query, &[Some(1), Some(0), Some(0), Some(240), Some(0)]);
    let queries = related_queries(&counted);
    assert_eq!(queries.len(), 2, "{counted}");
    assert_eq!(queries[0]["filters"]["archive"], "include", "{counted}");
    assert_eq!(queries[0]["filters"]["fork"], "include", "{counted}");
    assert_eq!(queries[1]["keywords"], json!(["x"]), "{counted}");
    let hint = counted["hints"][0].as_str().expect("hint");
    assert!(
        hint.contains(&format!("runs {} searches", queries.len())),
        "{hint}"
    );
    assert!(
        hint.contains(
            "with archived repositories and forks (1 match), without `zebra` (240 matches)"
        ),
        "{hint}"
    );
    let single = widened(&query, &[Some(1), Some(0), Some(0), Some(0), Some(0)]);
    assert!(
        single["hints"][0]
            .as_str()
            .expect("hint")
            .contains("runs 1 search "),
        "{single}"
    );
    let none = widened(&query, &[Some(0); 5]);
    assert!(none.get("related").is_none(), "{none}");
    let hint = none["hints"][0].as_str().expect("hint");
    assert!(
        labels.iter().all(|label| hint.contains(label)) && hint.contains("try other words"),
        "{hint}"
    );
}

/// A search that keeps nothing of what was asked (every Rust repository) or
/// that GitHub would be sent in the same words is no wider search.
#[test]
fn a_wider_search_keeps_its_subject_and_asks_something_new() {
    let terms = |query: serde_json::Value| {
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        let sent = query::repositories(&query);
        let wider = leads::wider_searches(&query);
        assert!(wider.iter().all(|search| search.terms != sent), "{sent}");
        wider
            .into_iter()
            .map(|search| search.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x"],
            "filters": {"language": "rust"}})),
        [
            "with archived repositories and forks",
            "without filters.language"
        ]
    );
    // `archive: "exclude"` is the default: dropping it changes nothing.
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x"],
            "filters": {"archive": "exclude"}})),
        ["with archived repositories and forks"]
    );
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x y"],
            "filters": {"archive": "include"}})),
        ["with forks", "`x y` as separate words"]
    );
    // Dropping a filter that includes repositories would hide them again.
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x y"],
            "filters": {"archive": "include", "fork": "include"}})),
        ["`x y` as separate words"]
    );
    // Archived repositories alone widen to all of them, never to the rest.
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x"],
            "filters": {"archive": "only", "fork": "only"}})),
        ["with active repositories and repositories that are no fork"]
    );
    // Operators are no words to set apart.
    assert_eq!(
        terms(json!({"operation": "search", "keywords": ["x OR y"],
            "filters": {"archive": "include", "fork": "include", "language": "rust"}})),
        ["without filters.language"]
    );
    assert_eq!(
        terms(json!({"operation": "search", "owner": "o", "keywords": ["x"]})),
        ["with archived repositories", "without `x`"]
    );
}

/// GitHub's incomplete page and a capped one have rows still: neither asks
/// wider.
#[test]
fn only_a_complete_empty_search_asks_wider() {
    let incomplete = repository_output(
        json_fixture(r#"{"repositories": []}"#),
        None,
        true,
        (false, None),
    );
    assert_eq!(incomplete.status, Some("empty"));
    assert!(incomplete.data.get("next").is_none());
    assert!(incomplete.data.get("related").is_none());
    let capped = repository_output(
        json_fixture(r#"{"repositories": []}"#),
        None,
        true,
        (true, None),
    );
    assert_eq!(capped.status, None);
    assert!(capped.data.get("next").is_none());
}

fn created_bound(part: &serde_json::Value, key: &str) -> Option<i64> {
    part["filters"]["createdAt"][key]
        .as_str()
        .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
        .map(|(secs, _)| secs)
}

/// A capped search splits into one call's parts, adjacent at whole seconds
/// inside its own creation range and weighted to GitHub's growth: over
/// GitHub's whole life the newest part is the shortest, inside a week all
/// are about as long. A range of one second, and a listing, have none.
#[test]
fn a_capped_search_splits_along_githubs_growth() {
    let now = 1_800_000_000;
    let split = |query: serde_json::Value| {
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        leads::split_by_creation(&query, now)
    };
    let week = now - 7 * 86_400;
    for (created, low, high) in [
        (json!({}), None, None),
        (
            json!({"from": "2020-01-01T00:00:00Z"}),
            Some(1_577_836_800),
            None,
        ),
        (
            json!({"from": octocode_runtime_base::civil_date::iso8601_secs(week),
                "to": octocode_runtime_base::civil_date::iso8601_secs(now)}),
            Some(week),
            Some(now),
        ),
    ] {
        let call = split(json!({"operation": "search", "keywords": ["http client"],
            "filters": {"language": "Rust", "createdAt": created}}))
        .expect("a split");
        let parts = call["input"]["queries"].as_array().expect("parts").clone();
        assert_eq!(
            parts.len(),
            octocode_runtime_base::response::result::rows_per_call(ToolId::GhSearchRepo),
            "{call}"
        );
        assert_eq!(created_bound(&parts[0], "from"), low, "{call}");
        assert_eq!(created_bound(&parts[parts.len() - 1], "to"), high, "{call}");
        for pair in parts.windows(2) {
            assert_eq!(
                created_bound(&pair[1], "from"),
                created_bound(&pair[0], "to").map(|to| to + 1),
                "{call}"
            );
            assert_eq!(pair[1]["keywords"], json!(["http client"]), "{call}");
        }
        let inner = parts[1..parts.len() - 1]
            .iter()
            .filter_map(|part| Some(created_bound(part, "to")? - created_bound(part, "from")?))
            .collect::<Vec<_>>();
        assert!(
            inner.windows(2).all(|pair| pair[1] <= pair[0] + 1),
            "{inner:?}"
        );
        if low == Some(week) {
            assert!(inner[0] - inner[inner.len() - 1] < 3_600, "{inner:?}");
        }
    }
    assert!(
        split(
            json!({"operation": "search", "keywords": ["x"], "filters": {"createdAt":
            {"from": "2020-01-01T00:00:00Z", "to": "2020-01-01T00:00:00Z"}}})
        )
        .is_none()
    );
    assert!(split(json!({"operation": "list", "owner": "o"})).is_none());
    // The split rides a capped page as its own next call, and the cap
    // warning names it.
    let capped = repository_output(
        json!({"repositories": [{"repo": "o/r"}], "warnings": [
            "GitHub matched 5000 repository results; the first 1000 are reachable."
        ]}),
        None,
        false,
        (
            true,
            split(json!({"operation": "search", "keywords": ["x"]})),
        ),
    );
    assert!(
        capped.data["next"]["split"]["input"]["queries"].is_array(),
        "{}",
        capped.data
    );
    assert!(capped.data.get("related").is_none(), "{}", capped.data);
    assert!(
        capped.data["warnings"][0]
            .as_str()
            .is_some_and(|w| w.ends_with("next.split reaches the rest.")),
        "{}",
        capped.data
    );
}

/// An empty search inside one repository with a lone keyword broadens
/// to that repository's own row; each narrowing drops by its wire name.
#[test]
fn a_lone_keyword_in_one_repository_broadens_to_its_row() {
    let query: GhSearchRepoQuery = serde_json::from_value(json_fixture(
        r#"{"owner": "o", "repo": "r", "keywords": ["x"], "operation": "search"}"#,
    ))
    .expect("query");
    let empty = widened(&query, &[Some(0), Some(1)]);
    let row = &related_queries(&empty)[0];
    assert_eq!(row["owner"], "o");
    assert_eq!(row["repo"], "r");
    assert!(row.get("keywords").is_none());
    let matched: GhSearchRepoQuery = serde_json::from_value(json_fixture(
        r#"{"keywords": ["x"], "matchIn": ["name"], "operation": "search"}"#,
    ))
    .expect("query");
    let empty = widened(&matched, &[Some(0), Some(3)]);
    let row = &related_queries(&empty)[0];
    assert_eq!(row["keywords"], json_fixture(r#"["x"]"#));
    assert!(row.get("matchIn").is_none());
    assert!(
        empty["hints"].to_string().contains("without matchIn"),
        "{empty}"
    );
}

/// Every topic GitHub returns is kept, one spelling the repository's own
/// name (vitejs/vite's `vite`) or its language included; topics a query
/// asked for come first, the rest in GitHub's order.
#[test]
fn every_topic_github_returns_is_kept() {
    let item: octocode_github::RepositorySearchItem = serde_json::from_value(json_fixture(
        r#"{
            "full_name": "vitejs/vite",
            "name": "vite",
            "html_url": "h",
            "default_branch": "main",
            "language": "TypeScript",
            "topics": ["vite", "hmr", "frontend", "build-tool", "typescript"]
        }"#,
    ))
    .expect("item");
    let mut missing_owner = item.clone();
    missing_owner.full_name = missing_owner.name.clone();
    assert_eq!(
        repository_row(missing_owner, &[], &[])
            .expect_err("missing owner")
            .kind,
        octocode_github::ProviderErrorKind::Decode
    );
    let row = repository_row(item, &["hmr".to_owned()], &[]).expect("repository");
    assert_eq!(
        row["topics"],
        json_fixture(r#"["hmr", "vite", "frontend", "build-tool", "typescript"]"#),
        "{row}"
    );
}

/// A repository only the token's account can see is marked with its
/// visibility (GitHub's `visibility`, else its `private` flag); a public
/// one carries no mark.
#[test]
fn a_repository_that_is_not_public_names_its_visibility() {
    let row = |extra: serde_json::Value| {
        let mut item = json_fixture(
            r#"{
                "full_name": "me/r",
                "name": "r",
                "html_url": "h",
                "default_branch": "main"
            }"#,
        );
        item.as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        repository_row(serde_json::from_value(item).expect("item"), &[], &[]).expect("repository")
    };
    assert_eq!(
        row(json_fixture(
            r#"{"visibility": "private", "private": true}"#
        ))["visibility"],
        "private"
    );
    assert_eq!(
        row(json_fixture(r#"{"visibility": "internal"}"#))["visibility"],
        "internal"
    );
    assert_eq!(
        row(json_fixture(r#"{"private": true}"#))["visibility"],
        "private"
    );
    for public in [
        json_fixture(r#"{"visibility": "public", "private": false}"#),
        json!({}),
    ] {
        assert!(row(public.clone()).get("visibility").is_none(), "{public}");
    }
    let mut picked = json!({"repositories":[row(json_fixture(r#"{"visibility": "private"}"#))]});
    crate::gh_shared::pick_rows(&mut picked, "repositories", REPO_ID, &["stars".into()]);
    assert_eq!(
        picked["repositories"][0]["visibility"], "private",
        "{picked}"
    );
}

/// A listed row answers with what chooses the repository (its name, stars,
/// description and marks); one repository's own row adds its branch,
/// language, license and last push. A `fields` pick names any other fact
/// back, on either.
#[test]
fn a_default_row_leaves_secondary_facts_to_a_fields_pick() {
    let item = || -> octocode_github::RepositorySearchItem {
        serde_json::from_value(json_fixture(
            r#"{
                "full_name": "psf/requests",
                "name": "requests",
                "html_url": "h",
                "default_branch": "main",
                "stargazers_count": 5,
                "forks_count": 2,
                "language": "Python",
                "archived": true,
                "license": {"spdx_id": "Apache-2.0"},
                "description": "HTTP for Humans",
                "topics": ["http"],
                "pushed_at": "2024-12-17T00:00:00Z",
                "created_at": "2012-02-25T00:00:00Z",
                "updated_at": "2026-10-01T00:00:00Z",
                "homepage": "https://requests.readthedocs.io",
                "open_issues_count": 4,
                "size": 9000
            }"#,
        ))
        .expect("item")
    };
    let shown = |detail: &[&str], fields: &[&str]| {
        let fields = fields
            .iter()
            .map(|field| (*field).to_owned())
            .collect::<Vec<_>>();
        let mut value =
            json!({"repositories":[repository_row(item(), &[], &fields).expect("repository")]});
        crate::gh_shared::lean_rows(&mut value, "repositories", detail, &fields);
        crate::gh_shared::pick_rows(&mut value, "repositories", REPO_ID, &fields);
        value["repositories"][0].clone()
    };
    assert_eq!(
        shown(LISTED_DETAIL, &[]),
        json_fixture(
            r#"{
                "owner": "psf",
                "repo": "requests",
                "stars": 5,
                "description": "HTTP for Humans",
                "archived": true
            }"#
        )
    );
    assert_eq!(
        shown(EXACT_DETAIL, &[]),
        json_fixture(
            r#"{
                "owner": "psf",
                "repo": "requests",
                "defaultBranch": "main",
                "stars": 5,
                "language": "Python",
                "license": "Apache-2.0",
                "pushedAt": "2024-12-17T00:00:00Z",
                "description": "HTTP for Humans",
                "archived": true
            }"#
        )
    );
    // Every fact a default row leaves out is one `fields` pick away.
    for detail in [LISTED_DETAIL, EXACT_DETAIL] {
        let picked = shown(detail, detail);
        for key in detail {
            assert!(picked.get(*key).is_some(), "{key} is unreachable: {picked}");
        }
    }
}

/// Every `fields` value the repository states is kept when picked, on a
/// listed row and on `get`'s row alike: a mark at its default (`archived`
/// and `fork` false, `visibility` public) and an empty topic list are facts,
/// so none is dropped, none is reported as a field no row has, and each
/// is a value the published row schema admits.
#[test]
fn every_picked_field_github_states_is_on_the_row() {
    let pickable = octocode_runtime_base::contracts::query_schema_value(
        ToolId::GhSearchRepo,
        Some("get"),
        "fields",
        "items",
    )
    .and_then(|items| items["enum"].as_array())
    .expect("fields enum")
    .iter()
    .map(|field| field.as_str().expect("field name").to_owned())
    .collect::<Vec<_>>();
    // A public, non-archived, non-fork repository without topics: GitHub
    // states every value, none of them set.
    let item = || -> octocode_github::RepositorySearchItem {
        serde_json::from_value(json!({
            "full_name": "o/plain",
            "name": "plain",
            "html_url": "https://github.com/o/plain",
            "default_branch": "main",
            "description": "d",
            "stargazers_count": 0,
            "forks_count": 0,
            "open_issues_count": 0,
            "size": 0,
            "visibility": "public",
            "private": false,
            "topics": [],
            "created_at": "2020-01-01T00:00:00Z",
            "updated_at": "2020-01-01T00:00:00Z",
            "pushed_at": "2020-01-01T00:00:00Z",
            "language": "Rust",
            "homepage": "https://example.com",
            "license": {"spdx_id": "MIT"},
            "archived": false,
            "fork": false
        }))
        .expect("repository")
    };
    for detail in [LISTED_DETAIL, EXACT_DETAIL] {
        for field in &pickable {
            let fields = std::slice::from_ref(field);
            let mut response = json!({
                "repositories": [repository_row(item(), &[], fields).expect("repository")]
            });
            lean_rows(&mut response, "repositories", detail, fields);
            pick_rows(&mut response, "repositories", REPO_ID, fields);
            assert!(
                response["repositories"][0].get(field.as_str()).is_some(),
                "{field} picked but not stated: {response}"
            );
            assert!(response.get("warnings").is_none(), "{field}: {response}");
            // The stated value is one the published row schema admits.
            octocode_runtime_base::test_support::assert_part_contract(
                ToolId::GhSearchRepo,
                &json!({ "data": response }),
            );
        }
    }
    // A server that sends neither `visibility` nor `private` states no
    // visibility: a pick leaves it absent rather than guessing public.
    let mut unknown = item();
    unknown.visibility = String::new();
    unknown.private = None;
    let row = repository_row(unknown, &[], &["visibility".to_owned()]).expect("repository");
    assert!(row.get("visibility").is_none(), "{row}");
}

/// An owner listing excludes archived repositories unless its filters ask
/// for them: no filters, empty filters and an omitted `archive` all exclude.
#[test]
fn an_owner_listing_excludes_archived_unless_its_filter_includes_them() {
    let archive = |filters: Option<serde_json::Value>| {
        let mut query = json_fixture(r#"{"operation": "list", "owner": "o"}"#);
        if let Some(filters) = filters {
            query["filters"] = filters;
        }
        let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
        access::archive(&query)
    };
    assert_eq!(archive(None), KeptRepositories::Exclude);
    assert_eq!(archive(Some(json!({}))), KeptRepositories::Exclude);
    assert_eq!(
        archive(Some(json_fixture(r#"{"archive": "include"}"#))),
        KeptRepositories::Include
    );
    assert_eq!(
        archive(Some(json_fixture(r#"{"archive": "only"}"#))),
        KeptRepositories::Only
    );
}

/// A keyword spelled as a qualifier (`language:rust`, `stars:>1000`) matches
/// text, so a search would return repositories that merely mention it: the
/// call is refused, naming the field that carries each one. `user:` and `org:`
/// name `owner`, which search takes.
#[test]
fn a_qualifier_keyword_is_refused_naming_its_filter() {
    let refused =
        super::leads::reject_qualifier_keywords(&["language:rust", "stars:>1000", "parser"])
            .expect_err("refused");
    assert_eq!(refused.kind, octocode_github::ProviderErrorKind::Validation);
    let message = refused.to_string();
    assert!(message.contains("filters.language"), "{message}");
    assert!(message.contains("filters.stars"), "{message}");
    assert!(message.contains(r#"{"min":1001}"#), "{message}");
    assert!(!message.contains("`parser`"), "{message}");
    let owner = super::leads::reject_qualifier_keywords(&["org:pallets"]).expect_err("refused");
    let message = owner.to_string();
    assert!(
        message.contains("`owner`") && !message.contains("list"),
        "{message}"
    );
    super::leads::reject_qualifier_keywords(&["parser", "std::fs", r#""stars:>1""#, "topic:"])
        .expect("plain keywords run");
    // Inside a longer keyword the qualifier alone is named, its value whole.
    for (keyword, field) in [
        ("http client language:rust", "`filters.language` to `rust`"),
        (r#"lisp language:"Common Lisp" repl"#, "to `Common Lisp`"),
        ("language: rust", "`filters.language` to `rust`"),
        (
            "repo:vercel/next.js",
            "`owner` to `vercel` and `repo` to `next.js`",
        ),
        ("is:sponsorable", "`filters.isSponsorable`"),
        ("editor fork:true", "`filters.fork` to `include`"),
        ("fork:only", "`filters.fork` to `only`"),
    ] {
        let refused = super::leads::reject_qualifier_keywords(&[keyword]).expect_err("refused");
        assert!(
            refused.message.contains(field),
            "{keyword}: {}",
            refused.message
        );
    }
    // One it would exclude is never offered as a filter that keeps it.
    for keyword in ["http -language:rust", "NOT language:rust"] {
        let refused = super::leads::reject_qualifier_keywords(&[keyword]).expect_err("refused");
        assert!(!refused.message.contains("set `"), "{}", refused.message);
        assert!(
            refused.message.contains("no filter leaves a value out"),
            "{}",
            refused.message
        );
    }
}

/// A split weighs creation up to the end of the search window a call falls
/// in: never before the call, at most one window after it, and the same
/// moment for every call in that window, so their parts are the same.
#[test]
fn a_split_weighs_up_to_the_end_of_its_search_window() {
    let window = i64::try_from(octocode_github::SEARCH_REUSE_WINDOW.as_secs()).expect("secs");
    let start = 1_767_225_600 - 1_767_225_600 % window;
    for now in [start, start + 1, start + window - 1, start + window] {
        let moment = super::leads::split_moment(now);
        assert!(moment >= now, "{now} -> {moment}");
        assert!(moment - now < window, "{now} -> {moment}");
        assert_eq!(moment.rem_euclid(window), 0, "{now} -> {moment}");
    }
    assert_eq!(
        super::leads::split_moment(start + 1),
        super::leads::split_moment(start + window - 1),
        "one moment for one window"
    );
}

/// A search that only names a repository is that repository's read: a batch
/// shares it with `get`. Anything narrower, or an owner alone, is not.
#[test]
fn a_search_that_only_names_a_repository_shares_its_read() {
    let named = Some(("o".to_owned(), "r".to_owned()));
    for (query, read) in [
        (
            json!({"operation": "get", "owner": "o", "repo": "r"}),
            named.clone(),
        ),
        (
            json!({"operation": "search", "owner": "o", "repo": "r"}),
            named,
        ),
        (
            json!({"operation": "search", "owner": "o", "repo": "r", "keywords": ["x"]}),
            None,
        ),
        (
            json!({"operation": "search", "owner": "o", "repo": "r",
            "filters": {"archive": "only"}}),
            None,
        ),
        (json!({"operation": "search", "owner": "o"}), None),
        (json!({"operation": "list", "owner": "o"}), None),
    ] {
        assert_eq!(super::warm_repository(&query), read, "{query}");
    }
}

#[test]
fn a_topic_repair_supplies_the_array_the_contract_requires() {
    let error = super::leads::reject_qualifier_keywords(&["topic:rust"]).expect_err("qualifier");
    let hint = error.message;
    let value = hint
        .split("set `filters.topics` to `")
        .nth(1)
        .and_then(|s| s.split('`').next())
        .expect("repair");
    let topics: serde_json::Value = serde_json::from_str(value).expect("JSON");
    assert_eq!(topics, json!(["rust"]));
    let input = json!({"queries":[{"operation":"search","filters":{"topics": topics}}]});
    assert!(octocode_runtime_base::contracts::validate("ghSearchRepo", input).is_ok());
}

#[test]
fn topic_rank_keys_keep_only_distinct_words_and_phrases() {
    let query = serde_json::from_value(
        json!({"operation":"search","keywords":["Rust","rust","Rust Analyzer"]}),
    )
    .expect("query");
    let keys = super::rows::wanted_topics(&query);
    assert_eq!(keys, ["analyzer", "rust", "rust-analyzer"]);
}

#[test]
fn stop_pricing_rows_once_the_provider_walk_must_stop() {
    use super::walk::Enough;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let item: RepositorySearchItem = serde_json::from_value(json!({
        "full_name": "o/r", "name": "r",
        "html_url": "https://example.org", "default_branch": "main"
    }))
    .expect("item");
    let rows = (0..3)
        .map(|place| Candidate {
            place,
            item: item.clone(),
        })
        .collect::<Vec<_>>();
    let calls = AtomicUsize::new(0);
    let price = |_: &RepositorySearchItem| {
        calls.fetch_add(1, Ordering::Relaxed);
        10
    };
    let mut limited = Window::new(100, Some(2), &price);
    assert!(limited.holds(&rows));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let mut bounded = Window::new(10, None, &price);
    assert!(!bounded.holds(&rows[..1]));
    assert!(bounded.holds(&rows));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[test]
fn a_repository_page_takes_its_rows_without_reallocating_them() {
    let page = RepoPage {
        offset: 0,
        next: None,
        matched: 1,
        total: Some(1),
        incomplete: false,
        sso_partial: Vec::new(),
        archive_filtered: 0,
        past_end: false,
    };
    let rows = vec![json!({"repo":"r"})];
    let storage = rows.as_ptr();
    let value = page.value(rows);
    assert_eq!(
        value["repositories"].as_array().expect("rows").as_ptr(),
        storage
    );
}

#[test]
fn sparse_repository_license_and_shared_language_keep_only_stated_nulls() {
    let row = |name: &str, license: Value| {
        let item = serde_json::from_value(json!({
            "full_name":format!("o/{name}"),"name":name,"html_url":"h","default_branch":"main",
            "language":null,"license":license
        }))
        .unwrap();
        repository_row(item, &[], &[]).unwrap()
    };
    let mut page = json!({"repositories":[
        row("absent",json!({})),row("explicit",json!({"spdx_id":null})),row("known",json!({"spdx_id":"MIT"}))
    ]});
    hoist_marks(&mut page);
    assert_eq!(page.get("language"), Some(&Value::Null));
    assert!(page["repositories"][0].get("license").is_none());
    assert_eq!(page["repositories"][1].get("license"), Some(&Value::Null));
    assert_eq!(page["repositories"][2]["license"], "MIT");
    octocode_runtime_base::test_support::assert_part_contract(
        ToolId::GhSearchRepo,
        &json!({"data":page}),
    );
}
