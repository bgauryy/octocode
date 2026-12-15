//! The MCP instructions for a session's enabled tools, composed from the
//! presentation's `instructions` parts (core's `MCP_INSTRUCTION_PARTS`):
//! `head`, tips matching any enabled tool, `routeHeading` if any routes follow, each enabled route, then
//! `body`, then the `text` of each block whose `tool` is enabled, in array
//! order. Plain concatenation matches core's `mcpInstructions`.

use serde_json::Value;

/// The instructions for the tools `enabled` accepts. A part the presentation
/// lacks contributes nothing; the contract tests rule that out.
pub fn compose_instructions(presentation: &Value, enabled: impl Fn(&str) -> bool) -> String {
    compose_for_storage(presentation, enabled, true)
}

/// Compose the catalog routes for a host with or without persistent storage.
pub fn compose_for_storage(
    presentation: &Value,
    enabled: impl Fn(&str) -> bool,
    persistent: bool,
) -> String {
    let parts = &presentation["instructions"];
    let listed = |name: &str| parts[name].as_array().into_iter().flatten();
    let head = parts["head"].as_str().unwrap_or_default();
    let body = parts["body"].as_str().unwrap_or_default();
    let mut out = String::with_capacity(head.len() + body.len());
    out.push_str(head);
    for tip in listed("tips") {
        if tip["any"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(&enabled)
        {
            out.push_str(tip["text"].as_str().unwrap_or_default());
        }
    }
    let mut heading = parts["routeHeading"].as_str();
    for route in listed("routes") {
        let needs = route["needs"].as_array().into_iter().flatten();
        if (persistent || route["storage"] != "persistent")
            && needs.filter_map(Value::as_str).all(&enabled)
        {
            if let Some(title) = heading.take() {
                out.push_str(title);
            }
            out.push_str(route["text"].as_str().unwrap_or_default());
        }
    }
    out.push_str(body);
    for block in listed("blocks") {
        if block["tool"].as_str().is_some_and(&enabled) {
            out.push_str(block["text"].as_str().unwrap_or_default());
        }
    }
    out
}

#[cfg(test)]
mod tests;
