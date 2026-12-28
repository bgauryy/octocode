use super::*;
use crate::gh_search_repo::walk::Window;
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use std::sync::Arc;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn node(name: &str, archived: bool) -> Value {
    json!({"name":name, "archived":archived, "fork":true, "description":null,
        "pushed_at":"2026-12-10T22:23:33Z", "stargazers_count":19})
}

fn page(rows: Vec<Value>, more: bool) -> Value {
    json!({"viewer":{"login":"v"}, "repositoryOwner":{"__typename":"User","login":"O",
        "any":{"totalCount":5},"kept":{"totalCount":2},
        "public":{"totalCount":3,"nodes":rows,"pageInfo":{"hasNextPage":more,"endCursor":"opaque"}}}})
}

#[test]
fn another_users_public_repositories_never_stand_for_private_ones() {
    let complete = page(
        vec![node("a", true), node("b", false), node("c", false)],
        false,
    );
    let read = |data| decode(data, "o", 0, 3, KeptRepositories::Exclude);
    let batch = read(complete.clone()).expect("another user's public listing");
    assert_eq!(batch.rows[0].full_name, "O/a");
    assert_eq!(batch.rows[0].stargazers_count, Some(19));
    assert_eq!(batch.rows[0].fork, Some(true));
    let row = crate::gh_search_repo::repository_row(batch.rows[0].clone(), &[], &[])
        .expect("published row");
    assert!(row.get("defaultBranch").is_none() && row.get("url").is_none());
    assert_eq!(row["pushedAt"], "2026-12-10T22:23:33Z");
    assert_eq!(row["stars"], 19);
    for (pointer, value) in [
        ("/viewer/login", json!("o")),
        ("/viewer/login", json!("")),
        ("/repositoryOwner/__typename", json!("Organization")),
        ("/repositoryOwner/login", json!("renamed")),
        ("/repositoryOwner/public/pageInfo/hasNextPage", json!(true)),
        ("/repositoryOwner/public/nodes/1", Value::Null),
        ("/repositoryOwner/public/totalCount", json!(4)),
        ("/repositoryOwner/kept/totalCount", json!(4)),
        ("/repositoryOwner/kept/totalCount", json!(1)),
    ] {
        let mut changed = complete.clone();
        *changed.pointer_mut(pointer).expect("field") = value;
        assert!(read(changed).is_none(), "{pointer}");
    }
}

async fn mount(server: &MockServer, after: Value, first: usize, data: Value) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_partial_json(json!({"query":DOCUMENT,"variables":{
            "login":"o","order":{"field":"PUSHED_AT","direction":"DESC"},
            "first":first,"after":after,"archived":false}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data":data})))
        .expect(1)
        .mount(server)
        .await;
}

async fn read_page(
    server: &MockServer,
    context: &RequestContext,
    offset: usize,
) -> Result<Option<Read>, ProviderError> {
    let query: GhSearchRepoQuery =
        serde_json::from_value(json!({"operation":"list","owner":"o","limit":2})).expect("list");
    let mut enough = Window::new(usize::MAX, Some(1), &|_| 1);
    connection(
        &one_shot_provider(server),
        &query,
        "o",
        (offset, 2),
        context,
        &mut enough,
    )
    .await
}

#[tokio::test]
async fn projected_pages_respect_archive_offsets_and_resume_with_the_real_cursor() {
    let server = MockServer::start().await;
    mount(
        &server,
        Value::Null,
        2,
        page(vec![node("archived", true), node("live", false)], true),
    )
    .await;
    mount(
        &server,
        json!("opaque"),
        100,
        page(vec![node("last", false)], false),
    )
    .await;
    let context = default_context();
    let Some(Read::Listing { listing, total }) =
        read_page(&server, &context, 0).await.expect("first")
    else {
        panic!("projection");
    };
    assert_eq!(total, Some(2));
    assert_eq!(listing.filtered, vec![0]);
    assert_eq!(listing.kept[0].place, 1);
    assert!(listing.more);
    let resumed = default_context().resuming(Arc::new(context.evidence()));
    let Some(Read::Listing { listing, total }) =
        read_page(&server, &resumed, 2).await.expect("resume")
    else {
        panic!("projection");
    };
    assert_eq!(total, None);
    assert_eq!(listing.kept[0].place, 2);
    assert_eq!(listing.kept[0].item.full_name, "O/last");
    assert!(!listing.more);
    assert!(
        read_page(&server, &default_context(), 2)
            .await
            .expect("REST continuation")
            .is_none()
    );
}

#[tokio::test]
async fn malformed_first_page_falls_back_but_a_broken_continuation_never_switches_api() {
    let server = MockServer::start().await;
    mount(&server, Value::Null, 2, page(vec![], true)).await;
    assert!(
        read_page(&server, &default_context(), 0)
            .await
            .expect("fallback")
            .is_none()
    );
    let server = MockServer::start().await;
    mount(
        &server,
        Value::Null,
        2,
        page(vec![node("archived", true), node("live", false)], true),
    )
    .await;
    mount(&server, json!("opaque"), 100, page(vec![], false)).await;
    let context = default_context();
    assert!(
        read_page(&server, &context, 0)
            .await
            .expect("first")
            .is_some()
    );
    let resumed = default_context().resuming(Arc::new(context.evidence()));
    assert!(
        matches!(read_page(&server,&resumed,2).await, Err(error) if error.kind==ProviderErrorKind::Decode)
    );
}

#[tokio::test]
async fn custom_api_hosts_keep_the_rest_owner_listing() {
    let server = MockServer::start().await;
    let query: GhSearchRepoQuery =
        serde_json::from_value(json!({"operation":"list","owner":"o"})).expect("list");
    let mut enough = Window::new(usize::MAX, None, &|_| 1);
    assert!(
        read(
            &one_shot_provider(&server),
            &query,
            "o",
            (0, 100),
            &default_context(),
            &mut enough
        )
        .await
        .expect("fallback")
        .is_none()
    );
    assert!(
        server
            .received_requests()
            .await
            .expect("requests")
            .is_empty()
    );
}

#[tokio::test]
async fn graphql_502_timeout_falls_back_on_first_page_and_propagates_on_continuation() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;
    assert!(
        read_page(&server, &default_context(), 0)
            .await
            .expect("first-page 502 falls back to REST")
            .is_none()
    );

    let server = MockServer::start().await;
    mount(
        &server,
        Value::Null,
        2,
        page(vec![node("archived", true), node("live", false)], true),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_partial_json(json!({
            "query": DOCUMENT,
            "variables": {"after": "opaque"}
        })))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&server)
        .await;
    let context = default_context();
    assert!(
        read_page(&server, &context, 0)
            .await
            .expect("first page")
            .is_some()
    );
    let resumed = default_context().resuming(Arc::new(context.evidence()));
    assert!(matches!(
        read_page(&server, &resumed, 2).await,
        Err(error) if error.is_graphql_timeout()
    ));
}
