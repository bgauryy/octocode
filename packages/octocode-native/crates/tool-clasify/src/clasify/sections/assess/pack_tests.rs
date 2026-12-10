//! A sections batch packs its sections into as few provider requests as the
//! windows take, every section judged once (docs.typesafe.ai: many questions
//! about one state in one request), against a mocked provider.
use super::*;
use crate::clasify::units::tests::retry::Judging;
use crate::selection::transient_fake::Transient;
use std::time::{Duration, Instant};

/// A plan of `count` sections of ten lines each, every question pending.
fn sections(count: usize) -> Session {
    let mut session = super::super::tests::session();
    let template = session.resources[0].units[0].clone();
    session.resources[0].units = (0..count)
        .map(|at| {
            let (first, last) = (at * 10 + 1, at * 10 + 10);
            let text = (first..=last)
                .map(|line| format!("Entry {line}: the job copied records.\n"))
                .collect::<String>();
            let mut unit = template.clone();
            unit.metadata["id"] = json!(format!("s{at}"));
            unit.metadata["target"] =
                json!({"bytes": [0, text.len()], "lines": {"startLine": first, "endLine": last}});
            unit.state = json!({
                "target": {"range": {"lines": {"startLine": first, "endLine": last}}, "text": text},
                "context": []
            });
            unit.chars = crate::selection::serialized_chars(&unit.state);
            unit.cells = vec![None, None];
            unit
        })
        .collect();
    session
}

#[test]
fn a_batch_of_sections_is_one_request_judging_each_section_once() {
    let provider = Transient::start();
    let reader = Judging {
        evaluator: provider.evaluator(0),
        handle: provider.executor.handle().clone(),
    };
    let session = sections(9);
    let admitted = pending(&session);
    let plan = plan_of(&session, &admitted, &reader);
    assert_eq!(plan.first, 1, "{plan:?}");
    let asked = admitted
        .iter()
        .map(|&[resource, unit]| pending_of(&session.resources[resource].units[unit]))
        .collect::<Vec<_>>();
    let inputs = inputs(&session, &admitted, &asked);
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(Instant::now() + Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    let _enter = provider.executor.handle().enter();
    let gate = reader.evaluator.gate();
    let results = judge_units(&session, &inputs, &reader, &context, &gate, None);
    let bodies = provider.bodies();
    assert_eq!(bodies.len(), 1, "one request for the batch");
    // Each section is one unit of the packed state, asked each question once.
    let units = bodies[0]["state"]["units"].as_object().expect("packed");
    assert_eq!(units.len(), 9);
    assert_eq!(
        bodies[0]["questions"].as_object().expect("questions").len(),
        9 * 2
    );
    assert_eq!(results.len(), 9);
    for result in &results {
        assert_eq!(result.answers.len(), 2);
        assert!(
            result.answers.iter().all(Result::is_ok),
            "{:?}",
            result.answers
        );
    }
    // The spend is the batch's one request, counted once.
    let calls = results
        .iter()
        .filter_map(|result| result.complete.as_ref().ok())
        .map(|judged| judged.provider_calls)
        .sum::<u64>();
    assert_eq!(calls, 1);
}
