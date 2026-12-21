//! The repair half of a type or name error: the value the caller sent,
//! rendered in the shape the field takes, or the field or value it most
//! likely meant. Each is a clause appended to the error line, so one line
//! says what is wrong and what to send instead.
use super::written_range::written_range;
use serde_json::Value;

/// Widest received value a repair quotes; a longer one is elided.
const SHOWN_CHARS: usize = 60;

/// `value` as compact JSON, elided past [`SHOWN_CHARS`].
pub(super) fn shown(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() <= SHOWN_CHARS {
        return text;
    }
    match value {
        Value::Object(_) => "{…}".to_owned(),
        Value::Array(_) => "[…]".to_owned(),
        Value::String(_) => "\"…\"".to_owned(),
        _ => text,
    }
}

/// A string whose text parses as JSON of the kind the field takes.
fn holds_json(received: &Value, wanted: fn(&Value) -> bool) -> bool {
    received
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .is_some_and(|parsed| wanted(&parsed))
}

const SEND_ITSELF: &str = "send the JSON value itself, not a string holding it";

/// For an array field: unquote a JSON string, wrap a value that is one
/// item (`fits`), else name the item shape.
pub(super) fn array(received: &Value, fits: bool, item_shape: Option<&str>) -> String {
    if holds_json(received, Value::is_array) {
        return format!("Expected a JSON array; {SEND_ITSELF}");
    }
    if fits {
        let value = shown(received);
        return format!("Expected a JSON array; send [{value}], not {value}");
    }
    match item_shape {
        Some(shape) => format!("Expected a JSON array of {shape}"),
        None => "Expected a JSON array".to_owned(),
    }
}

/// The repaired `queries` value. A string holding the array and a lone
/// object are read before validation (`normalize::shaped`).
pub(crate) fn queries(received: &Value) -> String {
    format!(
        "send \"queries\":[{{…}}], not \"queries\":{}",
        shown(received)
    )
}

/// For a string field: one value per query row, or a number quoted (`5` is
/// the text `"5"`: a path, ref or version). A boolean is a switch the field
/// is not: its quoted form is no value the field means, so none is offered.
/// `row_field` says the field sits directly in a query row, where the other
/// values of an array belong in rows of their own.
pub(super) fn string(received: &Value, row_field: bool) -> String {
    match received {
        Value::Array(_) if row_field => {
            "Expected string, not an array; send one value, and each other value in its own query row"
                .to_owned()
        }
        Value::Array(_) => "Expected string, not an array".to_owned(),
        Value::Number(_) => {
            let text = received.to_string();
            format!("Expected string; send \"{text}\", not {text}")
        }
        Value::Bool(_) => "Expected string, not a boolean".to_owned(),
        _ => "Expected string".to_owned(),
    }
}

/// For an object field sent a JSON string holding its object: unquote it.
pub(super) fn object_text(received: &Value) -> Option<String> {
    holds_json(received, Value::is_object).then(|| SEND_ITSELF.to_owned())
}

/// The object form `schema` filled from the scalar `received`: a required
/// property pinned to a constant takes the constant, a scalar one takes
/// `received` when it is of that type, an object one is filled the same
/// way. `None` when a required property takes neither, or when none takes
/// `received` (constants alone would drop the value sent). Only the type is
/// matched here: the caller validates the candidate against the form.
pub(super) fn filled(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    let mut placed = false;
    let candidate = fill_object(schema, defs, received, &mut placed, &mut Vec::new())?;
    placed.then_some(candidate)
}

/// `schema`'s required properties, each filled ([`fill`]). `open` holds the
/// object schemas being filled, so a schema requiring itself ends the fill.
fn fill_object<'a>(
    schema: &'a Value,
    defs: &'a Value,
    received: &Value,
    placed: &mut bool,
    open: &mut Vec<&'a Value>,
) -> Option<Value> {
    let schema = super::super::resolve_ref(schema, defs);
    if open.iter().any(|filling| std::ptr::eq(*filling, schema)) {
        return None;
    }
    let required = schema.get("required")?.as_array()?;
    let properties = schema.get("properties")?.as_object()?;
    open.push(schema);
    let mut fields = serde_json::Map::new();
    for name in required.iter().filter_map(Value::as_str) {
        let Some(value) = properties
            .get(name)
            .and_then(|property| fill(property, defs, received, placed, open))
        else {
            open.pop();
            return None;
        };
        fields.insert(name.to_owned(), value);
    }
    open.pop();
    (!fields.is_empty()).then_some(Value::Object(fields))
}

/// One required property's value: its constant, `received` when it is of
/// the property's scalar type, or its object filled.
fn fill<'a>(
    property: &'a Value,
    defs: &'a Value,
    received: &Value,
    placed: &mut bool,
    open: &mut Vec<&'a Value>,
) -> Option<Value> {
    let property = super::super::resolve_ref(property, defs);
    if let Some(constant) = property.get("const") {
        return Some(constant.clone());
    }
    let takes = match property.get("type").and_then(Value::as_str)? {
        "object" => return fill_object(property, defs, received, placed, open),
        "integer" => received
            .as_f64()
            .is_some_and(|number| number.fract() == 0.0),
        "number" => received.is_number(),
        "string" => received.is_string(),
        "boolean" => received.is_boolean(),
        _ => false,
    };
    *placed |= takes;
    takes.then(|| received.clone())
}

/// A text or a list of them sent for an object whose one required field is a
/// list: that list (`symbolFilter: ["x"]` is `{"terms": ["x"]}`). The caller
/// validates it.
fn in_required_list(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    let [required] = schema.get("required")?.as_array()?.as_slice() else {
        return None;
    };
    let required = required.as_str()?;
    let list = super::super::child_schemas(schema, defs, required)
        .into_iter()
        .any(|property| super::super::resolve_ref(property, defs)["type"] == "array");
    let held = match received {
        Value::Array(_) => received.clone(),
        Value::String(_) => Value::Array(vec![received.clone()]),
        _ => return None,
    };
    list.then(|| serde_json::json!({ required: held }))
}

/// A text sent for an object that requires nothing, set as the first
/// declared field whose declarations all take a value of its type: the object's
/// first reading of it, which the caller validates against the whole form.
/// Several fields may take it (`rule: "identifier"` fits `pattern` and
/// `kind`); the error line lists them all, and the example shows the first.
fn in_first_taking_field(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    if !(received.is_string() || received.is_number() || received.is_boolean()) {
        return None;
    }
    let taking = super::super::property_order(schema, defs)
        .into_iter()
        .filter(|name| {
            // Every part of a composed schema that declares the field must
            // take the value (a part may forbid the field: `{"not": {}}`).
            super::super::child_schemas(schema, defs, name)
                .into_iter()
                .all(|property| takes_scalar(property, defs, received, 0))
        })
        .collect::<Vec<_>>();
    let chosen = if received.is_string() {
        taking.first().copied()
    } else {
        match taking.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    };
    chosen.map(|name| serde_json::json!({ name: received }))
}

/// Whether `schema`, through references and unions, takes the scalar
/// `received` by its type or enum.
fn takes_scalar(schema: &Value, defs: &Value, received: &Value, depth: usize) -> bool {
    let schema = super::super::resolve_ref(schema, defs);
    if depth > 4 {
        return false;
    }
    // A schema that states nothing (`additionalProperties: {}`) takes any value.
    if schema
        .as_object()
        .is_some_and(|keywords| keywords.keys().all(|keyword| keyword == "description"))
    {
        return true;
    }
    if let Some(members) = schema.get("enum").and_then(Value::as_array) {
        return members.contains(received);
    }
    // A text must meet the constraints the schema states on its form.
    if let Some(text) = received.as_str() {
        if schema.get("format").is_some() {
            return false;
        }
        if schema["pattern"]
            .as_str()
            .is_some_and(|pattern| !super::schema::pattern_matches(pattern, text))
        {
            return false;
        }
    }
    let by_type = match schema.get("type").and_then(Value::as_str) {
        Some("string") => received.is_string(),
        Some("integer") => received
            .as_f64()
            .is_some_and(|number| number.fract() == 0.0),
        Some("number") => received.is_number(),
        Some("boolean") => received.is_boolean(),
        _ => false,
    };
    by_type
        || ["anyOf", "oneOf"].iter().any(|union| {
            schema[union]
                .as_array()
                .into_iter()
                .flatten()
                .any(|branch| takes_scalar(branch, defs, received, depth + 1))
        })
}

/// The repair for a scalar sent for an object: every object it completes
/// into a valid value ([`filled`], validated by the caller).
pub(super) fn send_instead(candidates: &[Value], received: &Value) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    let objects = candidates
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join(" or ");
    Some(format!("send {objects}, not {}", shown(received)))
}

/// A filter selection: `{include, exclude}` and nothing else. A row may declare
/// an `include` of its own without being one.
fn takes_selection(schema: &Value) -> bool {
    schema["properties"].as_object().is_some_and(|fields| {
        fields.contains_key("include")
            && fields
                .keys()
                .all(|field| field == "include" || field == "exclude")
    })
}

/// What is wrong with `received`, a bare list longer than a selection's
/// `include` takes: said of the list sent, which has no reading as an
/// `include` nobody wrote.
pub(super) fn selection_overflow(schema: &Value, defs: &Value, received: &Value) -> Option<String> {
    let schema = super::super::resolve_ref(schema, defs);
    let length = received.as_array()?.len();
    let include = super::super::resolve_ref(schema.pointer("/properties/include")?, defs);
    let maximum = include.get("maxItems")?.as_u64()?;
    (takes_selection(schema) && u64::try_from(length).is_ok_and(|length| length > maximum))
        .then(|| format!("Value length {length} exceeds the maximum of {maximum}"))
}

/// The value `received` is read as where `schema` declares another type,
/// when the schema alone gives it one typed reading: a text holding JSON of
/// the declared type is that JSON value, a `[lower, upper]` pair where an
/// ordered pair object is declared is that object ([`ordered_pair`]), a
/// number where `{before, after}` is declared is both ([`both_sides`]), a
/// range as GitHub writes it is its two ends ([`written_range`]), a
/// value that fills one field of an object is that object ([`one_field`]), and a
/// value where a list is declared is the one-item list. Validation of the
/// result decides whether it fits.
pub(crate) fn lenient_value(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    let schema = super::super::resolve_ref(schema, defs);
    // An object of several forms (`sort`) has no `type` of its own.
    let Some(kind) = schema.get("type").and_then(Value::as_str) else {
        return one_field(schema, defs, received);
    };
    let wanted: fn(&Value) -> bool = match kind {
        "array" => Value::is_array,
        "object" => Value::is_object,
        "integer" | "number" => Value::is_number,
        "boolean" => Value::is_boolean,
        _ => return None,
    };
    if holds_json(received, wanted) {
        return serde_json::from_str(received.as_str()?).ok();
    }
    if let Some(pair) = ordered_pair(schema, received) {
        return Some(pair);
    }
    if let Some(sides) = both_sides(schema, received) {
        return Some(sides);
    }
    if let Some(range) = written_range(schema, received) {
        return Some(range);
    }
    if let Some(object) = one_field(schema, defs, received) {
        return Some(object);
    }
    (wanted(&Value::Array(Vec::new())) && !received.is_array() && !received.is_null())
        .then(|| Value::Array(vec![received.clone()]))
}

/// The one item of a list sent where `schema`, a part of `root`, takes a
/// single value the item is: the mirror of the one value read as a list by
/// [`lenient_value`]. Several items say no one value, and an item the schema
/// refuses is no reading.
pub(crate) fn one_item(root: &Value, schema: &Value, received: &Value) -> Option<Value> {
    let [item] = received.as_array()?.as_slice() else {
        return None;
    };
    fits(root, schema, item).then(|| item.clone())
}

/// The value an example shows for a list sent where `schema` takes a single
/// value: the first item that is one, as sent or by its one spelling
/// ([`literal_reading`]), so a value the caller sent is never shown as
/// another.
pub(super) fn first_fitting_item(root: &Value, schema: &Value, received: &Value) -> Option<Value> {
    let items = received.as_array()?;
    let shape = super::super::resolve_ref(schema, &root["$defs"]);
    items
        .iter()
        .find(|item| fits(root, schema, item))
        .cloned()
        .or_else(|| items.iter().find_map(|item| literal_reading(shape, item)))
}

/// Whether `schema`, a part of `root`, takes `value` as sent.
pub(super) fn fits(root: &Value, schema: &Value, value: &Value) -> bool {
    super::schema::validate_input_schema(root, schema, &mut value.clone(), &mut Vec::new()).is_ok()
}

/// A two-item list, or the `A-B` span a reply row opens with, where an
/// object of two ordered fields is declared, its `x-order` naming the lower
/// and the upper: that object, the first item its lower (`[3, 9]` and
/// `"3-9"` for `{"startLine": 3, "endLine": 9}`).
pub(crate) fn ordered_pair(schema: &Value, received: &Value) -> Option<Value> {
    let (lower, upper) = match received {
        Value::Array(items) => match items.as_slice() {
            [lower, upper] => (lower.clone(), upper.clone()),
            _ => return None,
        },
        Value::String(span) => {
            let (lower, upper) = span.split_once('-')?;
            let end = |text: &str| text.trim().parse::<u64>().ok().map(Value::from);
            (end(lower)?, end(upper)?)
        }
        _ => return None,
    };
    let order = schema.get("x-order")?;
    let names = [order.get("lower")?.as_str()?, order.get("upper")?.as_str()?];
    let fields = schema.get("properties")?.as_object()?;
    if fields.len() != 2 || !names.iter().all(|name| fields.contains_key(*name)) {
        return None;
    }
    let mut pair = serde_json::Map::new();
    pair.insert(names[0].to_owned(), lower);
    pair.insert(names[1].to_owned(), upper);
    Some(Value::Object(pair))
}

/// One count where an object of the lines `before` and `after` a hit is
/// declared: that many on each side, as rg's `-C 2` means it.
fn both_sides(schema: &Value, received: &Value) -> Option<Value> {
    let lines = received.as_u64()?;
    let fields = schema.get("properties")?.as_object()?;
    let sides = fields.len() == 2 && fields.contains_key("before") && fields.contains_key("after");
    sides.then(|| serde_json::json!({"before": lines, "after": lines}))
}

/// The object a lone value means where `schema` declares one: a text is the
/// `pattern` of a rule, as it is outside one, and a literal the one field
/// that lists it (`"bytes"` is `{"by": "bytes"}`). A value several fields
/// take, or that none lists, says no one object.
fn one_field(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    let names = super::super::property_order(schema, defs);
    if received.is_string() && names.contains(&"pattern") {
        return Some(serde_json::json!({ "pattern": received }));
    }
    let lists = |name: &&str| {
        super::super::child_schemas(schema, defs, name)
            .into_iter()
            .map(|property| super::super::resolve_ref(property, defs))
            .any(|property| {
                property.get("const") == Some(received)
                    || property["enum"]
                        .as_array()
                        .is_some_and(|literals| literals.contains(received))
            })
    };
    let mut listing = names.into_iter().filter(lists);
    let name = listing.next()?;
    listing
        .next()
        .is_none()
        .then(|| serde_json::json!({ name: received }))
}

/// The value an error's example shows for `received` where `schema` takes
/// another type: its lenient reading ([`lenient_value`]), else the fix the
/// error line names, which the caller makes: a selection's values as its
/// `include`, one line where a range is declared as that line's range, a
/// scalar as the object it fills ([`filled`]), a scalar's text.
pub(super) fn repaired_value(schema: &Value, defs: &Value, received: &Value) -> Option<Value> {
    if let Some(read) = lenient_value(schema, defs, received) {
        return Some(read);
    }
    let schema = super::super::resolve_ref(schema, defs);
    // A schema composed of object parts (`allOf`) has no `type` of its own.
    let kind = schema
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| (!super::super::property_order(schema, defs).is_empty()).then_some("object"))?;
    match kind {
        "object" => {
            if selection_overflow(schema, defs, received).is_some() {
                return None;
            }
            // An empty list holds nothing to keep: so does an empty object.
            if received.as_array().is_some_and(Vec::is_empty) {
                return Some(serde_json::json!({}));
            }
            if takes_selection(schema) && !received.is_object() {
                let values = if received.is_array() {
                    received.clone()
                } else {
                    Value::Array(vec![received.clone()])
                };
                return Some(serde_json::json!({"include": values}));
            }
            // One count for a range without a required end (`stars`) may be
            // either end, or both.
            let starts = schema["required"]
                .as_array()
                .is_some_and(|ends| !ends.is_empty());
            let line = received
                .as_u64()
                .or_else(|| received.as_str()?.trim().parse().ok())
                .filter(|_| starts);
            if let Some(range) =
                line.and_then(|line| ordered_pair(schema, &serde_json::json!([line, line])))
            {
                return Some(range);
            }
            filled(schema, defs, received)
                .or_else(|| in_required_list(schema, defs, received))
                .or_else(|| in_first_taking_field(schema, defs, received))
        }
        "string" => match received {
            Value::Number(_) | Value::Bool(_) => Some(Value::String(received.to_string())),
            _ => None,
        },
        _ => None,
    }
}

/// Lowercase without separators: `match_string`, `MatchString` and
/// `matchstring` all spell `matchstring`.
fn folded(name: &str) -> String {
    name.chars()
        .filter(|character| !matches!(character, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether two names differ only in case or separator style.
pub(crate) fn same_name(left: &str, right: &str) -> bool {
    folded(left) == folded(right)
}

/// `sent` with a sort direction spelled out in full (`ascending`,
/// `descending`) as its short literal; any other text unchanged.
fn spelled_short(sent: &str) -> String {
    match folded(sent).as_str() {
        "ascending" => "asc".to_owned(),
        "descending" => "desc".to_owned(),
        _ => sent.to_owned(),
    }
}

/// A registry site's own name read as the registry's name here: the site
/// without its domain suffix (`rubygems.org` → `rubygems`), and the one
/// site named other than its registry (`npmjs` → `npm`). `None` for any
/// other text.
pub(super) fn registry_site(folded: &str) -> Option<&str> {
    let site = [".org", ".com", ".io", ".net"]
        .iter()
        .find_map(|domain| folded.strip_suffix(domain))
        .unwrap_or(folded);
    match site {
        "npmjs" => Some("npm"),
        _ if site.len() < folded.len() => Some(site),
        _ => None,
    }
}

/// The literal of `schema`'s `enum` a text outside it means, when it has one
/// reading: the one literal it spells in another case or separator style
/// (`pypi` for `PyPI`), or a direction spelled out (`descending` for
/// `desc`). A former value is no reading: its error names what it is now.
pub(crate) fn literal_reading(schema: &Value, received: &Value) -> Option<Value> {
    let sent = spelled_short(received.as_str()?);
    let mut spelled = schema
        .get("enum")?
        .as_array()?
        .iter()
        .filter(|literal| literal.as_str().is_some_and(|name| same_name(name, &sent)));
    match (spelled.next(), spelled.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

/// Whether `name` holds every letter of `sent`, as often as `sent` does.
fn holds_letters(name: &str, sent: &str) -> bool {
    let mut left = name.chars().collect::<Vec<_>>();
    sent.chars().all(|letter| {
        let at = left.iter().position(|held| *held == letter);
        at.map(|at| left.swap_remove(at)).is_some()
    })
}

/// The candidates `sent` most likely means, each once in candidate order:
/// the same name in another case or separator style, else every one at the
/// nearest distance within two edits. Edits of half of a word make it another
/// one (`rust`, `SUSE`), unless no letter sent is lost (`nmp` of `npm`, `mvn`
/// of `maven`). Nothing near is none.
pub(super) fn nearest<'a>(
    sent: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let sent = folded(sent);
    let mut least: Option<usize> = None;
    let mut found = Vec::new();
    let letters = sent.chars().count();
    for candidate in candidates {
        let name = folded(candidate);
        let distance = super::levenshtein(&sent, &name);
        if distance > 2
            || distance >= letters
            || distance * 2 >= letters && !holds_letters(&name, &sent)
        {
            continue;
        }
        match least {
            Some(least) if distance > least => {}
            Some(least) if distance == least => {
                if !found.contains(&candidate) {
                    found.push(candidate);
                }
            }
            _ => {
                least = Some(distance);
                found = vec![candidate];
            }
        }
    }
    found
}

/// The words of a field name, lower-cased: `pullNumber` and `pull_number`
/// are `pull`, `number`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut start = true;
    for character in name.chars() {
        if matches!(character, '_' | '-' | ' ' | '.') {
            start = true;
            continue;
        }
        if start || character.is_uppercase() || words.is_empty() {
            words.push(String::new());
        }
        start = false;
        if let Some(word) = words.last_mut() {
            word.extend(character.to_lowercase());
        }
    }
    words
}

/// The candidates whose name holds `sent`'s words in a row, or whose words
/// `sent` holds in a row (`context` for `contextLines`, `pullNumber` for
/// `number`), each once in candidate order: a name that is part of another
/// names the same thing more or less exactly. For a field no candidate is
/// within two edits of ([`nearest`]).
pub(super) fn sharing_words<'a>(
    sent: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let sent = words(sent);
    let holds = |whole: &[String], part: &[String]| {
        !part.is_empty() && whole.windows(part.len()).any(|window| window == part)
    };
    let mut found = Vec::new();
    for candidate in candidates {
        let named = words(candidate);
        if (holds(&named, &sent) || holds(&sent, &named)) && !found.contains(&candidate) {
            found.push(candidate);
        }
    }
    found
}

/// The candidates `sent` is short for: it starts as they do and its letters
/// come in their order (`defn` for `definition`). Under three letters is too
/// short to say.
pub(super) fn short_for<'a>(
    sent: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let sent = folded(sent);
    let spells = |name: &str| {
        let mut rest = name.chars();
        sent.chars()
            .all(|letter| rest.any(|character| character == letter))
    };
    candidates
        .into_iter()
        .filter(|candidate| {
            let name = folded(candidate);
            sent.chars().count() >= 3 && name.chars().next() == sent.chars().next() && spells(&name)
        })
        .collect()
}

/// The one candidate `sent` most likely means ([`nearest`]); a tie or
/// nothing near is no guess.
pub(super) fn closest<'a>(
    sent: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    match nearest(sent, candidates).as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}
