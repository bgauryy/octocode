use super::super::ValidationIssue;
use super::super::answers::check;
use super::super::sample::{is_empty_holder, placeholder, row_field_schemas, sample, schemas_at};
use super::repaired_reference;
use super::row_terms::{Rejected, in_row_terms, nearest_form, with_meant_values, with_own_globs};
use super::vocabulary::{authored_row_fields, owning_row_fields};
use serde_json::Value;

/// The row field that holds what narrows a search.
const FILTERS: &str = "filters";

/// The line a call reference starts with: one request the tool accepts.
pub(super) const EXAMPLE: &str = "Example: ";

/// What repairs a rejected call when its causes alone do not: one request
/// the tool accepts, core's example of the form that takes the most fields
/// of the row sent, among the forms of the `operation` it names (the first
/// such form on a tie; with nothing sent, the tool's first form, the one
/// `schema <tool> --view variants` shows), in the row's own terms
/// (`in_row_terms`). Stated once per rejected call or row, after its
/// causes; empty for a name that is no tool, and left out where a misplaced
/// request field or a refused value (`security.*`) is the whole repair.
pub(super) fn call_reference(tool_name: &str, rejected: Option<&Rejected<'_>>) -> Vec<String> {
    if tool_name == "clasify"
        && let Some(rejected) = rejected
        && rejected.faulted.iter().any(|field| field == "questions")
        && let Some(questions) = rejected.row.get("questions")
        && questions.as_object().is_none_or(|named| {
            named
                .values()
                .any(|item| item.is_string() || item.get("question").is_some())
        })
    {
        return question_example(rejected.row, questions)
            .into_iter()
            .collect();
    }
    // A value or a field the messages say the meaning of is repaired first:
    // the rest of the row is judged as what it meant.
    if let Some(request) = rejected.and_then(|rejected| {
        with_meant_values(tool_name, rejected).or_else(|| with_own_globs(tool_name, rejected))
    }) {
        return repaired_reference(tool_name, &request);
    }
    // Fields another form admits are that form's: the row runs under it,
    // every field it asked kept, rather than stripped of them.
    if let Some(switched) = rejected.and_then(|rejected| switched_row(tool_name, rejected)) {
        return vec![format!(
            "{EXAMPLE}{}",
            serde_json::json!({ "queries": [switched] })
        )];
    }
    // Fields of one row field's objects sent on the row itself run as
    // meant inside it, with the values sent (`startLine` and `endLine` in
    // one `ranges` element).
    if let Some(relocated) = rejected.and_then(|rejected| relocated_row(tool_name, rejected)) {
        return vec![format!(
            "{EXAMPLE}{}",
            serde_json::json!({ "queries": [relocated] })
        )];
    }
    let row = rejected.map(|rejected| rejected.row);
    let example = rejected.and_then(|rejected| with_missing_fields(tool_name, rejected));
    let example = match example {
        Some(example) => example,
        None => {
            let form = tool_variants(tool_name)
                .and_then(|variants| nearest_form(variants, row)?.get("example"));
            let Some(form) = form else {
                return Vec::new();
            };
            let Some(example) = in_row_terms(tool_name, form, rejected) else {
                return Vec::new();
            };
            example
        }
    };
    // An empty candidate selected from a malformed list may itself disappear
    // during normalization. Do not present omission as the caller's repair.
    if rejected.is_some_and(|rejected| {
        rejected.faulted.iter().any(|field| {
            example.get(field).is_none()
                && rejected
                    .row
                    .get(field)
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.iter().any(is_empty_holder))
        })
    }) {
        return Vec::new();
    }
    // A required value the row never sent is shown only as a visible
    // placeholder (`placeholder`) or a literal its schema names. A literal
    // the row's other fields leave open (several of them stand) would read
    // as the caller's own choice, and may contradict what was sent (a
    // TypeScript parser beside a Rust snippet): such a refusal shows no
    // example and lists the values (`open_choice`).
    if let Some(listed) = rejected.and_then(|rejected| open_choice(tool_name, rejected, &example)) {
        return vec![listed];
    }
    // A number has no placeholder: any number reads as a real one (issue
    // `1`), so such a refusal shows no example and names the field.
    if rejected.is_some_and(|rejected| {
        rejected.missing.iter().any(|field| {
            example
                .get(field)
                .is_some_and(|shown| shown.is_number() && !rejected.row.contains_key(field))
        })
    }) {
        return Vec::new();
    }
    // An example applies the fix its causes state. Where a cause states
    // the form to send and the example does not hold the value sent (a
    // number for an object of several members: which one?), only the cause
    // can state the fix.
    if rejected.is_some_and(|rejected| !rejected.holds_mistyped(&example)) {
        return Vec::new();
    }
    if rejected.is_some_and(|rejected| {
        // Omitting an unrecognized operation would run the default.
        rejected.row.contains_key("operation") && example.get("operation").is_none()
            || loses_a_filter(tool_name, rejected, &example)
            || loses_its_command(tool_name, rejected.row)
    }) {
        return Vec::new();
    }
    // A sample question in a form may illustrate its shape, but cannot
    // stand in for a named question the caller actually sent.
    if tool_name == "clasify"
        && let Some(named) = row
            .and_then(|row| row.get("questions"))
            .and_then(Value::as_object)
        && named.iter().any(|(name, original)| {
            let Some(shown) = example["questions"].get(name) else {
                return true;
            };
            original
                .get("instructions")
                .is_some_and(|text| shown.get("instructions") != Some(text))
        })
    {
        return Vec::new();
    }
    vec![format!(
        "{EXAMPLE}{}",
        serde_json::json!({ "queries": [example] })
    )]
}

/// Whether `example` leaves out a filter the row sent: it would answer with
/// what the row ruled out. A filter is a row field that is one
/// (`field_effects::filters`), a member of another row field sent beside it
/// (`stars` of `filters`), or a member of `filters`, held under its name or as
/// the flag its value names (`state: "merged"` as `isMerged: true`). A tool
/// whose search is one text holds it there.
fn loses_a_filter(tool_name: &str, rejected: &Rejected<'_>, example: &Value) -> bool {
    let row = rejected.row;
    let Some(tool) = crate::id::ToolId::from_name(tool_name) else {
        return false;
    };
    let as_text = crate::contracts::text_field(tool)
        .is_some_and(|text| example.get(text).is_some() && example.get(text) != row.get(text));
    let declared = authored_row_fields(tool_name);
    let dropped = rejected.faulted.iter().any(|field| {
        row.contains_key(field)
            && example.get(field).is_none()
            && (crate::contracts::field_effects::filters(tool, field)
                || !declared.contains(field)
                    && !owning_row_fields(tool_name, &declared, field).is_empty())
    });
    if dropped && !as_text {
        return true;
    }
    let none = serde_json::Map::new();
    let sent = row.get(FILTERS).and_then(Value::as_object).unwrap_or(&none);
    let shown = example[FILTERS].as_object().unwrap_or(&none);
    let lost = sent.keys().filter(|name| !shown.contains_key(*name));
    let flags = shown
        .iter()
        .filter(|(name, value)| !sent.contains_key(*name) && **value == Value::Bool(true));
    lost.count() > flags.count()
}

/// Whether `row` sent a search command that does not read and that nothing
/// rewrites (`text_query::meant_text`):
/// the example would state another search, where the cause names what to
/// change in the one sent.
fn loses_its_command(tool_name: &str, row: &serde_json::Map<String, Value>) -> bool {
    use crate::contracts::{rg_command, text_field, text_query};
    let Some(tool) = crate::id::ToolId::from_name(tool_name) else {
        return false;
    };
    let field = text_field(tool).filter(|field| *field == rg_command::FIELD);
    field.is_some_and(|field| {
        !row.is_empty()
            && row
                .get(field)
                .and_then(Value::as_str)
                .is_none_or(|command| rg_command::decode(command).is_err())
            && text_query::meant_text(tool, row).is_none()
    })
}

/// The line naming a required field the row never sent whose value `example`
/// picked among several literals that each let the row stand: `parser: one
/// of typescript, rust, …`. `None` when every such field has one literal the
/// row admits (the form the row's fields select decides it, as `operation`).
fn open_choice(tool_name: &str, rejected: &Rejected<'_>, example: &Value) -> Option<String> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = crate::contracts::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    rejected
        .missing
        .iter()
        .filter(|field| !rejected.row.contains_key(*field) && example.get(field.as_str()).is_some())
        .find_map(|field| {
            let mut literals = Vec::new();
            for schema in schemas_at(schema, defs, std::slice::from_ref(field)) {
                literals_of(schema, defs, &mut literals, 0);
            }
            let standing = literals
                .iter()
                .filter(|literal| {
                    let mut row = example.clone();
                    row[field.as_str()] = (*literal).clone();
                    check(tool_name, &serde_json::json!({ "queries": [row] })).is_ok()
                })
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            (standing.len() > 1).then(|| format!("{field}: one of {}", standing.join(", ")))
        })
}

/// Every literal `schema` names (`enum` members and `const` branches of its
/// unions), once each, in schema order.
fn literals_of(schema: &Value, defs: &Value, out: &mut Vec<Value>, depth: usize) {
    if depth > 4 {
        return;
    }
    let schema = crate::contracts::resolve_ref(schema, defs);
    let found = schema["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(schema.get("const"));
    for literal in found {
        if !out.contains(literal) {
            out.push(literal.clone());
        }
    }
    for union in ["anyOf", "oneOf"] {
        for branch in schema[union].as_array().into_iter().flatten() {
            literals_of(branch, defs, out, depth + 1);
        }
    }
}

/// `own`, the row's value of a field at fault, with each ordered pair a
/// fault names put in order: where an object declares its bounds' order
/// (`x-order` lower and upper) and holds both, the two swapped. Both bounds
/// stay: dropping the upper one asks another request (a range without
/// `endLine` reads to the end of the file). `None` when no pair is out of
/// order.
pub(super) fn in_order(tool_name: &str, own: &Value, inside: &[&[String]]) -> Option<Value> {
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = crate::contracts::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let mut value = own.clone();
    let mut swapped = false;
    for fault in inside {
        let Some((_, parent)) = fault.split_last() else {
            continue;
        };
        let Some(order) = schemas_at(schema, defs, parent)
            .into_iter()
            .find_map(|holder| crate::contracts::resolve_ref(holder, defs).get("x-order"))
        else {
            continue;
        };
        let (Some(lower), Some(upper)) = (order["lower"].as_str(), order["upper"].as_str()) else {
            continue;
        };
        let Some(Value::Object(pair)) = value.pointer_mut(&crate::json_pointer::of(
            parent.get(1..).unwrap_or_default(),
        )) else {
            continue;
        };
        let (Some(low), Some(high)) = (pair.get(lower).cloned(), pair.get(upper).cloned()) else {
            continue;
        };
        pair.insert(lower.to_owned(), high);
        pair.insert(upper.to_owned(), low);
        swapped = true;
    }
    swapped.then_some(value)
}

/// Plain questions use the same yes/no form as classifier predicates. Keep
/// supplied names and typed questions; an unnamed list gets stable ordinal
/// names. Only replay this row: other rows in a batch may already have run.
fn question_example(row: &serde_json::Map<String, Value>, questions: &Value) -> Option<String> {
    let question = |value: &Value| match value {
        Value::String(text) => Some(serde_json::json!({"type":"noul", "instructions":text})),
        Value::Object(fields) if fields.contains_key("question") => {
            if fields.contains_key("instructions") {
                return None;
            }
            let mut fields = fields.clone();
            let text = fields.shift_remove("question")?;
            fields.insert("instructions".into(), text);
            Some(Value::Object(fields))
        }
        Value::Object(_) => Some(value.clone()),
        _ => None,
    };
    let mut named = serde_json::Map::new();
    match questions {
        Value::String(_) => {
            named.insert("q1".into(), question(questions)?);
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                named.insert(format!("q{}", index + 1), question(item)?);
            }
        }
        Value::Object(fields) => {
            for (key, item) in fields {
                named.insert(key.clone(), question(item)?);
            }
        }
        _ => return None,
    }
    let mut retry = row.clone();
    retry.insert("questions".into(), Value::Object(named));
    let request = serde_json::json!({"queries":[retry]});
    check("clasify", &request).ok()?;
    Some(format!("{EXAMPLE}{request}"))
}

/// The rejected row itself, when all it gets wrong is lacking required row
/// fields: each one set to a value its schema accepts (`sample`: a
/// placeholder for text, the first literal of a choice), every field sent
/// kept (its brief and page position aside). `None` when the row has any
/// other fault or the result is still refused.
fn with_missing_fields(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    if rejected.faults.is_empty()
        || !rejected
            .faults
            .iter()
            .all(|fault| matches!(fault.as_slice(), [field] if !rejected.row.contains_key(field)))
    {
        return None;
    }
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let contract = crate::contracts::tool_contract(tool).ok()?;
    let schema = crate::contracts::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let mut shown = rejected.without_call_fields(tool_name);
    let row_value = Value::Object(shown.clone());
    for field in &rejected.missing {
        let value = row_field_schemas(schema, defs, field, &row_value)
            .into_iter()
            .find_map(|schema| sample(schema, defs, field))?;
        shown.insert(field.clone(), value);
    }
    let accepted = |row: &serde_json::Map<String, Value>| {
        check(tool_name, &serde_json::json!({ "queries": [row] })).is_ok()
    };
    if !accepted(&shown) {
        return None;
    }
    // A field the fix of an earlier one makes needless is left out, the
    // later rules first: `owner`, which `repo` requires, also makes a
    // search runnable, so no keyword placeholder joins it.
    for field in rejected.missing.iter().rev() {
        let mut without = shown.clone();
        without.shift_remove(field);
        if accepted(&without) {
            shown = without;
        }
    }
    Some(Value::Object(shown))
}

/// The rejected row with each refused field moved into the one row field
/// whose objects declare it (`owning_row_fields`), its value as sent: the
/// fields one owner takes join one object, an array owner's one element
/// (`{"ranges":[{"startLine":3,"endLine":9}]}`). The brief and page
/// position stay out. `None` unless every issue is such a field, the row
/// sent no value of its owner, and the row so moved is accepted.
fn relocated_row(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    if rejected.faults.is_empty() {
        return None;
    }
    let row_fields = authored_row_fields(tool_name);
    let mut shown = rejected.without_call_fields(tool_name);
    let mut owned: Vec<(&str, serde_json::Map<String, Value>)> = Vec::new();
    for fault in &rejected.faults {
        let [field] = fault.as_slice() else {
            return None;
        };
        let [owner] = owning_row_fields(tool_name, &row_fields, field)[..] else {
            return None;
        };
        if rejected.row.contains_key(owner) {
            return None;
        }
        let value = shown.shift_remove(field)?;
        match owned.iter_mut().find(|(known, _)| *known == owner) {
            Some((_, members)) => {
                members.insert(field.clone(), value);
            }
            None => owned.push((owner, std::iter::once((field.clone(), value)).collect())),
        }
    }
    let accepted = |row: &serde_json::Map<String, Value>| {
        check(tool_name, &serde_json::json!({ "queries": [row] })).is_ok()
    };
    for (owner, members) in owned {
        let members = Value::Object(members);
        let mut listed = shown.clone();
        listed.insert(owner.to_owned(), Value::Array(vec![members.clone()]));
        shown = if accepted(&listed) {
            listed
        } else {
            shown.insert(owner.to_owned(), members);
            shown
        };
    }
    accepted(&shown).then_some(Value::Object(shown))
}

/// The rejected row under the selector values that admit every field its
/// issues refuse (`Rejected::switch`), its brief and page position aside.
/// A field the switched form refuses (an issue search's `sort` under a
/// commit search) is left out while that leaves fewer issues; the fields the
/// switch is for and the filters always stay. `None` when no one switch admits
/// them or the switched row stays refused.
fn switched_row(tool_name: &str, rejected: &Rejected<'_>) -> Option<Value> {
    let switch = rejected.switch?;
    let tool = crate::id::ToolId::from_name(tool_name)?;
    let mut shown = rejected.without_call_fields(tool_name);
    for (selector, literal) in switch {
        shown.insert(selector.clone(), literal.clone());
    }
    let issues = |row: &serde_json::Map<String, Value>| {
        check(tool_name, &serde_json::json!({ "queries": [row] }))
            .err()
            .map_or(0, |error| error.issues.len())
    };
    let mut left = issues(&shown);
    while left > 0 {
        let (fewer, count) = shown
            .keys()
            .filter(|field| {
                !switch.contains_key(*field)
                    && !rejected.faulted.contains(*field)
                    && !crate::contracts::field_effects::filters(tool, field)
            })
            .find_map(|field| {
                let mut without = shown.clone();
                without.shift_remove(field);
                let count = issues(&without);
                (count < left).then_some((without, count))
            })?;
        shown = fewer;
        left = count;
    }
    Some(Value::Object(shown))
}

/// The paths of the rejected row's missing-field issues that the repair
/// (`with_missing_fields`) leaves out: the fix of another rule already
/// satisfies them, so they are no cause of their own.
pub(super) fn satisfied_by_another_fix(
    tool_name: &str,
    rejected: &Rejected<'_>,
) -> Vec<Vec<String>> {
    let Some(repaired) = with_missing_fields(tool_name, rejected) else {
        return Vec::new();
    };
    let satisfied = rejected
        .missing
        .iter()
        .filter(|field| repaired.get(field.as_str()).is_none())
        .map(|field| vec!["queries".to_owned(), rejected.index.clone(), field.clone()])
        .collect::<Vec<_>>();
    // Some fix is the cause the others give way to.
    if satisfied.len() < rejected.missing.len() {
        satisfied
    } else {
        Vec::new()
    }
}

/// The forms `tool_name` publishes (`schema <tool> --view variants`): each
/// one's `operations`, `fields`, `requires` and `example`.
fn tool_variants(tool_name: &str) -> Option<&'static [Value]> {
    let presentation = crate::contracts::cli_presentation().ok()?;
    let entry = presentation["tools"]
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == tool_name)?;
    entry["views"]["variants"]["variants"]
        .as_array()
        .map(Vec::as_slice)
}

/// The row fields that picked the form a missing required field belongs
/// to: each one only forms that require the field take, sent in the row
/// that lacks it (clasify `each` needs `source`). `None` when the field
/// is required whatever the row sends, no sent field decided it, or the
/// issue already states why (the union names the sent field and the value
/// it requires, `super::super::union`): one reason, once.
pub(super) fn picked_by(
    tool_name: &str,
    issue: &ValidationIssue,
    sent: &Value,
) -> Option<Vec<String>> {
    if issue.rule_id != "schema.required" {
        return None;
    }
    let [queries, index, field] = issue.path.as_slice() else {
        return None;
    };
    let row = sent
        .get(queries)?
        .get(index.parse::<usize>().ok()?)?
        .as_object()?;
    if row.contains_key(field)
        || issue.message != super::super::schema::missing_required_text(field)
    {
        return None;
    }
    let names = |variant: &Value, list: &str, name: &str| {
        variant[list]
            .as_array()
            .is_some_and(|names| names.iter().any(|known| known == name))
    };
    let operation = row.get("operation").and_then(Value::as_str);
    let variants = tool_variants(tool_name)?
        .iter()
        .filter(|variant| operation.is_none_or(|operation| names(variant, "operations", operation)))
        .collect::<Vec<_>>();
    let requires = |variant: &&Value| names(variant, "requires", field);
    if variants.iter().all(requires) {
        return None;
    }
    let picked = row
        .keys()
        .filter(|sent| {
            *sent != "operation"
                && !crate::contracts::BRIEF_FIELDS.contains(&sent.as_str())
                && variants
                    .iter()
                    .any(|variant| names(variant, "fields", sent))
                && variants
                    .iter()
                    .filter(|variant| names(variant, "fields", sent))
                    .all(requires)
        })
        .cloned()
        .collect::<Vec<_>>();
    (!picked.is_empty()).then_some(picked)
}

/// The row's own `value` of a field whose issues all lie inside it, as the
/// candidates an example may show, the plainest first: each key at fault
/// removed (`source.query.bogusField`); then with the keys the row lacks, filled with a visible placeholder
/// (`placeholder`) as text or a list of text, and an `http://` value
/// removed for its scheme spelled `https://` when its host is a name
/// (`names_reachable_host`). Empty when an issue names the
/// field itself or a fault is not an object key.
pub(super) fn without_faults(value: &Value, faults: &[&[String]]) -> Vec<Value> {
    let mut plain = value.clone();
    let mut missing = Vec::new();
    let mut upgraded = Vec::new();
    for fault in faults {
        let Some((leaf, parents)) = fault.split_last() else {
            return Vec::new();
        };
        if parents.is_empty() {
            return Vec::new();
        }
        let mut at = &mut plain;
        for segment in &parents[1..] {
            at = match at {
                Value::Object(fields) => match fields.get_mut(segment) {
                    Some(next) => next,
                    None => return Vec::new(),
                },
                Value::Array(items) => match segment
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get_mut(index))
                {
                    Some(next) => next,
                    None => return Vec::new(),
                },
                _ => return Vec::new(),
            };
        }
        let Some(fields) = at.as_object_mut() else {
            return Vec::new();
        };
        let removed = fields.shift_remove(leaf);
        if let Some(Value::String(text)) = &removed
            && let Some(rest) = text.strip_prefix("http://")
            && names_reachable_host(text)
        {
            upgraded.push((fault.to_vec(), Value::String(format!("https://{rest}"))));
        }
        if removed.is_none() {
            missing.push(fault.to_vec());
        }
    }
    let set = |base: &Value, path: &[String], leaf: Value| {
        let mut value = base.clone();
        let mut at = &mut value;
        for segment in &path[1..path.len() - 1] {
            at = match at {
                Value::Object(fields) => fields.get_mut(segment)?,
                Value::Array(items) => items.get_mut(segment.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        at.as_object_mut()?.insert(path.last()?.clone(), leaf);
        Some(value)
    };
    let mut candidates = vec![plain.clone()];
    let mut with_upgrades = plain.clone();
    for (path, scheme) in &upgraded {
        with_upgrades = set(&with_upgrades, path, scheme.clone()).unwrap_or(with_upgrades);
    }
    if !upgraded.is_empty() {
        candidates.push(with_upgrades);
    }
    for text in [true, false] {
        let mut shown = plain.clone();
        for path in &missing {
            let name = path.last().map(String::as_str).unwrap_or_default();
            let placeholder = if text {
                placeholder(name, &Value::String(String::new()))
            } else {
                placeholder(name, &serde_json::json!([""]))
            };
            if let Some(next) = placeholder.and_then(|leaf| set(&shown, path, leaf)) {
                shown = next;
            }
        }
        candidates.push(shown);
    }
    // What a removed key leaves empty asks nothing.
    candidates.retain(|shown| !is_empty_holder(shown) || is_empty_holder(value));
    candidates
}

/// Whether `url` names its host: an address literal or `localhost` (RFC
/// 6761: always loopback) names a machine, which the runtime reaches only
/// when the address is public (`policy::network`, a layer above this one).
/// No example changes the scheme of such a url: the request could be
/// refused whatever its scheme.
fn names_reachable_host(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name != "localhost" && !name.ends_with(".localhost")
        }
        Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) | None => false,
    }
}
