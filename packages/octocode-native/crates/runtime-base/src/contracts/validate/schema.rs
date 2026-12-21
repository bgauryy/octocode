//! Generic JSON-schema validation.
//!
//! Tool-agnostic structural validation of a value against a (sub)schema:
//! `$ref`/`not`/`oneOf`/`anyOf` resolution, `const`/`enum`, and the
//! object/array/string/number/size checks. Union-branch selection lives in `super::union`.

#[cfg(test)]
pub(super) mod audit;
mod checks;
mod kinds;
mod object;
mod pattern;
mod predicates;
mod relationships;
pub(crate) use pattern::pattern_matches;
pub(crate) use relationships::tool_query_pair;
mod scalar;
use super::{ContractValidationError, issue, schema_issue, union};
use kinds::declared_kind;
#[cfg(test)]
use kinds::known_type;
use object::validate_object;
pub(super) use object::{authored_property, missing_required_text, name_object_forms};
use pattern::{compiled_pattern, describe_unreadable_pattern, pattern_message};
use predicates::predicate_root;
pub(super) use predicates::probe;
use scalar::{check_size, validate_array, validate_number, validate_string};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ValidationMode {
    Input,
    /// Input whose query items have already been validated individually.
    Envelope,
    Output,
    /// Output validation of a schema that declares no defaults: nothing is
    /// ever written, so union branches and `not` probes check the value
    /// itself instead of a copy.
    ReadOnly,
}

/// Shared or mutable handle to the value being validated: read-only output
/// validation borrows `&Value` directly with no clone.
pub(super) enum ValueSlot<'a> {
    Ref(&'a Value),
    Mut(&'a mut Value),
}

impl ValueSlot<'_> {
    pub(super) fn as_ref(&self) -> &Value {
        match self {
            Self::Ref(value) => value,
            Self::Mut(value) => value,
        }
    }

    pub(super) fn as_mut(&mut self) -> Option<&mut Value> {
        match self {
            Self::Ref(_) => None,
            Self::Mut(value) => Some(value),
        }
    }

    pub(super) fn reborrow(&mut self) -> ValueSlot<'_> {
        match self {
            Self::Ref(value) => ValueSlot::Ref(value),
            Self::Mut(value) => ValueSlot::Mut(value),
        }
    }
}

pub(super) fn validate_schema(
    root: &Value,
    schema: &Value,
    value: &mut Value,
    path: &mut Vec<String>,
) -> Result<(), ContractValidationError> {
    validate_with_mode(
        root,
        schema,
        ValueSlot::Mut(value),
        path,
        ValidationMode::Output,
    )
}

/// [`validate_schema`] for a schema with no `default` anywhere: `value` is
/// only read ([`ValidationMode::ReadOnly`]).
pub(super) fn validate_read_only_ref(
    root: &Value,
    schema: &Value,
    value: &Value,
    path: &mut Vec<String>,
) -> Result<(), ContractValidationError> {
    validate_with_mode(
        root,
        schema,
        ValueSlot::Ref(value),
        path,
        ValidationMode::ReadOnly,
    )
}

#[cfg(test)]
pub(super) fn validate_read_only(
    root: &Value,
    schema: &Value,
    value: &mut Value,
    path: &mut Vec<String>,
) -> Result<(), ContractValidationError> {
    validate_read_only_ref(root, schema, value, path)
}

pub(super) fn validate_input_schema(
    root: &Value,
    schema: &Value,
    value: &mut Value,
    path: &mut Vec<String>,
) -> Result<(), ContractValidationError> {
    validate_with_mode(
        root,
        schema,
        ValueSlot::Mut(value),
        path,
        ValidationMode::Input,
    )
}

pub(super) fn validate_with_mode(
    root: &Value,
    schema: &Value,
    value: ValueSlot<'_>,
    path: &mut Vec<String>,
    mode: ValidationMode,
) -> Result<(), ContractValidationError> {
    validate_schema_with_ref_depth(root, schema, value, path, 0, mode)
}

/// JSON integers include 1.0 and 1e0; generated integer types need an integer
/// representation. Only input positions declaring an integer normalize it.
fn normalize_integer(schema: &Value, value: &mut Value) {
    let integer = match schema.get("type") {
        Some(Value::String(kind)) => kind == "integer",
        Some(Value::Array(kinds)) => {
            kinds.iter().any(|kind| kind == "integer") && !kinds.iter().any(|kind| kind == "number")
        }
        _ => false,
    };
    if !integer || !value.is_f64() {
        return;
    }
    if let Value::Number(number) = value
        && let Some(integer) = super::literals::integral_number(number)
    {
        *value = Value::Number(integer);
    }
}

fn validate_schema_with_ref_depth(
    root: &Value,
    schema: &Value,
    mut value: ValueSlot<'_>,
    path: &mut Vec<String>,
    ref_depth: usize,
    mode: ValidationMode,
) -> Result<(), ContractValidationError> {
    let keywords = match schema {
        Value::Bool(true) => return Ok(()),
        Value::Bool(false) => {
            return Err(issue("schema.false", path.clone(), "Value is forbidden"));
        }
        Value::Object(keywords) => keywords,
        _ => {
            return Err(super::internal(
                "Schema must be an object or boolean".into(),
            ));
        }
    };
    // Published rows frequently repeat unconstrained scalar fields. A matching
    // JSON type satisfies the entire schema here. Mismatches take the normal
    // diagnostic path and any sibling keyword takes full validation.
    if mode == ValidationMode::ReadOnly
        && keywords.len() == 1
        && let Some(kind) = keywords.get("type").and_then(Value::as_str)
        && match value.as_ref() {
            Value::String(_) => kind == "string",
            Value::Bool(_) => kind == "boolean",
            Value::Null => kind == "null",
            Value::Number(n) => {
                kind == "number" || (kind == "integer" && (n.is_i64() || n.is_u64()))
            }
            _ => false,
        }
    {
        return Ok(());
    }
    if matches!(mode, ValidationMode::Input | ValidationMode::Envelope)
        && let Some(mutable) = value.as_mut()
    {
        normalize_integer(schema, mutable);
    }
    reject_forbidden(root, schema, value.as_ref(), path, mode)?;
    if let Some(reference) = schema.get("$ref") {
        let target = reference
            .as_str()
            .filter(|reference| reference.starts_with("#/$defs/"))
            .and_then(|reference| reference.strip_prefix('#'))
            .and_then(|pointer| {
                definition(root, pointer).or_else(|| {
                    if let Some(name) = pointer
                        .strip_prefix("/$defs/")
                        .filter(|name| !name.contains(['/', '~']))
                    {
                        return super::super::contract_def(name);
                    }
                    super::super::parsed_contract()
                        .ok()
                        .and_then(|contract| definition(contract, pointer))
                })
            })
            .filter(|_| ref_depth < 32)
            .ok_or_else(|| {
                issue(
                    "schema.unsupported-ref",
                    path.clone(),
                    format!("Unresolved schema reference: {reference}"),
                )
            })?;
        // Every reference in a chain can carry constraints of its own.
        validate_schema_with_ref_depth(root, target, value.reborrow(), path, ref_depth + 1, mode)?;
        if keywords.len() == 1 {
            return Ok(());
        }
    }

    // Preserve successful branch defaults, but retain enclosing field errors
    // after a failed refinement so its discriminator remains diagnostic.
    let union_issues = union_issues(root, schema, value.reborrow(), path, mode)?;

    let mut intersection_issues = Vec::new();
    if let Some(branches) = schema.get("allOf").and_then(Value::as_array) {
        for branch in branches {
            if let Err(error) = validate_schema_with_ref_depth(
                root,
                branch,
                value.reborrow(),
                path,
                ref_depth,
                mode,
            ) {
                if error.is_contract_error() {
                    return Err(error);
                }
                intersection_issues.extend(error.issues);
            }
        }
    }

    check_literals(schema, value.as_ref(), path)?;
    let kind = declared_kind(schema, value.as_ref(), path)?;
    let own = match kind {
        Some("object") => validate_object(root, schema, value.reborrow(), path, mode),
        Some("array") => validate_array(root, schema, value.reborrow(), path, mode),
        Some("string") => validate_string(schema, value.as_ref(), path),
        Some("integer") => validate_number(schema, value.as_ref(), path, true),
        Some("number") => validate_number(schema, value.as_ref(), path, false),
        Some("boolean") if !value.as_ref().is_boolean() => Err(schema_issue(
            "schema.type",
            path.clone(),
            match value.as_ref().as_str() {
                Some(text @ ("true" | "false")) => {
                    format!("Expected boolean; send {text}, not \"{text}\"")
                }
                _ => "Expected boolean".to_owned(),
            },
            schema,
            value.as_ref(),
        )),
        Some("null") if !value.as_ref().is_null() => Err(schema_issue(
            "schema.type",
            path.clone(),
            "Expected null",
            schema,
            value.as_ref(),
        )),
        Some("boolean" | "null") | None => Ok(()),
        Some(other) => Err(issue(
            "schema.unsupported-type",
            path.clone(),
            format!("Unsupported schema type: {other}"),
        )),
    };
    let mut issues = own.err().map_or_else(Vec::new, |error| error.issues);
    issues.extend(union_issues);
    issues.extend(intersection_issues);
    if issues.is_empty() {
        relationships::validate(schema, value.as_ref(), path)?;
        checks::validate(schema, value.as_ref(), path)?;
    } else {
        prefer_guidance(&mut issues, schema, value.as_ref(), path)?;
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ContractValidationError { issues })
    }
}

/// A field's own guidance (an `x-checks` message the contract authored for
/// it) wins over the generic issues at or below that field: a one-level
/// score scale reads "score criteria is an array of at least two levels…",
/// not the bare minimum-length rule. A check that covers no issue here
/// waits until the value's shape is valid.
///
/// A check judges a value of the shape its schema declares, so two issues
/// are never its to explain: a wrong type at the check's own path (the
/// assertion failed on a value of another kind), and an unknown field (the
/// key the check found missing may be the one misspelt).
fn prefer_guidance(
    issues: &mut Vec<super::ValidationIssue>,
    schema: &Value,
    value: &Value,
    path: &[String],
) -> Result<(), ContractValidationError> {
    let Err(guidance) = checks::validate(schema, value, path) else {
        return Ok(());
    };
    if guidance.is_contract_error() {
        return Err(guidance);
    }
    for check in guidance.issues {
        // A selector of the checked object that does not match (`type`
        // const or enum) says the value is another branch's: this branch's
        // guidance is not its to explain, and hiding the mismatch would
        // make this branch look like the closest.
        let other_branch = issues.iter().any(|issue| {
            matches!(issue.rule_id.as_str(), "schema.const" | "schema.enum")
                && issue.path.len() == check.path.len() + 1
                && issue.path.starts_with(&check.path)
        });
        if other_branch {
            continue;
        }
        let before = issues.len();
        issues.retain(|issue| {
            !issue.path.starts_with(&check.path)
                || issue.rule_id == "schema.unknown-field"
                || (issue.rule_id == "schema.type" && issue.path == check.path)
        });
        if issues.len() < before {
            issues.push(check);
        }
    }
    Ok(())
}

/// Reject a value its schema's `not` accepts.
fn reject_forbidden(
    root: &Value,
    schema: &Value,
    value: &Value,
    path: &[String],
    mode: ValidationMode,
) -> Result<(), ContractValidationError> {
    let Some(forbidden) = schema.get("not") else {
        return Ok(());
    };
    // Only acceptance matters here: probe speculatively, and an empty
    // schema accepts every value without a copy.
    let accepted = {
        let _speculation = union::Speculation::enter();
        if mode == ValidationMode::ReadOnly {
            probe(validate_with_mode(
                root,
                forbidden,
                ValueSlot::Ref(value),
                &mut path.to_vec(),
                mode,
            ))?
        } else {
            let mut candidate = value.clone();
            probe(validate_with_mode(
                root,
                forbidden,
                ValueSlot::Mut(&mut candidate),
                &mut path.to_vec(),
                mode,
            ))?
        }
    };
    if accepted {
        // `{"not":{}}` forbids the field outright in this variant; a
        // description beside it says where the field belongs instead.
        let message = if forbidden.as_object().is_some_and(serde_json::Map::is_empty) {
            schema
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Field is not allowed in this variant")
        } else {
            "Value matches a forbidden schema"
        };
        return Err(issue("schema.not", path.to_vec(), message));
    }
    Ok(())
}

/// The issues of the value's `oneOf`/`anyOf` branches; a branch's pattern
/// too long to read is described by the note of the field they belong to.
fn union_issues(
    root: &Value,
    schema: &Value,
    value: ValueSlot<'_>,
    path: &[String],
    mode: ValidationMode,
) -> Result<Vec<super::ValidationIssue>, ContractValidationError> {
    let mut value = value;
    let mut union_issues = Vec::new();
    for (keyword, exclusive) in [("oneOf", true), ("anyOf", false)] {
        if let Some(branches) = schema.get(keyword).and_then(Value::as_array)
            && let Err(error) =
                union::validate(root, branches, exclusive, value.reborrow(), path, mode)
        {
            if error.is_contract_error() {
                return Err(error);
            }
            union_issues.extend(error.issues);
        }
    }
    // A branch's pattern too long to read falls back to the note of the
    // field whose branches they are (`path`: a string or a list of them).
    if let Some(note) = schema.get("description").and_then(Value::as_str) {
        for item in &mut union_issues {
            if item.path.starts_with(path)
                && item.path[path.len()..]
                    .iter()
                    .all(|segment| segment.parse::<usize>().is_ok())
            {
                describe_unreadable_pattern(item, note);
            }
        }
    }
    Ok(union_issues)
}

/// Reject a value other than the schema's `const`, or outside its `enum`,
/// naming what is allowed.
fn check_literals(
    schema: &Value,
    value: &Value,
    path: &[String],
) -> Result<(), ContractValidationError> {
    if let Some(constant) = schema.get("const")
        && !super::literals::equivalent(value, constant)
    {
        // Name the expected constant so a wrong variant selector is
        // self-correcting instead of a generic rejection.
        let expected = constant
            .as_str()
            .map_or_else(|| constant.to_string(), str::to_owned);
        return Err(schema_issue(
            "schema.const",
            path.to_vec(),
            format!("Unexpected constant value; expected: {expected}"),
            schema,
            value,
        ));
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values
            .iter()
            .any(|expected| super::literals::equivalent(value, expected))
    {
        return Err(schema_issue(
            "schema.enum",
            path.to_vec(),
            super::literals::enum_message(Some(value), values, schema.get("x-replacedValues")),
            schema,
            value,
        ));
    }
    Ok(())
}

/// The schema `pointer` (`/$defs/<name>`) names in `document`: a name with no
/// escape is looked up directly, as [`Value::pointer`] would find it, without
/// unescaping each part into a new string; any other pointer goes through it.
fn definition<'a>(document: &'a Value, pointer: &str) -> Option<&'a Value> {
    match pointer.strip_prefix("/$defs/") {
        Some(name) if !name.contains(['/', '~']) => document.get("$defs")?.get(name),
        _ => document.pointer(pointer),
    }
}

#[cfg(test)]
mod tests;
