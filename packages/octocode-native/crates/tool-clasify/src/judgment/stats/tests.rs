//! The runtime's classification counters (`--stats`) count what the
//! provider was sent and what an identical earlier evaluation answered.
use crate::judgment::shared::Evaluations;
use crate::judgment::{EvaluationInput, LongContext};
use crate::selection::transient_fake::Transient;
use octocode_io::stats::RequestStats;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Each provider request an evaluation sends is counted sent, as its usage
/// bills it; an identical evaluation answered from the first one is counted
/// reused and sends nothing.
#[test]
fn the_counters_count_each_request_sent_and_each_evaluation_reused() {
    let provider = Transient::start();
    let stats = Arc::new(RequestStats::default());
    let evaluator = provider.evaluator(1).with_stats(Arc::clone(&stats));
    let questions = [json!({"type": "noul", "instructions": "Is it fine?"})];
    let ask = |state: Value| {
        let evaluator = evaluator.clone();
        let questions = questions.clone();
        provider.executor.block_on(async move {
            let budget = evaluator.budget(
                Instant::now() + Duration::from_secs(20),
                octocode_io::cancellation::Cancellation::new(),
            );
            let gate = evaluator.gate();
            let input = EvaluationInput {
                state: &state,
                questions: &questions,
                assets: None,
                long_context: LongContext::Never,
                companions: 0,
                cap: None,
            };
            evaluator
                .evaluate_once(&Evaluations::default(), input, None, &budget, &gate)
                .await
                .0
                .expect("an answer")
        })
    };
    let first = ask(json!("one entry"));
    let sent = stats.snapshot();
    assert_eq!(sent.requests, first.provider_calls, "{sent:?}");
    assert_eq!(sent.reused, 0, "{sent:?}");
    let again = ask(json!("one entry"));
    assert_eq!(again.provider_calls, 0);
    let after = stats.snapshot();
    assert_eq!(
        after.requests, sent.requests,
        "a reuse sends nothing: {after:?}"
    );
    assert_eq!(after.reused, 1, "{after:?}");
    assert_eq!(
        provider.bodies().len(),
        usize::try_from(after.requests).expect("a count"),
        "the counter is what the provider received"
    );
}
