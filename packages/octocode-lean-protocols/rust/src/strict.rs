//! Normalize against the original schema. Do not guess which ambiguous union
//! branch the caller meant, or remove explicit nulls from unconstrained data.
use crate::simplify::detect_discriminated_union;
use serde_json::Value;
use std::collections::HashSet;

fn resolve<'a>(root: &'a Value, mut schema: &'a Value) -> &'a Value {
    let mut seen = HashSet::new();
    while let Some(path) = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix('#'))
        && seen.insert(path)
        && let Some(target) = root.pointer(path)
    {
        schema = target;
    }
    schema
}

fn admits_null(root: &Value, schema: &Value, mut seen: HashSet<*const Value>) -> bool {
    let node = resolve(root, schema);
    if !seen.insert(std::ptr::from_ref(node)) {
        return true;
    }
    if let Some(v) = node.get("const") {
        return v.is_null();
    }
    if let Some(values) = node["enum"].as_array() {
        return values.contains(&Value::Null);
    }
    match &node["type"] {
        Value::String(ty) => return ty == "null",
        Value::Array(types) => return types.iter().any(|v| v == "null"),
        _ => {}
    }
    if let Some(branches) = node
        .get("anyOf")
        .or_else(|| node.get("oneOf"))
        .and_then(Value::as_array)
    {
        return branches.iter().any(|b| admits_null(root, b, seen.clone()));
    }
    if let Some(parts) = node["allOf"].as_array() {
        return parts.iter().all(|b| admits_null(root, b, seen.clone()));
    }
    !node["not"].is_object()
}

fn clean(root: &Value, schema: &Value, value: &mut Value) {
    if !value.is_array() && !value.is_object() {
        return;
    }
    let mut node = resolve(root, schema);
    let mut seen = HashSet::new();
    while let Some(branches) = node
        .get("anyOf")
        .or_else(|| node.get("oneOf"))
        .and_then(Value::as_array)
    {
        if !seen.insert(std::ptr::from_ref(node)) {
            return;
        }
        let ty = if value.is_array() { "array" } else { "object" };
        let candidates: Vec<_> = branches
            .iter()
            .filter(|b| b.is_object())
            .map(|b| resolve(root, b))
            .filter(|b| {
                b["type"].is_null()
                    || b["type"] == ty
                    || b["type"]
                        .as_array()
                        .is_some_and(|types| types.iter().any(|t| t == ty))
            })
            .collect();
        node = match candidates.as_slice() {
            [one] => one,
            _ => {
                let copies: Vec<_> = candidates.iter().copied().cloned().collect();
                let Some((key, options)) = detect_discriminated_union(&copies) else {
                    return;
                };
                let Some(i) = options.iter().position(|b| value.get(&key) == Some(&b.tag)) else {
                    return;
                };
                candidates[i]
            }
        };
    }
    match value {
        Value::Array(values) => {
            let prefix = node["prefixItems"]
                .as_array()
                .or_else(|| node["items"].as_array());
            let rest = if node["items"].is_array() {
                &node["additionalItems"]
            } else {
                &node["items"]
            };
            for (i, v) in values.iter_mut().enumerate() {
                let sub = prefix.and_then(|list| list.get(i)).unwrap_or(rest);
                if sub.is_object() {
                    clean(root, sub, v);
                }
            }
        }
        Value::Object(values) => {
            values.retain(|k, v| {
                let declared = node["properties"].get(k);
                let sub = declared.unwrap_or(&node["additionalProperties"]);
                if !sub.is_object() {
                    return true;
                }
                if declared.is_some()
                    && v.is_null()
                    && !node["required"]
                        .as_array()
                        .is_some_and(|r| r.iter().any(|n| n == k))
                    && !admits_null(root, sub, HashSet::new())
                {
                    return false;
                }
                clean(root, sub, v);
                true
            });
        }
        _ => {}
    }
}

/// Remove strict-mode null placeholders on optional fields before deserialization.
/// Pass the original input JSON Schema and the received arguments.
pub fn strip_strict_nulls(schema: &Value, mut payload: Value) -> Value {
    clean(schema, schema, &mut payload);
    payload
}
