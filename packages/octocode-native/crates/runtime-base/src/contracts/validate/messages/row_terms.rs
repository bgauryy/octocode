use super::super::answers::check;
use super::super::sample::{placeholder, sampled};
use super::super::{ContractValidationError, ValidationIssue};
use super::examples::{in_order, without_faults};
use super::named_repository;
use serde_json::Value;

/// `example`, core's request of a form, in the rejected row's own terms, so
/// copying it runs what the row asked. One rule holds for every tool
/// (`rule_tests`):
/// - It keeps what the row sent without an issue, apart from its brief
///   (`crate::contracts::BRIEF_FIELDS`) and page position (its state fields),
///   which describe the call rather than its form.
/// - A value at fault stays in the reading its field gives it (`sampled`: a
///   pair put in order, one value as a list, a number as its nearest bound),
///   or leaves with its field. For an unknown operation, the example names
///   the suggested form explicitly. The original call remains rejected.
/// - It adds only what the request cannot run without, as a visible
///   placeholder (`placeholder`) for a text, never core's value, which reads as
///   the caller's own.
///
/// Each change is kept only while the request validates, so the example stays
/// one the tool accepts. A row at fault as a whole (two forms mixed) names no
/// field at fault: its own values stand wherever the request still validates,
/// so a commit row mixing `keywords` and `path` is shown its own repository's
/// search. `None` when a value the request needs cannot be kept.
pub(super) fn in_row_terms(
    tool_name: &str,
    example: &Value,
    rejected: Option<&Rejected<'_>>,
) -> Option<Value> {
    let (
        Some(Rejected {
            row,
            faulted,
            faults,
            formed,
            ..
        }),
        Some(fields),
    ) = (rejected, example.as_object())
    else {
        return Some(example.clone());
    };
    let accepted = |candidate: &serde_json::Map<String, Value>| {
        check(tool_name, &serde_json::json!({ "queries": [candidate] })).is_ok()
    };
    // A repository sent as one value names both fields the example sets.
    let named = named_repository(row);
    let mut shown = fields.clone();
    // The fields of the example that hold core's value still.
    let mut unplaced = Vec::new();
    for (field, value) in fields {
        let derived = named
            .as_ref()
            .and_then(|(owner, repo)| match field.as_str() {
                "owner" => Some(owner),
                "repo" => Some(repo),
                _ => None,
            })
            .filter(|_| row.get(field).is_none() || faulted.contains(field))
            .map(|text| Value::String(text.clone()));
        // The tool's one text field shows the text the row means where its
        // own does not read (`text_query::meant_text`).
        let meant_text = crate::id::ToolId::from_name(tool_name)
            .filter(|tool| crate::contracts::text_query::field(*tool) == Some(field.as_str()))
            .and_then(|tool| crate::contracts::text_query::meant_text(tool, row));
        let candidates = derived
            .into_iter()
            .chain(meant_text)
            .chain(match row.get(field) {
                Some(own) if !faulted.contains(field) => vec![own.clone()],
                Some(own) => {
                    let inside = faults
                        .iter()
                        .filter(|fault| fault.first() == Some(field))
                        .map(Vec::as_slice)
                        .collect::<Vec<_>>();
                    // An ordered pair sent out of order is shown in order, both
                    // bounds kept (`in_order`).
                    // A field refused only for its form keeps the value sent
                    // in the form the example runs.
                    let mut candidates = formed
                        .contains(field)
                        .then(|| own.clone())
                        .into_iter()
                        .collect::<Vec<_>>();
                    candidates.extend(in_order(tool_name, own, &inside));
                    // A list where the field takes one value holds the values
                    // sent: the example shows the first the field takes.
                    let listed = own.is_array() && !value.is_array();
                    if listed || !inside.iter().any(|fault| fault.len() == 1) {
                        candidates.extend(sampled(tool_name, row, own, &inside));
                    }
                    candidates.extend(without_faults(own, &inside));
                    if candidates.is_empty() {
                        candidates.extend(sampled(tool_name, row, own, &inside));
                    }
                    // Never repair an unknown operation by silently running
                    // the default. Show the nearest form's explicit operation
                    // in the labelled example only, after literal repairs.
                    if field == "operation" && own.is_string() && value.is_string() {
                        candidates.push(value.clone());
                    }
                    // Left out where no reading of it stands.
                    candidates.push(Value::Null);
                    candidates
                }
                // A row that sent inline source to a form that reads files
                // names the file it means: left out, the walk's default root
                // would read a whole repository.
                None if field == "path" && row.contains_key("content") => {
                    placeholder(field, value).into_iter().collect::<Vec<_>>()
                }
                // Left out, then a placeholder where the request needs it.
                None => std::iter::once(Value::Null)
                    .chain(placeholder(field, value))
                    .collect::<Vec<_>>(),
            });
        let placed = candidates.into_iter().find_map(|value| {
            let mut candidate = shown.clone();
            if value.is_null() {
                candidate.shift_remove(field);
            } else {
                candidate.insert(field.clone(), value);
            }
            accepted(&candidate).then_some(candidate)
        });
        match placed {
            Some(candidate) => shown = candidate,
            None => unplaced.push(field),
        }
    }
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    let is_of_the_call = |field: &String| {
        crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
            || state.is_some_and(|state| state.contains(field))
    };
    for (field, value) in row.iter() {
        let placed = shown.contains_key(field) && !unplaced.contains(&field);
        if is_of_the_call(field) || placed || faulted.contains(field) {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.insert(field.clone(), value.clone());
        if accepted(&candidate) {
            shown = candidate;
            unplaced.retain(|known| *known != field);
        }
    }
    // Core's value of a field the row sent asks what the row did not.
    if unplaced.iter().any(|field| row.contains_key(*field)) {
        return None;
    }
    // A field at fault that the example does not set stays in the example,
    // in a shape its schema accepts.
    for field in faulted {
        if shown.contains_key(field) || is_of_the_call(field) {
            continue;
        }
        let Some(own) = row.get(field) else {
            continue;
        };
        let inside = faults
            .iter()
            .filter(|fault| fault.first() == Some(field))
            .map(Vec::as_slice)
            .collect::<Vec<_>>();
        let mut candidates = sampled(tool_name, row, own, &inside);
        if !inside.iter().any(|fault| fault.len() == 1) {
            candidates.extend(without_faults(own, &inside));
        }
        for value in candidates {
            let mut candidate = shown.clone();
            candidate.insert(field.clone(), value);
            if accepted(&candidate) {
                shown = candidate;
                break;
            }
        }
    }
    // Inline source sent to a form that reads files names the file it means
    // even where the form's example sets no `path`: left out, the walk's
    // default root would read a whole repository.
    if row.contains_key("content")
        && faulted.iter().any(|field| field == "content")
        && !shown.contains_key("content")
        && !shown.contains_key("path")
    {
        let mut candidate = shown.clone();
        if let Some(path) = placeholder("path", &Value::String(String::new())) {
            candidate.insert("path".into(), path);
            if accepted(&candidate) {
                shown = candidate;
            }
        }
    }
    // A field the row lacks that fields it sent need (`view` for `unique`):
    // the first literal its schema names that lets one of them stand, with
    // every sent field that then stands.
    let pending = row
        .iter()
        .filter(|(field, _)| {
            !is_of_the_call(field) && !shown.contains_key(*field) && !faulted.contains(field)
        })
        .collect::<Vec<_>>();
    for field in faulted {
        if pending.is_empty()
            || shown.contains_key(field)
            || row.contains_key(field)
            || is_of_the_call(field)
        {
            continue;
        }
        for literal in super::super::sample::literals(tool_name, std::slice::from_ref(field)) {
            let mut candidate = shown.clone();
            candidate.insert(field.clone(), literal);
            let alone = candidate.len();
            for (name, value) in &pending {
                let mut with = candidate.clone();
                with.insert((*name).clone(), (*value).clone());
                if accepted(&with) {
                    candidate = with;
                }
            }
            if candidate.len() > alone {
                shown = candidate;
                break;
            }
        }
    }
    // What the form's example brought and the request now runs without.
    for (field, value) in fields {
        let core = shown.get(field) == Some(value)
            || placeholder(field, value).as_ref() == shown.get(field);
        // Inline source names the file it means (above).
        let named = field == "path" && row.contains_key("content");
        if row.contains_key(field) || !core || named {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.shift_remove(field);
        if accepted(&candidate) {
            shown = candidate;
        }
    }
    Some(Value::Object(shown))
}

/// The rejected row with each value outside its enum replaced by the one literal
/// its message says it means (`sort` with `by: "modified"`, which means
/// `modifiedAt`), its brief and page position aside: what else the row gets wrong
/// is then said in terms of what it meant. `None` when no message names one.
pub(super) fn with_meant_values(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    if rejected.meant.is_empty() {
        return None;
    }
    let mut repaired = Value::Object(rejected.without_call_fields(tool_name));
    for (path, literal) in &rejected.meant {
        repaired = with_literal(repaired, path, literal)?;
    }
    let sent = rejected.row.get("operation").and_then(Value::as_str);
    if let Some(sent) = sent.filter(|_| repaired["operation"] == "refs")
        && repaired.get("refKinds").is_none()
    {
        // The kind of ref the operation sent named is the one it asked for.
        for kind in ["tags", "branches"] {
            let mut narrowed = repaired.clone();
            narrowed["refKinds"] = serde_json::json!([kind]);
            let named = super::super::repair::same_name(sent, kind)
                || kind.starts_with(&sent.to_ascii_lowercase());
            if named && check(tool_name, &serde_json::json!({ "queries": [narrowed] })).is_ok() {
                repaired = narrowed;
                break;
            }
        }
    }
    Some(serde_json::json!({ "queries": [repaired] }))
}

/// The rejected row with a regular expression its form does not take as the
/// globs that ask the same of that form (`own_globs`), its brief and page
/// position aside. `None` when no field at fault is one.
pub(super) fn with_own_globs(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    let (field, (globs, value)) = rejected.faulted.iter().find_map(|field| {
        super::vocabulary::own_globs(tool_name, rejected.row, field).map(|own| (field, own))
    })?;
    let mut row = rejected.without_call_fields(tool_name);
    row.shift_remove(field);
    row.insert(globs.to_owned(), value);
    Some(serde_json::json!({ "queries": [row] }))
}

/// The form of `variants` that takes the most fields of `row`, among those
/// of the `operation` it names when any form has it; on a tie, the one whose
/// example shares the most of the row's values (a Maven row is shown the
/// Maven example, not the first form's npm one); then the first.
pub(super) fn nearest_form<'a>(
    variants: &'a [Value],
    row: Option<&serde_json::Map<String, Value>>,
) -> Option<&'a Value> {
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    // A list of operations names the first that is one.
    let operations = match row.and_then(|row| row.get("operation")) {
        Some(Value::Array(listed)) => listed.as_slice(),
        Some(one) => std::slice::from_ref(one),
        None => &[],
    };
    let of_operation = operations
        .iter()
        .filter_map(Value::as_str)
        .map(|operation| {
            variants
                .iter()
                .filter(|variant| names(variant, "operations", operation))
                .collect::<Vec<_>>()
        })
        .find(|forms| !forms.is_empty())
        .unwrap_or_default();
    let forms = if of_operation.is_empty() {
        variants.iter().collect()
    } else {
        of_operation
    };
    let taken = |variant: &Value| {
        row.map_or((0, 0), |row| {
            let fields = row
                .keys()
                .filter(|field| names(variant, "fields", field))
                .count();
            let shared = row
                .iter()
                .filter(|(field, value)| variant["example"].get(field.as_str()) == Some(value))
                .count();
            (fields, shared)
        })
    };
    let mut nearest: Option<(&Value, (usize, usize))> = None;
    for form in forms {
        let score = taken(form);
        if nearest.is_none_or(|(_, most)| score > most) {
            nearest = Some((form, score));
        }
    }
    nearest.map(|(form, _)| form)
}

/// A rejected row as it was sent, and the row fields its issues name.
pub(super) struct Rejected<'a> {
    pub(super) row: &'a serde_json::Map<String, Value>,
    /// The row's index in `queries`, as its issues' paths state it.
    pub(super) index: String,
    /// The fields the row's issues name; none for an issue of the row as a
    /// whole, whose fields stand only where the request validates.
    pub(super) faulted: Vec<String>,
    /// Each issue's path under the row (`source`, `query`, `bogusField`).
    pub(super) faults: Vec<Vec<String>>,
    /// Each value outside its enum whose message names the one literal it
    /// means (`use "modifiedAt"`): its path under the row, and that literal.
    pub(super) meant: Vec<(Vec<String>, Value)>,
    /// The row fields an issue names that the row lacks.
    pub(super) missing: Vec<String>,
    /// Each text, number or boolean sent where another type is declared,
    /// whose message states the form to send (`…; send [\"x\"], not \"x\"`):
    /// its path under the row, and the value.
    pub(super) mistyped: Vec<(Vec<String>, Value)>,
    /// The selector values (`{"operation":"search"}`) that admit every field
    /// the row's issues refuse, when each issue is such a field and one
    /// switch admits them all (`siblingSwitch`, set by union validation).
    pub(super) switch: Option<&'a serde_json::Map<String, Value>>,
    /// The fields refused only because another form takes them
    /// (`siblingRequires`): their values are the caller's, and stand
    /// wherever the example runs that form.
    pub(super) formed: Vec<String>,
}

impl Rejected<'_> {
    /// The row without its brief and page position, which describe the call
    /// rather than what it asks.
    pub(super) fn without_call_fields(&self, tool_name: &str) -> serde_json::Map<String, Value> {
        let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
        self.row
            .iter()
            .filter(|(field, _)| {
                !crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
                    && !state.is_some_and(|state| state.contains(*field))
            })
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect()
    }

    /// Whether `example` (a row) holds each mistyped value where it was
    /// sent, as it is or inside the value shown there (`"x"` in `["x"]`,
    /// `5` as `"5"`).
    pub(super) fn holds_mistyped(&self, example: &Value) -> bool {
        fn text(value: &Value) -> String {
            match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            }
        }
        fn holds(shown: &Value, sent: &str) -> bool {
            match shown {
                Value::Array(items) => items.iter().any(|item| holds(item, sent)),
                Value::Object(fields) => fields.values().any(|value| holds(value, sent)),
                Value::Null => false,
                scalar => text(scalar) == sent,
            }
        }
        self.mistyped.iter().all(|(path, sent)| {
            example
                .pointer(&crate::json_pointer::of(path))
                .is_some_and(|shown| holds(shown, &text(sent)))
        })
    }
}

/// The one literal an enum issue's message says its value means
/// (`super::super::literals::enum_message`: `…; use "<literal>"; allowed: …`);
/// `None` for any other issue, or a choice of several.
fn meant_literal(issue: &ValidationIssue) -> Option<Value> {
    if issue.rule_id != "schema.enum" {
        return None;
    }
    let (_, after) = issue.message.split_once("; use \"")?;
    let (literal, _) = after.split_once("\"; allowed: ")?;
    (!literal.contains('"')).then(|| Value::String(literal.to_owned()))
}

/// `value` with `literal` at `path` under it (object keys, array indexes);
/// `None` when the path is not there.
fn with_literal(mut value: Value, path: &[String], literal: &Value) -> Option<Value> {
    let mut at = &mut value;
    for segment in path {
        at = match at {
            Value::Object(fields) => fields.get_mut(segment)?,
            Value::Array(items) => items.get_mut(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    *at = literal.clone();
    Some(value)
}

/// The first rejected row of `sent`, read at the row index its first issue's
/// path states (`queries.<n>.…`), with the fields that row's issues name. An
/// input guard's path names a value inside its field (`keywords[]`,
/// `outer.key`): the field is the one at fault.
pub(super) fn sent_row<'a>(
    error: &'a ContractValidationError,
    sent: &'a Value,
) -> Option<Rejected<'a>> {
    let path = &error.issues.iter().find(|issue| !issue.is_note())?.path;
    let [queries, index, ..] = path.as_slice() else {
        return None;
    };
    if queries != "queries" {
        return None;
    }
    let row = sent["queries"]
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    let mut faulted = Vec::new();
    let mut faults = Vec::new();
    let mut meant = Vec::new();
    let mut missing = Vec::new();
    let mut mistyped = Vec::new();
    let mut switches = Vec::new();
    let mut formed = Vec::new();
    let mut misvalued = Vec::new();
    // A note on other issues names no fault: the example keeps what it
    // points at the caller's own.
    for issue in error.issues.iter().filter(|issue| !issue.is_note()) {
        if let [queries, at, field, ..] = issue.path.as_slice()
            && queries == "queries"
            && at == index
        {
            let of_another_form = issue.path.len() == 3
                && issue
                    .schema
                    .as_ref()
                    .is_some_and(|schema| schema.get("siblingRequires").is_some());
            if of_another_form {
                formed.push(field.clone());
            } else {
                misvalued.push(field.clone());
            }
            switches.push(
                issue
                    .schema
                    .as_ref()
                    .and_then(|schema| schema["siblingSwitch"].as_object()),
            );
            if let Some(literal) = meant_literal(issue) {
                meant.push((issue.path[2..].to_vec(), literal));
            }
            if issue.path.len() == 3 && !row.contains_key(field) && !missing.contains(field) {
                missing.push(field.clone());
            }
            if issue.rule_id == "schema.type"
                && (issue.message.contains("send ")
                    || issue
                        .schema
                        .as_ref()
                        .is_some_and(|schema| schema["type"] == "object"))
                && let Some(sent) = issue.received.as_ref()
                && (sent.is_string() || sent.is_number() || sent.is_boolean())
            {
                mistyped.push((issue.path[2..].to_vec(), sent.clone()));
            }
            let field = field.split(['.', '[']).next().unwrap_or(field);
            faulted.push(field.to_owned());
            let mut under = vec![field.to_owned()];
            under.extend(issue.path[3..].iter().cloned());
            faults.push(under);
        }
    }
    let switch = switches
        .first()
        .copied()
        .flatten()
        .filter(|first| switches.iter().all(|switch| *switch == Some(*first)));
    formed.retain(|field| !misvalued.contains(field));
    Some(Rejected {
        row,
        index: index.clone(),
        faulted,
        faults,
        meant,
        missing,
        mistyped,
        switch,
        formed,
    })
}
