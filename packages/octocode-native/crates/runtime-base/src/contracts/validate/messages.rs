mod examples;
mod row_terms;
mod vocabulary;

use super::answers::check;
use super::sample::schemas_at;
use super::{ContractValidationError, Keeping, ValidationIssue};
use examples::{EXAMPLE, call_reference, picked_by, satisfied_by_another_fix};
use row_terms::sent_row;
use serde_json::Value;
pub(crate) use vocabulary::FOREIGN_WORDS;
pub(super) use vocabulary::core_examples;
use vocabulary::{forms_clause, translated, unknown_field_message};

/// Projects transport-neutral validation issues into the stable tool-error
/// envelope. `sent` is the request as the caller sent it: the example
/// shown is of the form its rejected row comes nearest. Every surface
/// receives the same cause and repair guidance.
#[must_use]
pub fn format_input_error(tool_name: &str, error: &ContractValidationError, sent: &Value) -> Value {
    let _answers = Keeping::enter();
    // A request field inside a row explains every other issue of that row
    // (the row lacks its own fields because it was never a row).
    let misplaced = error
        .issues
        .iter()
        .filter(|issue| misplaced_request_field(tool_name, issue).is_some())
        .filter_map(|issue| issue.path.get(..2))
        .collect::<Vec<_>>();
    let renamed = renamed_row(tool_name, error, sent);
    let satisfied = sent_row(error, sent)
        .map(|rejected| satisfied_by_another_fix(tool_name, &rejected))
        .unwrap_or_default();
    let mut issues = error
        .issues
        .iter()
        .filter(|issue| {
            misplaced_request_field(tool_name, issue).is_some()
                || !misplaced.iter().any(|row| issue.path.starts_with(row))
        })
        // A rule the fix of another one satisfies is no cause of its own.
        .filter(|issue| !satisfied.contains(&issue.path))
        // A field a rename supplies is not also missing.
        .filter(|issue| {
            !(issue.rule_id == "schema.required"
                && renamed
                    .as_ref()
                    .is_some_and(|renamed| renamed.supplies(&issue.path)))
        })
        .collect::<Vec<_>>();
    // A request that mixes the form a field holds alone (`cursor`) with
    // queries is answered by that rule first: its rows' issues matter only
    // to a new request.
    let mixed = issues
        .iter()
        .position(|issue| mixed_with_whole_request(tool_name, issue).is_some());
    if let Some(at) = mixed {
        issues[..=at].rotate_right(1);
    }
    // An empty queries list beside a cursor may fail as an unknown field
    // instead of a mixed union. Neither repair should start a fresh call.
    let resumed = mixed.is_some()
        || whole_request_field(tool_name).is_some_and(|field| sent.get(field).is_some());
    if let Some(at) = sent_value_lead(&issues) {
        issues[..=at].rotate_right(1);
    }
    // A value the input guard refused (a credential, an oversized fragment),
    // or a capability this surface's settings leave off (`availability.*`),
    // sits in a well-formed call: its cause names the whole repair, and an
    // example of the same call would only be refused again.
    let value_refused = !issues.is_empty()
        && issues.iter().all(|issue| {
            issue.rule_id.starts_with("security.") || issue.rule_id.starts_with("availability.")
        });
    // A source anchor or a time bound needs a caller-supplied value. The
    // diagnostic already names how to obtain or format it.
    let needs_input = issues.iter().any(|issue| {
        issue.rule_id == "schema.pattern"
            && issue
                .schema
                .as_ref()
                .and_then(|schema| schema["format"].as_str())
                == Some("date-time")
            || tool_name == "lspSearch"
                && issue.rule_id == "schema.required"
                && issue.path.get(2).is_some_and(|field| field == "line")
                && issue
                    .path
                    .get(1)
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| sent["queries"].get(index))
                    .is_some_and(|row| row["path"].is_string() || row["symbolName"].is_string())
    });
    let merged_state = issues
        .iter()
        .copied()
        .find(|issue| issue.rule_id == "history.pull-request-state");
    let details = issues
        .into_iter()
        .map(|issue| {
            let path = issue.path.join(".");
            // One wording for an unknown field, alone or beside other issues.
            if issue.rule_id == "schema.unknown-field" {
                return unknown_field_message(
                    tool_name,
                    issue,
                    Row {
                        unselected: unselected_row(error, issue),
                        operation: row_operation(issue, sent),
                        request: sent,
                    },
                );
            }
            if let Some(message) = mixed_with_whole_request(tool_name, issue) {
                return message;
            }
            if issue.rule_id == "schema.union"
                && let Some(forms) = forms_clause(tool_name, issue, &issue.path)
            {
                return format!("{path}: {}; {forms}.", issue.message);
            }
            let message = match required_guidance(tool_name, issue) {
                Some(guidance) => format!("{} ({guidance})", issue.message),
                None => match picked_by(tool_name, issue, sent) {
                    Some(fields) => format!("{} ({} needs it)", issue.message, fields.join(", ")),
                    None => issue.message.clone(),
                },
            };
            if path.is_empty() {
                message
            } else {
                format!("{path}: {message}")
            }
        })
        .collect::<Vec<_>>();
    // Two rules (a union's branches) can name one cause: said once.
    let mut said = std::collections::HashSet::new();
    let details = details
        .into_iter()
        .filter(|line| said.insert(line.clone()))
        .collect::<Vec<_>>();
    // A request field sent inside a row, a refused value, or a resumed call
    // mixed with queries has one repair, stated whole: a fresh example beside it would point away from it.
    let reference = if !misplaced.is_empty() || value_refused || needs_input || resumed {
        Vec::new()
    } else if let Some(issue) = merged_state {
        merged_state_example(tool_name, sent, issue)
            .into_iter()
            .collect()
    } else if let Some(examples) = mixed_row_examples(tool_name, error, sent) {
        examples
    } else {
        match renamed {
            None => reader_view_example(tool_name, error, sent)
                .or_else(|| moved_items_example(tool_name, error, sent))
                .or_else(|| flat_text_example(tool_name, sent))
                .map_or_else(
                    || call_reference(tool_name, sent_row(error, sent).as_ref()),
                    |example| vec![example],
                ),
            // A value that does not carry over to the field meant: an
            // example without the field would run something else.
            Some(Renamed { request: None, .. }) => Vec::new(),
            Some(Renamed {
                request: Some(request),
                ..
            }) => repaired_reference(tool_name, &request),
        }
    };
    issues_error(details, reference)
}

/// A reader uses a view for the choice localSearch calls minify. Keep the
/// caller's selection in the example and never replace an explicit view.
fn reader_view_example(
    tool: &str,
    error: &ContractValidationError,
    sent: &Value,
) -> Option<String> {
    if !matches!(tool, "ghGetFileContent" | "localFetch") {
        return None;
    }
    let mut row = sent_row(error, sent)?.without_call_fields(tool);
    if row.contains_key("view") {
        return None;
    }
    let compact = row.shift_remove("minify")?.as_bool()?;
    let view = if compact { "compact" } else { "content" };
    row.insert("view".to_owned(), Value::from(view));
    let request = serde_json::json!({ "queries": [row] });
    check(tool, &request).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// When a row mixes two valid forms, show each separately. Dropping
/// either set of fields can change the question (commit message vs path).
fn mixed_row_examples(
    tool: &str,
    error: &ContractValidationError,
    sent: &Value,
) -> Option<Vec<String>> {
    let issue = error.issues.iter().find(|issue| !issue.is_note())?;
    if issue.rule_id != "schema.union-mixed" || issue.path.len() != 2 {
        return None;
    }
    let rejected = sent_row(error, sent)?;
    issue.schema.as_ref()?["forms"]
        .as_array()?
        .iter()
        .rev()
        .map(|excluded| {
            let mut row = rejected.without_call_fields(tool);
            for field in excluded.as_array()? {
                row.shift_remove(field.as_str()?)?;
            }
            let request = serde_json::json!({ "queries": [row] });
            check(tool, &request).ok()?;
            Some(format!("{EXAMPLE}{request}"))
        })
        .collect()
}

/// The reference of a call whose first fault `request` repairs: that request
/// where it runs, else what repairs the rest of it, in its own terms.
fn repaired_reference(tool_name: &str, request: &Value) -> Vec<String> {
    match check(tool_name, request) {
        Ok(()) => vec![format!("{EXAMPLE}{request}")],
        Err(rest) => call_reference(tool_name, sent_row(&rest, request).as_ref()),
    }
}

/// A search sent as one flat object instead of `queries` (`{"pattern":…,
/// "path":…}`), for a tool that takes its query as one text, shown as the
/// request that states it: built from the caller's own fields
/// (`text_query::meant_text`). `None` for any other request.
fn flat_text_example(tool_name: &str, sent: &Value) -> Option<String> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let field = crate::contracts::text_query::field(tool)?;
    let text = crate::contracts::text_query::meant_text(tool, sent.as_object()?)?;
    let request = serde_json::json!({ "queries": [{ field: text }] });
    check(tool_name, &request).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// Items a list field refuses that another field of the same form takes in
/// another spelling, as (field, field that takes them, prefix): an
/// extension with an inner dot (`d.ts`) is no suffix `extensions` takes,
/// but the include glob `*.d.ts` selects it. Data only.
const MOVED_ITEMS: &[(&str, &str, &str)] = &[("extensions", "include", "*.")];

/// The first rejected row's request with each refused item of a
/// [`MOVED_ITEMS`] field that still holds a `.` inside once its ends are
/// trimmed moved to the field that takes it (`extensions:["d.ts"]` →
/// `include:["*.d.ts"]`), the other refused items trimmed in place and the
/// row's other values kept: built from the caller's own values, and shown
/// only when the tool accepts it. `None` when no refused item needs moving.
fn moved_items_example(
    tool_name: &str,
    error: &ContractValidationError,
    sent: &Value,
) -> Option<String> {
    let (queries, index, field, to, prefix) = error.issues.iter().find_map(|issue| {
        let [queries, index, field, item] = issue.path.as_slice() else {
            return None;
        };
        item.parse::<usize>().ok()?;
        let (_, to, prefix) = MOVED_ITEMS.iter().find(|(from, ..)| from == field)?;
        Some((queries, index, field, *to, *prefix))
    })?;
    let refused = error
        .issues
        .iter()
        .filter_map(|issue| match issue.path.as_slice() {
            [q, n, f, item] if q == queries && n == index && f == field => {
                item.parse::<usize>().ok()
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?
        .clone();
    let ends = |c: char| c == '*' || c == '.';
    let mut kept = Vec::new();
    let mut moved = row
        .get(to)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut any_moved = false;
    for (at, item) in row.get(field)?.as_array()?.iter().enumerate() {
        if !refused.contains(&at) {
            kept.push(item.clone());
            continue;
        }
        let text = item.as_str()?.trim_matches(ends);
        if text.is_empty() {
            return None;
        }
        if text.contains('.') {
            let glob = Value::String(format!("{prefix}{text}"));
            if !moved.contains(&glob) {
                moved.push(glob);
            }
            any_moved = true;
        } else {
            kept.push(Value::String(text.to_owned()));
        }
    }
    if !any_moved {
        return None;
    }
    if kept.is_empty() {
        row.shift_remove(field.as_str());
    } else {
        row.insert(field.clone(), Value::Array(kept));
    }
    row.insert(to.to_owned(), Value::Array(moved));
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    row.retain(|name, _| {
        !crate::contracts::BRIEF_FIELDS.contains(&name.as_str())
            && !state.is_some_and(|state| state.contains(name))
    });
    let request = serde_json::json!({ "queries": [row] });
    check(tool_name, &request).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The owner and repository a row names in one value where the schema
/// takes two: `"owner/repo"`, or a github.com URL, sent as `repo` or
/// `owner`. `None` for a name alone or another host.
pub(crate) fn named_repository(row: &serde_json::Map<String, Value>) -> Option<(String, String)> {
    let name = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    ["repo", "owner"].into_iter().find_map(|field| {
        let text = row.get(field)?.as_str()?.trim();
        let (path, url) = match text.split_once("://") {
            Some((scheme, rest)) => {
                let (host, path) = rest.split_once('/')?;
                let github = matches!(scheme, "https" | "http")
                    && ["github.com", "www.github.com"]
                        .iter()
                        .any(|known| host.eq_ignore_ascii_case(known));
                github.then_some((path, true))?
            }
            None => (text.strip_prefix("github.com/").unwrap_or(text), false),
        };
        let mut segments = path.split('/').filter(|segment| !segment.is_empty());
        let owner = segments.next()?;
        let repo = segments.next()?;
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        // Bare text names exactly `owner/repo`; a URL may go on into the tree.
        if !url && segments.next().is_some() {
            return None;
        }
        (name(owner) && name(repo)).then(|| (owner.to_owned(), repo.to_owned()))
    })
}

/// Retain the explicit merged selection and drop the conflicting state.
fn merged_state_example(tool: &str, sent: &Value, issue: &ValidationIssue) -> Option<String> {
    let [queries, index, fields @ .., _] = issue.path.as_slice() else {
        return None;
    };
    if queries != "queries" {
        return None;
    }
    let mut row = sent[queries].get(index.parse::<usize>().ok()?)?.clone();
    row.pointer_mut(&crate::json_pointer::of(fields))?
        .as_object_mut()?
        .shift_remove("state");
    let request = serde_json::json!({ "queries": [row] });
    check(tool, &request).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The first rejected row with each field its issues refuse by one declared
/// name (`…; use '<field>'.`) sent under that name.
struct Renamed {
    /// The row's path (`queries`, `<n>`).
    row: Vec<String>,
    /// The declared fields the renames supply, by their path in the row.
    places: Vec<Vec<String>>,
    /// The request of that row alone, each renamed field holding the value
    /// sent, as it is or in the one typed reading its schema gives
    /// (`super::repair::lenient_value`: the reading a declared field gets);
    /// `None` when a value carries over in neither.
    request: Option<Value>,
}

impl Renamed {
    /// Whether a rename supplies the field at `path`.
    fn supplies(&self, path: &[String]) -> bool {
        path.strip_prefix(self.row.as_slice())
            .is_some_and(|place| self.places.iter().any(|supplied| supplied == place))
    }
}

/// The one declared field an unknown field's `message` says to use
/// (`unknown_field_message`); `None` for a choice of several or any other
/// repair.
fn meant_field(message: &str) -> Option<&str> {
    let (_, after) = message.split_once("; use '")?;
    let (field, rest) = after.split_once('\'')?;
    let one = rest == "."
        || ["; it requires ", ": {", " ("]
            .iter()
            .any(|more| rest.starts_with(more));
    one.then_some(field)
}

/// [`Renamed`] of the first rejected row of `sent`; `None` when none of its
/// fields is refused by one declared name.
fn renamed_row(tool_name: &str, error: &ContractValidationError, sent: &Value) -> Option<Renamed> {
    let [queries, index, ..] = error.issues.first()?.path.as_slice() else {
        return None;
    };
    let row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    // Each rename: where the field was sent in the row, and the name meant.
    let renames = error
        .issues
        .iter()
        .filter(|issue| issue.rule_id == "schema.unknown-field")
        .filter_map(|issue| {
            let [at, n, place @ ..] = issue.path.as_slice() else {
                return None;
            };
            if at != queries || n != index {
                return None;
            }
            let message = unknown_field_message(
                tool_name,
                issue,
                Row {
                    unselected: unselected_row(error, issue),
                    operation: row_operation(issue, sent),
                    request: sent,
                },
            );
            Some((place.split_last()?, meant_field(&message)?.to_owned()))
        })
        .collect::<Vec<_>>();
    if renames.is_empty() {
        return None;
    }
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    // The call's brief and page position describe the call, not its form.
    let mut shown = Value::Object(
        row.iter()
            .filter(|(field, _)| {
                !crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                    && !state.is_some_and(|state| state.contains(*field))
            })
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect(),
    );
    let mut carried = true;
    let mut places = Vec::new();
    for ((field, holder), meant) in renames {
        let place = [holder, std::slice::from_ref(&meant)].concat();
        let at = crate::json_pointer::of(holder);
        if let Some(value) = shown.pointer(&at).and_then(|held| held.get(field)).cloned() {
            let stands = |candidate: &Value| match check(
                tool_name,
                &serde_json::json!({ "queries": [candidate] }),
            ) {
                Ok(()) => true,
                Err(error) => !error.issues.iter().any(|issue| {
                    issue
                        .path
                        .get(2..)
                        .is_some_and(|path| path.starts_with(&place))
                }),
            };
            let next = (!translated(field, &meant))
                .then(|| {
                    let read = readings(tool_name, &place, &value);
                    let repaired =
                        read_by(tool_name, &place, &value, super::repair::repaired_value);
                    read.into_iter().chain(repaired)
                })
                .into_iter()
                .flatten()
                .filter_map(|reading| renamed_at(&shown, &at, field, (&meant, reading)))
                .find(stands);
            match next {
                Some(next) => shown = next,
                None => carried = false,
            }
        }
        places.push(place);
    }
    Some(Renamed {
        row: vec![queries.clone(), index.clone()],
        places,
        request: carried.then(|| serde_json::json!({ "queries": [shown] })),
    })
}

/// `row` with `field` of its object at `at` sent as `meant`, in its place, so
/// the row reads as it was sent.
fn renamed_at(row: &Value, at: &str, field: &str, (meant, value): (&str, Value)) -> Option<Value> {
    let mut row = row.clone();
    let held = row.pointer_mut(at)?.as_object_mut()?;
    *held = std::mem::take(held)
        .into_iter()
        .map(|(name, held)| {
            if name == field {
                (meant.to_owned(), value.clone())
            } else {
                (name, held)
            }
        })
        .collect();
    Some(row)
}

/// `sent` as the field at `place` of a row of `tool_name` may hold it: as it
/// is, then in the one typed reading each schema of the field gives.
fn readings(tool_name: &str, place: &[String], sent: &Value) -> Vec<Value> {
    let mut readings = vec![sent.clone()];
    for read in read_by(tool_name, place, sent, super::repair::lenient_value) {
        if !readings.contains(&read) {
            readings.push(read);
        }
    }
    readings
}

/// What `read` makes of `sent` by each schema of the field at `place` of a row
/// of `tool_name`.
fn read_by(
    tool_name: &str,
    place: &[String],
    sent: &Value,
    read: fn(&Value, &Value, &Value) -> Option<Value>,
) -> Vec<Value> {
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return Vec::new();
    };
    let schema = super::super::resolve_ref(&tool["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    schemas_at(schema, defs, place)
        .into_iter()
        .filter_map(|schema| read(schema, defs, sent))
        .collect()
}

/// Whether the field at `place` of a row of `tool_name` takes `sent`, as it is
/// or as it is read.
pub(super) fn takes_value(tool_name: &str, place: &[String], sent: &Value) -> bool {
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return true;
    };
    let schema = super::super::resolve_ref(&tool["querySchema"], &Value::Null);
    let schemas = schemas_at(schema, &schema["$defs"], place);
    readings(tool_name, place, sent).iter().any(|reading| {
        schemas
            .iter()
            .any(|field| super::repair::fits(schema, field, reading))
    })
}

/// What an unknown field's message reads of the row holding it.
pub(super) struct Row<'a> {
    /// The row lacks its form selector (`operation`): the fields of every
    /// form are its allowed ones ([`unselected_row`]).
    pub(super) unselected: bool,
    /// The `operation` the row sent, when the request was sent.
    pub(super) operation: Option<&'a str>,
    /// The request as sent (`null` when unknown).
    pub(super) request: &'a Value,
}

/// The `operation` the row holding `issue` sent (`queries.<n>.…`).
fn row_operation<'a>(issue: &ValidationIssue, sent: &'a Value) -> Option<&'a str> {
    let [queries, index, ..] = issue.path.as_slice() else {
        return None;
    };
    (queries == "queries")
        .then(|| sent["queries"].get(index.parse::<usize>().ok()?)?["operation"].as_str())
        .flatten()
}

/// Whether some form of `tool_name` that runs `operation` takes `field`:
/// every form, when the row names no operation or no form lists it.
pub(super) fn operation_takes(tool_name: &str, operation: Option<&str>, field: &str) -> bool {
    let Some(operation) = operation else {
        return true;
    };
    let variants = crate::contracts::cli_presentation()
        .ok()
        .and_then(|presentation| {
            presentation["tools"]
                .as_array()?
                .iter()
                .find(|entry| entry["name"] == tool_name)?["views"]["variants"]["variants"]
                .as_array()
        })
        .map_or(&[][..], Vec::as_slice);
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    let running = variants
        .iter()
        .filter(|variant| names(variant, "operations", operation))
        .collect::<Vec<_>>();
    running.is_empty()
        || running
            .iter()
            .any(|variant| names(variant, "fields", field))
}

/// The position of the issue that should lead when the first says only that
/// a form selector (`operation`) is missing: the same row's first wrong value.
/// That value is wrong under any form, and the fields a missing selector
/// leaves unknown are guesses from a form that was scored, not chosen.
fn sent_value_lead(issues: &[&ValidationIssue]) -> Option<usize> {
    let first = issues.first()?;
    let row = first.path.get(..first.path.len().checked_sub(1)?)?;
    let selector_missing = first.rule_id == "schema.required"
        && first
            .schema
            .as_ref()
            .is_some_and(|schema| schema.get("const").is_some() || schema.get("enum").is_some());
    selector_missing
        .then(|| {
            issues.iter().position(|issue| {
                issue.path.starts_with(row)
                    && !matches!(
                        issue.rule_id.as_str(),
                        "schema.required" | "schema.unknown-field"
                    )
            })
        })
        .flatten()
}

/// Whether the row holding `issue` lacks its form selector (`operation`):
/// the form its issues come from was then scored, not chosen, so its fields
/// are not the row's allowed fields.
fn unselected_row(error: &ContractValidationError, issue: &ValidationIssue) -> bool {
    let row = &issue.path[..issue.path.len().saturating_sub(1)];
    error.issues.iter().any(|other| {
        other.rule_id == "schema.required"
            && other.path.len() == row.len() + 1
            && other.path.starts_with(row)
            && other
                .schema
                .as_ref()
                .is_some_and(|schema| schema.get("const").is_some() || schema.get("enum").is_some())
    })
}

/// A request that mixes the form a field holds alone (`cursor`) with
/// another form's fields: a resumed call is that field and nothing else.
fn mixed_with_whole_request(tool_name: &str, issue: &ValidationIssue) -> Option<String> {
    if issue.rule_id != "schema.union-mixed" || !issue.path.is_empty() {
        return None;
    }
    let alone = whole_request_field(tool_name)?;
    let forms = issue.schema.as_ref()?["forms"].as_array()?;
    let fields = |form: &Value| {
        form.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let others = forms
        .iter()
        .map(fields)
        .find(|form| *form != [alone.as_str()])?;
    forms
        .iter()
        .any(|form| fields(form) == [alone.as_str()])
        .then(|| {
            let others = others.iter().map(String::as_str).collect::<Vec<_>>();
            alone_rule(&alone, &others)
        })
}

/// The rule of the field a request holds alone (`cursor`), against the
/// fields `others` of a new request.
pub(super) fn alone_rule(alone: &str, others: &[&str]) -> String {
    let others = others
        .iter()
        .map(|field| format!("'{field}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "Resume the request with {alone} alone. Copy {{\"{alone}\":\"…\"}} from next. Omit {others}."
    )
}

/// The fields of a request form that select it: every property but the
/// call's brief ([`crate::contracts::BRIEF_FIELDS`]), which rides every form.
fn form_fields(properties: &serde_json::Map<String, Value>) -> impl Iterator<Item = &String> {
    properties
        .keys()
        .filter(|name| !crate::contracts::BRIEF_FIELDS.contains(&name.as_str()))
}

/// The field `tool_name`'s request envelope holds alone in one of its forms
/// (`cursor`, beside nothing but the call's brief), when exactly one form is
/// a single field.
pub(super) fn whole_request_field(tool_name: &str) -> Option<String> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let input = &crate::contracts::tool_contract(tool).ok()?["inputSchema"];
    let mut alone = input["anyOf"].as_array()?.iter().filter_map(|form| {
        let form = crate::contracts::resolve_ref(form, &input["$defs"]);
        let properties = form["properties"].as_object()?;
        let mut names = form_fields(properties);
        match (names.next(), names.next()) {
            (Some(name), None) => Some(name.clone()),
            _ => None,
        }
    });
    let field = alone.next()?;
    alone.next().is_none().then_some(field)
}

/// For an unknown field directly in a query row (`queries.N.field`) that
/// `tool_name`'s request envelope declares: whether its envelope form holds
/// that field alone (`{cursor}`), or beside `queries` (`responseChars`).
pub(super) fn misplaced_request_field(tool_name: &str, issue: &ValidationIssue) -> Option<bool> {
    let [queries, _, field] = issue.path.as_slice() else {
        return None;
    };
    if issue.rule_id != "schema.unknown-field" || queries != "queries" {
        return None;
    }
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let input = &crate::contracts::tool_contract(tool).ok()?["inputSchema"];
    input["anyOf"].as_array()?.iter().find_map(|form| {
        let form = crate::contracts::resolve_ref(form, &input["$defs"]);
        let properties = form["properties"].as_object()?;
        properties.contains_key(field.as_str()).then(|| {
            !crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                && form_fields(properties).count() == 1
        })
    })
}

/// The error envelope every surface returns for a call that never reached a
/// tool: the error and, when there are more, its other repair details. The
/// caller knows the tool; `error` (not `results`) marks the envelope.
pub fn tool_error(error: &str, details: Vec<String>) -> Value {
    let mut value = serde_json::json!({ "error": error });
    if !details.is_empty() {
        value["details"] = serde_json::json!(details);
    }
    value
}

/// Repair details as one error: the first names the fix, the rest follow,
/// then the call's `reference` (`call_reference`).
fn issues_error(mut details: Vec<String>, reference: Vec<String>) -> Value {
    let first = if details.is_empty() {
        "Invalid input.".to_owned()
    } else {
        details.remove(0)
    };
    details.extend(reference);
    tool_error(&first, details)
}

/// Core-authored guidance for a required field the request gets wrong: the
/// field's contract `x-requiredMessage`, rendered after `Missing required
/// field: <name>` as MCP renders the core message, and after a value outside
/// the field's range (`Number is outside the allowed range`), where the
/// writer needs the same help finding the value.
fn required_guidance<'a>(tool_name: &str, issue: &'a ValidationIssue) -> Option<&'a str> {
    if !matches!(issue.rule_id.as_str(), "schema.required" | "schema.range") {
        return None;
    }
    let core = issue
        .schema
        .as_ref()
        .and_then(|schema| schema.get("x-requiredMessage")?.as_str());
    // An item number cannot be shown in an example (any number reads as a
    // real one): the message says where to find it.
    core.or_else(|| {
        (tool_name == "ghGetHistoryItem"
            && issue.rule_id == "schema.required"
            && issue.path.last().is_some_and(|field| field == "number"))
        .then_some("PR or issue number; find one with ghSearchHistory")
    })
}
