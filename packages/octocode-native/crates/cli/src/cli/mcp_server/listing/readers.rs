//! The source readers named by a clasify request are tools of this session.
//! Keep the enum and file/URL alternatives in sync with admission without
//! generating one copy of the schema per subset of the reader catalog.
use serde_json::Value;

const LOCAL: &str = "localFetch";
const REMOTE: &str = "ghGetFileContent";

/// A URL capture is read back by localFetch, including image captures.
fn available(branch: &Value, listed: &[&str]) -> bool {
    let fields = &branch["properties"];
    fields["tool"]["const"].as_str().map_or_else(
        || fields.get("url").is_none() || listed.contains(&LOCAL),
        |name| listed.contains(&name),
    )
}

pub(super) fn restrict(input: &mut Value, listed: &[&str]) {
    let Some(row) = input.pointer_mut("/properties/queries/items") else {
        return;
    };
    let Some(fields) = row.get_mut("properties").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(source) = fields
        .get_mut("source")
        .and_then(|source| source.get_mut("properties"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let Some(readers) = source
        .get_mut("tool")
        .and_then(|tool| tool.get_mut("enum"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let full = readers.len();
    readers.retain(|name| name.as_str().is_some_and(|name| listed.contains(&name)));
    if readers.len() == full {
        return;
    }
    let no_sources = readers.is_empty();
    let files = listed.contains(&LOCAL) || listed.contains(&REMOTE);
    let units = readers
        .iter()
        .filter_map(Value::as_str)
        .any(|name| !matches!(name, LOCAL | REMOTE));
    if !listed.contains(&LOCAL) {
        source.remove("url");
    }
    // Core shares each file query's $ref between resources and source.
    // Match those identities instead of parsing their human-readable labels.
    let mut file_refs = Vec::new();
    if let Some(resources) = fields.get_mut("resources") {
        if !listed.contains(&LOCAL)
            && let Some(map) = resources.as_object_mut()
        {
            map.remove("description");
        }
        if let Some(branches) = resources
            .pointer_mut("/additionalProperties/anyOf")
            .and_then(Value::as_array_mut)
        {
            for branch in branches.iter() {
                if let Some(key) = branch.pointer("/properties/query/$ref") {
                    file_refs.push((key.clone(), available(branch, listed)));
                }
            }
            branches.retain(|branch| available(branch, listed));
        }
    }
    if let Some(branches) = fields
        .get_mut("assets")
        .and_then(|assets| assets.pointer_mut("/additionalProperties/properties/source/anyOf"))
        .and_then(Value::as_array_mut)
    {
        branches.retain(|branch| available(branch, listed));
    }
    if no_sources {
        fields.remove("source");
    } else if let Some(branches) = fields
        .get_mut("source")
        .and_then(|source| source.pointer_mut("/properties/query/anyOf"))
        .and_then(Value::as_array_mut)
    {
        branches.retain(|branch| {
            file_refs
                .iter()
                .find(|(key, _)| *key == branch["$ref"])
                .map_or(units, |(_, keep)| *keep)
        });
    }
    if !files {
        for name in ["assets", "resources", "collapse"] {
            fields.remove(name);
        }
        if let Some(operation) = fields.get_mut("operation").and_then(Value::as_object_mut) {
            operation.remove("description");
            if let Some(ops) = operation.get_mut("enum").and_then(Value::as_array_mut) {
                ops.retain(|op| op != "sections");
            }
        }
        // The full row's pairing notes include the removed sections form.
        if let Some(row) = row.as_object_mut() {
            row.remove("description");
        }
    }
}
