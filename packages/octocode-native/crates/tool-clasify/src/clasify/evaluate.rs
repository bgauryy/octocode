//! One evaluation row: capture its source when it names one, capture its
//! assets, and judge the state.
use super::{Row, RowOutcome, Target};
use crate::judgment::{
    ClassificationError, EvaluationInput, Evaluator, LongContext, RequestCap, shared::Evaluations,
};
use crate::source_capture::{self, Captured, SourceReader};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::ExecutionContext;

pub(super) fn rejected(error: ClassificationError, captured: Option<Box<Captured>>) -> RowOutcome {
    RowOutcome::Judgment {
        judged: Err(error),
        captured,
        assets: None,
        identity: None,
        price: None,
    }
}

/// Whether literal `content` holds nothing to judge.
fn blank(state: &serde_json::Value) -> bool {
    match state {
        serde_json::Value::Null => true,
        serde_json::Value::String(text) => text.trim().is_empty(),
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

pub(super) fn evaluate_row(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &octocode_providers::classification::gate::GateLease,
    can_resume: bool,
) -> RowOutcome {
    match target {
        Target::Content(content) if row.per_item => {
            return super::units::judge_items(
                evaluator,
                evaluations,
                row,
                content,
                dispatcher,
                context,
                gate,
                can_resume,
            );
        }
        Target::Source(source) => {
            if row.per_hit && super::units::rows_tool(source).is_none() {
                return rejected(no_hits(source), None);
            }
            if row.collapse {
                // Each kind is keyed by its line in the file, which the
                // caller reads next: a row source has no lines, a URL's text
                // is a capture the units row does not lead to, and a ranges
                // read numbers its lines within the ranges.
                let whole_file = source.get("url").is_none()
                    && super::units::rows_tool(source).is_none()
                    && source["query"].get("ranges").is_none();
                if !whole_file {
                    return rejected(
                        ClassificationError::new(
                            ErrorCode::InvalidClassificationContext,
                            "collapse judges the kinds of line of one whole local or GitHub file, keyed by file line; this source is a URL, a search or listing, or a ranges read, so nothing was read or sent.",
                            "Name a whole file as the source, or drop collapse.",
                        ),
                        None,
                    );
                }
                return match judged_state(target, dispatcher, context, can_resume) {
                    Ok((state, _)) => super::units::judge_kinds(
                        evaluator,
                        evaluations,
                        row,
                        state["text"].as_str().unwrap_or_default(),
                        dispatcher,
                        context,
                        gate,
                        can_resume,
                    ),
                    Err(error) => rejected(error, None),
                };
            }
            if let Some(tool) = super::units::rows_tool(source) {
                return super::units::judge_source(
                    evaluator,
                    evaluations,
                    row,
                    tool,
                    source,
                    dispatcher,
                    context,
                    gate,
                    can_resume,
                );
            }
        }
        Target::Content(_) => {}
    }
    let prepared = match prepare(row, target, dispatcher, context, can_resume) {
        Ok(prepared) => prepared,
        Err(outcome) => return *outcome,
    };
    // A source or content judged whole is what the row names, every
    // question included: its first round is the row's own.
    // Its first round runs when it fits `maxRequests`; what a refusal adds
    // past the cap is stopped there and offered at its price.
    let plan = prepared.plan(evaluator, row);
    let admitted =
        match super::admission::admit(row.max_requests, plan, plan.first, evaluator.retry_room()) {
            Ok(admitted) => admitted,
            Err(over) => return RowOutcome::OverBudget(over),
        };
    let mut outcome = judge_prepared(
        evaluator,
        evaluations,
        row,
        target,
        prepared,
        admitted.cap.as_ref(),
        admitted.price,
        dispatcher,
        context,
        gate,
        can_resume,
    );
    let ceiling = RequestCap::ceiling(plan.at_most, evaluator.retry_room());
    if let RowOutcome::Judgment {
        judged: Err(error), ..
    } = &mut outcome
    {
        offer_ceiling(row, error, ceiling, can_resume);
    }
    outcome
}

/// A row its `maxRequests` stopped after its first round (a refusal's retry
/// or split the cap does not hold) offers the same row at the whole plan's
/// `ceiling` as a billed confirmation.
fn offer_ceiling(row: &Row, error: &mut ClassificationError, ceiling: u64, can_resume: bool) {
    if error.code != ErrorCode::ClassificationOverBudget
        || row.max_requests.is_none_or(|max| ceiling <= max)
    {
        return;
    }
    let Some((call, channel)) = super::reply::confirmation(row, ceiling, can_resume) else {
        return;
    };
    error.leads.push(("confirm".into(), call));
    error.hints = vec![format!(
        "{channel} reruns the row with maxRequests raised to {ceiling} (billed)."
    )];
}

/// A row's state, captured and ready to judge: its capture, its assets,
/// where its answers sit, and the questions as they are sent.
pub(super) struct Prepared {
    state: serde_json::Value,
    captured: Option<Box<Captured>>,
    assets: Option<source_capture::assets::CapturedAssets>,
    located: Option<super::locate::Located>,
    /// A source's text cut into the units it is judged in ([`super::scout`]).
    scouted: Option<super::scout::Scouted>,
    questions: Vec<serde_json::Value>,
    /// The bytes of the request sent ([`Evaluator::request_sizes`]): measured
    /// once, for the plan and the check that the provider is not known to
    /// refuse it.
    sizes: std::sync::OnceLock<(usize, usize)>,
}

impl Prepared {
    /// Avoid building a packed copy of the evidence for a scope-only preview.
    pub(super) fn preview_selection(&self, row: &Row) -> serde_json::Value {
        if row.details {
            return self.sent(row).into_owned();
        }
        if let Some(scouted) = &self.scouted {
            return scouted.preview_scope();
        }
        let lines = self.state["text"]
            .as_str()
            .map_or(0, |text| text.lines().count());
        serde_json::json!({"lines": lines})
    }

    /// The judged state with the row's task context: a source judged in
    /// units, as one packed request holds them.
    pub(super) fn sent<'a>(&'a self, row: &Row) -> std::borrow::Cow<'a, serde_json::Value> {
        if let Some(scouted) = &self.scouted {
            return std::borrow::Cow::Owned(scouted.preview_state());
        }
        super::rows::contextual_state(
            self.located
                .as_ref()
                .map_or(&self.state, |located| &located.state),
            row.context.as_deref(),
        )
    }

    /// The bytes of `input`'s request ([`Self::sizes`]).
    fn sizes(
        &self,
        evaluator: &Evaluator,
        row: &Row,
        input: EvaluationInput<'_>,
    ) -> (usize, usize) {
        *self
            .sizes
            .get_or_init(|| evaluator.request_sizes(input, row.model.as_deref()))
    }

    /// The evaluation sent, over `sent`.
    fn input<'a>(
        &'a self,
        row: &Row,
        sent: &'a serde_json::Value,
        cap: Option<&'a crate::judgment::RequestCap>,
    ) -> EvaluationInput<'a> {
        EvaluationInput {
            state: sent,
            questions: &self.questions,
            assets: self.assets.as_ref().map(|assets| &assets.provider),
            long_context: LongContext::from_field(row.long_context),
            companions: self
                .located
                .as_ref()
                .map_or(0, |located| located.companions.len()),
            cap,
        }
    }

    /// What its evaluation sends before any is sent
    /// ([`super::admission::Plan`]): a source the last window may refuse is
    /// unbounded under `maxRequests`, whose cap its sections may then use;
    /// without it no section follows unconfirmed, so its evaluation bounds
    /// it.
    pub(super) fn plan(&self, evaluator: &Evaluator, row: &Row) -> super::admission::Plan {
        if let Some(scouted) = &self.scouted {
            return scouted.plan(evaluator, row);
        }
        let sent = self.sent(row);
        let input = self.input(row, &sent, None);
        let sends = evaluator.sends_at(input, self.sizes(evaluator, row, input));
        super::admission::Plan {
            first: sends.first,
            at_most: sends.at_most,
            bounded: !(sends.refusable && row.max_requests.is_some() && self.captured.is_some()),
            units: 1,
            tokens: evaluator.first_round_tokens_at_most(
                row.model.as_deref(),
                row.long_context == Some(true),
                &sends,
                self.questions.len(),
            ),
            window: Some(evaluator.request_window(row.long_context == Some(true))),
            basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
        }
    }
}

/// Capture `target`'s state and assets and locate its answers; a capture
/// that fails is the row's outcome.
pub(super) fn prepare(
    row: &Row,
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    can_resume: bool,
) -> Result<Prepared, Box<RowOutcome>> {
    let state = judged_state(target, dispatcher, context, can_resume);
    prepare_with_state(row, target, dispatcher, context, state)
}

/// Local preview uses the text capture, and leaves an image as its selector.
/// Preparing a real image would persist its pixels and construct the provider payload.
pub(super) fn preview_text(
    row: &Row,
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
) -> Result<Option<Prepared>, Box<RowOutcome>> {
    let state = judged_state(target, dispatcher, context, false);
    if matches!(&state, Err(error) if error.code == ErrorCode::BinaryFileUnsupported) {
        return Ok(None);
    }
    prepare_with_state(row, target, dispatcher, context, state).map(Some)
}

/// Raw local or literal text state for `collapse: true` preview (`None` when binary).
pub(super) fn preview_local_state(
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
) -> Result<Option<serde_json::Value>, ClassificationError> {
    match judged_state(target, dispatcher, context, false) {
        Ok((state, _)) => Ok(Some(state)),
        Err(error) if error.code == ErrorCode::BinaryFileUnsupported => Ok(None),
        Err(error) => Err(error),
    }
}

fn prepare_with_state(
    row: &Row,
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    state: Result<(serde_json::Value, Option<Box<Captured>>), ClassificationError>,
) -> Result<Prepared, Box<RowOutcome>> {
    let (state, captured, image) = match state {
        Ok((state, captured)) => (state, captured, None),
        // A source that is no text may be an image: it is judged as one.
        Err(refusal) => match image_source(row, target, &refusal) {
            Some((key, assets)) => (serde_json::json!(key), None, Some((assets, refusal))),
            None => return Err(Box::new(rejected(refusal, None))),
        },
    };
    let field = matches!(target, Target::Content(_)).then_some("content");
    let named = image
        .as_ref()
        .map(|(assets, _)| assets)
        .or(row.assets.as_ref());
    let assets = match named
        .map(|assets| {
            source_capture::assets::capture(
                assets,
                &state,
                field,
                &row.questions,
                dispatcher,
                context,
            )
        })
        .transpose()
    {
        Ok(assets) => assets,
        // Bytes that are no PNG or JPEG keep the text reader's refusal: the
        // source is binary, and no image failed.
        Err(error) => {
            let error = match image {
                Some((_, refusal)) if error.code == ErrorCode::InvalidClassificationContext => {
                    refusal
                }
                _ => error,
            };
            return Err(Box::new(rejected(error, captured)));
        }
    };
    if assets.is_none()
        && row
            .questions
            .iter()
            .any(|question| question["type"] == "box")
    {
        return Err(Box::new(rejected(
            ClassificationError::new(
                ErrorCode::InvalidClassificationContext,
                "A box question locates a region of an image, and this row judges text; nothing was sent.",
                "Name a PNG or JPEG as the source or resource, or drop the box question.",
            ),
            captured,
        )));
    }
    // A source's text is judged in units ([`super::scout`]); literal text
    // judged whole says where its answers sit ([`super::locate`]); images
    // point with their own boxes.
    let scouted = assets
        .is_none()
        .then(|| super::scout::scout(target, &state, row, dispatcher.evaluator()))
        .flatten();
    let located = (assets.is_none() && scouted.is_none())
        .then(|| {
            super::locate::locate(
                target,
                &state,
                &row.questions,
                octocode_runtime_base::response::page_windows::page_budget(Some(
                    dispatcher.limits().auto_page_chars,
                )),
            )
        })
        .flatten();
    let questions = super::locate::questions(located.as_ref(), &row.questions).into_owned();
    Ok(Prepared {
        state,
        captured,
        assets,
        located,
        scouted,
        questions,
        sizes: std::sync::OnceLock::new(),
    })
}

/// The key a source judged as an image is named by in its state. The provider
/// puts an image wherever a request string holds its key, so the key is no
/// word a question would use: one that said "the image" under the key `image`
/// was billed the image a second time (measured 2026-11-21: 4,444 input
/// tokens against 2,304).
const IMAGE_KEY: &str = "sourceImage";

/// `target` as an image beside the row's own assets, when its text reader
/// refused it as binary: the state's key and the assets that hold it. The
/// asset reads the source's identity; line ranges select text and are left.
fn image_source(
    row: &Row,
    target: &Target,
    refusal: &ClassificationError,
) -> Option<(String, serde_json::Value)> {
    let Target::Source(source) = target else {
        return None;
    };
    if refusal.code != ErrorCode::BinaryFileUnsupported {
        return None;
    }
    let mut asset = source.clone();
    if let Some(query) = asset
        .get_mut("query")
        .and_then(serde_json::Value::as_object_mut)
    {
        query.shift_remove("ranges");
    }
    let mut assets = row
        .assets
        .as_ref()
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default();
    let key = source_capture::glob::free_key(IMAGE_KEY, |key| assets.contains_key(key));
    assets.insert(key.clone(), serde_json::json!({ "source": asset }));
    Some((key, serde_json::Value::Object(assets)))
}

/// Judge a prepared row: a source's units ([`super::scout`]), else one
/// evaluation of the whole state.
#[expect(
    clippy::too_many_arguments,
    reason = "one row's evaluation: its runtime, its capture and its cap"
)]
pub(super) fn judge_prepared(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    target: &Target,
    mut prepared: Prepared,
    cap: Option<&crate::judgment::RequestCap>,
    price: super::reply::Price,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &octocode_providers::classification::gate::GateLease,
    can_resume: bool,
) -> RowOutcome {
    if let Some(scouted) = prepared.scouted.take() {
        return super::scout::judge(
            evaluator,
            evaluations,
            row,
            scouted,
            prepared.captured,
            cap,
            price,
            dispatcher,
            context,
            gate,
            can_resume,
        );
    }
    let sent = prepared.sent(row);
    let input = prepared.input(row, &sent, cap);
    // One request's time starts when it runs, after the capture.
    let budget = evaluator.budget(
        octocode_runtime_base::execution::cancel::deadline_of(context),
        context.cancellation.clone(),
    );
    // A state the provider is known to refuse at this size is not sent to
    // be refused again.
    let sizes = prepared.sizes(evaluator, row, input);
    if evaluator.known_refused(input, row.model.as_deref(), sizes) {
        drop(sent);
        return rejected(known_too_large(), prepared.captured);
    }
    let (mut judged, identity) = dispatcher.handle().block_on(evaluator.evaluate_once(
        evaluations,
        input,
        row.model.as_deref(),
        &budget,
        gate,
    ));
    drop(sent);
    let Prepared {
        state,
        mut captured,
        assets,
        located,
        ..
    } = prepared;
    // Jev's boxes are fractions of the fitted canvas; callers also get them
    // on the original image.
    if let (Ok(judged), Some(assets)) = (&mut judged, &assets) {
        assets.attach_source_boxes(&row.questions, &mut judged.answers);
    }
    if let (Ok(judged), Some(located)) = (&mut judged, &located) {
        let likely = located.settle(&mut judged.answers, row.questions.len());
        if let (Target::Source(source), Some(captured)) = (target, captured.as_deref_mut()) {
            super::locate::narrow_read(
                captured,
                source,
                &state,
                &judged.answers,
                &likely,
                can_resume,
                dispatcher.limits().auto_page_chars,
            );
        }
    }
    RowOutcome::Judgment {
        judged,
        captured,
        assets: assets.map(|assets| assets.provenance),
        identity,
        price: Some(price),
    }
}

/// The refusal of `each` on a source judged whole: a file or page read has
/// no hits to send alone, so nothing was read or sent.
fn no_hits(source: &serde_json::Value) -> ClassificationError {
    let what = source["tool"].as_str().map_or_else(
        || "a URL source".to_owned(),
        |tool| format!("a {tool} source"),
    );
    ClassificationError::new(
        ErrorCode::InvalidClassificationContext,
        format!(
            "each sends each hit of a search or listing source alone; {what} is one text with no hits, so nothing was read or sent."
        ),
        "Drop each to judge the text whole, or name a search tool as source.tool.",
    )
}

/// The refusal of literal content the provider's window refused at this
/// size for an earlier request ([`Evaluator::known_refused`]): it has no
/// sections, so nothing was sent.
fn known_too_large() -> ClassificationError {
    ClassificationError::new(
        ErrorCode::ClassificationStateTooLarge,
        "The provider refused a request this large for this model and window for an earlier request, so this one was not sent.",
        "Send less content, or save it under the workspace and judge that path as a source.",
    )
}

/// The state `target` is judged by, and its capture when it names a source.
fn judged_state(
    target: &Target,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    can_resume: bool,
) -> Result<(serde_json::Value, Option<Box<Captured>>), ClassificationError> {
    match target {
        // An empty literal is nothing to judge, as an empty source is.
        Target::Content(state) if blank(state) => Err(ClassificationError::new(
            ErrorCode::ClassificationContextEmpty,
            "content is empty; nothing was judged.",
            "Supply the text to judge.",
        )),
        Target::Content(state) => Ok((state.clone(), None)),
        Target::Source(source) => {
            // Only local memory bounds a capture: the provider's own window
            // decides what it judges, and its refusal says so.
            let limit = dispatcher.text_capture_limit();
            let mut captured =
                source_capture::capture(source, dispatcher, context, limit, can_resume)?;
            // The answer row reports the capture's read and provenance, never
            // its state.
            Ok((
                std::mem::take(&mut captured.state),
                Some(Box::new(captured)),
            ))
        }
    }
}

/// One resource of an `evaluate` row with `resources`: its key, the source
/// judged (none when it could not be expanded), and its outcome.
pub struct ResourceOutcome {
    pub key: String,
    pub source: Option<serde_json::Value>,
    pub outcome: RowOutcome,
}

/// The requests an `evaluate` row over `resources` sends before any is
/// sent, as one plan ([`super::admission::Plan`]): the resources whose text
/// is judged in units share requests ([`super::scout::packed`]) when more
/// than one is, so many small resources cost what their units need packed;
/// every other resource adds its own plan. Also the shared requests' own
/// plan, when there are any: what the packed resources are held to.
pub(super) fn resources_plan(
    evaluator: &Evaluator,
    row: &Row,
    prepared: &[&Prepared],
) -> (super::admission::Plan, Option<super::admission::Plan>) {
    let mut plan = super::admission::Plan {
        first: 0,
        at_most: 0,
        bounded: true,
        units: 0,
        tokens: 0,
        window: Some(evaluator.request_window(row.long_context == Some(true))),
        basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
    };
    let mut add = |one: super::admission::Plan| {
        plan.first = plan.first.saturating_add(one.first);
        plan.at_most = plan.at_most.saturating_add(one.at_most);
        plan.bounded &= one.bounded;
        plan.tokens = plan.tokens.saturating_add(one.tokens);
        plan.units += one.units;
    };
    let scouted = packable(prepared.iter().copied());
    let packed = (scouted.len() > 1).then(|| super::scout::packed::plan(evaluator, row, &scouted));
    if let Some(shared) = packed {
        add(shared);
    }
    for one in prepared {
        if packed.is_none() || one.scouted.is_none() {
            add(super::admission::Plan {
                units: 1,
                ..one.plan(evaluator, row)
            });
        }
    }
    (plan, packed)
}

/// A resources row over its `prepared` resources, of the `named` resource
/// keys it names, admitted as one plan ([`resources_plan`],
/// [`super::admission::admit`]) before anything is sent; with the packed
/// resources' shared plan, when there is one. The run and its preview both
/// price the row here.
pub(super) fn admit_resources(
    evaluator: &Evaluator,
    row: &Row,
    prepared: &[&Prepared],
    named: u64,
) -> (
    Result<super::admission::Admitted, Box<super::reply::OverBudget>>,
    Option<super::admission::Plan>,
) {
    let (plan, packed) = resources_plan(evaluator, row, prepared);
    (
        super::admission::admit(row.max_requests, plan, named, evaluator.retry_room()),
        packed,
    )
}

/// The units of every prepared resource whose text is judged in units
/// ([`super::scout`]), in order.
fn packable<'a>(
    prepared: impl IntoIterator<Item = &'a Prepared>,
) -> Vec<&'a super::scout::Scouted> {
    prepared
        .into_iter()
        .filter_map(|prepared| prepared.scouted.as_ref())
        .collect()
}

/// An `evaluate` row with `resources`: every glob expanded
/// ([`source_capture::glob`]), then each resource judged with all the row's
/// questions, as a `source` is. The resources judged in units share their
/// requests ([`resources_plan`]), the rest send one grouped request each,
/// run in parallel under the gate. Every resource is captured and priced
/// before any is sent, and the row is admitted as one plan
/// ([`super::admission::admit`]): with `maxRequests` the resources share the
/// one cap, and only a packed plan still past it is refused; without it the
/// row sends one request per resource key it names, so a glob that matched
/// more sends nothing until it is bounded.
pub(super) fn resources_row(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    resources: &serde_json::Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &octocode_providers::classification::gate::GateLease,
    can_resume: bool,
) -> RowOutcome {
    let none = serde_json::Map::new();
    let named = resources.as_object().unwrap_or(&none);
    let expanded = source_capture::glob::expand(named, dispatcher, context);
    let mut notices = expanded.notices;
    // The width the provider gate grants one call: more workers would only
    // wait for it.
    let width = octocode_providers::classification::gate::call_cap(evaluator.max_concurrency);
    // Capture and price every resource before any is sent.
    let mut prepared = each(expanded.resources, width, |(key, entry)| {
        let _enter = dispatcher.handle().enter();
        let prepared = entry.map(|source| {
            let prepared = prepare(
                row,
                &Target::Source(source.clone()),
                dispatcher,
                context,
                can_resume,
            )
            .map(|prepared| {
                let one = prepared.plan(evaluator, row);
                (prepared, one)
            });
            (source, prepared)
        });
        (key, prepared)
    });
    // The resources' plans as one: the row's transient retries are shared
    // once, and the resources judged in units share their requests.
    let retries = evaluator.retry_room();
    let ready: Vec<&Prepared> = prepared
        .iter()
        .filter_map(|(_, entry)| match entry {
            Ok((_, Ok((prepared, _)))) => Some(prepared),
            _ => None,
        })
        .collect();
    let named = u64::try_from(named.len()).unwrap_or(u64::MAX);
    let (admitted, packed_plan) = admit_resources(evaluator, row, &ready, named);
    drop(ready);
    let admitted = match admitted {
        Ok(admitted) => admitted,
        Err(over) => return RowOutcome::OverBudget(over),
    };
    let row_room = admitted.price.room;
    let bound =
        |one: super::admission::Plan| resource_bound(row.max_requests, row_room, one, retries);
    // The row's one cap, when its resources share it.
    let one_cap = admitted.cap.as_ref().filter(|_| row.max_requests.is_some());
    // The resources judged in units, judged together first.
    let mut shared: Vec<Option<RowOutcome>> = prepared.iter().map(|_| None).collect();
    if let Some(plan) = packed_plan {
        let mut sources = Vec::new();
        let mut at = Vec::new();
        for (index, (key, entry)) in prepared.iter_mut().enumerate() {
            if let Ok((_, Ok((prepared, _)))) = entry
                && let Some(scouted) = prepared.scouted.take()
            {
                sources.push((scouted, prepared.captured.take()));
                at.push((index, key.clone()));
            }
        }
        let (own, price) = bound(plan);
        let _enter = dispatcher.handle().enter();
        let outcomes = super::scout::packed::judge(
            evaluator,
            evaluations,
            row,
            sources,
            one_cap.or(own.as_ref()),
            price,
            dispatcher,
            context,
            gate,
            can_resume,
        );
        notices.push(format!(
            "{} resources were judged together in shared requests; '{}' states their usage and price, the others none.",
            at.len(),
            at.first().map_or("", |(_, key)| key.as_str()),
        ));
        for ((index, _), outcome) in at.into_iter().zip(outcomes) {
            shared[index] = Some(outcome);
        }
    }
    let resources = prepared.into_iter().zip(shared).collect::<Vec<_>>();
    let resources = each(resources, width, |((key, entry), shared)| {
        let _enter = dispatcher.handle().enter();
        match (entry, shared) {
            (Ok((source, _)), Some(outcome)) => ResourceOutcome {
                key,
                outcome,
                source: Some(source),
            },
            (Ok((source, Ok((prepared, one)))), None) => {
                let target = Target::Source(source.clone());
                let (own, price) = bound(one);
                ResourceOutcome {
                    key,
                    outcome: judge_prepared(
                        evaluator,
                        evaluations,
                        row,
                        &target,
                        prepared,
                        one_cap.or(own.as_ref()),
                        price,
                        dispatcher,
                        context,
                        gate,
                        can_resume,
                    ),
                    source: Some(source),
                }
            }
            (Ok((source, Err(outcome))), None) => ResourceOutcome {
                key,
                outcome: *outcome,
                source: Some(source),
            },
            (Err(error), _) => ResourceOutcome {
                key,
                source: None,
                outcome: rejected(error, None),
            },
        }
    });
    RowOutcome::Resources {
        resources,
        notices,
        related: expanded.related,
    }
}

/// What one resource (or the packed resources' shared requests) of `one`'s
/// plan is held to and priced at, in a resources row admitted with
/// `row_room` transient retries: a capped row's resources share its one cap;
/// an uncapped row's are each held to their own ceiling, as a source is.
pub(super) fn resource_bound(
    max_requests: Option<u64>,
    row_room: u64,
    one: super::admission::Plan,
    retries: u64,
) -> (Option<RequestCap>, super::reply::Price) {
    match max_requests {
        // Its price within the row's one cap: a ceiling never past it, and
        // only the transient retries the row's cap leaves (`row_room`),
        // never the runtime's whole retry count.
        Some(max) => (None, super::admission::within(max, one, row_room).price),
        None => {
            let own = super::admission::own_ceiling(one, retries);
            (own.cap, own.price)
        }
    }
}

/// `work` over every item, `width` at a time, in input order.
pub(super) fn each<T: Send, U: Send>(
    items: Vec<T>,
    width: usize,
    work: impl Fn(T) -> U + Sync,
) -> Vec<U> {
    let width = width.clamp(1, items.len().max(1));
    // Each item is taken once, by whichever worker reaches it first, and
    // leaves exactly one outcome with its input position.
    let queue = items
        .into_iter()
        .map(|item| std::sync::Mutex::new(Some(item)))
        .collect::<Vec<_>>();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (queue, next, work) = (&queue, &next, &work);
    let mut done = std::thread::scope(|scope| {
        let workers = (0..width)
            .map(|_| {
                scope.spawn(octocode_io::notice::carried(move || {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(slot) = queue.get(index) else {
                            break done;
                        };
                        let taken = slot
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .take();
                        let Some(item) = taken else {
                            continue;
                        };
                        done.push((index, work(item)));
                    }
                }))
            })
            .collect::<Vec<_>>();
        // A worker's panic goes on as the panic it is, as a row's does.
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect::<Vec<_>>()
    });
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, outcome)| outcome).collect()
}

#[cfg(test)]
mod tests;
