//! Admission of a row judged whole, against a mocked provider.
use super::*;
use crate::clasify::units::tests::retry::Judging;
use std::time::{Duration, Instant};
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::method};

/// A provider at a mocked endpoint that answers every question it is asked,
/// and a reader judging through it.
fn answering() -> (tokio::runtime::Runtime, MockServer, Judging) {
    let executor = tokio::runtime::Runtime::new().expect("runtime");
    let server = executor.block_on(MockServer::start());
    executor.block_on(
        Mock::given(method("POST"))
            .respond_with(|request: &Request| {
                let body: serde_json::Value = request.body_json().expect("body");
                let answers = body["questions"]
                    .as_object()
                    .expect("questions")
                    .iter()
                    .map(|(id, question)| {
                        let answer = if question["type"] == "choice" {
                            let label = question["criteria"]
                                .as_object()
                                .and_then(|labels| labels.keys().next().cloned())
                                .expect("a label");
                            serde_json::json!({"type":"choice","choice":label,"confidence":1.0,"probabilities":{label.clone():1.0}})
                        } else {
                            serde_json::json!({"type":"noul","noul":0.9})
                        };
                        (id.clone(), answer)
                    })
                    .collect::<serde_json::Map<_, _>>();
                ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "model":"jev-1.14.0","answers":answers,
                    "usage":{"input_tokens":10,"output_tokens":1}
                }))
            })
            .mount(&server),
    );
    let evaluator = Evaluator::new(
        Some(secrecy::SecretString::from(
            crate::judgment::test_identity::unique("admit"),
        )),
        server.uri(),
        crate::judgment::test_identity::unique("jev-admit"),
        octocode_providers::classification::provider(),
        Some(Duration::from_secs(20)),
        3,
        4,
    );
    let reader = Judging {
        evaluator,
        handle: executor.handle().clone(),
    };
    (executor, server, reader)
}

/// A row whose first round fits its `maxRequests` runs, even when a refusal
/// could add requests its cap does not hold (a long-window retry): the cap
/// stops what follows, never the first round. Text larger than the default
/// window's byte bound, before any answer taught what a token costs, is such
/// a row: one request first, a long-window retry only if it is refused.
#[test]
fn a_row_whose_first_round_fits_max_requests_runs() {
    let (executor, server, reader) = answering();
    let window = usize::try_from(
        octocode_providers::classification::provider()
            .defaults()
            .question_window(false),
    )
    .expect("small");
    let content = (0..)
        .map(|line| format!("Entry {line}: the nightly job copied records.\n"))
        .scan(0usize, |size, line| {
            *size += line.len();
            (*size <= window + window / 4).then_some(line)
        })
        .collect::<String>();
    let query = serde_json::json!({
        "operation": "evaluate",
        "maxRequests": 1,
        "content": content,
        "questions": {"ok": {"type": "noul", "instructions": "An entry failed."}}
    });
    let row = super::super::rows::parse_rows(std::slice::from_ref(&query), None)
        .pop()
        .expect("one row");
    let super::super::Input::Judge(target) = &row.input else {
        panic!("a judged row");
    };
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let _enter = executor.handle().enter();
    let gate = reader.evaluator.gate();
    let outcome = evaluate_row(
        &reader.evaluator,
        &crate::judgment::shared::Evaluations::default(),
        &row,
        target,
        &reader,
        &context,
        &gate,
        true,
    );
    let RowOutcome::Judgment { judged, price, .. } = outcome else {
        panic!("the row is judged, not refused");
    };
    assert!(judged.is_ok(), "{judged:?}");
    let price = price.expect("priced");
    assert_eq!(price.planned, 1);
    assert!(
        price.ceiling.is_some_and(|ceiling| ceiling <= 1),
        "{price:?}"
    );
    let sent = executor
        .block_on(server.received_requests())
        .expect("requests")
        .len();
    assert_eq!(sent, 1);
}

/// Measuring a request screens all of it: a row measures once for its plan
/// and for the check that the provider is not known to refuse it.
#[test]
fn a_row_measures_its_request_once() {
    let (executor, server, reader) = answering();
    let query = serde_json::json!({
        "operation": "evaluate",
        "content": "Entry 1: the nightly job copied records.\n",
        "questions": {"ok": {"type": "noul", "instructions": "An entry failed."}}
    });
    let row = super::super::rows::parse_rows(std::slice::from_ref(&query), None)
        .pop()
        .expect("one row");
    let super::super::Input::Judge(target) = &row.input else {
        panic!("a judged row");
    };
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let _enter = executor.handle().enter();
    let gate = reader.evaluator.gate();
    let measured = || crate::judgment::batch::tests::MEASURED.with(std::cell::Cell::get);
    let before = measured();
    let outcome = evaluate_row(
        &reader.evaluator,
        &crate::judgment::shared::Evaluations::default(),
        &row,
        target,
        &reader,
        &context,
        &gate,
        true,
    );
    let RowOutcome::Judgment { judged, .. } = outcome else {
        panic!("the row is judged, not refused");
    };
    assert!(judged.is_ok(), "{judged:?}");
    assert_eq!(
        measured() - before,
        1,
        "one measurement for the plan and the check"
    );
    let sent = executor
        .block_on(server.received_requests())
        .expect("requests")
        .len();
    assert_eq!(sent, 1);
}

#[test]
fn a_cap_reached_after_the_first_round_names_the_actual_confirmation() {
    let query = serde_json::json!({
        "operation":"evaluate","content":"x","maxRequests":1,
        "questions":{"q":{"type":"noul","instructions":"Is it?"}}
    });
    let row = super::super::rows::parse_rows(&[query], None)
        .pop()
        .expect("row");
    for saved in [false, true] {
        let mut error = ClassificationError::new(
            ErrorCode::ClassificationOverBudget,
            "Limit reached.",
            "Narrow the source.",
        );
        offer_ceiling(&row, &mut error, 3, saved);
        let out = super::super::reply::failed(&row, &error, None, saved);
        let hint = out["hints"][0].as_str().expect("recovery");
        assert_eq!(hint.contains("next.confirm"), saved, "{out}");
        assert_eq!(hint.contains("related"), !saved, "{out}");
        assert!(hint.contains("billed"));
        let call = if saved {
            &out["next"]["confirm"]
        } else {
            &out["related"][0]
        };
        assert_eq!(call["input"]["queries"][0]["maxRequests"], 3);
    }
}
