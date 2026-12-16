//! A runtime that asks for its request counts reads what went on the wire
//! and what a saved answer served instead.
use super::proven_commits::read;
use super::*;
use octocode_io::stats::{RequestStats, StatsSnapshot};

#[tokio::test]
async fn a_repeat_of_a_pinned_read_counts_as_reused_and_sends_nothing() {
    let server = MockServer::start().await;
    let sha = "d".repeat(40);
    Mock::given(path(format!("/api/v3/repos/a/b/git/blobs/{sha}")))
        .respond_with(ResponseTemplate::new(200).set_body_string("{\"content\":\"\"}"))
        .mount(&server)
        .await;
    let endpoint = mock_endpoint(&server);
    let mut transport = anonymous_transport(&endpoint);
    transport.set_saved_answers(Some(Arc::new(Memory::default())));
    let stats = Arc::new(RequestStats::default());
    let mut context = request("t");
    context.budget = context.budget.clone().with_stats(stats.clone());
    let spec = read(&endpoint, &["git", "blobs", &sha]);

    transport.execute(spec.clone(), &context).await.unwrap();
    assert_eq!(
        stats.snapshot(),
        StatsSnapshot {
            requests: 1,
            reused: 0
        }
    );
    transport.execute(spec, &context).await.unwrap();
    assert_eq!(
        stats.snapshot(),
        StatsSnapshot {
            requests: 1,
            reused: 1
        }
    );
    assert_eq!(
        requests(&server).await.len(),
        stats.snapshot().requests as usize,
        "the counter is what the server saw"
    );
}
