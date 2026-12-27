//! Local preview never dispatches a remote reader or starts an evaluation.
//! Named remote sources are described through selectors; local direct reads
//! use the same capture/redaction path as the live evaluation.
use super::*;
use serde_json::Map;

/// Keep caller-supplied fields visible. Only the requested detail view
/// pulls a reader's evidence back into the agent's context.
fn selection_key(row: &Row) -> &'static str {
    if row.details { "captured" } else { "scope" }
}

pub(super) fn row(
    evaluator: &Evaluator,
    row: &Row,
    reader: &dyn SourceReader,
    context: &ExecutionContext,
) -> RowOutcome {
    let origin = match evaluator.provider_origin() {
        Ok(origin) => origin,
        Err(e) => return evaluate::rejected(e, None),
    };
    let models = matches!(row.input, Input::Models);
    let sends = if models {
        "model catalog request"
    } else {
        "selected evidence, questions, and supplied task context"
    };
    let mut destinations = vec![
        json!({"provider":"classification","origin":origin,"sends":[sends,"classification provider authorization header"]}),
    ];
    if let Err(error) = add_source_destinations(&row.query, reader, &mut destinations) {
        return evaluate::rejected(error, None);
    }
    let mut preview = json!({"destinations":destinations});
    if models {
        preview["requestsCeiling"] = json!(1 + evaluator.retry_room());
        return RowOutcome::Preview(json!({"preview":preview}));
    }
    let asset_notes = match check_assets(row, reader, context) {
        Ok(notes) => notes,
        Err(error) => return evaluate::rejected(error, None),
    };
    let mut selection = declared_selection(row, evaluator);
    let mut price = None;
    // What the price leaves out, said as the row's warnings.
    let mut notes: Vec<String> = asset_notes;
    if let Input::Judge(target) = &row.input
        && row.assets.is_none()
        && !row.per_item
        && !row.per_hit
        && !row.collapse
        && match target {
            Target::Content(_) => true,
            Target::Source(s) => s["tool"] == "localFetch",
        }
    {
        // Only literal or direct local text reaches this reader. Binary inputs
        // stay source selectors, without pricing or persisting image bytes.
        match evaluate::preview_text(row, target, reader, context) {
            Ok(Some(prepared)) => {
                if matches!(target, Target::Source(_)) {
                    selection.insert(selection_key(row).into(), prepared.preview_selection(row));
                }
                let plan = prepared.plan(evaluator, row);
                price = Some(
                    match super::admission::admit(
                        row.max_requests,
                        plan,
                        plan.first,
                        evaluator.retry_room(),
                    ) {
                        Ok(admitted) => admitted.price,
                        Err(over) => over.price,
                    },
                );
            }
            Ok(None) => {}
            Err(out) => return *out,
        }
    } else if let Input::Judge(Target::Content(Value::Array(items))) = &row.input
        && row.per_item
        && row.assets.is_none()
        && !items.is_empty()
    {
        price = Some(units::preview_items_price(evaluator, row, items));
    } else if let Input::Judge(Target::Source(source)) = &row.input
        && row.assets.is_none()
        && !row.collapse
        && let Some(tool) = units::rows_tool(source).filter(|tool| {
            matches!(
                tool,
                octocode_runtime_base::id::ToolId::LocalSearch
                    | octocode_runtime_base::id::ToolId::StructureSearch
            )
        })
    {
        // A local text tool reads only this machine: the preview runs its
        // query through the tool's own contract and sanitization, as the
        // live walk does, and shows the units each request would send. Tools
        // that call out (GitHub, registries) and lspSearch, which starts
        // language servers, stay selectors.
        // A preview prices what the run would read whole: it sends nothing.
        match crate::source_capture::read_rows(
            tool,
            &source["query"],
            None,
            &|_| Ok(()),
            reader,
            context,
        ) {
            Ok((data, _)) => {
                price = Some(units::preview_page(
                    evaluator,
                    row,
                    &data,
                    &source["query"],
                    &mut selection,
                ));
                let units = selection["units"].as_u64().unwrap_or(0);
                notes.extend(hits_notice(row.questions.len(), &data));
                notes.extend(first_page_notice(tool, &data, units, row.max_requests));
            }
            Err(error) => return evaluate::rejected(error, None),
        }
    } else if let Input::Judge(target) = &row.input
        && row.collapse
        && row.assets.is_none()
        && match target {
            Target::Content(Value::String(_)) => true,
            Target::Source(s) => s["tool"] == "localFetch" && s["query"].get("ranges").is_none(),
            _ => false,
        }
    {
        match evaluate::preview_local_state(target, reader, context) {
            Ok(Some(state)) => {
                let text = state["text"]
                    .as_str()
                    .or_else(|| state.as_str())
                    .unwrap_or_default();
                let kinds = super::kinds::kinds(text);
                if kinds.is_empty() {
                    return evaluate::rejected(units::empty_kinds_error(), None);
                }
                selection.insert("units".into(), json!(kinds.len()));
                if row.details && matches!(target, Target::Source(_)) {
                    let states = kinds.iter().map(|kind| kind.state.clone()).collect();
                    selection.insert("captured".into(), Value::Array(states));
                }
                price = Some(units::preview_kinds_price(evaluator, row, kinds));
            }
            Ok(None) => {}
            Err(error) => return evaluate::rejected(error, None),
        }
    } else if let Input::Resources(resources) = &row.input
        && row.assets.is_none()
        && let Some(named) = resources.as_object()
        && !named.is_empty()
        && named.values().all(|entry| entry["tool"] == "localFetch")
    {
        price = preview_local_resources(evaluator, row, named, reader, context, &mut selection);
    } else if let Input::Sections(input) = &row.input
        && let Some(named) = input["resources"].as_object()
        && !named.is_empty()
        && named.values().all(|entry| entry["tool"] == "localFetch")
    {
        // The plan is cut from local text alone, as the live row cuts it.
        match super::sections::first_page(row, input, reader, context) {
            Ok(Some(page)) => {
                selection.insert("units".into(), json!(page.sections));
                notes.extend(page.notices);
                notes.extend(first_sections_notice(
                    page.judged,
                    page.sections,
                    row.max_requests,
                ));
                if row.details {
                    selection.insert("captured".into(), Value::Array(page.states));
                }
                price = Some(page.price);
            }
            Ok(None) => {}
            Err(error) => return evaluate::rejected(error, None),
        }
    }
    let mut selection = Value::Object(selection);
    // URL queries, userinfo and image encodings never appear in the preview.
    safe_display(&mut selection);
    preview["selection"] = selection;
    // Only single-target text and literal item plans prove resolution.
    // A priced resource collection may still contain unread or binary entries.
    let notice = match &row.input {
        Input::Judge(target) if price.is_some() && row.assets.is_none() => {
            if matches!(target, Target::Source(_)) && !row.details {
                "Known secret formats are redacted. Preview with view=details to inspect local text."
            } else {
                "Known secret formats are redacted."
            }
        }
        _ => {
            "Known secret formats are redacted. Preview with view=details to inspect local text. Selectors without scope, units or captured data remain unresolved. Image pixels are not text-redacted."
        }
    };
    preview["redaction"] = json!(notice);
    // What the preview cannot price is a disclosure of the row, as any other
    // row's `warnings`; `redaction` says only how selected text is handled.
    let unpriced = price.is_none()
        && row.assets.is_none()
        && matches!(
            &row.input,
            Input::Judge(Target::Source(_)) | Input::Resources(_) | Input::Sections(_)
        );
    let sections = matches!(&row.input, Input::Sections(_));
    // A page of sections takes what its cap holds; any other row sends
    // nothing under a cap its first round passes.
    if let Some((max, price)) = row.max_requests.zip(price)
        && price.planned > max
        && !sections
    {
        notes.push(format!(
            "maxRequests {max} is below the first round ({planned}): the live call sends nothing; {planned} runs it without retries.",
            planned = price.planned
        ));
    }
    // The first round and its bound are the live row's own plan, read from
    // text captured here; a source still to be fetched has none.
    if let Some(price) = price {
        preview["requestsPlanned"] = json!(price.planned);
        if let Some(tokens) = price.tokens {
            preview["inputTokensAtMost"] = json!(tokens);
        }
        // Admission already applied the cap. For a rejected first round it
        // returns the price of next.confirm, just as the live refusal does.
        if let Some(ceiling) = price.ceiling.or(row.max_requests) {
            preview["requestsCeiling"] = json!(ceiling);
        }
    } else if let Some(ceiling) = row.max_requests {
        preview["requestsCeiling"] = json!(ceiling);
    }
    let mut row_data = json!({"preview":preview});
    if price.is_none() && row.assets.is_some() {
        notes.insert(
            0,
            image_unpriced_notice(row.max_requests, row.questions.len()),
        );
    } else if unpriced {
        let held = if sections { "each page" } else { "the row" };
        notes.insert(0, unpriced_notice(row.max_requests, held));
    }
    if !notes.is_empty() {
        row_data["warnings"] = json!(notes);
    }
    RowOutcome::Preview(row_data)
}

/// What a preview of a search's hits asked `questions` questions says of
/// its price: each hit's window rides inside every question that asks of it
/// (so one question's evidence never bleeds into another's answer), so the
/// windows bill once per question, not once per request. `None` for one
/// question.
pub(super) fn hit_windows_notice(questions: usize) -> Option<String> {
    (questions > 1).then(|| {
        format!(
            "Each hit's window is sent inside every question that asks of it, so these {questions} questions bill each window {questions} times; the price above counts it so. Ask only the questions the answer needs."
        )
    })
}

/// [`hit_windows_notice`] for a preview priced from the tool page `data`.
/// Only a page that lists hits (a search row's `matches`, the rows the units
/// reader judges by target, [`units::preview_page`]) carries windows that
/// ride in each question; a listing's or tree's whole units share one state.
fn hits_notice(questions: usize, data: &Value) -> Option<String> {
    let lists_hits = data.as_object().is_some_and(|fields| {
        fields
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .any(|row| {
                row["matches"]
                    .as_array()
                    .is_some_and(|matches| !matches.is_empty())
            })
    });
    lists_hits.then(|| hit_windows_notice(questions)).flatten()
}

/// What a preview priced from `tool`'s first page `data` (`units` units)
/// says when the tool has rows past it: the price is that page's alone, and
/// each later page is judged and billed when the live reply's next walks
/// it; `maxRequests` is what bounds the whole walk. `None` for a page with
/// nothing past it, whose price is the whole row's.
pub(super) fn first_page_notice(
    tool: octocode_runtime_base::id::ToolId,
    data: &Value,
    units: u64,
    max_requests: Option<u64>,
) -> Option<String> {
    if !units::has_next_page(data) {
        return None;
    }
    let name = tool.as_str();
    let remain = units::rows_remaining(name, data);
    let counted = octocode_engine::text::counted(units, "unit", "units");
    let bound = match max_requests {
        Some(max) => format!("maxRequests holds the whole walk to at most {max} requests"),
        None => "set maxRequests to hold the whole walk to a fixed number of requests".to_owned(),
    };
    Some(format!(
        "First page only: requestsPlanned and inputTokensAtMost price {name}'s first page ({counted}); {remain}, and each later page is judged and billed again when the live reply's next walks it; {bound}."
    ))
}

/// [`first_page_notice`] for a plan of `sections` whose first page judges
/// `judged`: `maxRequests` holds each of its pages, never the walk.
fn first_sections_notice(judged: usize, sections: usize, max: Option<u64>) -> Option<String> {
    if judged >= sections {
        return None;
    }
    let bound = match max {
        Some(max) => sections::page_bound(max),
        None => "maxRequests holds each page, not the walk".to_owned(),
    };
    Some(format!(
        "First page only: requestsPlanned and inputTokensAtMost price {judged} of {sections} sections; each later page is judged and billed again when the live reply's next walks it; {bound}."
    ))
}

/// What a preview says of a source it does not read: its text exists only when
/// the call runs, so its size, and with it the requests it needs, are not
/// known now. The one input that bounds the spend regardless is `maxRequests`,
/// which holds `held` (the row, or each page of a sections row).
fn unpriced_notice(max_requests: Option<u64>, held: &str) -> String {
    let bound = match max_requests {
        Some(max) => format!("maxRequests holds {held} to at most {max} requests"),
        None => format!("set maxRequests to hold {held} to a fixed number of requests"),
    };
    format!(
        "No price: the source is fetched or read only when the call runs, so its size and the requests it needs are unknown now; {bound}."
    )
}

fn image_unpriced_notice(max_requests: Option<u64>, questions: usize) -> String {
    let bound = match max_requests {
        Some(max) => format!("maxRequests holds the row to at most {max} requests"),
        None => "set maxRequests to hold the row to a fixed number of requests".to_owned(),
    };
    if questions > 1 {
        let split_max = questions.saturating_add(1);
        format!(
            "No price: image tokens are sized only when the call runs, and a window refusal splits {questions} questions into up to {split_max} requests (long context does not take images); {bound}."
        )
    } else {
        format!("No price: image tokens are sized only when the call runs; {bound}.")
    }
}

/// The live row's refusal of an image asset its state and questions never
/// name ([`crate::source_capture::assets::cited`]), wherever preview knows that
/// state without calling out: written `content`, or a local file's text (an
/// image file names no asset). A remote source's text stays unread, so its
/// assets remain unresolved selectors. Also warns when an asset key appears in
/// both `content` and a question, since TypeSafe embeds a copy per mention.
fn check_assets(
    row: &Row,
    reader: &dyn SourceReader,
    context: &ExecutionContext,
) -> Result<Vec<String>, ClassificationError> {
    let (Some(assets), Input::Judge(target)) = (&row.assets, &row.input) else {
        return Ok(Vec::new());
    };
    let (state, field) = match target {
        Target::Content(content) if !row.per_item => (content.clone(), Some("content")),
        Target::Source(source) if source["tool"] == "localFetch" && !row.collapse => (
            evaluate::preview_local_state(target, reader, context)?.unwrap_or(Value::Null),
            None,
        ),
        _ => return Ok(Vec::new()),
    };
    let map = crate::source_capture::assets::cited(assets, &state, field, &row.questions)?;
    let duplicated: Vec<&str> = map
        .keys()
        .filter(|key| {
            crate::judgment::referenced(&state, key)
                && row
                    .questions
                    .iter()
                    .any(|question| crate::judgment::referenced(question, key))
        })
        .map(String::as_str)
        .collect();
    let mut notes = Vec::new();
    if !duplicated.is_empty() {
        notes.push(format!(
            "Asset {} appears in both content and questions: TypeSafe embeds a copy per mention; put shared keys once in content (e.g. {{\"img\":\"<key>\"}}) and refer to the field name in questions, or pass one image directly as source.",
            duplicated.join(", ")
        ));
    }
    Ok(notes)
}

fn preview_local_resources(
    evaluator: &Evaluator,
    row: &Row,
    named: &Map<String, Value>,
    reader: &dyn SourceReader,
    context: &ExecutionContext,
    selection: &mut Map<String, Value>,
) -> Option<super::reply::Price> {
    let expanded = crate::source_capture::glob::expand(named, reader, context);
    let mut captured = Map::new();
    let mut prepared = Vec::new();
    for (key, entry) in expanded.resources {
        let Ok(source) = entry else {
            continue;
        };
        if let Ok(Some(one)) = evaluate::preview_text(row, &Target::Source(source), reader, context)
        {
            captured.insert(key, one.preview_selection(row));
            prepared.push(one);
        }
    }
    if !captured.is_empty() {
        selection.insert(selection_key(row).into(), Value::Object(captured));
    }
    let named_len = u64::try_from(named.len()).unwrap_or(u64::MAX);
    resources_price(
        evaluator,
        row,
        &prepared.iter().collect::<Vec<_>>(),
        named_len,
    )
}

/// The price of a resources row over the `prepared` resources it read, of
/// the `named` resource keys it names (`None`: none read): the run's own
/// admission ([`evaluate::admit_resources`]), so the resources judged in
/// units are priced packed, as the run sends them.
pub(super) fn resources_price(
    evaluator: &Evaluator,
    row: &Row,
    prepared: &[&evaluate::Prepared],
    named: u64,
) -> Option<super::reply::Price> {
    if prepared.is_empty() {
        return None;
    }
    Some(
        match evaluate::admit_resources(evaluator, row, prepared, named).0 {
            Ok(admitted) => admitted.price,
            Err(over) => over.price,
        },
    )
}

/// The fields that select or supply evidence to the classification provider.
fn declared_selection(row: &Row, evaluator: &Evaluator) -> Map<String, Value> {
    let mut selection = Map::new();
    for key in [
        "content",
        "questions",
        "predicates",
        "background",
        "mainGoal",
        "source",
        "assets",
        "resources",
        "each",
        "collapse",
        "model",
        "longContext",
    ] {
        // The goal is the call's, read by every row's judge.
        let value = match key {
            "mainGoal" => row.goal.clone().map(Value::String),
            key => row.query.get(key).cloned(),
        };
        if let Some(value) = value {
            selection.insert(key.to_owned(), value);
        }
    }
    selection
        .entry("model")
        .or_insert_with(|| json!(evaluator.model));
    selection
}

fn add_source_destinations(
    query: &Value,
    reader: &dyn SourceReader,
    destinations: &mut Vec<Value>,
) -> Result<(), ClassificationError> {
    for source in query
        .get("source")
        .into_iter()
        .chain(
            query["resources"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values()),
        )
        .chain(
            query["assets"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
                .filter_map(|asset| asset.get("source")),
        )
    {
        for dest in reader_destinations(source, reader)? {
            if !destinations.contains(&dest) {
                destinations.push(dest);
            }
        }
    }

    Ok(())
}

/// Inspect a nested source without executing it. Registry sources use the same
/// offline planner as a direct artifactSearch preview.
fn reader_destinations(
    source: &Value,
    reader: &dyn SourceReader,
) -> Result<Vec<Value>, ClassificationError> {
    let github = &reader.config().resolved.github.api_url;
    if let Some(raw) = source["url"].as_str() {
        let url = crate::source_capture::url::parse(raw)?;
        return Ok(vec![
            json!({"provider":"source website","origin":url.origin().ascii_serialization(),"sends":["requested URL path and query"],"when":"source capture"}),
            json!({"provider":"source website","sends":["redirect URL path and query"],"when":"source responds with a redirect to another permitted HTTPS origin"}),
        ]);
    }
    let tool = source["tool"]
        .as_str()
        .and_then(octocode_runtime_base::id::ToolId::from_name);
    if tool == Some(octocode_runtime_base::id::ToolId::ArtifactSearch) {
        if source["query"]["preview"] == true {
            return Ok(Vec::new());
        }
        let query = serde_json::from_value(source["query"].clone()).map_err(|_| {
            ClassificationError::new(
                octocode_contract_types::ErrorCode::InvalidInput,
                "Invalid registry source selector.",
                "Supply an artifactSearch query.",
            )
        })?;
        return reader.artifact_preview_destinations(&query);
    }
    if tool.is_some_and(octocode_runtime_base::id::ToolId::is_github) {
        let origin = url::Url::parse(github)
            .ok()
            .map(|url| url.origin().ascii_serialization());
        let mut dest = json!({"provider":"github","sends":["repository, source selection and revision","GitHub authorization header when authenticated"],"when":"source capture"});
        if let Some(origin) = origin {
            dest["origin"] = origin.into();
        }
        return Ok(vec![dest]);
    }
    Ok(Vec::new())
}

fn safe_display(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, v) in fields {
                if matches!(key.as_str(), "url" | "registryUrl")
                    && let Some(url) = v.as_str().and_then(|u| url::Url::parse(u).ok())
                {
                    *v = json!(url.origin().ascii_serialization());
                } else {
                    safe_display(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(safe_display),
        Value::String(text)
            if text.contains("data:image/")
                || text.contains("iVBORw0KGgo")
                || text.contains("/9j/") =>
        {
            *value = json!("[image data withheld]");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
