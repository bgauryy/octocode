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

/// `count` resources of `text(index)`, each prepared as a localFetch
/// source's capture is, under one `evaluate` row capped at `max`.
fn prepared_resources(
    reader: &Judging,
    count: usize,
    max: u64,
    text: impl Fn(usize) -> String,
) -> (Row, Vec<Prepared>) {
    let paths: Vec<String> = (0..count).map(|index| format!("src/r{index}.rs")).collect();
    let resources = paths
        .iter()
        .map(|path| {
            (
                path.clone(),
                serde_json::json!({"tool":"localFetch","query":{"path":path}}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let query = serde_json::json!({
        "operation": "evaluate",
        "maxRequests": max,
        "resources": resources,
        "predicates": ["The value is propagated to the caller."]
    });
    let row = super::super::rows::parse_rows(std::slice::from_ref(&query), None)
        .pop()
        .expect("one row");
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let prepared = paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let text = text(index);
            let source = serde_json::json!({"tool":"localFetch","query":{"path":path}});
            let captured = Captured {
                state: serde_json::Value::Null,
                read: source_capture::read_lead(
                    octocode_runtime_base::id::ToolId::LocalFetch,
                    &serde_json::json!({"path": path}),
                    Some(&"a1".repeat(32)),
                ),
                read_chars: text.chars().count(),
                read_pages: false,
                source: None,
                pin: None,
            };
            let state = serde_json::json!({"source": {"path": path}, "text": text});
            let prepared = prepare_with_state(
                &row,
                &Target::Source(source),
                reader,
                &context,
                Ok((state, Some(Box::new(captured)))),
            )
            .unwrap_or_else(|_| panic!("{path} prepared"));
            assert!(prepared.scouted.is_some(), "{path} is judged in units");
            prepared
        })
        .collect();
    (row, prepared)
}

/// Many small resources (measured: 37 ranges of a few call sites each,
/// `maxRequests` 4) share requests: the row plans what their units need
/// packed and is admitted, where one request per resource was refused.
#[test]
fn small_resources_are_packed_and_admitted_under_max_requests() {
    let (_executor, _server, reader) = answering();
    let (row, prepared) = prepared_resources(&reader, 37, 4, |index| {
        format!(
            "fn caller{index}() -> Result<(), Error> {{\n    let value = run()?;\n    Ok(value)\n}}\n"
        )
    });
    let refs: Vec<&Prepared> = prepared.iter().collect();
    let each: u64 = refs
        .iter()
        .map(|prepared| prepared.plan(&reader.evaluator, &row).first)
        .sum();
    assert_eq!(each, 37, "alone, each resource is one request");
    let (plan, packed) = resources_plan(&reader.evaluator, &row, &refs);
    assert!(
        packed.is_some_and(|packed| packed.first == plan.first),
        "{plan:?}"
    );
    assert_eq!(plan.units, refs.len());
    assert!(plan.first <= 4, "{plan:?}");
    let admitted = super::super::admission::admit(
        row.max_requests,
        plan,
        u64::try_from(refs.len()).unwrap(),
        reader.evaluator.retry_room(),
    );
    assert!(admitted.is_ok(), "packed resources fit maxRequests 4");
}

/// A packed plan still past `maxRequests` is refused before anything is
/// sent, at its packed price, never at one request per resource.
#[test]
fn a_packed_plan_past_max_requests_is_refused_at_its_packed_price() {
    let (executor, server, reader) = answering();
    let room = reader.evaluator.request_fit(None, false).bytes;
    let (row, prepared) = prepared_resources(&reader, 6, 1, |index| {
        (0..)
            .map(|line| format!("// resource {index} line {line}: the job copied records.\n"))
            .scan(0usize, |size, line| {
                *size += line.len();
                (*size <= room / 2).then_some(line)
            })
            .collect()
    });
    let refs: Vec<&Prepared> = prepared.iter().collect();
    let (plan, packed) = resources_plan(&reader.evaluator, &row, &refs);
    assert!(
        packed.is_some_and(|packed| packed.first == plan.first),
        "{plan:?}"
    );
    assert!(plan.first > 1, "{plan:?}");
    assert!(plan.first < u64::try_from(refs.len()).unwrap(), "{plan:?}");
    let over = super::super::admission::admit(
        row.max_requests,
        plan,
        u64::try_from(refs.len()).unwrap(),
        reader.evaluator.retry_room(),
    )
    .err()
    .expect("refused");
    assert_eq!(over.price.planned, plan.first);
    let sent = executor
        .block_on(server.received_requests())
        .expect("requests")
        .len();
    assert_eq!(sent, 0);
}

/// A preview of a resources row states the price the run admits it at: the
/// resources judged in units share requests there ([`resources_plan`]), so
/// a preview that summed one plan per resource priced 37 small ranges at 37
/// requests while the run sent what their units need packed.
#[test]
fn a_resources_preview_states_the_packed_price_the_run_admits() {
    let (_executor, _server, reader) = answering();
    let (row, prepared) = prepared_resources(&reader, 37, 4, |index| {
        format!(
            "fn caller{index}() -> Result<(), Error> {{\n    let value = run()?;\n    Ok(value)\n}}\n"
        )
    });
    let refs: Vec<&Prepared> = prepared.iter().collect();
    let named = u64::try_from(refs.len()).unwrap();
    let run = match admit_resources(&reader.evaluator, &row, &refs, named).0 {
        Ok(admitted) => admitted.price,
        Err(over) => over.price,
    };
    let previewed = super::super::preview::resources_price(&reader.evaluator, &row, &refs, named)
        .expect("priced");
    assert_eq!(previewed, run, "the preview prices what the run admits");
    assert!(
        previewed.planned <= row.max_requests.expect("capped"),
        "{previewed:?}"
    );
}

/// In a capped resources row every resource shares the row's one cap: the
/// price it states never counts transient retries the row's cap leaves no
/// room for. Three resources of one request each under `maxRequests` 3
/// leave the row no retry, so none of them may state one.
#[test]
fn a_capped_resource_states_only_the_retries_the_row_leaves() {
    let retries = 2;
    let one = super::super::admission::Plan {
        first: 1,
        at_most: 1,
        bounded: true,
        units: 1,
        tokens: 10,
        window: Some(1_000),
        basis: None,
    };
    let row_plan = super::super::admission::Plan {
        first: 3,
        at_most: 3,
        units: 3,
        tokens: 30,
        ..one
    };
    let max = 3;
    let admitted = super::super::admission::admit(Some(max), row_plan, 3, retries)
        .expect("the row fits its cap");
    let row_room = admitted.price.room;
    let row_ceiling = admitted
        .price
        .ceiling
        .expect("a capped row states its ceiling");
    assert!(row_ceiling <= max, "{:?}", admitted.price);
    // What the row's one cap lets a resource send: its own requests and the
    // retries the row shares.
    let cap = admitted.cap.expect("held to its cap");
    let (own, price) = resource_bound(Some(max), row_room, one, retries);
    assert!(own.is_none(), "a capped row's resources share its one cap");
    assert!(
        price.room <= cap.room(),
        "a resource states {} retries; the row's cap holds {}",
        price.room,
        cap.room()
    );
    assert!(
        price
            .ceiling
            .is_some_and(|ceiling| ceiling <= one.at_most.saturating_add(cap.room())),
        "{price:?} past what the row's cap lets one resource send"
    );
}

/// A content row whose grouped request the provider refused, and whose
/// `maxRequests` holds no request for the per-question requests a refusal
/// splits into, is stopped by its ceiling after one request was sent: its
/// error says that request was sent and returned no answer, as its usage
/// counts it.
#[test]
fn a_ceiling_reached_after_a_sent_request_says_what_was_sent() {
    // Text over the default window's byte bound: the provider may refuse
    // it, so its plan counts the per-question requests a refusal adds.
    let bound = usize::try_from(
        octocode_providers::classification::provider()
            .defaults()
            .question_window(false),
    )
    .expect("small");
    let content = (0..)
        .map(|line| format!("Entry {line}: the nightly job copied records.\n"))
        .scan(0usize, |size, line| {
            *size += line.len();
            (*size <= bound + bound / 4).then_some(line)
        })
        .collect::<String>();
    let window = crate::selection::long_window_fake::LongWindow::start();
    let reader = Judging {
        evaluator: crate::selection::long_window_fake::evaluator(&window.server),
        handle: window.executor.handle().clone(),
    };
    let query = serde_json::json!({
        "operation": "evaluate",
        "maxRequests": 1,
        "longContext": false,
        "content": content,
        "questions": {
            "failed": {"type": "noul", "instructions": "An entry failed."},
            "copied": {"type": "noul", "instructions": "An entry copied records."}
        }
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
    let _enter = window.executor.handle().enter();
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
    let RowOutcome::Judgment {
        judged: Err(error), ..
    } = outcome
    else {
        panic!("the ceiling stops the row");
    };
    assert_eq!(error.code, ErrorCode::ClassificationOverBudget, "{error:?}");
    let sent = u64::try_from(
        window
            .executor
            .block_on(window.server.received_requests())
            .expect("requests")
            .len(),
    )
    .unwrap();
    assert!(sent >= 1 && sent <= row.max_requests.unwrap(), "{sent}");
    let out = super::super::reply::failed(&row, &error, None, true);
    assert_eq!(out["usage"]["calls"], sent, "{out:#}");
    let text = out["error"].as_str().expect("an error text");
    let counted = octocode_engine::text::counted(sent, "provider request", "provider requests");
    assert!(text.contains(&format!("Before it, {counted}")), "{text}");
    assert!(out["next"]["confirm"].is_object(), "{out:#}");
}
