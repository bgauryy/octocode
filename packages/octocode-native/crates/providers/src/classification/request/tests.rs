use super::BUILT;
use futures_util::StreamExt;
use serde_json::json;
use std::cell::Cell;

/// Split requests are built as a sender takes them: a sender that keeps
/// `cap` requests in flight holds at most `cap` built requests at once,
/// however many questions the evaluation asks.
#[test]
fn split_requests_are_built_as_they_are_sent() {
    let provider = super::super::provider();
    let state = json!({"text": "evidence ".repeat(200)});
    let questions = (0..9)
        .map(|at| json!({"type": "noul", "instructions": format!("Question {at}?")}))
        .collect::<Vec<_>>();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    for cap in [1, 3] {
        let built = || BUILT.with(Cell::get);
        let start = built();
        let (done, peak) = (Cell::new(0_usize), Cell::new(0_usize));
        let singles = provider.build_singles(&state, &questions, "m", &|_| None);
        let sent = runtime.block_on(
            futures_util::stream::iter(singles)
                .map(|request| {
                    peak.set(peak.get().max(built() - start - done.get()));
                    let done = &done;
                    async move {
                        tokio::task::yield_now().await;
                        drop(request);
                        done.set(done.get() + 1);
                    }
                })
                .buffered(cap)
                .count(),
        );
        assert_eq!(sent, questions.len());
        assert!(
            peak.get() <= cap,
            "{} requests held at once with {cap} in flight",
            peak.get()
        );
    }
}
