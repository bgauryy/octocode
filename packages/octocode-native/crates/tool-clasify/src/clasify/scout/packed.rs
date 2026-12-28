//! Several sources judged in shared requests: an `evaluate` row over
//! `resources` packs every resource's units together, as one source's units
//! are packed ([`crate::selection::judge::UnitCall`]), so many small
//! resources cost the requests their text needs, not one request each.
//! The sources share no scope, so each unit names the source it is part of
//! ([`SOURCE`]) and the row's own context is the only one beside them; a
//! unit sent alone (a split) keeps its source's scope. Each source is then
//! answered on its own ([`super::finish`]). The shared requests' usage and
//! price are stated once, on the first source; the others state none, so
//! the resources' usage sums to what was billed.
use super::{Judged, Part, Scouted, call, finish, judge_units};
use crate::clasify::{Row, RowOutcome, reply};
use crate::judgment::shared::Evaluations;
use crate::judgment::{Evaluator, RequestCap};
use crate::selection::judge::Unit as Sent;
use crate::source_capture::{Captured, SourceReader};
use octocode_providers::classification::gate::GateLease;
use octocode_runtime_base::execution::ExecutionContext;
use serde_json::Value;

/// The field of a packed unit's state that names the source it is part of.
pub(super) const SOURCE: &str = "source";

/// The units of `sources` as one list, each naming its source and
/// [`Part::owner`] its index in `sources`.
fn units<'a>(sources: impl IntoIterator<Item = &'a Scouted>) -> Vec<Part> {
    sources
        .into_iter()
        .enumerate()
        .flat_map(|(owner, scouted)| {
            scouted.units.iter().map(move |part| {
                let mut state = part.state.clone();
                state[SOURCE] = Value::String(scouted.named.clone());
                Part {
                    lines: part.lines,
                    state,
                    alone: part.alone.clone(),
                    carried: part.carried,
                    owner,
                }
            })
        })
        .collect()
}

fn sent(units: &[Part]) -> Vec<Option<Sent<'_>>> {
    units
        .iter()
        .map(|part| {
            Some(Sent {
                state: &part.state,
                alone: part.alone.clone(),
            })
        })
        .collect()
}

/// The requests judging every unit of `sources` together sends before any
/// is sent ([`crate::clasify::admission::Plan`]): the plan of their units
/// packed, as one source's are ([`Scouted::plan`]).
pub(in crate::clasify) fn plan(
    evaluator: &Evaluator,
    row: &Row,
    sources: &[&Scouted],
) -> crate::clasify::admission::Plan {
    let units = units(sources.iter().copied());
    let sent = sent(&units);
    let plan = evaluator.plan_units(&call(row, row.context.as_deref(), &sent, None));
    crate::clasify::admission::Plan {
        first: u64::try_from(plan.requests).unwrap_or(u64::MAX),
        at_most: plan.requests_at_most,
        bounded: true,
        units: sources.len(),
        tokens: plan.input_tokens_at_most,
        window: Some(evaluator.request_window(row.long_context == Some(true))),
        basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
    }
}

/// Judge every unit of `sources` in shared requests, held to `cap`, and
/// answer each source on its own, in order: the first states the requests'
/// usage at `price`, the others none.
#[expect(
    clippy::too_many_arguments,
    reason = "several sources' units: their runtime, their captures and their bound"
)]
pub(in crate::clasify) fn judge(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    sources: Vec<(Scouted, Option<Box<Captured>>)>,
    cap: Option<&RequestCap>,
    price: reply::Price,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    can_resume: bool,
) -> Vec<RowOutcome> {
    let parts = units(sources.iter().map(|(scouted, _)| scouted));
    let scopes: Vec<&str> = sources
        .iter()
        .map(|(scouted, _)| scouted.context.as_str())
        .collect();
    let judged = judge_units(
        evaluator,
        evaluations,
        row,
        row.context.as_deref(),
        &scopes,
        parts,
        cap,
        price.ceiling,
        context,
        gate,
        dispatcher,
    );
    let mut each = share(judged, sources.len());
    sources
        .into_iter()
        .zip(each.drain(..))
        .enumerate()
        .map(|(at, ((scouted, captured), judged))| {
            finish(
                row,
                judged,
                captured,
                &scouted.lines,
                scouted.ranged,
                (at == 0).then_some(price),
                dispatcher,
                can_resume,
            )
        })
        .collect()
}

/// `judged` as each of `count` sources' own: its sections and splits; the
/// requests' spend on the first; the model and the first failure on every
/// one.
fn share(judged: Judged, count: usize) -> Vec<Judged> {
    let Judged {
        sections,
        owners,
        spends,
        refused,
        model,
        split,
        failure,
    } = judged;
    let mut each: Vec<Judged> = (0..count)
        .map(|_| Judged {
            sections: Vec::new(),
            owners: Vec::new(),
            spends: Vec::new(),
            refused: 0,
            model: model.clone(),
            split: Vec::new(),
            failure: failure.clone(),
        })
        .collect();
    for (section, owner) in sections.into_iter().zip(owners) {
        if let Some(own) = each.get_mut(owner) {
            own.owners.push(owner);
            own.sections.push(section);
        }
    }
    for cut in split {
        if let Some(own) = each.get_mut(cut.0) {
            own.split.push(cut);
        }
    }
    if let Some(first) = each.first_mut() {
        first.spends = spends;
        first.refused = refused;
    }
    each
}

#[cfg(test)]
mod tests;
