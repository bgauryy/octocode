//! What the MCP server advertises: the tool definitions and the server
//! instructions, composed from the embedded presentation (`octocode-config`
//! emits it from the same core Zod contract) and the runtime catalog.
//!
//! The presentation carries each tool's `mcp` definition at rest and its
//! context-selection variant (`selection`). This module only chooses among
//! them with runtime truth: which tools are available, whether selection is
//! on and which language servers resolve.
mod readers;
use super::super::schema::{instructions, with_lsp_servers};
use serde_json::Value;

/// The `tools/list` entries (JSON, in catalog order) and `initialize`
/// instructions.
pub(super) struct Listing {
    pub tools: Vec<Value>,
    pub discovery: String,
    pub instructions: String,
}

/// The tool names the catalog marks available, in catalog order.
pub(super) fn available(catalog: &Value) -> Vec<&str> {
    catalog["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|tool| tool["available"] == true)
        .filter_map(|tool| tool["name"].as_str())
        .collect()
}

/// One tool's `tools/list` entry from its presentation `mcp` definition.
fn entry(
    name: &str,
    mcp: &mut Value,
    listed: &[&str],
    lsp_servers: Option<&[&str]>,
    materialize_listed: bool,
) -> Value {
    let mut description = super::super::schema::without_unlisted_clauses(
        &mcp["description"],
        &mcp["gatedClauses"],
        materialize_listed,
        |needs| listed.contains(&needs),
    );
    // Without an operation whose tool is not listed: a session is never
    // offered a call admission refuses.
    // This presentation belongs to this connection. Move the chosen schema
    // out before restricting it so discovery never copies its nested tree.
    let mut input_schema =
        super::super::schema::unlisted_gate(mcp, |needs| listed.contains(&needs))
            .and_then(|key| {
                mcp.get_mut("gatedViews")?
                    .get_mut(&key)?
                    .get_mut("inputSchema")
                    .map(Value::take)
            })
            .unwrap_or_else(|| mcp["inputSchema"].take());
    if octocode_runtime_base::id::ToolId::from_name(name)
        .is_some_and(octocode_runtime_base::id::ToolId::lists_lsp_servers)
        && let (Some(text), Some(servers)) = (description.as_str(), lsp_servers)
    {
        description = Value::String(with_lsp_servers(text, servers));
    }
    restrict_input(&mut input_schema, name, listed, materialize_listed);
    let mut entry = serde_json::Map::new();
    entry.insert("name".into(), name.into());
    // No `title`: the tool name is the label, and a title is catalog tokens every request re-reads.
    entry.insert("description".into(), description);
    entry.insert("inputSchema".into(), input_schema);
    if name == "ghStructure" && materialize_listed {
        entry.insert(
            "annotations".into(),
            // Hints equal to the MCP default (readOnlyHint false, openWorldHint
            // true) are omitted, as for every other tool.
            serde_json::json!({
                "destructiveHint": false,
                "idempotentHint": true,
            }),
        );
    } else if let Some(annotations) = mcp.get_mut("annotations") {
        entry.insert("annotations".into(), annotations.take());
    }
    Value::Object(entry)
}

/// Both discovery forms honor the session's reader and storage permissions.
pub(super) fn restrict_input(
    input_schema: &mut Value,
    name: &str,
    listed: &[&str],
    materialize_listed: bool,
) {
    if name == "clasify" {
        readers::restrict(input_schema, listed);
    }
    if !materialize_listed && name == "ghStructure" {
        super::super::schema::strip_materialize_mode(input_schema);
    }
}

/// The listing for this runtime's catalog.
pub(super) fn build(mut presentation: Value, catalog: &Value) -> Result<Listing, String> {
    let names = available(catalog);
    if names.is_empty() {
        return Err("No tools are available: this server's settings turn every tool off; check TOOLS_TO_RUN and DISABLE_TOOLS, or choose a tool set with OCTOCODE_TOOLS_PRESET (full, local, github, githubcode, githubhistory).".into());
    }
    // Materialize needs its reader to read what it downloads and persistent
    // storage to write it; a catalog that states no storage keeps it.
    let materialize_listed = names
        .contains(&octocode_runtime_base::execution::availability::MATERIALIZE_READER.as_str())
        && super::super::schema::storage_is_persistent(catalog);
    let lsp_servers = catalog["lspServers"]
        .as_array()
        .map(|servers| servers.iter().filter_map(Value::as_str).collect::<Vec<_>>());
    readers::restrict_instructions(&mut presentation, &names);
    let discovery = octocode_runtime_base::contracts::compose_discovery(&presentation, &names)
        .ok_or("Missing MCP discovery instructions")?;
    let instructions = instructions(&presentation, catalog, |name| names.contains(&name));
    let mut tools = Vec::with_capacity(names.len());
    for name in &names {
        let mcp = presentation["tools"]
            .as_array_mut()
            .and_then(|tools| tools.iter_mut().find(|tool| tool["name"] == *name))
            .and_then(|tool| tool.get_mut("mcp"))
            .filter(|mcp| mcp.is_object())
            .ok_or_else(|| format!("Native catalog tool has no contract: {name}"))?;
        tools.push(entry(
            name,
            mcp,
            &names,
            lsp_servers.as_deref(),
            materialize_listed,
        ));
    }
    Ok(Listing {
        tools,
        discovery,
        instructions,
    })
}

#[cfg(test)]
mod tests;
