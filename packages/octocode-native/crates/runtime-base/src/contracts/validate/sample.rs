//! Values a schema accepts, built from the schema alone: the shape a
//! rejected field is shown in when the request's own value cannot stand.

use super::super::schema_facts::{
    child_schemas, item_schemas, property_order, property_schemas, resolve_ref, schema_keyword,
};
use serde_json::Value;

/// How deep a sample descends into nested objects and lists.
const DEPTH: usize = 8;

/// A visible placeholder for a required `field` the rejected row lacks, in
/// the shape of the example's `value`: the field's name in capitals
/// (`repo` → `REPO`, `matchString` → `MATCH_STRING`), never a value that
/// reads as a real name. `None` for a value that is not text.
pub(super) fn placeholder(field: &str, value: &Value) -> Option<Value> {
    let mut name = String::new();
    for (at, character) in field.chars().enumerate() {
        if at > 0 && character.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(character.to_ascii_uppercase());
    }
    match value {
        Value::String(_) => Some(Value::String(name)),
        Value::Array(items) if items.first().is_some_and(Value::is_string) => {
            Some(Value::Array(vec![Value::String(name)]))
        }
        _ => None,
    }
}

/// The schemas that describe the value at `path` (object keys, list
/// indexes) under `schema`: one per form of the schema that declares it.
pub(crate) fn schemas_at<'a>(
    schema: &'a Value,
    defs: &'a Value,
    path: &[String],
) -> Vec<&'a Value> {
    let mut found = vec![schema];
    for segment in path {
        found = schemas_at_step(found, defs, segment);
    }
    found
}

/// [`schemas_at`] narrowed to the forms `row` does not select against, falling
/// back to [`schemas_at`] when `row`'s selectors match no form.
pub(super) fn row_field_schemas<'a>(
    schema: &'a Value,
    defs: &'a Value,
    field: &str,
    row: &Value,
) -> Vec<&'a Value> {
    let narrowed = children_of(schema, defs, field, Some(row), 0);
    if narrowed.is_empty() {
        schemas_at(schema, defs, &[field.to_owned()])
    } else {
        narrowed
    }
}

/// [`schemas_at`] for a fault inside `own` (the row's value of the field
/// `path` starts with): at each step, a form that pins a field to a literal
/// the row's value there does not hold is left out, so the schemas are
/// those of the form the row's own selector names (a clasify `choice`
/// question's `criteria`, not `noul`'s). A value whose selectors name no
/// form keeps every form.
fn schemas_of_own<'a>(
    schema: &'a Value,
    defs: &'a Value,
    path: &[String],
    own: &Value,
    row_holder: Option<&Value>,
) -> Vec<&'a Value> {
    let mut found = vec![schema];
    for (depth, segment) in path.iter().enumerate() {
        let holder = match depth.checked_sub(1) {
            Some(inside) => own.pointer(&crate::json_pointer::of(&path[1..=inside])),
            None => row_holder,
        };
        let narrowed = found
            .iter()
            .flat_map(|schema| children_of(schema, defs, segment, holder, 0))
            .collect::<Vec<_>>();
        found = if narrowed.is_empty() {
            schemas_at_step(found, defs, segment)
        } else {
            narrowed
        };
    }
    found
}

/// One step of [`schemas_at`]: the schemas of `segment` under each of `found`.
fn schemas_at_step<'a>(found: Vec<&'a Value>, defs: &'a Value, segment: &str) -> Vec<&'a Value> {
    found
        .into_iter()
        .flat_map(|schema| {
            if segment.parse::<usize>().is_ok() {
                item_schemas(schema, defs)
            } else {
                child_schemas(schema, defs, segment)
            }
        })
        .collect()
}

/// The schemas of `segment` under `schema` and under each form it composes,
/// apart from a form `holder` (the value that holds the segment) selects
/// against ([`selects_against`]).
fn children_of<'a>(
    schema: &'a Value,
    defs: &'a Value,
    segment: &str,
    holder: Option<&Value>,
    depth: usize,
) -> Vec<&'a Value> {
    let shape = resolve_ref(schema, defs);
    if depth > DEPTH || holder.is_some_and(|holder| selects_against(shape, defs, holder)) {
        return Vec::new();
    }
    let own = if segment.parse::<usize>().is_ok() {
        shape.get("items")
    } else {
        shape["properties"].get(segment).or_else(|| {
            shape
                .get("additionalProperties")
                .filter(|schema| schema.is_object())
        })
    };
    let mut found = own.into_iter().collect::<Vec<_>>();
    for composition in ["allOf", "oneOf", "anyOf"] {
        for form in shape[composition].as_array().into_iter().flatten() {
            found.extend(children_of(form, defs, segment, holder, depth + 1));
        }
    }
    found
}

/// Whether the object `value` holds a field that `shape` pins to other
/// literals (`const`, `enum`): the value names another form of the union
/// `shape` is a form of.
fn selects_against(shape: &Value, defs: &Value, value: &Value) -> bool {
    let (Some(fields), Some(properties)) = (value.as_object(), shape["properties"].as_object())
    else {
        return false;
    };
    properties.iter().any(|(name, property)| {
        let Some(held) = fields.get(name) else {
            return false;
        };
        let property = resolve_ref(property, defs);
        match (property.get("const"), property["enum"].as_array()) {
            (Some(constant), _) => constant != held,
            (None, Some(members)) => !members.contains(held),
            (None, None) => false,
        }
    })
}

/// A value `schema` accepts, or `None` when the schema gives no basis for
/// one (a text pattern, an unknown format). A declared `default`, `const`
/// or the first `enum` member stands for the value; an object holds each
/// required property (see [`sample_object`]); text is the placeholder of `name`
/// ([`placeholder`]) and a date is the epoch.
pub(crate) fn sample(schema: &Value, defs: &Value, name: &str) -> Option<Value> {
    sample_within(schema, defs, name, 0)
}

fn sample_within(schema: &Value, defs: &Value, name: &str, depth: usize) -> Option<Value> {
    if depth > DEPTH {
        return None;
    }
    if let Some(default) = schema_keyword(schema, defs, "default") {
        return Some(default.clone());
    }
    let shape = resolve_ref(schema, defs);
    if let Some(constant) = shape.get("const") {
        return Some(constant.clone());
    }
    if let Some(first) = shape["enum"].as_array().and_then(|members| members.first()) {
        return Some(first.clone());
    }
    for union in ["oneOf", "anyOf"] {
        if let Some(branches) = shape[union].as_array() {
            return branches
                .iter()
                .find_map(|branch| sample_within(branch, defs, name, depth + 1));
        }
    }
    let kind = match &shape["type"] {
        Value::String(kind) => Some(kind.as_str()),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null"),
        _ => shape.get("properties").map(|_| "object"),
    }?;
    match kind {
        "object" => sample_object(shape, defs, name, depth),
        "array" => {
            let item = item_schemas(shape, defs)
                .into_iter()
                .find_map(|item| sample_within(item, defs, name, depth + 1))?;
            let count = shape["minItems"].as_u64().map_or(1, |least| least.max(1));
            Some(Value::Array(
                (0..count).map(|_| item.clone()).collect::<Vec<_>>(),
            ))
        }
        "string" => sample_text(shape, name),
        "integer" | "number" => Some(
            shape
                .get("minimum")
                .cloned()
                .or_else(|| {
                    let above = shape["exclusiveMinimum"].as_i64()?;
                    Some(Value::from(above + 1))
                })
                .unwrap_or_else(|| Value::from(0)),
        ),
        "boolean" => Some(Value::Bool(false)),
        _ => None,
    }
}

/// Text a string schema accepts: the first of the field's placeholder, an
/// epoch date-time, an epoch date and a one-day duration that passes the
/// schema's `format` and `pattern`; `None` when none does.
fn sample_text(shape: &Value, name: &str) -> Option<Value> {
    let placeholder = placeholder(name, &Value::String(String::new()))?;
    let pattern = shape["pattern"].as_str();
    let format = shape["format"].as_str();
    [
        placeholder.as_str().unwrap_or_default(),
        "1970-01-01T00:00:00Z",
        "1970-01-01",
        "-P1D",
        // An octal file mode (`permissions`).
        "755",
    ]
    .into_iter()
    .find(|text| {
        let by_format = match format {
            None => true,
            Some("date-time") => text.contains('T') && text.ends_with('Z'),
            Some("date") => text.len() == 10 && text.starts_with(char::is_numeric),
            Some(_) => false,
        };
        by_format && pattern.is_none_or(|pattern| super::schema::pattern_matches(pattern, text))
    })
    .map(|text| Value::String(text.to_owned()))
}

/// An object holding each property its schema requires, by its sample: a
/// property the caller may leave out is no part of the fix, and its sample
/// would state a filter nobody asked for (`bytes: {max: 0, min: 0}` selects
/// only empty files). A schema that requires none but refuses an empty
/// object holds its first property that has a sample, which shows the shape.
/// `None` when a required property has no sample, or nothing can be held.
fn sample_object(shape: &Value, defs: &Value, name: &str, depth: usize) -> Option<Value> {
    let required = shape["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let sample_of = |property: &str| {
        property_schemas(shape, defs, property)
            .into_iter()
            .find_map(|schema| sample_within(schema, defs, property, depth + 1))
    };
    let mut fields = serde_json::Map::new();
    for property in property_order(shape, defs) {
        if required.contains(&property) {
            fields.insert(property.to_owned(), sample_of(property)?);
        }
    }
    // Close a required numeric start at that same point. Leaving the end
    // out of a synthesized line range would ask for the rest of the file.
    let order = &shape["x-order"];
    if order["kind"] == "number"
        && order["exclusive"] != true
        && let Some(lower) = order["lower"].as_str()
        && let Some(upper) = order["upper"].as_str()
        && !fields.contains_key(upper)
        && let Some(start) = fields.get(lower)
        && let Some(pair) = super::repair::ordered_pair(shape, &serde_json::json!([start, start]))
    {
        return Some(pair);
    }
    if fields.is_empty() && shape.get("minProperties").is_some() {
        let declared = property_order(shape, defs)
            .into_iter()
            .find_map(|name| Some((name, sample_of(name)?)));
        match declared {
            Some((name, value)) => {
                fields.insert(name.to_owned(), value);
            }
            None => return sample_record(shape, defs, name, depth),
        }
    }
    Some(Value::Object(fields))
}

/// Fallback sample for an object schema whose plain [`sample`] is `{}` yet the
/// parent schema rejects empty objects (e.g. range/filter objects without an
/// explicit `minProperties` keyword): populates the first declared property
/// with a valid sample so a mistyped optional field stays in `Example:`.
fn sample_first_member_object(schema: &Value, defs: &Value, name: &str) -> Option<Value> {
    let shape = resolve_ref(schema, defs);
    for union in ["oneOf", "anyOf"] {
        if let Some(branches) = shape[union].as_array() {
            return branches
                .iter()
                .find_map(|branch| sample_first_member_object(branch, defs, name));
        }
    }
    let declared = property_order(shape, defs).into_iter().find_map(|prop| {
        let val = property_schemas(shape, defs, prop)
            .into_iter()
            .find_map(|s| sample_within(s, defs, prop, 1))?;
        Some((prop, val))
    });
    match declared {
        Some((prop, val)) => {
            let mut fields = serde_json::Map::new();
            fields.insert(prop.to_owned(), val);
            Some(Value::Object(fields))
        }
        None => sample_record(shape, defs, name, 1),
    }
}

/// A record (an object of any keys, each value of one schema) that refuses
/// an empty object: as many entries as it requires, each key a numbered
/// placeholder of the field's `name` (`CRITERIA_1`, `CRITERIA_2`: a key
/// names what the caller chooses, so none reads as a real one) and each
/// value the sample of the record's value schema. `None` when the values
/// have no sample.
fn sample_record(shape: &Value, defs: &Value, name: &str, depth: usize) -> Option<Value> {
    let values = shape
        .get("additionalProperties")
        .filter(|values| values.is_object())?;
    let value = sample_within(values, defs, name, depth + 1)?;
    let key = placeholder(name, &Value::String(String::new()))?;
    let key = key.as_str()?;
    let count = shape["minProperties"]
        .as_u64()
        .map_or(1, |least| least.max(1));
    Some(Value::Object(
        (1..=count)
            .map(|entry| (format!("{key}_{entry}"), value.clone()))
            .collect(),
    ))
}

/// Every literal the schemas at `path` under `tool_name`'s query name
/// (`const`, `enum`, through unions), each once: the values a field that
/// selects a form may hold.
pub(super) fn literals(tool_name: &str, path: &[String]) -> Vec<Value> {
    fn collect(schema: &Value, defs: &Value, out: &mut Vec<Value>) {
        let shape = resolve_ref(schema, defs);
        let named = shape["enum"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(shape.get("const"));
        for literal in named {
            if !out.contains(literal) {
                out.push(literal.clone());
            }
        }
        for union in ["oneOf", "anyOf"] {
            for branch in shape[union].as_array().into_iter().flatten() {
                collect(branch, defs, out);
            }
        }
    }
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return Vec::new();
    };
    let schema = resolve_ref(&tool["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let mut out = Vec::new();
    for schema in schemas_at(schema, defs, path) {
        collect(schema, defs, &mut out);
    }
    out
}

/// The row's `own` value of the field its `faults` lie in (each a path from
/// the field, as the row holds it), with each fault shown as the query schema
/// accepts it: a wrong value in the one reading its schema gives it, and
/// removed where it gives none (a made-up value in its place would read as the
/// caller's), a key the schema does not declare removed, a required key the
/// value lacks set to a [`sample`]. One candidate per form of the schema that
/// declares a fault, the plainest first.
pub(super) fn sampled(
    tool_name: &str,
    row: &serde_json::Map<String, Value>,
    own: &Value,
    faults: &[&[String]],
) -> Vec<Value> {
    let Some(tool) = crate::id::ToolId::from_name(tool_name)
        .and_then(|id| crate::contracts::tool_contract(id).ok())
    else {
        return Vec::new();
    };
    let schema = resolve_ref(&tool["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let row_val = Value::Object(row.clone());
    let (settled, left) = settle_named_siblings(schema, defs, own, faults, Some(&row_val));
    let mut candidates = shown_faults(schema, defs, &settled, &left, Some(&row_val));
    // A sibling found without the row's form (its `operation` is not in
    // `own`) may belong to another form: the faults as sent follow, each
    // shown by its own schema.
    if left.len() < faults.len() {
        for candidate in shown_faults(schema, defs, own, faults, None) {
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }
    // A form that takes a value sent in a list comes before one shown by its
    // own literal (`view: ["symbols", …]` is never shown as `content`).
    let kept = |candidate: &Value| {
        faults
            .iter()
            .map(|fault| crate::json_pointer::of(&fault[1..]))
            .filter(|at| {
                let items = own.pointer(at).and_then(Value::as_array);
                items.is_some_and(|items| {
                    candidate
                        .pointer(at)
                        .is_some_and(|shown| items.contains(shown))
                })
            })
            .count()
    };
    candidates.sort_by_key(|candidate| std::cmp::Reverse(kept(candidate)));
    candidates
}

/// `own` with each of `faults` shown ([`sampled`]).
fn shown_faults(
    schema: &Value,
    defs: &Value,
    own: &Value,
    faults: &[&[String]],
    row_holder: Option<&Value>,
) -> Vec<Value> {
    let samples = faults
        .iter()
        .map(|fault| {
            // A list item is named by its list: `extensions.0` is an
            // `EXTENSIONS` text, never a `0`.
            let name = fault
                .iter()
                .rev()
                .find(|segment| segment.parse::<usize>().is_err())
                .map_or("", String::as_str);
            let sent = own
                .pointer(&crate::json_pointer::of(&fault[1..]))
                .filter(|sent| !sent.is_null());
            schemas_of_own(schema, defs, fault, own, row_holder)
                .into_iter()
                .flat_map(|own_schema| {
                    let (root, schema) = (schema, own_schema);
                    // The value sent, in the type its field takes (the fix
                    // its error names: `"5"`, not `5`): nothing else stands
                    // in for it. Only a value never sent is a sample.
                    if let Some(sent) = sent {
                        return super::repair::first_fitting_item(root, schema, sent)
                            .or_else(|| super::repair::repaired_value(schema, defs, sent))
                            .or_else(|| number_within_range(schema, defs, sent))
                            .or_else(|| text_within_pattern(schema, defs, sent))
                            .or_else(|| meant_member(schema, defs, sent))
                            .into_iter()
                            .chain(None);
                    }
                    let primary = sample(schema, defs, name);
                    let non_empty_fallback = primary
                        .as_ref()
                        .filter(|val| val.as_object().is_some_and(serde_json::Map::is_empty))
                        .and_then(|_| sample_first_member_object(schema, defs, name));
                    primary.into_iter().chain(non_empty_fallback)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let forms = samples.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let mut candidates: Vec<Value> = Vec::new();
    for form in 0..forms {
        let mut value = own.clone();
        let mut shown = Vec::new();
        for (fault, samples) in faults.iter().zip(&samples) {
            let sample = samples.get(form).or(samples.first());
            if !show_fault(&mut value, &fault[1..], sample) {
                break;
            }
            shown.push(&fault[1..]);
        }
        drop_repeated_entries(&mut value, &shown);
        // The last entry first: one that leaves its list moves those behind it.
        for fault in faults.iter().rev() {
            drop_emptied(&mut value, own, &fault[1..fault.len().max(2) - 1]);
        }
        let emptied = is_empty_holder(&value) && !is_empty_holder(own);
        if !emptied && !candidates.contains(&value) {
            candidates.push(value);
        }
    }
    candidates
}

/// A list entry shown as a value its list already holds repeats it
/// (`commitSha` shown as `title` beside `title`): the entry is left out
/// instead, the first of equal shown entries too, so one stays.
fn drop_repeated_entries(value: &mut Value, shown: &[&[String]]) {
    let mut lists: Vec<(String, Vec<usize>)> = Vec::new();
    for path in shown {
        let Some((leaf, parent)) = path.split_last() else {
            continue;
        };
        let Ok(index) = leaf.parse::<usize>() else {
            continue;
        };
        let pointer = crate::json_pointer::of(parent);
        match lists.iter_mut().find(|(at, _)| *at == pointer) {
            Some((_, indexes)) => indexes.push(index),
            None => lists.push((pointer, vec![index])),
        }
    }
    for (pointer, mut indexes) in lists {
        let Some(items) = value.pointer_mut(&pointer).and_then(Value::as_array_mut) else {
            continue;
        };
        indexes.sort_unstable();
        indexes.dedup();
        let mut repeats: Vec<usize> = Vec::new();
        for index in indexes {
            let Some(item) = items.get(index) else {
                continue;
            };
            if items
                .iter()
                .enumerate()
                .any(|(other, held)| other != index && !repeats.contains(&other) && held == item)
            {
                repeats.push(index);
            }
        }
        for index in repeats.into_iter().rev() {
            items.remove(index);
        }
    }
}

/// The one member of the enum `schema` declares that `sent` means
/// ([`super::literals::meant`]); `None` for a word that means none or several.
fn meant_member(schema: &Value, defs: &Value, sent: &Value) -> Option<Value> {
    let shape = resolve_ref(schema, defs);
    let members = shape["enum"].as_array()?;
    let named = super::literals::meant(sent.as_str()?, members, shape.get("x-replacedValues"));
    let [only] = named.as_slice() else {
        return None;
    };
    Some(Value::String(only.clone()))
}

/// The bound of the number `schema` declares that `sent` lies past: the
/// valid value nearest the one sent (`110` context lines of at most `100`
/// shows `100`), so an example asks for as much of what the caller wanted
/// as the field takes rather than for its default. `None` for a value that
/// is no number or lies within the bounds.
fn number_within_range(schema: &Value, defs: &Value, sent: &Value) -> Option<Value> {
    let shape = resolve_ref(schema, defs);
    let sent = sent.as_f64()?;
    let past = |bound: &str, is_past: fn(f64, f64) -> bool| {
        shape
            .get(bound)
            .filter(|limit| limit.as_f64().is_some_and(|limit| is_past(sent, limit)))
    };
    past("minimum", |sent, least| sent < least)
        .or_else(|| past("maximum", |sent, most| sent > most))
        .cloned()
}

/// The text `sent` with the characters its schema's `pattern` refuses one
/// by one trimmed off both ends (`.js` → `js` for an extension that may
/// hold no `.`), when that text satisfies the pattern whole and differs
/// from `sent`: the fix the constraint itself states, from the caller's own
/// value. A refused character inside the text is never removed: "Jun Yang"
/// is no login "JunYang", so it has no such fix; nor has a text whose ends
/// compare (`>=0.7` is no version `0.7`).
fn text_within_pattern(schema: &Value, defs: &Value, sent: &Value) -> Option<Value> {
    let shape = resolve_ref(schema, defs);
    let pattern = shape["pattern"].as_str()?;
    let sent = sent.as_str()?;
    let refused =
        |character: char| !super::schema::pattern_matches(pattern, &character.to_string());
    let kept = sent.trim_matches(refused);
    if sent.contains(['<', '>', '=', '~', '^', '!']) {
        return None;
    }
    (kept != sent && !kept.is_empty() && super::schema::pattern_matches(pattern, kept))
        .then(|| Value::String(kept.to_owned()))
}

/// Letters and digits alone, in lower case.
fn fold(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The flags an object of `schema` declares, each with what it says is true:
/// the boolean properties named `is…` (`isMerged`, `merged`).
fn flags<'a>(schema: &'a Value, defs: &'a Value) -> impl Iterator<Item = (&'a str, String)> {
    let holder = resolve_ref(schema, defs);
    property_order(holder, defs)
        .into_iter()
        .filter_map(move |name| {
            let flag = fold(name).strip_prefix("is")?.to_owned();
            child_schemas(holder, defs, name)
                .into_iter()
                .any(|child| resolve_ref(child, defs)["type"] == "boolean")
                .then_some((name, flag))
        })
}

/// The flag of an object, declared by one of `holders`, that `text` names
/// whole (`merged` for `isMerged`), in any case.
pub(crate) fn flag_named<'a>(
    holders: &[&'a Value],
    defs: &'a Value,
    text: &str,
) -> Option<&'a str> {
    let text = fold(text);
    holders
        .iter()
        .find_map(|holder| flags(holder, defs).find(|(_, flag)| *flag == text))
        .map(|(name, _)| name)
}

/// `own` with each fault that is a text outside an enum naming a boolean
/// sibling of its object (`state: "merged"` beside `isMerged`) replaced by
/// that sibling set true and the refused key removed; the faults left. The
/// sibling is the declared boolean property whose name, after `is`, starts
/// the text or is started by it, in any case or separator style.
fn settle_named_siblings<'a>(
    schema: &Value,
    defs: &Value,
    own: &Value,
    faults: &[&'a [String]],
    row_holder: Option<&Value>,
) -> (Value, Vec<&'a [String]>) {
    let mut settled = own.clone();
    let mut left = Vec::new();
    for fault in faults {
        let named = (|| {
            let (leaf, parent) = fault.split_last()?;
            if fault.len() < 2 {
                return None;
            }
            let sent = fold(
                own.pointer(&crate::json_pointer::of(&fault[1..]))?
                    .as_str()?,
            );
            let outside_enum = schemas_of_own(schema, defs, fault, own, row_holder)
                .into_iter()
                .any(|shape| resolve_ref(shape, defs)["enum"].is_array());
            if sent.len() < 3 || !outside_enum {
                return None;
            }
            schemas_of_own(schema, defs, parent, own, row_holder)
                .into_iter()
                .find_map(|holder| {
                    flags(holder, defs)
                        .find(|(name, flag)| {
                            *name != leaf.as_str()
                                && (flag.starts_with(&sent) || sent.starts_with(flag))
                        })
                        .map(|(name, _)| name)
                })
                .map(str::to_owned)
        })();
        let holder = named.as_ref().and_then(|_| {
            settled.pointer_mut(&crate::json_pointer::of(&fault[1..fault.len() - 1]))
        });
        match (named, holder.and_then(Value::as_object_mut)) {
            (Some(sibling), Some(holder)) => {
                holder.shift_remove(fault[fault.len() - 1].as_str());
                holder.insert(sibling, Value::Bool(true));
            }
            _ => left.push(*fault),
        }
    }
    (settled, left)
}

/// Whether `value` is a list or an object that holds nothing.
pub(super) fn is_empty_holder(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// Takes the entries nothing stands for out of the list at `path` of `value`,
/// and what that or a removed key leaves empty there out of its holder, up to
/// `value` itself: a filter emptied of what it asked is no filter. A holder
/// `own`, the value sent, already had empty stays.
fn drop_emptied(value: &mut Value, own: &Value, path: &[String]) {
    let at = crate::json_pointer::of(path);
    let Some(held) = value.pointer_mut(&at) else {
        return;
    };
    if let Some(items) = held.as_array_mut() {
        items.retain(|item| !item.is_null());
    }
    let sent_empty = own.pointer(&at).is_some_and(is_empty_holder);
    let Some((leaf, holder)) = path.split_last() else {
        return;
    };
    if !is_empty_holder(held) || sent_empty {
        return;
    }
    match value.pointer_mut(&crate::json_pointer::of(holder)) {
        Some(Value::Object(fields)) => {
            fields.shift_remove(leaf);
        }
        Some(Value::Array(items)) => {
            if let Some(item) = leaf.parse::<usize>().ok().and_then(|at| items.get_mut(at)) {
                *item = Value::Null;
            }
        }
        _ => {}
    }
    drop_emptied(value, own, holder);
}

/// Sets `sample` at `path` under `value`, or removes what is there when
/// there is no sample; `false` when the path leads nowhere a fault can be
/// shown (the fault stays).
fn show_fault(value: &mut Value, path: &[String], sample: Option<&Value>) -> bool {
    let Some((leaf, parents)) = path.split_last() else {
        return sample.is_some_and(|sample| {
            *value = sample.clone();
            true
        });
    };
    let mut at = &mut *value;
    for segment in parents {
        at = match at {
            Value::Object(fields) => match fields.get_mut(segment) {
                Some(next) => next,
                None => return false,
            },
            Value::Array(items) => match segment
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get_mut(index))
            {
                Some(next) => next,
                None => return false,
            },
            _ => return false,
        };
    }
    match (at, sample) {
        (Value::Object(fields), Some(sample)) => {
            fields.insert(leaf.clone(), sample.clone());
            true
        }
        (Value::Object(fields), None) => {
            fields.shift_remove(leaf);
            true
        }
        // An entry nothing stands for leaves its list after every fault is
        // shown: the entries behind it keep their indexes until then
        // (`drop_emptied`).
        (Value::Array(items), sample) => leaf
            .parse::<usize>()
            .ok()
            .and_then(|index| items.get_mut(index))
            .map(|item| *item = sample.cloned().unwrap_or_default())
            .is_some(),
        _ => false,
    }
}
