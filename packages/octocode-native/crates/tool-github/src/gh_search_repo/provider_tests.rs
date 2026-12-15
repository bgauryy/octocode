//! Provider-backed ghSearchRepo tests: typed filters, archived disclosure,
//! and row facts.
use super::{GhSearchRepoQuery, execute};
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use octocode_runtime_base::response::result::ToolData;
use octocode_test_support::mock_http::mount_json;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn run(server: &MockServer, query: Value) -> ToolData {
    let provider = one_shot_provider(server);
    let query: GhSearchRepoQuery = serde_json::from_value(query).expect("query");
    let context = default_context();
    execute(&provider, &query, &context, None)
        .await
        .expect("search")
}

fn repo_item(name: &str, archived: bool) -> Value {
    json!({
        "full_name": format!("o/{name}"), "name": name,
        "html_url": "https://x", "default_branch": "main",
        "archived": archived
    })
}

/// A page's repository rows as the objects they spell: each line read back
/// ([`super::lines`]), so tests assert facts, not spellings.
fn listed(data: &Value) -> Value {
    Value::Array(crate::gh_search_repo::lines::rows(data))
}

fn page(items: Vec<Value>) -> Value {
    json!({"total_count": items.len(), "incomplete_results": false, "items": items})
}

/// GitHub's GraphQL match counts: each aliased search of a request by the
/// count `0` gives its query string.
struct MatchCounts(fn(&str) -> usize);

impl wiremock::Respond for MatchCounts {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).expect("GraphQL body");
        let counts = body["variables"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, terms)| {
                let count = (self.0)(terms.as_str().expect("a search"));
                (
                    format!("p{}", &name[1..]),
                    json!({ "repositoryCount": count }),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        ResponseTemplate::new(200).set_body_json(json!({ "data": counts }))
    }
}

async fn mount_counts(server: &MockServer, count: fn(&str) -> usize) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(MatchCounts(count))
        .mount(server)
        .await;
}

/// The paths `server` was asked, in order.
async fn asked(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect()
}

mod backed;
mod keywords;
mod language;
mod lines;
mod owner_listing;
mod owner_route;
mod pages;
mod rows;
mod search;

#[tokio::test]
async fn uncertain_evidence_never_becomes_an_owner_total() {
    use super::counts::owner_repositories;
    use octocode_contract_types::KeptRepositories;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data":{"viewer":null,"repositoryOwner":{
                "__typename":"User","any":{"totalCount":8},"public":{"totalCount":3}
            }},
            "errors":[{"message":"Viewer unavailable","path":["viewer","login"]}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let count = owner_repositories(
        &one_shot_provider(&server),
        "o",
        KeptRepositories::Include,
        &default_context(),
    )
    .await
    .expect("optional count");
    assert_eq!(count, None);
}

#[tokio::test]
async fn uncertain_evidence_keeps_only_unaffected_search_counts() {
    use super::counts::search_counts;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data":{"p0":{"repositoryCount":0},"p1":{"repositoryCount":7}},
            "errors":[{"message":"Partial search","path":["p0","repositoryCount"]}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let counts = search_counts(
        &one_shot_provider(&server),
        vec!["foo".into(), "bar".into()],
        &default_context(),
    )
    .await
    .expect("optional counts");
    assert_eq!(counts, [None, Some(7)]);
}
