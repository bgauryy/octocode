//! ghSearchRepo against the mock server: picked rows, owner listings, leads.
use super::listed;
use super::{asked, mount_counts};
use crate::test_support::backed::run_repo as run;
use crate::test_support::backed::*;
use octocode_test_support::json_fixture;
use octocode_test_support::mock_http::mount_json;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod listing;

#[tokio::test]
async fn picked_rows_keep_the_repository_id() {
    let server = MockServer::builder().start().await;
    let mut item = repo_item("r", false);
    item["stargazers_count"] = json!(0);
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        json!({
            "total_count":1,"incomplete_results":false,"items":[item]
        }),
    )
    .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "keywords": ["x"],
                "fields": ["stars"]
            }"#,
        ),
    )
    .await
    .expect("search");
    assert_eq!(
        listed(&out.data)[0]
            .as_object()
            .map(|row| row.keys().cloned().collect::<Vec<_>>()),
        Some(vec![
            "owner".to_owned(),
            "repo".to_owned(),
            "stars".to_owned()
        ]),
        "{}",
        out.data
    );
    // An answered page carries no call: each row states the owner and repo
    // every next tool takes.
    assert!(out.data.get("related").is_none(), "{}", out.data);
}

/// A `fields` pick of `archived` states `false` on an active repository,
/// and the published row passes the output contract (it is not withheld).
#[tokio::test]
async fn an_archived_pick_on_an_active_repository_passes_the_output_contract() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        json!({
            "total_count":2,"incomplete_results":false,
            "items":[repo_item("active", false), repo_item("old", true)]
        }),
    )
    .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "keywords": ["x"],
                "filters": {"archive": "include"},
                "fields": ["archived", "defaultBranch"]
            }"#,
        ),
    )
    .await
    .expect("search");
    let archived_listed = listed(&out.data);
    let archived = archived_listed
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["archived"].clone())
        .collect::<Vec<_>>();
    assert_eq!(archived, [json!(false), json!(true)], "{}", out.data);
    let served = json!({"results": [{"index": 0, "data": out.data}]});
    octocode_runtime_base::test_support::checks::assert_output_contract("ghSearchRepo", &served);
}

/// ghSearchRepo rows carry decision facts only, topics
/// favor the query, and pagination does not restate next.nextPage.
#[tokio::test]
async fn repository_rows_are_compact_and_paging_is_not_duplicated() {
    let server = MockServer::builder().start().await;
    let topics = (0..20)
        .map(|n| format!("t{n}"))
        .chain(["http-client".into()])
        .collect::<Vec<String>>();
    let long = "x".repeat(300);
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":75,"incomplete_results":false,"items":[{
                "full_name":"httpie/cli","name":"cli","html_url":"h","default_branch":"master",
                "stargazers_count":38602,"forks_count":4012,"language":"Python",
                "license":{"spdx_id":"BSD-3-Clause"},"description":long,
                "topics":topics,"pushed_at":"2024-12-17T00:00:00Z",
                "created_at":"2012-02-25T00:00:00Z","updated_at":"2026-10-01T00:00:00Z"
            }]
        })))
        .mount(&server)
        .await;
    // Past its first page the index serves nothing: the results end there,
    // whatever GitHub's count.
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 75, "incomplete_results": false, "items": []
        })))
        .mount(&server)
        .await;
    let query = json_fixture(r#"{"operation": "search", "keywords": ["http client"], "limit": 1}"#);
    let out = run(&server, query.clone()).await.expect("search");
    let row_listed = listed(&out.data);
    let row = &row_listed[0];
    // Topics are opt-in through `fields`: a page of rows leaves them out.
    assert!(row.get("topics").is_none(), "{row}");
    let default_row = row.clone();
    let with = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "keywords": ["http client"],
                "fields": ["topics"]
            }"#,
        ),
    )
    .await
    .expect("search");
    let picked_listed = listed(&with.data);
    let picked = &picked_listed[0];
    assert_eq!(default_row["repo"], "cli", "{default_row}");
    assert_eq!(default_row["owner"], "httpie", "{default_row}");
    assert_eq!(default_row["stars"], 38602);
    // Dates, language, license and forks are a `fields` pick too.
    assert!(default_row.get("pushedAt").is_none(), "{default_row}");
    let row = &default_row;
    // Every topic and the whole description stay: nothing reaches a
    // cut remainder, so a row never shortens them.
    let shown = picked["topics"].as_array().expect("topics");
    assert_eq!(shown.len(), 21, "{picked}");
    assert_eq!(
        shown[0], "http-client",
        "query-matching topics come first: {picked}"
    );
    assert_eq!(row["description"], long.as_str(), "{row}");
    assert!(row.get("topicCount").is_none(), "{row}");
    // Forks and the dates are a `fields` pick: a default row leaves them out.
    for field in ["forks", "updatedAt", "createdAt"] {
        assert!(row.get(field).is_none(), "{row}");
    }

    assert_eq!(
        out.data["next"]["nextPage"]["input"]["queries"][0]["rowOffset"],
        1
    );

    let facts = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "keywords": ["http client"],
                "fields": ["forks", "createdAt"]
            }"#,
        ),
    )
    .await
    .expect("search");
    let row_listed = listed(&facts.data);
    let row = &row_listed[0];
    assert_eq!(row["forks"], 4012, "{row}");
    assert_eq!(row["createdAt"], "2012-02-25T00:00:00Z");
}

/// ghSearchRepo: `qualifiers` alone is a search, not an owner
/// listing, and reaches GitHub as normalized qualifiers.
#[tokio::test]
async fn qualifiers_reach_the_search_query() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(query_param(
            "q",
            octocode_github::canonical_terms(
                "user:o fork:true forks:>=51 good-first-issues:>=3 archived:false",
            ),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":1,"incomplete_results":false,"items":[repo_item("r", false)]
        })))
        .mount(&server)
        .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "owner": "o",
                "filters": {"forks": {"min": 51}, "goodFirstIssueCount": {"min": 3}}
            }"#,
        ),
    )
    .await
    .expect("qualified search");
    assert_eq!(listed(&out.data)[0]["repo"], "r", "{}", out.data);
    assert!(out.data.get("order").is_none(), "a search, not a listing");
}

/// An answered search leads nowhere (its rows name the repositories), and an
/// empty filtered one to the same keywords without the filter.
#[tokio::test]
async fn repositories_lead_nowhere_and_an_empty_search_broadens() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/repositories"))
        .and(wiremock::matchers::query_param_contains(
            "q",
            "language:rust",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"total_count": 0, "incomplete_results": false, "items": []}"#,
        )))
        .mount(&server)
        .await;
    mount_json(
        &server,
        "/api/v3/search/repositories",
        200,
        json!({
            "total_count":1,"incomplete_results":false,"items":[repo_item("top", false)]
        }),
    )
    .await;
    let out = run(
        &server,
        json_fixture(r#"{"operation": "search", "keywords": ["needle"]}"#),
    )
    .await
    .expect("search");
    // An answered page leads nowhere: its rows name the repositories.
    assert!(out.data["next"].get("searchCode").is_none(), "{}", out.data);
    assert!(out.data.get("related").is_none(), "{}", out.data);
    let empty = run(
        &server,
        json_fixture(
            r#"{
                "operation": "search",
                "keywords": ["needle"],
                "filters": {"language": "rust"}
            }"#,
        ),
    )
    .await
    .expect("search");
    assert_eq!(empty.status, Some("empty"));
    let broader = octocode_runtime_base::test_support::checks::related_call(
        &empty.data,
        "ghSearchRepo",
        |_| true,
    );
    assert_eq!(broader["tool"], "ghSearchRepo", "{}", empty.data);
    assert!(
        broader["input"]["queries"]
            .as_array()
            .expect("queries")
            .contains(&json_fixture(
                r#"{"keywords": ["needle"], "operation": "search"}"#
            )),
        "{}",
        empty.data
    );
}

/// An empty search asks GitHub once what its wider searches match and leads
/// to those that match something: the archived repository of that name, the
/// phrase's words apart. With none left it says so and leads nowhere, and
/// without counts it offers each.
#[tokio::test]
async fn an_empty_search_leads_to_the_wider_searches_that_match() {
    let empty_search = async |count: Option<fn(&str) -> usize>, query: serde_json::Value| {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/search/repositories",
            200,
            json_fixture(r#"{"total_count": 0, "incomplete_results": false, "items": []}"#),
        )
        .await;
        if let Some(count) = count {
            mount_counts(&server, count).await;
        }
        let out = run(&server, query).await.expect("search");
        assert_eq!(out.status, Some("empty"), "{}", out.data);
        let asked = asked(&server).await;
        assert_eq!(asked.len(), 2, "one search, one count: {asked:?}");
        out.data
    };
    let related = |data: &serde_json::Value| {
        octocode_runtime_base::test_support::checks::related_call(data, "ghSearchRepo", |_| true)
            ["input"]["queries"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let archived = empty_search(
        Some(|terms| usize::from(!terms.contains("archived:false"))),
        json!({"operation": "search", "owner": "o", "keywords": ["old name"]}),
    )
    .await;
    let queries = related(&archived);
    assert_eq!(queries.len(), 1, "{archived}");
    assert_eq!(queries[0]["filters"], json!({"archive": "include"}));
    assert_eq!(queries[0]["keywords"], json!(["old name"]));
    assert!(
        archived["hints"].to_string().contains("(1 match)"),
        "{archived}"
    );
    let apart = empty_search(
        Some(|terms| if terms.contains('"') { 0 } else { 12 }),
        json!({"operation": "search", "keywords": ["zzqq yyrr"]}),
    )
    .await;
    let queries = related(&apart);
    assert_eq!(queries.len(), 1, "{apart}");
    assert_eq!(queries[0]["keywords"], json!(["zzqq", "yyrr"]), "{apart}");
    let nowhere = empty_search(
        Some(|_| 0),
        json!({"operation": "search", "keywords": ["zzqq"]}),
    )
    .await;
    assert!(nowhere.get("related").is_none(), "{nowhere}");
    assert!(
        nowhere["hints"].to_string().contains("try other words"),
        "{nowhere}"
    );
    let uncounted = empty_search(
        None,
        json!({"operation": "search", "keywords": ["zzqq yyrr"], "matchIn": ["name"]}),
    )
    .await;
    assert_eq!(related(&uncounted).len(), 3, "{uncounted}");
}
