//! A row's answer or failure as the row reports it.
use super::{Input, Row, Target, recovery};
use crate::judgment::{ClassificationError, Judged};
use crate::source_capture::Captured;
use octocode_contract_types::ErrorCode;
use octocode_engine::num::saturating_i64;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::ErrorClass;
use serde_json::{Map, Value, json};

pub(super) fn answered(
    row: &Row,
    judged: Judged,
    captured: Option<Box<Captured>>,
    assets: Option<Value>,
) -> Value {
    let mut usage = crate::judgment::stats::ClassificationUsage::default();
    usage.add_retry(&judged);
    let reused = judged.reuse_notice();
    // An answer names its type by its value key (noul, choice, score, box), as
    // a sections answer does; the request's question states it too.
    let answers: Map<String, Value> = row
        .keys
        .iter()
        .cloned()
        .zip(judged.answers.into_iter().map(|mut answer| {
            if let Some(fields) = answer.as_object_mut() {
                fields.remove("type");
            }
            answer
        }))
        .collect();
    // A twin row that carries no requests carries none of their refusals.
    let refused = judged
        .long_context_retry
        .map_or(0, |retry| retry.refused_calls.min(judged.provider_calls));
    let mut out = json!({
        "model": judged.model,
        "answers": answers,
        "usage": evaluation_usage(
            judged.input_tokens,
            judged.output_tokens,
            judged.provider_calls,
            refused,
            &judged.request_ids,
        ),
    });
    let notices: Vec<String> = usage
        .long_context_notice()
        .into_iter()
        .chain(reused)
        .collect();
    if !notices.is_empty() {
        octocode_runtime_base::response::paging::push_warnings(&mut out, notices);
    }
    if let Some(assets) = assets {
        out["assets"] = assets;
    }
    if let Some(captured) = captured {
        recovery::disclose_paged_read(&mut out, &captured);
        if let Some(source) = captured.source {
            out["source"] = source;
        }
        out["readChars"] = json!(captured.read_chars);
        octocode_runtime_base::response::result::attach_calls(
            &mut out,
            json!({"read":captured.read}),
        );
    }
    // Where a yes sits is offered across rows ([`super::across`]).
    out
}

/// Say, as a warning of the row, which answers it reused ([`crate::judgment::reuse`]).
pub(super) fn disclose_reuse(
    output: &mut Value,
    ages: impl IntoIterator<Item = std::time::Duration>,
) {
    if let Some(notice) = crate::judgment::reuse::notice_of(ages) {
        octocode_runtime_base::response::paging::push_warnings(output, [notice]);
    }
}

pub(super) fn failed(
    row: &Row,
    error: &ClassificationError,
    captured: Option<&Captured>,
    can_resume: bool,
) -> Value {
    let mut failure = json!({
        "errorCode": error.code,
        "error": billed_failure(error),
    });
    if let Some(id) = error.request_id() {
        failure["requestId"] = json!(id);
    }
    octocode_runtime_base::response::result::add_hints(&mut failure, error.hints.clone());
    // Every request sent counts, a refused one included: whether the provider
    // bills it is not documented, and its source left this machine.
    if error.provider_calls > 0 {
        let usage = error.usage();
        let ids: Vec<String> = error.request_id().map(str::to_owned).into_iter().collect();
        failure["usage"] = evaluation_usage(
            usage.input_tokens,
            usage.output_tokens,
            error.provider_calls,
            0,
            &ids,
        );
    }
    octocode_runtime_base::response::result::attach_calls(
        &mut failure,
        Value::Object(error.leads.iter().cloned().collect()),
    );
    recovery::add(row, captured, &mut failure, can_resume);
    failure
}

/// `error`'s text, and, for a row its request ceiling stopped after it sent
/// requests that returned no answer, what those requests were: sent and
/// billed, as its usage counts them. The ceiling's own text speaks only of
/// the request it held back.
fn billed_failure(error: &ClassificationError) -> String {
    if error.code != ErrorCode::ClassificationOverBudget || error.provider_calls == 0 {
        return error.message.clone();
    }
    // A request the provider refused as too large is sent and counted, yet
    // whether it is billed is not documented: the text says only what is
    // known.
    let (were, them) = if error.provider_calls == 1 {
        ("was", "it")
    } else {
        ("were", "them")
    };
    format!(
        "{} Before it, {} {were} sent and returned no answer; usage counts {them}.",
        error.message,
        octocode_engine::text::counted(
            error.provider_calls,
            "provider request",
            "provider requests"
        )
    )
}

/// One evaluation's provider spend as the contract types it
/// (`ClasifyEvaluationUsage`): the field names are the generated type's, never
/// spelled here, so a contract rename reaches every evaluate row.
/// `refused`: of `calls`, the requests the window refused as too large
/// before the long window or the sections answered.
pub(super) fn evaluation_usage(
    input_tokens: u64,
    output_tokens: u64,
    calls: u64,
    refused: u64,
    request_ids: &[String],
) -> Value {
    let count = |value| saturating_i64(value);
    serde_json::to_value(octocode_contract_types::ClasifyEvaluationUsage {
        input_tokens: Some(count(input_tokens)),
        output_tokens: Some(count(output_tokens)),
        calls: Some(count(calls)),
        refused: std::num::NonZeroU64::new(refused),
        request_ids: request_ids
            .iter()
            .filter_map(|id| octocode_contract_types::TextMin1::try_from(id.as_str()).ok())
            .collect(),
        requests_planned: None,
        requests_ceiling: None,
        input_tokens_at_most: None,
        walk_calls: None,
    })
    .unwrap_or(Value::Null)
}

/// What a row's requests were planned at before any was sent: the first
/// round, and the most its refusals, re-asks and the transient retries it
/// shares can send (`None`: unbounded, a source over one window may be
/// judged in sections).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Price {
    pub planned: u64,
    pub ceiling: Option<u64>,
    /// Of `ceiling`, the transient retries the row shares.
    pub room: u64,
    /// The input tokens the first round costs at most: a bound a real run
    /// cannot pass, stated whenever the price is (`None` with no ceiling).
    pub tokens: Option<u64>,
}

/// A row whose first round is past what bounds it
/// ([`super::admission::admit`]), priced before anything was sent: how many
/// units it holds, its price (its ceiling with every transient retry it
/// shares, and the input tokens its first round costs at most), and the bound.
#[derive(Clone, Copy, Debug)]
pub struct OverBudget {
    pub units: usize,
    pub price: Price,
    pub limit: Limit,
    /// The transient retries the row's ceiling counts.
    pub room: u64,
    /// The requests already sent: a source the window refused whole, whose
    /// sections are what was not admitted.
    pub spent: u64,
    /// What sized and priced the plan (`None`: an unpriced plan), stated
    /// beside the price ([`basis_text`]).
    pub basis: Option<crate::judgment::PlanBasis>,
    /// Requests sent with no evidence to learn the provider's own prompt
    /// before this price ([`LEARNED_PROMPT`]): billed, so counted in `calls`.
    pub learned: u64,
}

/// What a row says when it spent one of the requests it names learning the
/// provider's own prompt before pricing its first round.
pub(super) const LEARNED_PROMPT: &str = "One request with no evidence measured the provider's own prompt before this row was priced; usage counts it.";

/// What sized and priced a plan, as its refusal states it: whether this
/// endpoint's answers or the stated prior sized the requests (so two
/// identical calls on different stores can be told apart), how
/// `inputTokensAtMost` prices each first-round request, and what the
/// requests past the first round (`requestsCeiling` less `requestsPlanned`)
/// can bill, which that price does not cover.
pub(super) fn basis_text(basis: crate::judgment::PlanBasis, price: Price) -> String {
    use crate::judgment::{PRICE_MARGIN, PRIOR_PROMPT_TOKENS, PRIOR_TOKENS_PER_BYTE};
    let sizing = basis.sizing;
    let window = basis.window;
    let sized = if sizing.learned() {
        format!(
            "Planned at what {} taken here for this model taught: {:.2} input tokens a body byte.",
            octocode_engine::text::counted(
                u64::try_from(sizing.takes).unwrap_or(u64::MAX),
                "request",
                "requests"
            ),
            sizing.tokens_per_byte,
        )
    } else {
        format!(
            "Planned at a stated prior of {PRIOR_TOKENS_PER_BYTE} input tokens a body byte and a provider prompt of {PRIOR_PROMPT_TOKENS} tokens a request: no request of this model was taken here yet, and the first one taken replaces the prior, so the same row may then plan other counts."
        )
    };
    let priced = if !sizing.prompt_bounded {
        format!(
            "The provider's own prompt is unknown until a request of this model is taken here, so inputTokensAtMost prices each request at its whole window ({window} input tokens)."
        )
    } else if sizing.learned() {
        format!(
            "inputTokensAtMost prices each request as the nearest of those requests scaled to its questions and to its bytes at {PRICE_MARGIN}x their cost a byte, at most its window ({window} input tokens); a text denser than that bills more, never past one token a byte beside the provider's prompt."
        )
    } else {
        format!(
            "inputTokensAtMost prices each request at one input token a body byte plus the provider's prompt as the requests taken here bound it, at most its window ({window} input tokens)."
        )
    };
    let beyond = match price.ceiling {
        Some(ceiling) if ceiling > price.planned => {
            let more = ceiling - price.planned;
            format!(
                " inputTokensAtMost covers the first round's {} only; the up to {more} more that requestsCeiling allows (refusal retries, splits, re-asks, transient retries) bill at most {} input tokens each (a refused request bills none), {} in all.",
                octocode_engine::text::counted(price.planned, "request", "requests"),
                basis.retry_window,
                more.saturating_mul(basis.retry_window),
            )
        }
        _ => String::new(),
    };
    format!("{sized} {priced}{beyond}")
}

/// What bounds a row's first round: its `maxRequests`, or, without one, the
/// sources, resources and items it names, one request each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Max(u64),
    Named(u64),
}

/// The usage fields of `price` as the contract types them; nothing for
/// `None`.
fn price_fields(price: Price, tokens: Option<u64>) -> Map<String, Value> {
    let count = |value| saturating_i64(value);
    let typed = octocode_contract_types::ClasifyEvaluationUsage {
        input_tokens: None,
        output_tokens: None,
        calls: None,
        refused: None,
        request_ids: Vec::new(),
        requests_planned: Some(count(price.planned)),
        requests_ceiling: price.ceiling.map(count),
        input_tokens_at_most: tokens.map(count),
        walk_calls: None,
    };
    match serde_json::to_value(typed) {
        Ok(Value::Object(fields)) => fields
            .into_iter()
            .filter(|(_, value)| !value.is_null())
            .collect(),
        _ => Map::new(),
    }
}

/// States `price` in the row's `usage`, when the row sent a request, and
/// says so when it sent more than its ceiling ([`past_ceiling`]).
pub(super) fn priced(row: &mut Value, price: Option<Price>) {
    let calls = row["usage"]["calls"].as_u64().unwrap_or(0);
    priced_with_sends(row, price, calls);
}

/// Checks a row's ceiling against its own sends when shared-call accounting
/// attributes another count to its usage.
pub(super) fn priced_with_sends(row: &mut Value, price: Option<Price>, sent: u64) {
    let (Some(price), Some(usage)) = (price, row.get_mut("usage").and_then(Value::as_object_mut))
    else {
        return;
    };
    // A row that ran states its real tokens; the bound is for a price not yet paid.
    usage.extend(price_fields(price, None));
    if let Some(notice) = price
        .ceiling
        .and_then(|ceiling| past_ceiling(sent, ceiling))
    {
        octocode_runtime_base::response::paging::push_warnings(row, [notice]);
    }
}

/// What a row without `maxRequests` that sent `calls` requests past its
/// `ceiling` says: the provider refused a request its stated window holds,
/// and the refusal's retry was sent anyway
/// ([`crate::judgment::RequestCap::implicit`]).
pub(super) fn past_ceiling(calls: u64, ceiling: u64) -> Option<String> {
    let past = calls.checked_sub(ceiling).filter(|past| *past > 0)?;
    Some(format!(
        "{} past requestsCeiling: the provider refused a request its stated window holds, and the refusal's retry was sent.",
        octocode_engine::text::counted(past, "request", "requests")
    ))
}

/// Keep the confirmation channel and its description together. A walk
/// already accounts for earlier pages, so its cap must include them.
pub(super) fn confirmation(
    row: &Row,
    ceiling: u64,
    can_resume: bool,
) -> Option<(Value, &'static str)> {
    use octocode_runtime_base::response::result::Continuation;
    let query = priced_query(row, Some(ceiling.saturating_add(row.walk_requests)))?;
    Some(if can_resume {
        (
            Continuation::continued(ToolId::Clasify, query).build(),
            "next.confirm",
        )
    } else {
        (
            Continuation::related(ToolId::Clasify, query).build(),
            "The related call",
        )
    })
}

/// What bounds `row`'s requests, as `limit` names it.
pub(super) fn bound(row: &Row, limit: Limit) -> String {
    match limit {
        Limit::Max(max) if row.walk_requests > 0 => format!(
            "maxRequests leaves {max} after the {} this walk's earlier pages sent",
            row.walk_requests
        ),
        Limit::Max(max) => format!("maxRequests is {max}"),
        Limit::Named(named) => format!(
            "without maxRequests a row sends at most one request per source, resource or item it names ({named})"
        ),
    }
}

/// A row refused before the first round: its plan is past what
/// bounds it ([`Limit`]). It states the price and offers the same row with
/// `maxRequests` raised to the ceiling, its transient retries included
/// (`next.confirm`, billed).
pub(super) fn over_budget(row: &Row, over: &OverBudget, can_resume: bool) -> Value {
    let ceiling = over.price.ceiling.unwrap_or(over.price.planned);
    let resources = matches!(row.input, Input::Resources(_));
    let what = match over.units {
        1 if resources => "This resource".to_owned(),
        1 => "This source".to_owned(),
        units if resources => format!("These {units} resources"),
        units => format!("These {units} units"),
    };
    let retries = match over.room {
        0 => String::new(),
        1 => " including 1 shared transient retry".to_owned(),
        room => format!(" including {room} shared transient retries"),
    };
    let bound = bound(row, over.limit);
    let requests = if over.price.planned == 1 {
        "request"
    } else {
        "requests"
    };
    let error = if over.spent == 0 {
        format!(
            "{what} would send {} provider {requests}, at most {ceiling} with retries and splits. {bound}, so no evidence was sent.",
            over.price.planned,
        )
    } else {
        format!(
            "The provider's window refused this source whole ({}); judged in {} sections it would send {} provider {requests}, at most {ceiling} (requestsCeiling) with the source asked whole once more and every transient retry; {bound}, so no section was sent.",
            octocode_engine::text::counted(over.spent, "request", "requests"),
            over.units,
            over.price.planned,
        )
    };
    let error = if over.learned > 0 {
        format!("{error} {LEARNED_PROMPT}")
    } else {
        error
    };
    let error = match over.basis {
        Some(basis) => format!("{error} {}", basis_text(basis, over.price)),
        None => error,
    };
    let mut failure = json!({
        "errorCode": ErrorCode::ClassificationOverBudget,
        "error": error,
    });
    let mut usage = Map::new();
    usage.insert(
        "calls".into(),
        json!(over.spent.saturating_add(over.learned)),
    );
    if row.walk_requests > 0 {
        usage.insert(
            "walkCalls".into(),
            json!(
                row.walk_requests
                    .saturating_add(over.spent)
                    .saturating_add(over.learned)
            ),
        );
    }
    usage.extend(price_fields(over.price, over.price.tokens));
    failure["usage"] = Value::Object(usage);
    if let Some((call, channel)) = confirmation(row, ceiling, can_resume) {
        // The resources share one price: no one source is narrowed out of
        // it, so the way under the bound is the split, as a `scopeTooBroad`
        // refusal names it.
        let cheaper = if resources {
            let fit = match over.limit {
                Limit::Max(max) => format!("To fit maxRequests {max}"),
                Limit::Named(_) => "To fit one request per resource without maxRequests".to_owned(),
            };
            format!(
                "{fit}, judge fewer resources per row (split them across rows); all {} together need maxRequests {}.",
                over.units,
                ceiling.saturating_add(row.walk_requests)
            )
        } else {
            "To reduce the cost, narrow the source.".to_owned()
        };
        // The least that runs it: the first round alone. (A source refused
        // whole is asked whole again first, so its first round is no price.)
        let first = over.price.planned.saturating_add(row.walk_requests);
        let least = if over.spent == 0 && over.price.planned < ceiling {
            format!(" maxRequests {first} runs its first round without retries.")
        } else {
            String::new()
        };
        octocode_runtime_base::response::result::add_hints(
            &mut failure,
            vec![format!(
                "{channel} reruns the row at its ceiling{retries} (billed).{least} {cheaper}"
            )],
        );
        octocode_runtime_base::response::result::attach_calls(
            &mut failure,
            json!({"confirm": call}),
        );
    }
    failure
}

/// Whether a retry of the same request can get past `error`: a transient
/// failure, never a cancelled call.
pub(super) fn transient(error: &ClassificationError) -> bool {
    error.code != ErrorCode::Cancelled
        && octocode_runtime_base::id::error_codes::class(error.code) == ErrorClass::Transient
}

/// The row as the caller sent it, its `maxRequests` at `ceiling` when one is
/// stated: the call that asks it again at its price.
pub(super) fn priced_query(row: &Row, ceiling: Option<u64>) -> Option<Value> {
    let mut query = row.query.as_object()?.clone();
    if let Some(ceiling) = ceiling {
        query.insert("maxRequests".into(), json!(ceiling));
    }
    Some(Value::Object(query))
}

/// Offers `query` after a transient failure: `next.retry` in a runtime that
/// keeps saved work, else a related call. Nothing when the row already
/// offers a retry (a source read's own) or the call would not pass the
/// contract.
pub(super) fn offer_retry(data: &mut Value, query: Value, can_resume: bool) {
    if data["next"].get("retry").is_some()
        || octocode_runtime_base::contracts::validate_built_query(
            ToolId::Clasify.as_str(),
            query.clone(),
        )
        .is_err()
    {
        return;
    }
    if can_resume {
        let call = octocode_runtime_base::response::result::Continuation::continued(
            ToolId::Clasify,
            query,
        );
        octocode_runtime_base::response::result::attach_calls(data, json!({"retry": call.build()}));
    } else {
        let call =
            octocode_runtime_base::response::result::Continuation::related(ToolId::Clasify, query);
        octocode_runtime_base::response::result::attach_related(data, call.build());
    }
}

pub(super) fn error_kind(error: &ClassificationError) -> ErrorClass {
    error
        .failure
        .unwrap_or_else(|| octocode_runtime_base::id::error_codes::class(error.code))
}

/// A sections row whose every resource failed to be read judged nothing,
/// so it fails as its reads did: their one code, else a failed context. A
/// row with any ready or unsupported resource is no failure.
pub(super) fn unread_resources_code(output: &Value) -> Option<ErrorCode> {
    one_code(output["resources"].as_object()?.values().map(|resource| {
        (resource["status"] == "error").then(|| {
            octocode_runtime_base::id::error_code_of(&resource["error"])
                .unwrap_or(ErrorCode::ClassificationContextFailed)
        })
    }))
}

/// The one code of `codes` when every one is a failure (`Some`): their code
/// when they agree, else a failed context; `None` when any one is no failure
/// or there are none.
fn one_code(mut codes: impl Iterator<Item = Option<ErrorCode>>) -> Option<ErrorCode> {
    let first = codes.next()??;
    codes.try_fold(first, |code, other| {
        other.map(|other| {
            if other == code {
                code
            } else {
                ErrorCode::ClassificationContextFailed
            }
        })
    })
}

/// An `evaluate` row with `resources`: each resource's answers, usage, read
/// and its read lead, or its own error. The row states the answering model,
/// the related calls once; `notices` are the expansion's. Resource warnings
/// and failed-resource recovery stay with the resource they describe.
pub(super) fn resources_answered(
    row: &Row,
    resources: Vec<super::evaluate::ResourceOutcome>,
    notices: Vec<String>,
    can_resume: bool,
) -> Value {
    let mut out = json!({"resources":{}});
    let mut model = None;
    let mut related = Vec::new();
    let mut hints = Vec::new();
    // The resources a transient failure left unjudged, and their price.
    let mut again = Map::new();
    let mut again_ceiling = Some(0_u64);
    let mut room = 0;
    for resource in resources {
        let (judged, captured, assets, price) = match resource.outcome {
            super::RowOutcome::Judgment {
                judged,
                captured,
                assets,
                price,
                ..
            } => (judged, captured, assets, price),
            // A resource over the window, answered from its sections: its
            // row is whole already.
            super::RowOutcome::Combined(combined) => {
                let mut value = combined.finish();
                if let Some(fields) = value.as_object_mut() {
                    model.get_or_insert_with(|| {
                        fields
                            .get("model")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    });
                    if fields.get("model").and_then(Value::as_str) == model.as_deref() {
                        fields.remove("model");
                    }
                    if let Some(Value::Array(calls)) = fields.remove("related") {
                        related.extend(calls);
                    }
                    // An answered resource holds no hints: the row states
                    // them, each naming its resource.
                    if let Some(Value::Array(said)) = fields.remove("hints") {
                        hints.extend(
                            said.iter()
                                .filter_map(Value::as_str)
                                .map(|hint| format!("{}: {hint}", resource.key)),
                        );
                    }
                }
                out["resources"][resource.key] = value;
                continue;
            }
            // A resource whose plan its bound does not hold: its price and
            // the call that confirms it alone.
            super::RowOutcome::OverBudget(over) => {
                let view = resource
                    .source
                    .as_ref()
                    .map(|source| view(row, Target::Source(source.clone())));
                let mut value = over_budget(view.as_ref().unwrap_or(row), &over, can_resume);
                if let Some(fields) = value.as_object_mut()
                    && let Some(Value::Array(calls)) = fields.remove("related")
                {
                    related.extend(calls);
                }
                out["resources"][resource.key] = value;
                continue;
            }
            _ => continue,
        };
        if let (Err(error), Some(source)) = (&judged, &resource.source)
            && transient(error)
        {
            again.insert(resource.key.clone(), source.clone());
            // The resources share the row's retries once.
            again_ceiling = again_ceiling
                .zip(price.and_then(|price| price.ceiling))
                .map(|(sum, ceiling)| {
                    let room_of = price.map_or(0, |price| price.room);
                    room = room.max(room_of);
                    sum.saturating_add(ceiling.saturating_sub(room_of))
                });
        }
        let mut value = match judged {
            Ok(judged) => {
                model.get_or_insert_with(|| judged.model.clone());
                answered(row, judged, captured, assets)
            }
            // The failure a `source` row over this resource reports: its
            // spend, its leads, its read and its recovery calls.
            Err(error) => match &resource.source {
                Some(source) => failed(
                    &view(row, Target::Source(source.clone())),
                    &error,
                    captured.as_deref(),
                    can_resume,
                ),
                // A glob that did not expand has no file to read: its way
                // back, when one can succeed, is the same row over it.
                None => {
                    let mut failure = failed(
                        &view(row, Target::Content(Value::Null)),
                        &error,
                        None,
                        can_resume,
                    );
                    if recovery::rereadable(&failure)
                        && let Input::Resources(asked) = &row.input
                        && let Some(glob) = asked.get(&resource.key)
                        && let Some(call) = recovery::rerun_resource(row, &resource.key, glob)
                    {
                        octocode_runtime_base::response::result::attach_related(&mut failure, call);
                    }
                    failure
                }
            },
        };
        priced(&mut value, price);
        if let Some(fields) = value.as_object_mut() {
            // The row states the model once; a resource another model
            // answered names its own.
            if fields.get("model").and_then(Value::as_str) == model.as_deref() {
                fields.remove("model");
            }
            if let Some(Value::Array(calls)) = fields.remove("related") {
                related.extend(calls);
            }
        }
        out["resources"][resource.key] = value;
    }
    if let Some(model) = model {
        out["model"] = json!(model);
    }
    // A row none of whose resources was judged fails as they did.
    let unjudged = out["resources"].as_object().and_then(|resources| {
        one_code(resources.values().map(|resource| {
            resource.get("answers").is_none().then(|| {
                octocode_runtime_base::id::error_code_of(resource)
                    .unwrap_or(ErrorCode::ClassificationContextFailed)
            })
        }))
    });
    if let Some(code) = unjudged {
        out["errorCode"] = json!(code);
        out["error"] = json!("No resource was judged; each resource's error says why.");
    }
    octocode_runtime_base::response::paging::push_warnings(&mut out, notices);
    if !hints.is_empty() {
        octocode_runtime_base::response::result::add_hints(&mut out, hints);
    }
    for call in related {
        octocode_runtime_base::response::result::attach_related(&mut out, call);
    }
    // The same row over only the resources left unjudged, at their price.
    if !again.is_empty()
        && let Some(mut query) =
            priced_query(row, again_ceiling.map(|sum| sum.saturating_add(room)))
    {
        query["resources"] = Value::Object(again);
        offer_retry(&mut out, query, can_resume);
    }
    out
}

/// `row` as a row over `target`: a resource as its own `source` row.
fn view(row: &Row, target: Target) -> Row {
    Row {
        context: row.context.clone(),
        goal: row.goal.clone(),
        background: row.background.clone(),
        model: row.model.clone(),
        keys: row.keys.clone(),
        questions: row.questions.clone(),
        input: Input::Judge(target),
        assets: row.assets.clone(),
        long_context: row.long_context,
        details: row.details,
        per_item: row.per_item,
        // A resource is a file read: no tool walk has progress here.
        source_progress: None,
        max_requests: row.max_requests,
        walk_requests: row.walk_requests,
        saved_page: None,
        per_hit: row.per_hit,
        collapse: row.collapse,
        retry_units: None,
        query: row.query.clone(),
    }
}

#[cfg(test)]
mod tests;
