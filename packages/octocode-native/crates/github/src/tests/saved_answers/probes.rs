//! Whether a saved answer would serve is decided from the store's probe: the
//! question loads no body, a body over the request's limit is asked for
//! again, and only a read that serves the answer loads it.
use super::proven_commits::read;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A store that probes as a disk store does (the answer without its body,
/// its length as set) and counts its loads and probes.
#[derive(Default)]
struct Counting {
    memory: Memory,
    loads: AtomicUsize,
    probes: AtomicUsize,
    length: Mutex<Option<usize>>,
}

impl SavedAnswers for Counting {
    fn load(&self, scope: &str, request: &str) -> Option<SavedAnswer> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.memory.load(scope, request)
    }
    fn probe(&self, scope: &str, request: &str) -> Option<(SavedAnswer, Option<usize>)> {
        self.probes.fetch_add(1, Ordering::SeqCst);
        let mut saved = self.memory.load(scope, request)?;
        saved.answer.body = AnswerBody::default();
        Some((saved, *self.length.lock().unwrap()))
    }
    fn save(&self, scope: &str, request: &str, saved: SavedAnswer) {
        self.memory.save(scope, request, saved);
    }
    fn forget(&self, scope: &str, request: &str) {
        self.memory.forget(scope, request);
    }
}

#[tokio::test]
async fn a_saved_answer_is_probed_to_decide_and_loaded_only_to_serve() {
    let server = MockServer::start().await;
    let sha = "c".repeat(40);
    Mock::given(path(format!("/api/v3/repos/a/b/git/blobs/{sha}")))
        .respond_with(ResponseTemplate::new(200).set_body_string("{\"content\":\"\"}"))
        .mount(&server)
        .await;
    let endpoint = mock_endpoint(&server);
    let mut transport = anonymous_transport(&endpoint);
    let store = Arc::new(Counting::default());
    transport.set_saved_answers(Some(store.clone()));
    let spec = read(&endpoint, &["git", "blobs", &sha]);
    let context = request("t");
    let first = transport.execute(spec.clone(), &context).await.unwrap();
    let loads = store.loads.load(Ordering::SeqCst);
    let probes = store.probes.load(Ordering::SeqCst);

    assert!(transport.answers_unasked(&spec, &context), "a pinned blob");
    assert_eq!(
        store.loads.load(Ordering::SeqCst),
        loads,
        "the question loads nothing"
    );
    assert_eq!(store.probes.load(Ordering::SeqCst), probes + 1);

    *store.length.lock().unwrap() = Some(context.budget.max_body_bytes + 1);
    assert!(
        !transport.answers_unasked(&spec, &context),
        "a body over the request's limit is asked for"
    );
    *store.length.lock().unwrap() = Some(context.budget.max_body_bytes);
    assert!(transport.answers_unasked(&spec, &context));

    let again = transport.execute(spec, &context).await.unwrap();
    assert_eq!(again.body, first.body);
    assert_eq!(requests(&server).await.len(), 1, "served unasked");
    assert!(store.loads.load(Ordering::SeqCst) > loads, "serving loads");
}

#[tokio::test]
async fn filtered_count_probe_reuses_only_the_matching_one_row_read() {
    let server = MockServer::start().await;
    Mock::given(path("/api/v3/repos/a/b/commits"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("cache-control", "max-age=60")
                .set_body_json(serde_json::json!([{"sha":"abc"}])),
        )
        .mount(&server)
        .await;
    let (transport, _, _) = keeping(&server);
    let mut list = CommitListRequest {
        owner: "a".into(),
        repo: "b".into(),
        branch: Some("topic/one".into()),
        path: Some("src/lib.rs".into()),
        author: None,
        since: None,
        until: None,
        page: 1,
        per_page: 1,
    };
    transport
        .list_commits_by_committer(&list, None, &request("t"))
        .await
        .unwrap();
    list.per_page = 20;
    let probe = |list: &CommitListRequest| transport.commit_list_spec(list, None).unwrap().url;
    assert_eq!(
        transport
            .list_size(&probe(&list), &request("t"), "commits")
            .await
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        requests(&server).await.len(),
        1,
        "fresh one-row read supplies count"
    );
    list.path = Some("src/main.rs".into());
    transport
        .list_size(&probe(&list), &request("t"), "commits")
        .await
        .unwrap();
    transport
        .list_size(&probe(&list), &request("other"), "commits")
        .await
        .unwrap();
    assert_eq!(requests(&server).await.len(), 3);
}
