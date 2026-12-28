//! Output references and the collection routes needed to reconstruct their pages.
use super::{SchemaError, presentation, tool_entry};
use serde_json::{Value, json};

/// What `tool`'s output fields and coverage reasons mean: the reference for
/// a field an answer holds. A reason also says what it means when it fires;
/// only the reasons this tool can emit are listed.
pub(super) fn output_view(tool: &Value) -> Result<Value, SchemaError> {
    let name = tool["name"].as_str().ok_or_else(|| SchemaError {
        message: "Embedded output reference has no tool name".to_owned(),
        exit: 5,
    })?;
    let contract = octocode_runtime_base::contracts::tool_contract_named(name)
        .ok_or_else(|| SchemaError {
            message: format!("Embedded contract has no tool {name}"),
            exit: 5,
        })?
        .map_err(|error| SchemaError {
            message: format!("Embedded tool contract is invalid: {error}"),
            exit: 5,
        })?;
    let reasons = octocode_runtime_base::id::ToolId::from_name(name)
        .and_then(octocode_runtime_base::contracts::partial_reasons_of);
    let mut output = json!({
        "name": tool["name"],
        "fields": tool["output"],
        "partialReasons": reasons,
    });
    // Clients need the same collection routes as the response pager: only
    // declared collections append across fragments; repeated context stays whole.
    for field in ["collectionPaths", "collectionRefs"] {
        if let Some(value) = contract.get(field) {
            output[field] = value.clone();
        }
    }
    Ok(output)
}

/// [`output_view`] of the tool named `name`, for its MCP resource.
pub(in crate::cli) fn output_of(name: &str) -> Option<Value> {
    let presentation = presentation().ok()?;
    tool_entry(presentation, name).and_then(|tool| output_view(tool).ok())
}

/// Standalone canonical result schema. Resolve the reachable part of the
/// shared contract only when a client requests the full definition.
/// A continuation must never advertise a tool missing from this session.
pub(in crate::cli) fn result_schema(
    name: &str,
    enabled: impl Fn(&str) -> bool,
    materialize: bool,
) -> Option<Value> {
    let contract = octocode_runtime_base::contracts::parsed_contract().ok()?;
    let mut root = tool_entry(contract, name)?.get("outputSchema")?.clone();
    let mut definitions = serde_json::Map::new();
    let mut pending = std::collections::BTreeSet::new();
    project(&mut root, contract, &enabled, &mut pending)?;
    while let Some(key) = pending.pop_first() {
        if definitions.contains_key(&key) {
            continue;
        }
        let mut schema = contract["$defs"].get(&key)?.clone();
        // A related call embeds the destination's request. Do not reintroduce
        // unavailable operations through another tool's response schema.
        if let Some(peer) = schema
            .pointer("/properties/tool/const")
            .and_then(Value::as_str)
            && schema
                .pointer("/properties/kind/const")
                .and_then(Value::as_str)
                == Some("related")
        {
            let entry = tool_entry(presentation().ok()?, peer)?;
            let hidden = super::hidden_operations(entry, &enabled);
            if peer == "ghStructure" && !materialize {
                super::strip_materialize_mode(&mut schema);
            }
            if !hidden.is_empty() {
                exclude_operations(&mut schema, &hidden);
            }
        }
        project(&mut schema, contract, &enabled, &mut pending)?;
        definitions.insert(key, schema);
    }
    root["$defs"] = Value::Object(definitions);
    Some(root)
}

fn project(
    value: &mut Value,
    contract: &Value,
    enabled: &impl Fn(&str) -> bool,
    pending: &mut std::collections::BTreeSet<String>,
) -> Option<()> {
    let allowed = |schema: &Value| {
        schema
            .pointer("/properties/tool/const")
            .and_then(Value::as_str)
            .is_none_or(enabled)
    };
    match value {
        Value::Object(_) if !allowed(value) => *value = Value::Bool(false),
        Value::Object(map) => {
            // Admission extensions include repair text and private checks.
            // Public JSON Schema consumers only need structural keywords.
            map.retain(|key, _| !key.starts_with("x-"));
            if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
                let key = reference.strip_prefix("#/$defs/")?;
                if !allowed(contract["$defs"].get(key)?) {
                    *value = Value::Bool(false);
                    return Some(());
                }
                pending.insert(key.to_owned());
            }
            if let Some(choices) = map.get_mut("enum").and_then(Value::as_array_mut) {
                choices.retain(|v| {
                    v.as_str().is_none_or(|name| {
                        octocode_runtime_base::id::ToolId::from_name(name).is_none()
                            || enabled(name)
                    })
                });
                if choices.is_empty() {
                    *value = Value::Bool(false);
                    return Some(());
                }
            }
            for child in map.values_mut() {
                project(child, contract, enabled, pending)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                project(item, contract, enabled, pending)?;
            }
        }
        _ => {}
    }
    Some(())
}

fn exclude_operations(node: &mut Value, hidden: &[&str]) {
    match node {
        Value::Object(_)
            if node
                .pointer("/properties/operation/const")
                .and_then(Value::as_str)
                .is_some_and(|op| hidden.contains(&op)) =>
        {
            *node = Value::Bool(false);
        }
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|v| exclude_operations(v, hidden)),
        Value::Array(items) => items.iter_mut().for_each(|v| exclude_operations(v, hidden)),
        _ => {}
    }
}
