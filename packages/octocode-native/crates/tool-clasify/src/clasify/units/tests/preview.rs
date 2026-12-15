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
        let notice = preview["redaction"].as_str().unwrap();
        assert!(notice.contains("secret"));
        assert!(
            !notice.contains("unresolved") && !notice.contains("pixels"),
            "{notice}"
        );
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
    let notice = preview["redaction"].as_str().unwrap();
    assert!(
        notice.contains("unresolved") && notice.contains("pixels"),
        "{notice}"
    );
}

/// A source that is fetched only when the call runs has no price to preview:
/// the preview says so and names `maxRequests`, the input that bounds it; a
/// priced preview carries no such note.
#[test]
fn an_unpriced_remote_source_preview_names_what_bounds_its_cost() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let preview_of = |source: Value, max: Option<u64>| {
        let mut query = json!({
            "operation": "evaluate",
            "source": source,
            "questions": {"k": {"type": "noul", "instructions": "Is it fine?"}}
        });
        if let Some(max) = max {
            query["maxRequests"] = json!(max);
        }
        match super::super::super::preview::row(
            &reader.evaluator,
            &row(&query),
            &reader,
            &context(),
        ) {
            RowOutcome::Preview(out) => {
                // The note is a warning of the row; `redaction` says only how
                // selected text is handled.
                let redaction = out["preview"]["redaction"].as_str().unwrap();
                assert!(!redaction.contains("No price"), "{redaction}");
                let warnings = out["warnings"].as_array().expect("a price warning");
                assert_eq!(warnings.len(), 1, "{out:#}");
                warnings[0].as_str().unwrap().to_owned()
            }
            _ => panic!("a preview"),
        }
    };
    for source in [
        json!({"url": "https://example.com/page"}),
        json!({"tool": "ghSearchCode", "query": {"keywords": ["x"], "owner": "o", "repo": "r"}}),
    ] {
        let note = preview_of(source.clone(), None);
        assert!(
            note.contains("No price") && note.contains("maxRequests"),
            "{note}"
        );
        let note = preview_of(source, Some(3));
        assert!(note.contains("at most 3 requests"), "{note}");
    }
    let content = json!({
        "operation": "evaluate", "content": "text",
        "questions": {"k": {"type": "noul", "instructions": "Is it fine?"}}
    });
    let RowOutcome::Preview(priced) =
        super::super::super::preview::row(&reader.evaluator, &row(&content), &reader, &context())
    else {
        panic!("a preview");
    };
    assert!(priced.get("warnings").is_none(), "{priced}");
    assert!(
        !priced["preview"]["redaction"]
            .as_str()
            .unwrap()
            .contains("No price"),
        "{priced}"
    );
}
