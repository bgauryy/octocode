//! Dynamic `MCP` tool specs contributed by enabled plugins (`<home>/plugins/.agent-tools.json`).
//!
//! Every plugin tool is exposed on the wire as `plugin__<plugin_id>__<tool_name>`, which can never
//! collide with or shadow the seven built-in [`crate::tools::TOOLS`].

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};

/// Relative path under the `tinyeditor` home folder holding enabled plugin `MCP` tool specs.
pub const AGENT_TOOLS_INDEX_REL: &str = "plugins/.agent-tools.json";
/// Mandatory prefix of every plugin-contributed `MCP` tool name.
pub const PLUGIN_TOOL_PREFIX: &str = "plugin__";

/// One `MCP` tool contributed by an enabled plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicToolSpec {
    /// The installed plugin folder; the tool is offered only while `<plugin_dir>/plugin.toml` exists.
    pub plugin_dir: PathBuf,
    pub plugin_id: String,
    pub tool_name: String,
    pub description: String,
    pub read_only: bool,
    pub input_schema: Value,
}

impl DynamicToolSpec {
    /// Whether the plugin is still installed (its folder holds a `plugin.toml`).
    pub fn is_installed(&self) -> bool {
        self.plugin_dir.join("plugin.toml").is_file()
    }

    /// Namespaced `MCP` wire name (`plugin__<plugin_id>__<tool_name>`).
    pub fn mcp_name(&self) -> String {
        format!("{PLUGIN_TOOL_PREFIX}{}__{}", self.plugin_id, self.tool_name)
    }

    /// `tools/list` entry matching the `MCP` tool descriptor shape.
    pub fn to_mcp_entry(&self) -> Value {
        json!({
            "name": self.mcp_name(),
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": { "readOnlyHint": self.read_only },
        })
    }

    pub fn from_json(val: &Value) -> Option<Self> {
        let plugin_dir = PathBuf::from(val.get("plugin_dir")?.as_str()?);
        let plugin_id = val.get("plugin_id")?.as_str()?.trim();
        let tool_name = val.get("tool_name")?.as_str()?.trim();
        let description = val.get("description")?.as_str()?;
        let read_only = val
            .get("read_only")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let input_schema = val.get("input_schema")?.clone();
        if plugin_id.is_empty()
            || tool_name.is_empty()
            || !input_schema.is_object()
            || !plugin_dir.is_absolute()
        {
            return None;
        }
        Some(Self {
            plugin_dir,
            plugin_id: plugin_id.to_owned(),
            tool_name: tool_name.to_owned(),
            description: description.to_owned(),
            read_only,
            input_schema,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "plugin_dir": self.plugin_dir.to_string_lossy(),
            "plugin_id": self.plugin_id,
            "tool_name": self.tool_name,
            "description": self.description,
            "read_only": self.read_only,
            "input_schema": self.input_schema,
        })
    }
}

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
