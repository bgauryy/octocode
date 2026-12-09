//! Dynamic `MCP` tool specs contributed by enabled plugins (`<home>/plugins/.agent-tools.json`).
//!
//! Every plugin tool is exposed on the wire as `plugin__<plugin_id>__<tool_name>`, which can never
//! collide with or shadow the built-in [`crate::tools::TOOLS`].

use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};

pub use crate::workspace::plugin_spec::{
    AGENT_TOOLS_INDEX_REL, DynamicToolSpec, PLUGIN_TOOL_PREFIX,
};

/// Splits `plugin__<plugin_id>__<tool_name>` into `(plugin_id, tool_name)`.
pub fn split_mcp_plugin_tool(mcp_name: &str) -> Option<(&str, &str)> {
    let rest = mcp_name.strip_prefix(PLUGIN_TOOL_PREFIX)?;
    let (plugin_id, tool_name) = rest.split_once("__")?;
    if plugin_id.is_empty() || tool_name.is_empty() || tool_name.contains("__") {
        return None;
    }
    Some((plugin_id, tool_name))
}

/// Reads `<home>/plugins/.agent-tools.json`; returns an empty vector when absent or malformed.
/// Tools of a plugin whose folder is gone are left out, so an index that a removal did not
/// rewrite never advertises them.
pub fn load_index(home: &Path) -> Vec<DynamicToolSpec> {
    let path = home.join(AGENT_TOOLS_INDEX_REL);
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    parsed
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(DynamicToolSpec::from_json)
        .filter(DynamicToolSpec::is_installed)
        .collect()
}

/// Atomically writes `<home>/plugins/.agent-tools.json` so concurrent `tinyeditor --mcp` proxies
/// never observe a half-written file.
pub fn write_index_atomic(home: &Path, tools: &[DynamicToolSpec]) -> Result<()> {
    let dest = home.join(AGENT_TOOLS_INDEX_REL);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    let tmp = dest.with_extension(format!("json.tmp.{}", std::process::id()));
    let payload = json!({
        "version": 1,
        "tools": tools.iter().map(DynamicToolSpec::to_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&payload).context("serializing .agent-tools.json")?;
    std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &dest)
        .with_context(|| format!("renaming {} -> {}", tmp.display(), dest.display()))
}
