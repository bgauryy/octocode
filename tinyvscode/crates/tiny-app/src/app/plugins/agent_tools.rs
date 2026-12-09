//! Plugin tools for coding agents: the on-disk index `tinyeditor --mcp` lists, and tool calls,
//! which go through the same activation and queue as every other plugin job.

use std::sync::mpsc::Sender;

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use tiny_core::agent::plugin_tools;
use tiny_core::plugin::Permission;

use super::super::App;
use crate::host::tool_index::agent_tool_specs;
use crate::host::worker::{JobTicket, ToolCall, ToolFailure, WorkerJob};

impl App {
    /// Writes `<home>/plugins/.agent-tools.json` atomically for `tinyeditor --mcp`; a failed
    /// write is reported, since agents would otherwise see a stale tool list.
    pub(super) fn sync_agent_tools_index(&mut self) {
        let specs = agent_tool_specs(
            self.plugins
                .iter()
                .filter(|p| p.is_enabled())
                .map(|p| (p.dir.as_path(), &p.manifest)),
        );
        let plugins_dir = self.plugins_dir();
        if let Err(err) = plugin_tools::write_index_atomic(&self.home, &specs) {
            self.notify(
                format!(
                    "The agent tool list was not updated; agents may see old plugin tools: {err:#}"
                ),
                true,
            );
        } else {
            crate::host::tool_index::touch_lifecycle_stamp(&plugins_dir);
        }
        self.plugin_updates.last_stamp =
            crate::host::tool_index::plugins_stamp(&self.home, &plugins_dir);
    }

    /// Takes an MCP `plugin__<id>__<tool>` call and answers whether it was queued.
    pub(crate) fn start_agent_plugin_tool(&mut self, call: ToolCall) {
        let ToolCall {
            plugin_id,
            tool_name,
            arguments,
            ticket,
            reply,
            accepted,
        } = call;
        let queued = self.queue_agent_tool(&plugin_id, &tool_name, arguments, ticket, reply);
        let _ = accepted.send(queued);
    }

    /// Queues a plugin tool call. A plugin that is not running yet is activated through
    /// [`App::ensure_plugin_active`] and the call waits for it. `Ok` means the call was accepted
    /// and `reply` will answer, or drop when the plugin stops first.
    pub(crate) fn queue_agent_tool(
        &mut self,
        plugin_id: &str,
        tool_name: &str,
        arguments: Value,
        ticket: JobTicket,
        reply: Sender<Result<String>>,
    ) -> Result<()> {
        let index = self
            .plugins
            .iter()
            .position(|p| p.id == plugin_id)
            .ok_or_else(|| anyhow!("plugin `{plugin_id}` is not installed"))?;
        let plugin = &self.plugins[index];
        if !plugin.is_enabled() {
            bail!("plugin `{plugin_id}` is not enabled or awaits permission approval");
        }
        if !plugin.manifest.permissions.contains(&Permission::Agent) {
            bail!("plugin `{plugin_id}` does not hold `agent` permission");
        }
        let Some(tool_spec) = plugin
            .manifest
            .agent
            .tool
            .iter()
            .find(|t| t.name == tool_name)
        else {
            bail!("plugin `{plugin_id}` has no MCP tool `{tool_name}`");
        };
        if self.restricted && !tool_spec.read_only {
            bail!(
                "restricted_workspace: plugin `{plugin_id}` tool `{tool_name}` is not `read_only` and cannot run in an untrusted workspace"
            );
        }
        if !plugin.has_wasm {
            bail!("plugin `{plugin_id}` has no WebAssembly module to run `{tool_name}`");
        }
        self.emit_plugin_event(
            "agent:tool-called",
            None,
            None,
            json!({ "plugin": plugin_id, "tool": tool_name }),
        );
        let job = WorkerJob::AgentTool {
            tool_name: tool_name.to_owned(),
            arguments,
            ticket,
            reply,
        };
        self.enqueue_plugin_job(index, job).map_err(|rejection| {
            self.plugins[index].rejected += 1;
            anyhow!(ToolFailure::from(rejection))
        })
    }
}
