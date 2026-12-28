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

#[test]
fn image_asset_preview_warns_about_unpriced_split_and_duplicated_keys() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let preview_warnings = |query: &Value| -> Vec<String> {
        let RowOutcome::Preview(out) =
            super::super::super::preview::row(&reader.evaluator, &row(query), &reader, &context())
        else {
            panic!("a preview");
        };
        out["warnings"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    // Multi-question image preview with asset key repeated in both content and questions:
    // warns on unpriced image split ceiling AND duplicate key embedding.
    let duplicated = json!({
        "operation": "evaluate",
        "maxRequests": 5,
        "content": "Analyze bench.",
        "assets": {
            "bench": {"source": {"tool": "localFetch", "query": {"path": "bench.png"}}}
        },
        "questions": {
            "q1": {"type": "noul", "instructions": "Does bench have a chart?"},
            "q2": {"type": "noul", "instructions": "Does bench have a dark background?"}
        }
    });
    let notes = preview_warnings(&duplicated);
    assert!(
        notes
            .iter()
            .any(|note| note.contains("No price") && note.contains("up to 3 requests")),
        "expected unpriced split warning: {notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|note| note.contains("bench") && note.contains("copy per mention")),
        "expected duplicate asset mention warning: {notes:?}"
    );

    // Clean placement: shared asset key once in content object, questions refer to field name.
    let clean = json!({
        "operation": "evaluate",
        "maxRequests": 5,
        "content": {"chart": "bench_ref"},
        "assets": {
            "bench_ref": {"source": {"tool": "localFetch", "query": {"path": "bench.png"}}}
        },
        "questions": {
            "q1": {"type": "noul", "instructions": "Does `chart` have a chart?"}
        }
    });
    let clean_notes = preview_warnings(&clean);
    assert!(
        clean_notes
            .iter()
            .any(|note| note.contains("No price") && note.contains("at most 5 requests")),
        "expected single-question image unpriced warning: {clean_notes:?}"
    );
    assert!(
        !clean_notes
            .iter()
            .any(|note| note.contains("copy per mention")),
        "unexpected duplicate mention warning for clean placement: {clean_notes:?}"
    );
}

/// A preview priced from a tool's first page says, when the tool has rows
/// past it, that the price is that page's alone, what remains (a count only
/// from an exact total) and what bounds the whole walk; a last page says
/// nothing, its price being the whole row's.
#[test]
fn a_first_page_price_says_it_is_the_first_page_only() {
    use super::super::super::preview::first_page_notice;
    let tool = ToolId::LocalSearch;
    let walked = json!({"next": {"nextPage": {"tool": "localSearch", "input": {"queries": [{}]}}}});
    let note = first_page_notice(tool, &walked, 27, None).expect("a first-page note");
    assert!(note.starts_with("First page only"), "{note}");
    assert!(
        note.contains("27 units") && note.contains("more of localSearch's rows remain"),
        "{note}"
    );
    assert!(note.contains("set maxRequests"), "{note}");
    let counted = json!({"pagination": {"hasMore": true, "total": 57, "offset": 0, "length": 27}});
    let note = first_page_notice(tool, &counted, 27, Some(5)).expect("a first-page note");
    assert!(
        note.contains(&format!("{} of localSearch's rows remain", 57 - 27)),
        "{note}"
    );
    assert!(note.contains("at most 5 requests"), "{note}");
    for last in [json!({}), json!({"pagination": {"hasMore": false}})] {
        assert!(first_page_notice(tool, &last, 27, None).is_none(), "{last}");
    }
}

/// Each hit's window rides inside every question that asks of it: a
/// preview of several questions over hits says the windows bill once per
/// question; one question needs no such note.
#[test]
fn a_hits_preview_of_several_questions_says_windows_bill_per_question() {
    use super::super::super::preview::hit_windows_notice;
    assert!(hit_windows_notice(1).is_none());
    for questions in [2_usize, 6] {
        let note = hit_windows_notice(questions).expect("a note");
        assert!(
            note.contains(&format!("each window {questions} times")),
            "{note}"
        );
    }
}

/// A cap below the first round runs nothing, and only a preview can say so
/// before the call: it names the cap, what the first round needs, and the
/// cap that runs it. At that cap the row says nothing and holds to it.
#[test]
fn a_preview_says_when_its_cap_is_below_the_first_round() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(1),
        handle: provider.executor.handle().clone(),
    };
    let items = (1..=600)
        .map(|item| format!("Entry {item}: the nightly job copied {item} records of the store."))
        .collect::<Vec<_>>();
    let previewed = |max: Option<u64>| {
        let mut query = json!({
            "operation": "evaluate",
            "content": items,
            "each": true,
            "questions": {"k": {"type": "noul", "instructions": "Names a copy."}}
        });
        if let Some(max) = max {
            query["maxRequests"] = json!(max);
        }
        let evaluator = &reader.evaluator;
        match super::super::super::preview::row(evaluator, &row(&query), &reader, &context()) {
            RowOutcome::Preview(out) => out,
            _ => panic!("a preview"),
        }
    };
    let planned = previewed(None)["preview"]["requestsPlanned"]
        .as_u64()
        .expect("content is priced");
    assert!(planned > 1, "the items span requests");
    let short = previewed(Some(planned - 1));
    let warnings = short["warnings"].as_array().expect("a note");
    assert_eq!(warnings.len(), 1, "{short:#}");
    let note = warnings[0].as_str().expect("text");
    assert!(
        note.contains(&format!("maxRequests {}", planned - 1))
            && note.contains(&format!("{planned} runs it")),
        "{note}"
    );
    let fits = previewed(Some(planned));
    assert!(fits.get("warnings").is_none(), "{fits:#}");
    assert_eq!(fits["preview"]["requestsCeiling"], planned, "{fits:#}");
    assert!(provider.bodies().is_empty(), "a preview sends nothing");
}
