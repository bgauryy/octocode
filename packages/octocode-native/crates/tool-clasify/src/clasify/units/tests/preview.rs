//! A preview states the plan the live row would run, from text it reads
//! locally, and sends nothing.
use super::retry::Judging;
use super::*;
use crate::selection::transient_fake::Transient;
use std::time::{Duration, Instant};

fn row(query: &Value) -> super::super::super::Row {
    super::super::super::rows::parse_rows(std::slice::from_ref(query), None)
        .pop()
        .expect("one row")
}

fn context() -> ExecutionContext {
    ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    }
}

fn previewed(reader: &Judging, query: &Value) -> Value {
    match super::super::super::preview::row(&reader.evaluator, &row(query), reader, &context()) {
        RowOutcome::Preview(out) => out["preview"].clone(),
        _ => panic!("a preview"),
    }
}

#[test]
fn a_content_preview_states_its_plan_and_sends_nothing() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    for per_item in [false, true] {
        let query = json!({
            "operation": "evaluate",
            "each": per_item,
            "content": ["a fine entry", "another entry"],
            "questions": {"keep": {"type": "noul", "instructions": "Is the entry fine?"}}
        });
        let preview = previewed(&reader, &query);
        let planned = preview["requestsPlanned"].as_u64().expect("planned");
        let ceiling = preview["requestsCeiling"].as_u64().expect("ceiling");
        let tokens = preview["inputTokensAtMost"].as_u64().expect("tokens");
        assert!(planned >= 1 && planned <= ceiling, "{preview:#}");
        assert!(tokens > 0, "{preview:#}");
    }
    assert!(provider.bodies().is_empty(), "a preview sends no request");
}

#[test]
fn a_loose_request_cap_does_not_inflate_a_bounded_preview() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let mut query = json!({
        "operation": "evaluate",
        "content": "one short entry",
        "questions": {"keep": {"type": "noul", "instructions": "Is it short?"}}
    });
    let plan = previewed(&reader, &query);
    let ceiling = plan["requestsCeiling"].as_u64().expect("bounded plan");
    assert!((1..40).contains(&ceiling));
    query["maxRequests"] = json!(40);
    let loose = previewed(&reader, &query);
    assert_eq!(loose["requestsCeiling"], ceiling, "{loose:#}");
    query["maxRequests"] = json!(1);
    let tight = previewed(&reader, &query);
    assert_eq!(tight["requestsCeiling"], 1, "{tight:#}");
    assert!(provider.bodies().is_empty(), "previews send no requests");
}

#[test]
fn a_preview_without_captured_text_states_no_plan() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let query = json!({
        "operation": "evaluate",
        "maxRequests": 4,
        "source": {"tool": "ghGetHistoryItem", "query": {"operation": "pullRequest", "owner": "o", "repo": "r", "number": 1}},
        "questions": {"keep": {"type": "noul", "instructions": "Is it fine?"}}
    });
    let preview = previewed(&reader, &query);
    assert!(preview.get("requestsPlanned").is_none(), "{preview:#}");
    assert!(preview.get("inputTokensAtMost").is_none(), "{preview:#}");
    assert_eq!(preview["requestsCeiling"], 4, "{preview:#}");
}
