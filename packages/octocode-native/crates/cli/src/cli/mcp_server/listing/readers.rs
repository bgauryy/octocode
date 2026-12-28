//! The source readers named by a clasify request are tools of this session.
//! Keep the reader enum and the URL origins in sync with admission without
//! generating one copy of the schema per subset of the reader catalog.
use serde_json::Value;

const LOCAL: &str = "localFetch";
const REMOTE: &str = "ghGetFileContent";

/// The startup route groups tool and URL sources before the final arrow.
/// A URL requires localFetch. In narrower sessions keep the verification
/// and billing rules, prefacing them with the contract's preview note.
pub(super) fn restrict_instructions(presentation: &mut Value, listed: &[&str]) {
    if !listed.contains(&"clasify") || listed.contains(&LOCAL) {
        return;
    }
    let Some(preview) = presentation["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|tool| tool["name"] == "clasify")
        .and_then(|tool| {
            tool.pointer("/mcp/inputSchema/properties/queries/items/properties/preview/description")
        })
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    let Some(block) = presentation
        .pointer_mut("/instructions/blocks")
        .and_then(Value::as_array_mut)
        .and_then(|blocks| blocks.iter_mut().find(|block| block["tool"] == "clasify"))
    else {
        return;
    };
    if let Some((heading, route)) = block["text"]
        .as_str()
        .and_then(|text| text.rsplit_once('\n'))
        && let Some((_, verify)) = route.rsplit_once(" → ")
    {
        block["text"] = Value::String(format!("{heading}\npreview: {preview} → {verify}"));
    }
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
    // A URL capture is read back by localFetch, including image captures.
    // The resources note applies to either file reader.
    let captures = listed.contains(&LOCAL);
    if !captures {
        source.remove("url");
    }
    if no_sources {
        fields.remove("source");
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
    // On-demand definitions carry the strict union and its shared origins in
    // addition to the index above. A disabled alternative must not turn into
    // an empty object that would admit a request without a source.
    for key in ["allOf", "$defs"] {
        if let Some(forms) = input.get_mut(key) {
            restrict_forms(forms, listed, files, captures);
        }
    }
}

fn restrict_forms(value: &mut Value, listed: &[&str], files: bool, captures: bool) {
    if let Some(fields) = value.get_mut("properties").and_then(Value::as_object_mut) {
        if (!captures && fields.contains_key("url"))
            || (!files
                && fields
                    .get("operation")
                    .is_some_and(|op| op["const"] == "sections"))
        {
            *value = Value::Bool(false);
            return;
        }
        if let Some(tool) = fields.get_mut("tool") {
            if let Some(choices) = tool.get_mut("enum").and_then(Value::as_array_mut) {
                choices.retain(|v| v.as_str().is_some_and(|name| listed.contains(&name)));
                if choices.is_empty() {
                    *value = Value::Bool(false);
                    return;
                }
            }
            if tool["const"]
                .as_str()
                .is_some_and(|name| !listed.contains(&name))
            {
                *value = Value::Bool(false);
                return;
            }
        }
    }
    match value {
        Value::Object(map) => map
            .values_mut()
            .for_each(|v| restrict_forms(v, listed, files, captures)),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|v| restrict_forms(v, listed, files, captures)),
        _ => {}
    }
}
