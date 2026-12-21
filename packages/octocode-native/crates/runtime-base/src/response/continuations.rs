//! Publish explicitly typed calls at schema-declared output positions.
//! No name-based routing, default stripping, scope rewriting or caller-state merging occurs here.
use crate::contracts::{self, ContractValidationError, ValidationIssue};
use crate::id::ToolId;
use serde_json::Value;

/// The name of every linear walk (core `continuationChannels`).
pub const LINEAR_WALK: &str = "nextPage";
/// The envelope's one continuation: the call that continues every
/// unfinished row of the reply. A reply that carries it is unfinished.
pub const RESPONSE_NEXT: &str = "next";
/// When [`RESPONSE_NEXT`]'s saved work stops answering, and the fact that a
/// page was read back from saved output: envelope members beside it.
pub const RESPONSE_EXPIRES_AT: &str = "expiresAt";
pub const RESPONSE_REPLAYED: &str = "replayed";

/// What the host a reply is published on can run.
pub struct Scope<'a> {
    pub is_available: &'a dyn Fn(&str) -> bool,
    /// Whether ghStructure's `materialize` is admitted: files can be written
    /// here and read back.
    pub materializes: bool,
}

/// The private mark of a related call that is one of a row's ways to do one
/// job ([`one_of`]): [`finalize`] reads it, and it is never served.
pub const ONE_OF_KEY: &str = "oneOf";

/// `call` (a related one) as one of its row's ways to do one job. Of the
/// calls so marked, in the row's order, a reply offers the first this host
/// can run and follow up with `then`, and states that call's `hint` on the
/// row: so a hint names a tool only where the server lists it.
#[must_use]
pub fn one_of(mut call: Value, then: ToolId, hint: &str) -> Value {
    call[ONE_OF_KEY] = serde_json::json!({"then": then.as_str(), "hint": hint});
    call
}

/// [`checked_input`], or a caller's copy of it that reads back what it
/// checked before.
pub type Check<'a> = &'a dyn Fn(ToolId, bool, &Value) -> Result<Value, ContractValidationError>;

/// Validate related requests and retain complete normalized continuation requests before exposing handles.
pub fn finalize(
    structured: &mut Value,
    tool: ToolId,
    scope: &Scope<'_>,
    seal: &mut dyn FnMut(ToolId, Value, Option<usize>) -> Option<String>,
) -> Result<(), ContractValidationError> {
    finalize_with(structured, tool, scope, &checked_input, seal)
}

/// [`finalize`], each call checked by `check`: the runtime passes one that
/// reads back a call it checked on an earlier request.
pub fn finalize_with(
    structured: &mut Value,
    tool: ToolId,
    scope: &Scope<'_>,
    check: Check<'_>,
    seal: &mut dyn FnMut(ToolId, Value, Option<usize>) -> Option<String>,
) -> Result<(), ContractValidationError> {
    choose_ways(structured, tool, scope)?;
    let mut positions = Vec::new();
    visit_calls(tool, structured, &mut |_, path| {
        positions.push(path.to_vec());
    })?;
    let mut issues = Vec::new();
    for path in positions.into_iter().rev() {
        let pointer = crate::json_pointer::of(&path);
        let origin = path
            .first()
            .filter(|key| key.as_str() == "results")
            .and_then(|_| path.get(1)?.parse::<usize>().ok())
            .and_then(|position| {
                structured
                    .get("results")?
                    .get(position)?
                    .get("index")?
                    .as_u64()
            })
            .and_then(|index| usize::try_from(index).ok());
        let Some(call) = structured.pointer_mut(&pointer) else {
            continue;
        };
        match publish(call, scope, check, seal, origin) {
            Ok(true) => {}
            Ok(false) => remove_at(structured, &path),
            Err(error) => issues.extend(error.issues.into_iter().map(|mut issue| {
                issue.path.splice(0..0, path.iter().cloned());
                issue
            })),
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ContractValidationError { issues })
    }
}

/// Keep the first way each row's host can run ([`one_of`]), with its hint on
/// the row, and drop the others.
fn choose_ways(
    structured: &mut Value,
    tool: ToolId,
    scope: &Scope<'_>,
) -> Result<(), ContractValidationError> {
    let mut ways: Vec<(Vec<String>, bool)> = Vec::new();
    visit_calls(tool, structured, &mut |call, path| {
        if call.get(ONE_OF_KEY).is_some() {
            let siblings = &path[..path.len().saturating_sub(1)];
            let chosen = runs(call, scope)
                && !ways
                    .iter()
                    .any(|(held, chosen)| *chosen && held.starts_with(siblings));
            ways.push((path.to_vec(), chosen));
        }
    })?;
    for (path, chosen) in ways.into_iter().rev() {
        if !chosen {
            remove_at(structured, &path);
            continue;
        }
        let mark = structured
            .pointer_mut(&crate::json_pointer::of(&path))
            .and_then(Value::as_object_mut)
            .and_then(|call| call.shift_remove(ONE_OF_KEY));
        // A call is at `<row>/related/<index>`.
        let row = &path[..path.len().saturating_sub(2)];
        if let Some(hint) = mark.as_ref().and_then(|mark| mark["hint"].as_str())
            && let Some(row) = structured.pointer_mut(&crate::json_pointer::of(row))
        {
            crate::response::result::add_hints(row, [hint]);
        }
    }
    Ok(())
}

/// Whether this host runs a marked call and the tool that follows it.
fn runs(call: &Value, scope: &Scope<'_>) -> bool {
    let available = |tool: &Value| tool.as_str().is_some_and(scope.is_available);
    let writes = call
        .pointer("/input/queries")
        .and_then(Value::as_array)
        .is_some_and(|rows| rows.iter().any(|row| row["materialize"] == true));
    available(&call["tool"])
        && available(&call[ONE_OF_KEY]["then"])
        && (scope.materializes || !writes)
}

fn publish(
    call: &mut Value,
    scope: &Scope<'_>,
    check: Check<'_>,
    seal: &mut dyn FnMut(ToolId, Value, Option<usize>) -> Option<String>,
    origin: Option<usize>,
) -> Result<bool, ContractValidationError> {
    let target = call["tool"]
        .as_str()
        .and_then(ToolId::from_name)
        .ok_or_else(|| defect(&["tool"], "Continuation names no declared tool."))?;
    let related = call["kind"] == "related";
    if !(scope.is_available)(target.as_str()) {
        return if related {
            Ok(false)
        } else {
            Err(defect(
                &[],
                "Required continuation targets an unavailable tool.",
            ))
        };
    }
    write_text_queries(call, target, related)?;
    let input = check(target, related, &call["input"])?;
    if related {
        return Ok(true);
    }
    let token = seal(target, input, origin)
        .ok_or_else(|| defect(&[], "Continuation storage failed; no handle was published."))?;
    call["input"] = serde_json::json!({"cursor":token});
    Ok(true)
}

/// Agents send a text-query tool's query as its text: a related call is
/// published that way, and every nested tool query (a clasify source) is
/// saved that way too, since that is how a caller writes it.
fn write_text_queries(
    call: &mut Value,
    target: ToolId,
    related: bool,
) -> Result<(), ContractValidationError> {
    contracts::text_query::write_calls(target, &mut call["input"], related)
        .map_err(|error| defect(&["input"], &error.to_string()))
}

/// Every call of `structured` written as [`finalize`] publishes it, without
/// sealing anything: for a reply whose continuations are cursors already.
pub fn write_published_text(
    structured: &mut Value,
    tool: ToolId,
) -> Result<(), ContractValidationError> {
    let mut positions = Vec::new();
    visit_calls(tool, structured, &mut |_, path| {
        positions.push(path.to_vec());
    })?;
    for path in positions {
        let Some(call) = structured.pointer_mut(&crate::json_pointer::of(&path)) else {
            continue;
        };
        let Some(target) = call["tool"].as_str().and_then(ToolId::from_name) else {
            continue;
        };
        let related = call["kind"] == "related";
        write_text_queries(call, target, related)?;
    }
    Ok(())
}

/// The contract check every call passes before it is published: a related
/// call's input validates as a fresh request, continued work's as a saved
/// request with its private progress. `Ok` holds the validated input; for
/// continued work that is what its cursor saves. A pure function of the
/// contract, the target, the kind and the input.
pub fn checked_input(
    target: ToolId,
    related: bool,
    input: &Value,
) -> Result<Value, ContractValidationError> {
    if related {
        return contracts::validate(target.as_str(), input.clone());
    }
    let rows = contracts::prepare_saved_rows(target.as_str(), input.clone())?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut prepared = input.clone();
    prepared["queries"] = Value::Array(rows);
    Ok(prepared)
}

fn defect(path: &[&str], message: &str) -> ContractValidationError {
    ContractValidationError {
        issues: vec![ValidationIssue {
            rule_id: "output.continuation".into(),
            path: path.iter().map(|part| (*part).into()).collect(),
            message: message.into(),
            schema: None,
            received: None,
        }],
    }
}

/// Whether a row channel is a contract-declared linear walk.
fn is_linear(tool: ToolId, name: &str) -> bool {
    name == LINEAR_WALK || contracts::tool_linear_row_channels(tool).contains(&name)
}

/// Keep declared linear walks in document order. A scan resumes at the
/// next window only after the current window has no page left on that row.
pub fn linear_walks(
    tool: ToolId,
    structured: &Value,
) -> Result<Vec<Vec<String>>, ContractValidationError> {
    let mut walks = Vec::new();
    visit_calls(tool, structured, &mut |call, path| {
        let [root, .., next, name] = path else {
            return;
        };
        if root != "results" || next != "next" || call["kind"] != "continue" {
            return;
        }
        // Only a paged listing has a window after its last page. A paused
        // build also declares expandScan, but has no linear page channel.
        let window = matches!(name.as_str(), "expandScan" | "nextImporterWindow")
            && super::collection::row_walks(tool);
        if is_linear(tool, name)
            || window
                && !structured
                    .pointer(&crate::json_pointer::of(&path[..path.len() - 1]))
                    .is_some_and(|channels| channels[LINEAR_WALK]["kind"] == "continue")
        {
            walks.push(path.to_vec());
        }
    })?;
    Ok(walks)
}

/// The distinct handles of `walks`, in document order: a lead repeated on
/// several rows is one walk.
pub fn walk_handles(structured: &Value, walks: &[Vec<String>]) -> Vec<String> {
    let mut handles = Vec::new();
    for walk in walks {
        if let Some(handle) = structured
            .pointer(&format!("{}/input/cursor", crate::json_pointer::of(walk)))
            .and_then(Value::as_str)
            && !handles.iter().any(|known| known == handle)
        {
            handles.push(handle.to_owned());
        }
    }
    handles
}

/// Take `walks` off the rows and state their one continuation, `handle`, as
/// the response's.
pub fn hoist(structured: &mut Value, walks: &[Vec<String>], tool: ToolId, handle: &str) {
    for walk in walks {
        remove_at(structured, walk);
        let parent = &walk[..walk.len() - 1];
        if structured
            .pointer(&crate::json_pointer::of(parent))
            .and_then(Value::as_object)
            .is_some_and(serde_json::Map::is_empty)
        {
            remove_at(structured, parent);
        }
    }
    structured[RESPONSE_NEXT] =
        crate::response::result::Continuation::cursor(tool.as_str(), handle);
}

/// Drop `kind` from every call at a position `tool`'s output schema declares
/// in `structured`, once the response is final: a served call is its `tool`
/// and `input`, and the channel that holds it says what it does (the
/// envelope's `next` and a row's `next.*` continue this answer, `related[]`
/// starts new work). The runtime routes, publishes and validates calls by `kind`
/// before this point.
pub fn drop_call_kinds(
    tool: ToolId,
    structured: &mut Value,
) -> Result<(), ContractValidationError> {
    let mut positions = Vec::new();
    visit_calls(tool, structured, &mut |_, path| {
        positions.push(path.to_vec());
    })?;
    for path in positions {
        if let Some(Value::Object(call)) = structured.pointer_mut(&crate::json_pointer::of(&path)) {
            call.shift_remove("kind");
        }
    }
    Ok(())
}

/// Call `visit` with every call at a position `tool`'s output schema declares
/// in `structured`, and its path, in document order: a call the runtime is
/// still shaping (with its `kind`) or one it served (without).
pub fn visit_calls(
    tool: ToolId,
    structured: &Value,
    visit: &mut dyn FnMut(&Value, &[String]),
) -> Result<(), ContractValidationError> {
    call_tree::visit(tool, structured, visit).map_err(|message| defect(&[], message))
}

fn remove_at(value: &mut Value, path: &[String]) {
    let Some((last, parent)) = path.split_last() else {
        return;
    };
    match value.pointer_mut(&crate::json_pointer::of(parent)) {
        Some(Value::Object(object)) => {
            object.remove(last);
        }
        Some(Value::Array(items)) => {
            if let Ok(index) = last.parse::<usize>() {
                items.remove(index);
            }
        }
        _ => {}
    }
}

mod call_tree;
#[cfg(test)]
mod tests;
