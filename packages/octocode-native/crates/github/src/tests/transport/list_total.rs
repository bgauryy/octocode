//! A REST list's first page states the list's exact size: the size read
//! (the same list one row per page) goes out beside the page, not after it.
use super::*;

/// The commit list of `a/b`, `per_page` rows to a page.
fn commits(per_page: usize) -> CommitListRequest {
    CommitListRequest {
        owner: "a".to_owned(),
        repo: "b".to_owned(),
        branch: None,
        path: None,
        author: None,
        since: None,
        until: None,
        page: 1,
        per_page,
    }
}

/// `rows` commits answered as GitHub lists them: `per_page` to a page,
/// `Link` naming the next and last pages.
fn listed(server: &MockServer, rows: usize, per_page: usize) -> ResponseTemplate {
    let last = rows.div_ceil(per_page);
    let route = |page: usize| {
        format!(
            "<{}/api/v3/repos/a/b/commits?page={page}&per_page={per_page}>",
            server.uri()
        )
    };
    let items = (0..rows.min(per_page))
        .map(|row| serde_json::json!({"sha": format!("{row:040x}")}))
        .collect::<Vec<_>>();
    let template = ResponseTemplate::new(200).set_body_json(items);
    if last > 1 {
        template.insert_header(
            "link",
            format!("{}; rel=\"next\", {}; rel=\"last\"", route(2), route(last)),
        )
    } else {
        template
    }
}

async fn mount_list(server: &MockServer, rows: usize, per_page: usize, page: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits"))
        .and(query_param("per_page", per_page.to_string()))
        .respond_with(page)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits"))
        .and(query_param("per_page", "1"))
        .respond_with(listed(server, rows, 1))
        .mount(server)
        .await;
}

/// A first page of several states the size the one-row read links as its
/// last page; a first page that is the whole list states its own rows.
#[tokio::test]
async fn a_first_page_states_its_lists_size() {
    for (rows, per_page) in [(25, 10), (4, 10)] {
        let server = MockServer::builder().start().await;
        mount_list(&server, rows, per_page, listed(&server, rows, per_page)).await;
        let endpoint = mock_endpoint(&server);
        let page = anonymous_transport(&endpoint)
            .list_commits_by_committer(
                &commits(per_page),
                None,
                &RequestContext::with_timeout(Duration::from_secs(5), 1 << 20),
            )
            .await
            .expect("page");
        assert_eq!(page.list_total, Some(rows), "{rows} rows");
        assert_eq!(page.items.len(), rows.min(per_page));
    }
}

/// The size read is sent while the first page is still at the server: the
/// two cost one round trip, not two.
#[tokio::test]
async fn the_size_read_goes_out_beside_the_first_page() {
    // The page's answer outlasts the request's timeout: only a size read
    // sent beside it arrives before the read gives up.
    const HELD: Duration = Duration::from_secs(60);
    let server = MockServer::builder().start().await;
    let arrived = Arc::new(tokio::sync::Notify::new());
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits"))
        .and(query_param("per_page", "1"))
        .respond_with(Delayed {
            arrived: Some(Arc::clone(&arrived)),
            ..Delayed::new(Duration::ZERO, listed(&server, 25, 1))
        })
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits"))
        .and(query_param("per_page", "10"))
        .respond_with(Delayed::new(HELD, listed(&server, 25, 10)))
        .mount(&server)
        .await;
    let endpoint = mock_endpoint(&server);
    let transport = anonymous_transport(&endpoint);
    let context = RequestContext::with_timeout(Duration::from_secs(10), 1 << 20);
    let request = commits(10);
    tokio::select! {
        () = arrived.notified() => {}
        page = transport.list_commits_by_committer(&request, None, &context) => {
            panic!("the first page ended before its size was asked: {page:?}");
        }
    }
}

/// A first page of one row per page is the size read's own shape: its
/// `Link` names the last page, which is the list's size, so no second
/// request goes out.
#[tokio::test]
async fn a_one_row_first_page_states_its_size_without_a_size_read() {
    let server = MockServer::builder().start().await;
    let rows = 25;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits"))
        .and(query_param("per_page", "1"))
        .respond_with(listed(&server, rows, 1))
        .expect(1)
        .mount(&server)
        .await;
    let endpoint = mock_endpoint(&server);
    let page = anonymous_transport(&endpoint)
        .list_commits_by_committer(
            &commits(1),
            None,
            &RequestContext::with_timeout(Duration::from_secs(5), 1 << 20),
        )
        .await
        .expect("page");
    assert_eq!(page.list_total, Some(rows));
    assert_eq!(page.items.len(), 1);
    let sent = server.received_requests().await.expect("requests").len();
    assert_eq!(sent, 1, "one request answers page and size");
}
