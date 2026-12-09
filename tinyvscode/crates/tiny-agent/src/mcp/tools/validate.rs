//! Subset `JSON` Schema validator shared by built-in, plugin, skill, and direct tools.

use serde_json::{Value, json};

/// Checks `value` against the subset of `JSON` Schema the tool table uses.
pub fn validate(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    let kind = schema.get("type").and_then(Value::as_str).unwrap_or("");
    let fits = match kind {
        "object" => value.is_object(),
        "string" => value.is_string(),
        "integer" => value.is_u64() || value.is_i64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        _ => true,
    };
    if !fits {
        return Err(format!("{at} must be {}", article(kind)));
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        let opts: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
        return Err(format!("{at} must be one of: {}", opts.join(", ")));
    }
    if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
        && value
            .as_str()
            .is_some_and(|s| (s.chars().count() as u64) < min)
    {
        return Err(format!("{at} must not be empty"));
    }
    if let Some(min) = schema.get("minimum").and_then(Value::as_i64)
        && value.as_i64().is_some_and(|n| n < min)
    {
        return Err(format!("{at} must be at least {min}"));
    }
    if let Some(max) = schema.get("maximum").and_then(Value::as_i64)
        && (value.as_i64().is_some_and(|n| n > max) || (value.as_i64().is_none() && value.is_u64()))
    {
        return Err(format!("{at} must be at most {max}"));
    }
    if let Some(array) = value.as_array() {
        validate_array(schema, array, at)?;
    }
    if let Some(obj) = value.as_object() {
        validate_object(schema, obj, at)?;
    }
    if let Some(branches) = schema.get("oneOf").and_then(Value::as_array) {
        validate_one_of(branches, value, at)?;
    }
    Ok(())
}

fn validate_one_of(branches: &[Value], value: &Value, at: &str) -> Result<(), String> {
    let mut matched = 0usize;
    let mut errors = Vec::new();
    for branch in branches {
        match validate(branch, value, at) {
            Ok(()) => matched += 1,
            Err(err) => errors.push(err),
        }
    }
    if matched == 0 {
        return Err(format!(
            "{at} must satisfy one of: {}",
            errors.join("; or ")
        ));
    }
    if matched > 1 {
        return Err(format!(
            "{at} matched {matched} mutually exclusive `oneOf` options; pass exactly one"
        ));
    }
    Ok(())
}

fn validate_array(schema: &Value, array: &[Value], at: &str) -> Result<(), String> {
    if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
        && (array.len() as u64) < min
    {
        return Err(format!("{at} needs at least {min} items"));
    }
    if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
        && (array.len() as u64) > max
    {
        return Err(format!("{at} allows at most {max} items"));
    }
    if let Some(items) = schema.get("items") {
        for (index, item) in array.iter().enumerate() {
            validate(items, item, &format!("{at}[{index}]"))?;
        }
    }
    Ok(())
}

fn validate_object(
    schema: &Value,
    obj: &serde_json::Map<String, Value>,
    at: &str,
) -> Result<(), String> {
    let properties = schema.get("properties").and_then(Value::as_object);
    for key in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !obj.contains_key(key) {
            return Err(format!("{at} needs `{key}`"));
        }
    }
    for (key, item) in obj {
        match properties.and_then(|p| p.get(key)) {
            Some(property) => validate(property, item, &format!("`{key}`"))?,
            None if schema.get("additionalProperties") == Some(&json!(false)) => {
                let known: Vec<&str> = properties
                    .into_iter()
                    .flat_map(|p| p.keys())
                    .map(String::as_str)
                    .collect();
                return Err(format!(
                    "{at} has unknown `{key}`; known: {}",
                    known.join(", ")
                ));
            }
            None => {}
        }
    }
    Ok(())
}

fn article(kind: &str) -> String {
    match kind {
        "object" | "array" | "integer" => format!("an {kind}"),
        _ => format!("a {kind}"),
    }
}
