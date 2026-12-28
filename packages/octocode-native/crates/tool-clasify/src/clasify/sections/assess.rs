//! One bounded assessment batch over the frozen plan, saved before and
//! after its provider requests.
use super::emit::{Held, answered_cell, attach_continuations, emit, terminal_saved};
use super::{Budget, Outcome, Runtime, Session, error_value, token};
use crate::judgment::stats::ClassificationUsage;
use crate::judgment::{ClassificationError, QuestionOutcomes, RequestCap};
use crate::source_capture::SourceReader;
use octocode_contract_types::{
    ClasifyChannel, ClasifyQuery, ClasifyQuerySectionsAssessment,
    ClasifyQuerySectionsAssessmentOperation, ClasifyView, ErrorCode,
};
use octocode_providers::classification::gate::GateLease;
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::response::result::{Continuation, insert_next};
use serde_json::json;

/// Characters of the sections still to judge.
fn pending_chars(session: &Session) -> (usize, usize) {
    session
        .resources
        .iter()
        .flat_map(|resource| &resource.units)
        .filter(|unit| unit.cells.iter().any(Option::is_none))
        .fold((0usize, 0usize), |(units, chars), unit| {
            (units + 1, chars.saturating_add(unit.chars))
        })
}

pub(super) fn assess_and_save(
    session: &mut Session,
    ordinal: usize,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    runtime: Runtime<'_>,
    shared: &Budget,
    gate: &GateLease,
) -> Result<Outcome, ClassificationError> {
    let mut usage = ClassificationUsage::default();
    let (admitted, pending, admitted_inputs, plan, deferred_by_sibling) =
        admit_units(session, shared, !runtime.can_resume, dispatcher);
    let judged_chars = admitted
        .iter()
        .map(|&[resource, unit]| session.resources[resource].units[unit].chars)
        .sum::<usize>();
    session.active = admitted.clone();
    if runtime.can_resume
        && !admitted.is_empty()
        && !runtime.sessions.save(
            runtime.sessions.key(&runtime.access, &session.id),
            session.clone(),
            context,
        )
    {
        session.active.clear();
        return Ok(terminal_saved(
            session,
            "The assessment transaction could not be retained before inference; no requests were submitted for this batch.",
            usage,
            runtime,
            context,
        ));
    }
    // Every admitted unit is judged concurrently under the call's budget and
    // gate; results apply in admitted order, so the pinned model and every
    // mismatch decision match a serial run whatever order calls finish in.
    // The page's price, and the ceiling it is held to: the row's
    // `maxRequests`, which its admission fits, else the provider's windows
    // ([`RequestCap::implicit`]).
    let room = dispatcher.evaluator().retry_room();
    let held = held_to(session, plan, room);
    let cap = held
        .cap
        .unwrap_or_else(|| RequestCap::implicit(plan.at_most, room));
    usage.requests_planned = Some(held.price.planned);
    usage.requests_ceiling = held.price.ceiling;
    let results = judge_units(
        session,
        &admitted_inputs,
        dispatcher,
        context,
        gate,
        Some(&cap),
    );
    let (settled, deferred) = apply_results(
        session,
        &admitted,
        pending,
        results.into_iter(),
        &mut usage,
        runtime.can_resume,
    );
    session.active.clear();
    let (remaining, remaining_chars) = pending_chars(session);
    usage.estimate_rest(judged_chars, remaining_chars);
    if remaining > 0 && (!runtime.can_resume || (settled == 0 && !deferred_by_sibling)) {
        return Ok(terminal_saved(
            session,
            if runtime.can_resume {
                "This assessment batch made no progress before its execution budget ended; remaining cells were not assessed."
            } else {
                "The execution budget ended and this runtime cannot retain a later assessment batch; remaining cells were not assessed."
            },
            usage,
            runtime,
            context,
        ));
    }
    let mut output = emit(session, &usage, None);
    if let Some(notice) =
        super::super::reply::past_ceiling(usage.calls, usage.requests_ceiling.unwrap_or(u64::MAX))
    {
        octocode_runtime_base::response::paging::push_warnings(&mut output, [notice]);
    }
    if remaining > 0 {
        let note = billed_next_note(session, usage.calls, admitted.len(), remaining);
        octocode_runtime_base::response::paging::push_warnings(&mut output, [note]);
    }
    if deferred > 0 {
        octocode_runtime_base::response::paging::push_warnings(
            &mut output,
            [format!(
                "{} left unanswered by a transient failure: the reply's next asks {} again, once.",
                octocode_engine::text::counted(
                    u64::try_from(deferred).unwrap_or(u64::MAX),
                    "section answer",
                    "section answers"
                ),
                if deferred == 1 { "it" } else { "them" },
            )],
        );
    }
    let held = if runtime.can_resume {
        let held = attach_continuations(&mut output, session);
        // The kept page in view details, replayed without inference.
        if let Ok(assessment) = token(&session.id, ordinal).try_into() {
            let details = ClasifyQuery {
                subtype_0: None,
                subtype_1: None,
                subtype_2: None,
                subtype_3: Some(ClasifyQuerySectionsAssessment {
                    assessment,
                    operation: ClasifyQuerySectionsAssessmentOperation::Sections,
                    view: Some(ClasifyView::Details),
                }),
            };
            insert_next(
                &mut output["next"],
                ClasifyChannel::Details,
                Continuation::continued_query(details),
            );
        }
        held
    } else {
        Held::default()
    };
    if remaining > 0
        && let Ok(assessment) = token(&session.id, ordinal + 1).try_into()
    {
        let next = ClasifyQuery {
            subtype_0: None,
            subtype_1: None,
            subtype_2: None,
            subtype_3: Some(ClasifyQuerySectionsAssessment {
                assessment,
                operation: ClasifyQuerySectionsAssessmentOperation::Sections,
                view: None,
            }),
        };
        octocode_runtime_base::response::collection::insert_walk(
            &mut output["next"],
            octocode_runtime_base::id::ToolId::Clasify,
            Some("sections"),
            Continuation::continued_query(next),
        );
    }
    let source_disclosures = session.push_batch(&output);
    if runtime.can_resume
        && !runtime.sessions.save(
            runtime.sessions.key(&runtime.access, &session.id),
            session.clone(),
            context,
        )
    {
        session.batches.pop();
        session.source_disclosures = source_disclosures;
        // Include this batch again in the full terminal result because its
        // provisional output has not yet reached the caller: its quiet
        // sections too, which no kept plan can list.
        held.restore(&mut output);
        for resource in &mut session.resources {
            if output["resources"].get(&resource.key).is_some() {
                resource.shown = None;
            }
            if let Some(shown) = output["resources"][&resource.key]["sections"].as_array() {
                for unit in &mut resource.units {
                    if shown.iter().any(|item| item["id"] == unit.metadata["id"]) {
                        unit.emitted = false;
                    }
                }
            }
        }
        return Ok(terminal_saved(
            session,
            "The next assessment batch could not be retained; remaining cells were not assessed.",
            usage,
            runtime,
            context,
        ));
    }
    Ok(Outcome { output })
}

/// What running a page's `next` costs: the next page of sections is judged,
/// so it bills as this one did; a row's `maxRequests` holds each page and so
/// bounds no walk.
fn billed_next_note(session: &Session, calls: u64, judged: usize, remaining: usize) -> String {
    let counted = |count: usize| {
        octocode_engine::text::counted(
            u64::try_from(count).unwrap_or(u64::MAX),
            "section",
            "sections",
        )
    };
    let remain = if remaining == 1 { "remains" } else { "remain" };
    let held = match session.max_requests {
        Some(max) => format!(" {}.", super::page_bound(max)),
        None => String::new(),
    };
    format!(
        "{} judges the next page of sections and bills again: this page took {} for {}; {} {remain}.{held} Stop when the answer is decided, or narrow resources.",
        super::super::units::WALK_NEXT,
        octocode_engine::text::counted(calls, "judge request", "judge requests"),
        counted(judged),
        counted(remaining),
    )
}

/// A page of `plan` under what bounds it: the row's `maxRequests`, else the
/// provider's own windows, with `room` shared transient retries.
fn held_to(
    session: &Session,
    plan: super::super::admission::Plan,
    room: u64,
) -> super::super::admission::Admitted {
    match session.max_requests {
        Some(max) => super::super::admission::within(max, plan, room),
        None => super::super::admission::own_ceiling(plan, room),
    }
}

/// How many sections the first page of a fresh plan judges, and its price.
pub(super) fn first_batch(
    session: &Session,
    budget: &Budget,
    dispatcher: &dyn SourceReader,
) -> (usize, super::super::reply::Price) {
    let (admitted, _, _, plan, _) = admit_units(session, budget, false, dispatcher);
    let room = dispatcher.evaluator().retry_room();
    (admitted.len(), held_to(session, plan, room).price)
}

/// One admitted section's evaluation: the state it is sent as alone (scoped
/// to its target, with the plan's context), the unit it is packed as beside
/// other sections, and its pending questions (their indices and the
/// questions).
pub(super) struct Input {
    state: serde_json::Value,
    packed: serde_json::Value,
    pending: Vec<usize>,
    questions: Vec<serde_json::Value>,
}

/// A section as one unit of a packed request: its target's lines and text,
/// and its supporting context (each entry's lines and text), which the
/// packed request's scope reads as background.
fn packed(state: &serde_json::Value) -> serde_json::Value {
    let lines = |range: &serde_json::Value| {
        let lines = &range["lines"];
        format!(
            "{}-{}",
            lines["startLine"].as_u64().unwrap_or_default(),
            lines["endLine"].as_u64().unwrap_or_default()
        )
    };
    let target = &state["target"];
    let mut unit = json!({
        crate::selection::judge::LINES: lines(&target["range"]),
        "text": target["text"],
    });
    if let Some(context) = state["context"]
        .as_array()
        .filter(|context| !context.is_empty())
    {
        unit["context"] = context
            .iter()
            .map(|entry| json!({crate::selection::judge::LINES: lines(&entry["range"]), "text": entry["text"]}))
            .collect();
    }
    unit
}

/// Every admitted unit's evaluation of its `pending` questions.
pub(super) fn inputs(
    session: &Session,
    admitted: &[[usize; 2]],
    pending: &[Vec<usize>],
) -> Vec<Input> {
    admitted
        .iter()
        .zip(pending)
        .map(|(&[resource, unit], pending)| {
            let state = &session.resources[resource].units[unit].state;
            Input {
                state: super::super::rows::scoped(super::super::rows::contextual_state(
                    state,
                    session.context.as_deref(),
                )),
                packed: packed(state),
                pending: pending.clone(),
                questions: pending
                    .iter()
                    .map(|&index| session.questions[&session.keys[index]].clone())
                    .collect(),
            }
        })
        .collect()
}

/// The inputs that share their pending questions, in input order: each
/// group is one packed call ([`crate::selection::judge::UnitCall`]).
fn groups(inputs: &[Input]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (at, input) in inputs.iter().enumerate() {
        match groups
            .iter_mut()
            .find(|group| inputs[group[0]].pending == input.pending)
        {
            Some(group) => group.push(at),
            None => groups.push(vec![at]),
        }
    }
    groups
}

/// The packed call over the inputs `group` holds, counted against `cap`.
fn packed_call<'a>(
    session: &'a Session,
    inputs: &'a [Input],
    sent: &'a [Option<crate::selection::judge::Unit<'a>>],
    group: &[usize],
    cap: Option<&'a RequestCap>,
) -> crate::selection::judge::UnitCall<'a> {
    crate::selection::judge::UnitCall {
        units: sent,
        questions: &inputs[group[0]].questions,
        context: session.context.as_deref(),
        model: session.model.as_deref(),
        long_context: match session.long_context {
            crate::judgment::LongContext::Always => Some(true),
            crate::judgment::LongContext::Never => Some(false),
            crate::judgment::LongContext::OnRefusal => None,
        },
        cap,
        isolate: false,
    }
}

/// The units of `group` as a packed call sends them.
fn sent<'a>(
    inputs: &'a [Input],
    group: &[usize],
) -> Vec<Option<crate::selection::judge::Unit<'a>>> {
    group
        .iter()
        .map(|&at| {
            Some(crate::selection::judge::Unit {
                state: &inputs[at].packed,
                alone: inputs[at].state.clone(),
            })
        })
        .collect()
}

/// Every input judged, the sections that share their pending questions
/// packed into as few requests as the provider's windows take (one for a
/// batch that fits them), under the call's budget and gate, each send
/// counted against `cap`; the answers come in input order. A group's spend
/// is its first section's, so the batch counts every request once.
pub(super) fn judge_units(
    session: &Session,
    inputs: &[Input],
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    cap: Option<&RequestCap>,
) -> Vec<QuestionOutcomes> {
    let evaluator = dispatcher.evaluator();
    let evaluations = crate::judgment::shared::Evaluations::default();
    let mut results: Vec<Option<QuestionOutcomes>> = inputs.iter().map(|_| None).collect();
    for group in groups(inputs) {
        let units = sent(inputs, &group);
        let call = packed_call(session, inputs, &units, &group, cap);
        let answered =
            dispatcher
                .handle()
                .block_on(evaluator.judge_units(&call, &evaluations, gate, context));
        let model = answered.model.clone().unwrap_or_default();
        let sum = |count: fn(&crate::selection::judge::Spend) -> u64| {
            answered
                .spends
                .iter()
                .map(count)
                .fold(0_u64, u64::saturating_add)
        };
        let spend = crate::judgment::Judged {
            answers: Vec::new(),
            model: model.clone(),
            input_tokens: sum(|spend| spend.input_tokens),
            output_tokens: sum(|spend| spend.output_tokens),
            provider_calls: sum(|spend| spend.calls),
            known_usage_calls: answered
                .spends
                .iter()
                .filter(|spend| spend.input_tokens > 0)
                .map(|spend| spend.calls)
                .fold(0_u64, u64::saturating_add),
            long_context_retry: None,
            request_ids: answered
                .spends
                .iter()
                .filter(|spend| spend.calls > 0)
                .flat_map(|spend| spend.request_ids.iter().cloned())
                .collect(),
            reused_after: answered
                .spends
                .iter()
                .filter_map(|spend| spend.reused_after)
                .max(),
        };
        let models = answered
            .model
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let count = inputs[group[0]].questions.len();
        for (position, (&at, answers)) in group.iter().zip(answered.answers).enumerate() {
            let answers = answers.unwrap_or_else(|| {
                (0..count)
                    .map(|_| {
                        Err(ClassificationError::invalid_response(
                            "The section was not sent.",
                        ))
                    })
                    .collect()
            });
            let complete = if position == 0 {
                spend.clone()
            } else {
                crate::judgment::Judged {
                    input_tokens: 0,
                    output_tokens: 0,
                    provider_calls: 0,
                    known_usage_calls: 0,
                    reused_after: None,
                    ..spend.clone()
                }
            };
            results[at] = Some(QuestionOutcomes {
                answers,
                complete: Ok(complete),
                models: models.clone(),
            });
        }
    }
    results.into_iter().flatten().collect()
}

/// Every unit with a question still pending, as `[resource, unit]`, in plan
/// order.
pub(super) fn pending(session: &Session) -> Vec<[usize; 2]> {
    session
        .resources
        .iter()
        .enumerate()
        .flat_map(|(resource, planned)| {
            planned
                .units
                .iter()
                .enumerate()
                .filter(|(_, unit)| unit.cells.iter().any(Option::is_none))
                .map(move |(unit, _)| [resource, unit])
        })
        .collect()
}

/// The requests the packed calls over `built` send first, and every request
/// their refusals, splits and re-asks can add, with their price.
fn packed_plan(
    session: &Session,
    built: &[Input],
    dispatcher: &dyn SourceReader,
) -> super::super::admission::Plan {
    let evaluator = dispatcher.evaluator();
    let mut plan = super::super::admission::Plan {
        first: 0,
        at_most: 0,
        bounded: true,
        units: built.len(),
        tokens: 0,
        window: None,
        basis: None,
    };
    for group in groups(built) {
        let units = sent(built, &group);
        let one = evaluator.plan_units(&packed_call(session, built, &units, &group, None));
        plan.first = plan
            .first
            .saturating_add(u64::try_from(one.requests).unwrap_or(u64::MAX));
        plan.at_most = plan.at_most.saturating_add(one.requests_at_most);
        plan.tokens = plan.tokens.saturating_add(one.input_tokens_at_most);
    }
    plan
}

/// The requests judging `units` (their pending questions) sends: the packed
/// first round, and every request its refusals can add.
pub(super) fn plan_of(
    session: &Session,
    units: &[[usize; 2]],
    dispatcher: &dyn SourceReader,
) -> super::super::admission::Plan {
    let pending = units
        .iter()
        .map(|&[resource, unit]| pending_of(&session.resources[resource].units[unit]))
        .collect::<Vec<_>>();
    packed_plan(session, &inputs(session, units, &pending), dispatcher)
}

/// The questions of `unit` still pending, in question order.
fn pending_of(unit: &super::Unit) -> Vec<usize> {
    unit.cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| cell.is_none().then_some(index))
        .collect()
}

type AdmittedBatch = (
    Vec<[usize; 2]>,
    Vec<Vec<usize>>,
    Vec<Input>,
    super::super::admission::Plan,
    bool,
);

/// The units this batch assesses, as `[resource, unit]`, in plan order
/// while the shared budget admits them and, with `maxRequests`, while their
/// packed first round fits it (the first always does); and whether a
/// sibling's admissions deferred the whole batch. What a batch does not
/// take, the next takes.
fn admit_units(
    session: &Session,
    shared: &Budget,
    whole: bool,
    dispatcher: &dyn SourceReader,
) -> AdmittedBatch {
    let all_pending = pending(session);
    if all_pending.is_empty() {
        return (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            packed_plan(session, &[], dispatcher),
            false,
        );
    }
    let mut admitted = Vec::new();
    let mut deferred_by_sibling = false;
    for at in all_pending {
        let unit = &session.resources[at[0]].units[at[1]];
        if !shared.admit(unit.chars, whole) {
            deferred_by_sibling = admitted.is_empty() && shared.has_admissions();
            break;
        }
        admitted.push(at);
    }
    let pending_of_all = |units: &[[usize; 2]]| {
        units
            .iter()
            .map(|&[resource, unit]| pending_of(&session.resources[resource].units[unit]))
            .collect::<Vec<_>>()
    };
    // With `maxRequests`, the longest prefix whose packed first round fits
    // it (a longer prefix never sends fewer requests first); the rest wait
    // for the next batch.
    let mut take = admitted.len();
    if let Some(max) = session.max_requests {
        let fits = |count: usize| plan_of(session, &admitted[..count], dispatcher).first <= max;
        if !fits(take) {
            let (mut low, mut high) = (1, take);
            while low + 1 < high {
                let middle = low + (high - low) / 2;
                if fits(middle) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            take = low;
        }
    }
    let admitted = admitted.get(..take).unwrap_or_default().to_vec();
    let pending = pending_of_all(&admitted);
    let built = inputs(session, &admitted, &pending);
    let plan = packed_plan(session, &built, dispatcher);
    (admitted, pending, built, plan, deferred_by_sibling)
}

/// Apply each admitted unit's answers, in admitted order, to its pending
/// cells; an answer from a model other than the session's pinned one is
/// refused. With `defer` (a plan a later batch continues), a cell a
/// transient failure left unanswered stays pending once, for the next batch
/// to ask again. Returns how many cells settled, the deferred ones
/// included, and how many were deferred.
pub(super) fn apply_results(
    session: &mut Session,
    admitted: &[[usize; 2]],
    pending: Vec<Vec<usize>>,
    results: impl Iterator<Item = QuestionOutcomes>,
    usage: &mut ClassificationUsage,
    defer: bool,
) -> (usize, usize) {
    let (mut settled, mut deferred) = (0, 0);
    for ((&[resource, unit], pending), result) in admitted.iter().zip(pending).zip(results) {
        let unit = &mut session.resources[resource].units[unit];
        usage.add(&result.complete);
        usage.models.extend(result.models.iter().cloned());
        let model_mismatch = result.models.len() > 1
            || session
                .resolved_model
                .as_ref()
                .is_some_and(|model| result.models.iter().any(|actual| actual != model));
        if !model_mismatch && session.resolved_model.is_none() {
            session.resolved_model = result.models.iter().next().cloned();
        }
        for (index, answer) in pending.into_iter().zip(result.answers) {
            let answer = if model_mismatch && answer.is_ok() {
                Err(ClassificationError::invalid_response(
                    "The provider resolved this frozen assessment plan to different model identities; this answer was not accepted.",
                ))
            } else {
                answer
            };
            match answer {
                Ok(answer) => {
                    unit.cells[index] = Some(answered_cell(answer));
                    settled += 1;
                }
                Err(error)
                    if matches!(error.code, ErrorCode::Timeout | ErrorCode::Cancelled)
                        && error.provider_calls == 0 => {}
                Err(error)
                    if defer
                        && super::super::reply::transient(&error)
                        && unit.deferred.insert(index) =>
                {
                    deferred += 1;
                    settled += 1;
                }
                Err(error) => {
                    unit.cells[index] =
                        Some(json!({"status":"error", "error":error_value(&error)}));
                    settled += 1;
                }
            }
        }
    }
    (settled, deferred)
}

#[cfg(test)]
#[path = "assess/retry_tests.rs"]
mod retry_tests;

#[cfg(test)]
#[path = "assess/pack_tests.rs"]
mod pack_tests;
