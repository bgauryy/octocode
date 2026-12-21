use super::super::{ContractValidationError, issue, schema_issue, union};
use super::{
    ValidationMode, ValueSlot, compiled_pattern, describe_unreadable_pattern, pattern_message,
    validate_with_mode,
};
use octocode_engine::num::saturating_u64;
use serde_json::Value;
use url::Url;

pub(super) fn validate_array(
    root: &Value,
    schema: &Value,
    mut value: ValueSlot<'_>,
    path: &mut Vec<String>,
    mode: ValidationMode,
) -> Result<(), ContractValidationError> {
    if !value.as_ref().is_array() {
        let received = value.as_ref();
        // A speculative probe reads only pass/fail: no repair text.
        let message = if union::speculative() {
            "Expected a JSON array".to_owned()
        } else {
            let items = schema.get("items");
            // Wrapping is the repair only when the value is one item
            // and the list takes one.
            let takes_one = schema
                .get("minItems")
                .and_then(Value::as_u64)
                .is_none_or(|least| least <= 1);
            let fits = takes_one
                && items.is_none_or(|items| {
                    let _speculation = union::Speculation::enter();
                    let result = if mode == ValidationMode::ReadOnly {
                        validate_with_mode(
                            root,
                            items,
                            ValueSlot::Ref(received),
                            &mut path.clone(),
                            mode,
                        )
                    } else {
                        let mut candidate = received.clone();
                        validate_with_mode(
                            root,
                            items,
                            ValueSlot::Mut(&mut candidate),
                            &mut path.clone(),
                            mode,
                        )
                    };
                    super::probe(result).unwrap_or(false)
                });
            let shape = items.and_then(|items| super::object::object_shape(root, items, 0));
            super::super::repair::array(received, fits, shape.as_deref())
        };
        return Err(schema_issue(
            "schema.type",
            path.clone(),
            message,
            schema,
            received,
        ));
    }
    let len = value.as_ref().as_array().map_or(0, Vec::len);
    let mut issues = Vec::new();
    if let Err(error) = check_size(schema, ("minItems", "maxItems"), len, path) {
        issues.extend(error.issues);
    }
    // Keep batch bounds and array-wide rules. Rechecking individual
    // queries here would turn one invalid row into an envelope failure,
    // including when the query array came through a shared reference.
    if let Some(items) = schema.get("items")
        && !(mode == ValidationMode::Envelope && path.as_slice() == ["queries"])
    {
        let mut handle_item = |index: usize, item: ValueSlot<'_>| -> bool {
            path.push(index.to_string());
            let result = validate_with_mode(root, items, item, path, mode);
            path.pop();
            if let Err(mut error) = result {
                // An item pattern too long to read falls back to the list's note.
                if let Some(note) = schema.get("description").and_then(Value::as_str) {
                    for issue in &mut error.issues {
                        describe_unreadable_pattern(issue, note);
                    }
                }
                issues.extend(error.issues);
                // A speculative probe reads only pass/fail.
                if union::speculative() {
                    return true;
                }
            }
            false
        };
        match &mut value {
            ValueSlot::Mut(Value::Array(array)) => {
                for (index, item) in array.iter_mut().enumerate() {
                    if handle_item(index, ValueSlot::Mut(item)) {
                        break;
                    }
                }
            }
            ValueSlot::Ref(Value::Array(array)) => {
                for (index, item) in array.iter().enumerate() {
                    if handle_item(index, ValueSlot::Ref(item)) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(contains) = schema.get("contains")
        && let Some(array) = value.as_ref().as_array()
    {
        let mut found = false;
        for item in array {
            if super::probe(super::validate_read_only_ref(
                super::predicate_root(root, contains),
                contains,
                item,
                &mut path.clone(),
            ))? {
                found = true;
                break;
            }
        }
        if !found {
            issues.extend(
                issue(
                    "schema.contains",
                    path.clone(),
                    "Array has no matching item",
                )
                .issues,
            );
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(ContractValidationError { issues })
    }
}

pub(super) fn validate_string(
    schema: &Value,
    value: &Value,
    path: &[String],
) -> Result<(), ContractValidationError> {
    let string = value.as_str().ok_or_else(|| {
        let row_field = path.len() == 3 && path[0] == "queries";
        schema_issue(
            "schema.type",
            path.to_vec(),
            super::super::repair::string(value, row_field),
            schema,
            value,
        )
    })?;
    check_size(
        schema,
        ("minLength", "maxLength"),
        string.chars().count(),
        path,
    )?;
    if let Some(pattern) = schema.get("pattern").and_then(Value::as_str) {
        let regex = compiled_pattern(pattern)
            .map_err(|error| issue("schema.unsupported-pattern", path.to_vec(), error))?;
        if regex.find(string).is_none() {
            let message = pattern_message(string, path, pattern, schema);
            return Err(schema_issue(
                "schema.pattern",
                path.to_vec(),
                message,
                schema,
                value,
            ));
        }
    }
    if schema.get("format").and_then(Value::as_str) == Some("uri") {
        let parsed = Url::parse(string)
            .map_err(|_| issue("schema.uri", path.to_vec(), "Expected a valid URI"))?;
        if let Some(policy) = schema.get("x-url") {
            let denied = policy["protocols"].as_array().is_some_and(|schemes| {
                !schemes
                    .iter()
                    .any(|scheme| scheme.as_str() == Some(parsed.scheme()))
            }) || (policy["credentials"] == false
                && (!parsed.username().is_empty() || parsed.password().is_some()))
                || (policy["query"] == false && parsed.query().is_some())
                || (policy["fragment"] == false && parsed.fragment().is_some());
            if denied {
                return Err(issue(
                    policy["id"].as_str().unwrap_or("schema.uri"),
                    path.to_vec(),
                    policy["message"]
                        .as_str()
                        .unwrap_or("URL components are not allowed"),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_number(
    schema: &Value,
    value: &Value,
    path: &[String],
    integer: bool,
) -> Result<(), ContractValidationError> {
    let number = value.as_f64().ok_or_else(|| {
        let message = match value.as_str() {
            Some(text) if text.trim().parse::<f64>().is_ok() => {
                format!("Expected number; send {}, not \"{text}\"", text.trim())
            }
            _ => "Expected number".to_owned(),
        };
        schema_issue("schema.type", path.to_vec(), message, schema, value)
    })?;
    if integer && number.fract() != 0.0 {
        return Err(issue("schema.integer", path.to_vec(), "Expected integer"));
    }
    let minimum = schema.get("minimum").and_then(Value::as_f64);
    let maximum = schema.get("maximum").and_then(Value::as_f64);
    if minimum.is_some_and(|minimum| number < minimum)
        || maximum.is_some_and(|maximum| number > maximum)
    {
        // Name the bounds so the caller can fix the value in one step.
        let bound = |value: f64| {
            Value::from(value)
                .to_string()
                .trim_end_matches(".0")
                .to_owned()
        };
        let range = match (minimum, maximum) {
            (Some(minimum), Some(maximum)) => format!("{}-{}", bound(minimum), bound(maximum)),
            (Some(minimum), None) => format!(">= {}", bound(minimum)),
            (None, Some(maximum)) => format!("<= {}", bound(maximum)),
            (None, None) => String::new(),
        };
        return Err(schema_issue(
            "schema.range",
            path.to_vec(),
            format!("Number is outside the allowed range ({range})"),
            schema,
            value,
        ));
    }
    Ok(())
}

pub(super) fn check_size(
    schema: &Value,
    keys: (&str, &str),
    length: usize,
    path: &[String],
) -> Result<(), ContractValidationError> {
    let minimum = schema.get(keys.0).and_then(Value::as_u64);
    let maximum = schema.get(keys.1).and_then(Value::as_u64);
    // A length past u64 exceeds every bound a schema can state.
    let length = saturating_u64(length);
    if let Some(bound) = minimum.filter(|bound| length < *bound) {
        return Err(issue(
            "schema.size",
            path.to_vec(),
            format!("Value length {length} is below the minimum of {bound}"),
        ));
    }
    if let Some(bound) = maximum.filter(|bound| length > *bound) {
        return Err(issue(
            "schema.size",
            path.to_vec(),
            format!("Value length {length} exceeds the maximum of {bound}"),
        ));
    }
    Ok(())
}
