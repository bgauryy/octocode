//! Optional discovery view for hosts that send every schema on every turn.
//! Project only the already gated listing. The original tools remain the
//! resource definitions and the runtime still validates every query.
use super::protocol::Tool;
use serde_json::Value;

pub(super) fn project(full: &Tool) -> Tool {
    let mut tool = full.clone();
    let schema = &mut tool.input_schema;
    let Some(row) = schema
        .get("properties")
        .and_then(|p| p.pointer("/queries/items"))
    else {
        return tool;
    };
    let Some(shape) = object(row, schema.get("$defs"), &mut Vec::new()) else {
        return tool;
    };
    let lead = full.description.as_deref().unwrap_or_default();
    let lead = lead
        .strip_prefix("<when>")
        .and_then(|s| s.split_once("</when>"))
        .map_or(lead, |(head, _)| head);
    let mut lines = vec![lead.to_owned(), format!("queries[]: {shape}")];
    if let Some(note) = row.get("description").and_then(Value::as_str) {
        lines.push(note.to_owned());
    }
    // A flattened choice list spans several operations. Its use-site note
    // carries which combinations are legal and what choosing a field omits.
    for (field, property) in row
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if property.pointer("/items/enum").is_some()
            && let Some(text) = property.get("description").and_then(Value::as_str)
        {
            lines.push(format!("{field}: {text}"));
        }
    }
    tool.description = Some(lines.join("\n"));
    // Preserve the original object type and envelope, including batch limits
    // and cursor. No row validator runs against this discovery-only view.
    if let Some(items) = schema
        .get_mut("properties")
        .and_then(|p| p.pointer_mut("/queries/items"))
        .and_then(Value::as_object_mut)
    {
        items.retain(|k, _| k == "type");
    }
    // Other fields may share definitions with the query.
    if schema
        .iter()
        .filter(|(key, _)| key.as_str() != "$defs")
        .all(|(_, v)| !has_ref(v))
    {
        schema.remove("$defs");
    }
    tool
}

fn has_ref(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.contains_key("$ref") || m.values().any(has_ref),
        Value::Array(a) => a.iter().any(has_ref),
        _ => false,
    }
}

fn object(v: &Value, defs: Option<&Value>, stack: &mut Vec<String>) -> Option<String> {
    let fields = v.get("properties")?.as_object()?;
    let required = v.get("required").and_then(Value::as_array);
    let mut parts = Vec::new();
    for (key, value) in fields {
        let marker = if required.is_some_and(|a| a.iter().any(|n| n == key)) {
            ""
        } else {
            "?"
        };
        parts.push(format!("{key}{marker}:{}", kind(value, defs, stack)));
    }
    Some(format!("{{{}}}", parts.join(", ")))
}

fn kind(v: &Value, defs: Option<&Value>, stack: &mut Vec<String>) -> String {
    if let Some(key) = v
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix("#/$defs/"))
        && let Some(target) = defs.and_then(|d| d.get(key))
    {
        if stack.iter().any(|name| name == key) {
            return "object".into();
        }
        stack.push(key.to_owned());
        let result = kind(target, defs, stack);
        stack.pop();
        return result;
    }
    let literal = |x: &Value| x.as_str().map_or_else(|| x.to_string(), str::to_owned);
    if let Some(only) = v.get("const") {
        return literal(only);
    }
    if let Some(options) = v.get("enum").and_then(Value::as_array) {
        return options.iter().map(literal).collect::<Vec<_>>().join("|");
    }
    if let Some(items) = v.get("items") {
        return format!("[{}]", kind(items, defs, stack));
    }
    if let Some(fields) = object(v, defs, stack) {
        return fields;
    }
    match v.get("type").and_then(Value::as_str) {
        Some("integer") => "int",
        Some("boolean") => "bool",
        Some("string") => "str",
        Some(other) => other,
        None => "json",
    }
    .into()
}

#[cfg(test)]
mod tests;
