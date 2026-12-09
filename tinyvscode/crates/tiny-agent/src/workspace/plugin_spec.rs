//! Dynamic `MCP` tool descriptor contributed by an enabled plugin (`<home>/plugins/.agent-tools.json`).

use std::path::PathBuf;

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
            "annotations": {
                "readOnlyHint": self.read_only,
                "idempotentHint": self.read_only,
            },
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
