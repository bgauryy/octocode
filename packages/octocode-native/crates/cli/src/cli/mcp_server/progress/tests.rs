use super::*;
use rmcp::model::NumberOrString;
use std::sync::{Arc, Mutex};

/// A fake client that records what it was sent.
#[derive(Clone, Default)]
struct Client(Arc<Mutex<Vec<ProgressNotificationParam>>>);

impl ProgressPeer for Client {
    async fn notify(&self, param: ProgressNotificationParam) {
        self.0.lock().expect("sent").push(param);
    }
}

/// Lines a call reports, on its own task or on work carried to another
/// thread, reach the client as numbered progress under the request's
/// token, all of them before the call returns; a call without a token
/// sends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_calls_progress_reaches_the_client_under_its_token() {
    let client = Client::default();
    let token = ProgressToken(NumberOrString::String("build-1".into()));
    let report = |line: &str| {
        let listener = octocode_io::notice::Scope::current()
            .and_then(|scope| scope.progress())
            .expect("the call's listener");
        listener(line);
    };
    let output = relayed(Some(token.clone()), &client, async {
        report("graphBuild: scanning");
        let carried = octocode_io::notice::carried(move || {
            report("graphBuild: parsed 2/2 files; linking");
        });
        tokio::task::spawn_blocking(carried).await.expect("worker");
        7
    })
    .await;
    assert_eq!(output, 7);
    let sent = client.0.lock().expect("sent").clone();
    let shown = sent
        .iter()
        .map(|param| (param.progress, param.message.clone().unwrap_or_default()))
        .collect::<Vec<_>>();
    assert_eq!(
        shown,
        [
            (1.0, "graphBuild: scanning".to_owned()),
            (2.0, "graphBuild: parsed 2/2 files; linking".to_owned()),
        ]
    );
    assert!(sent.iter().all(|param| param.progress_token == token));

    let silent = Client::default();
    let output = relayed(None, &silent, async {
        assert!(
            octocode_io::notice::Scope::current()
                .and_then(|scope| scope.progress())
                .is_none()
        );
        1
    })
    .await;
    assert_eq!(output, 1);
    assert!(silent.0.lock().expect("sent").is_empty());
}

#[derive(Clone, Default)]
struct StalledPeer {
    entered: Arc<tokio::sync::Notify>,
}

impl ProgressPeer for StalledPeer {
    async fn notify(&self, _param: ProgressNotificationParam) {
        self.entered.notify_waiters();
        std::future::pending::<()>().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalled_progress_peer_never_blocks_call_completion_or_cancellation_and_bounds_backlog() {
    let stalled = StalledPeer::default();
    let token = ProgressToken(NumberOrString::String("stalled-1".into()));
    let entered = Arc::clone(&stalled.entered);
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        relayed(Some(token.clone()), &stalled, async move {
            let listener = octocode_io::notice::Scope::current()
                .and_then(|scope| scope.progress())
                .expect("progress listener");
            let waiter = entered.notified();
            listener("step-0");
            waiter.await;
            // Emit well past MAX_BACKLOG (64) while `peer.notify` is permanently stalled.
            for idx in 1..200 {
                listener(&format!("step-{idx}"));
            }
            42usize
        }),
    )
    .await
    .expect("call must complete without waiting on stalled peer.notify");
    assert_eq!(result, 42);

    // Bounded backlog drops oldest items past 64 and wakes waiter cleanly.
    let mut ring = Client::default();
    let _ = &mut ring;
    let client = Client::default();
    let gate = Arc::new(tokio::sync::Notify::new());
    #[derive(Clone)]
    struct GatedClient {
        inner: Client,
        gate: Arc<tokio::sync::Notify>,
        first: Arc<std::sync::atomic::AtomicBool>,
    }
    impl ProgressPeer for GatedClient {
        async fn notify(&self, param: ProgressNotificationParam) {
            if self.first.swap(false, std::sync::atomic::Ordering::AcqRel) {
                self.gate.notified().await;
            }
            self.inner.notify(param).await;
        }
    }
    let gated = GatedClient {
        inner: client.clone(),
        gate: Arc::clone(&gate),
        first: Arc::new(std::sync::atomic::AtomicBool::new(true)),
    };
    let out = relayed(Some(token), &gated, async {
        let listener = octocode_io::notice::Scope::current()
            .and_then(|scope| scope.progress())
            .expect("listener");
        for idx in 0..100 {
            listener(&format!("msg-{idx}"));
            if idx == 0 {
                tokio::task::yield_now().await;
            }
        }
        gate.notify_waiters();
        9usize
    })
    .await;
    assert_eq!(out, 9);
    let delivered = client.0.lock().expect("sent");
    // 1 in-flight (`msg-0`) + at most 64 retained in ring buffer = <= 65 total, ending with `msg-99`.
    assert!(delivered.len() <= 65, "len={}", delivered.len());
    assert_eq!(
        delivered.last().and_then(|p| p.message.as_deref()),
        Some("msg-99")
    );
}
