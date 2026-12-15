use super::super::answers::check;
use super::super::sample::{placeholder, sampled};
use super::super::{ContractValidationError, ValidationIssue};
use super::examples::{in_order, without_faults};
use super::named_repository;
use serde_json::Value;

/// `example` in the rejected row's own terms, so copying it runs what the
/// row asked: the row's value of each field the example sets that the row
/// sent without an issue (a graphBuild of `src` is shown a graphBuild of
/// `src`, not of the whole workspace), a placeholder or else the example's
/// value of a field at fault, no field the row did not send that the request runs without, and
/// each other field the row sent without an issue (a graphQuery `hubs` keeps
/// its `path`), apart from its brief (`crate::contracts::BRIEF_FIELDS`) and page position
/// (its state fields), which describe the call rather than its form. A
/// field at fault only by a value its message names the meaning of (`sort`
/// with `by: "modified"`, which means `modifiedAt`) is the row's own with
/// that value, so the example still asks what the row did. A text field at
/// fault as a whole shows a visible placeholder (`placeholder`), so the
/// example never pairs core's values with the row's own. Each change is
/// kept only while the request validates, so the example stays one the tool
/// accepts. A row at fault as a whole (two forms mixed) names no field at
/// fault: its own values stand wherever the request still validates, so a
/// commit row mixing `keywords` and `path` is shown its own repository's
/// search, not core's example repository. A field whose faults all lie
/// inside it is the row's own with those keys removed (a clasify
/// `source.query` keeps the tool it names). A required value the row lacks
/// is a visible placeholder (`placeholder`), never core's example value.
pub(super) fn in_row_terms(
    tool_name: &str,
    example: &Value,
    rejected: Option<&Rejected<'_>>,
) -> Value {
    let (
        Some(Rejected {
            row,
            faulted,
            faults,
            meant,
            formed,
            ..
        }),
        Some(fields),
    ) = (rejected, example.as_object())
    else {
        return example.clone();
    };
    let accepted = |candidate: &serde_json::Map<String, Value>| {
        check(tool_name, &serde_json::json!({ "queries": [candidate] })).is_ok()
    };
    // A repository sent as one value names both fields the example sets.
    let named = named_repository(row);
    let mut shown = fields.clone();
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
                    // A value at fault as a whole shows a placeholder before
                    // core's example value, which beside the row's own values
                    // could name something that does not exist (core's owner
                    // with the row's repository). Where the field takes no
                    // placeholder (an object), the value sent in the shape the
                    // field takes stands in.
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
                        candidates.extend(placeholder(field, value));
                    }
                    if candidates.is_empty() {
                        candidates.extend(sampled(tool_name, row, own, &inside));
                    }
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
        for value in candidates {
            let mut candidate = shown.clone();
            if value.is_null() {
                candidate.shift_remove(field);
            } else {
                candidate.insert(field.clone(), value);
            }
            if accepted(&candidate) {
                shown = candidate;
                break;
            }
        }
    }
    let state = crate::id::ToolId::from_name(tool_name).map(crate::contracts::state_fields);
    let is_of_the_call = |field: &String| {
        crate::contracts::BRIEF_FIELDS.contains(&field.as_str())
            || state.is_some_and(|state| state.contains(field))
    };
    for (field, value) in row.iter() {
        if is_of_the_call(field) || shown.contains_key(field) || faulted.contains(field) {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.insert(field.clone(), value.clone());
        if accepted(&candidate) {
            shown = candidate;
        }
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
    // A field at fault by values whose meaning the messages name: the
    // row's own, each such value replaced by the literal it means.
    let mut repaired = Value::Object((*row).clone());
    for (path, literal) in meant {
        repaired = with_literal(repaired.clone(), path, literal).unwrap_or(repaired);
    }
    for field in faulted {
        let Some(value) = repaired.get(field) else {
            continue;
        };
        if !meant.iter().any(|(path, _)| path.first() == Some(field)) {
            continue;
        }
        let mut candidate = shown.clone();
        candidate.insert(field.clone(), value.clone());
        if tool_name == "ghStructure"
            && field == "operation"
            && value == "refs"
            && !candidate.contains_key("refKinds")
            && let Some(sent_op) = row.get("operation").and_then(Value::as_str)
        {
            let kind = if super::super::repair::same_name(sent_op, "tag")
                || super::super::repair::same_name(sent_op, "tags")
            {
                Some("tags")
            } else if super::super::repair::same_name(sent_op, "branch")
                || super::super::repair::same_name(sent_op, "branches")
            {
                Some("branches")
            } else {
                None
            };
            if let Some(kind) = kind {
                let mut narrowed = candidate.clone();
                narrowed.insert("refKinds".into(), serde_json::json!([kind]));
                if accepted(&narrowed) {
                    candidate = narrowed;
                }
            }
        }
        if accepted(&candidate) {
            shown = candidate;
        }
    }
    Value::Object(shown)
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
    let path = &error.issues.first()?.path;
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
    for issue in &error.issues {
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
                && issue.message.contains("send ")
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
