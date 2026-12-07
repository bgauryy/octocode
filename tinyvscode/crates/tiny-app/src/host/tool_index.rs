//! The `MCP` plugin tool index (`<home>/plugins/.agent-tools.json`) that `tinyeditor --mcp` lists
//! without a window. The window and the `--plugin` CLI build it with the same function, so each
//! install, uninstall, approval or toggle leaves the index matching the enabled plugins.

use std::path::Path;

use anyhow::Result;
use tiny_agent::plugin_tools::{self, DynamicToolSpec};
use tiny_config::Store;
use tiny_plugin::Permission;
use tiny_plugin::manifest::PluginManifest;

use super::triggers::{PluginRuntimeState, discover_plugins};

/// The index entries of `enabled` plugins (folder and manifest): every `[[agent.tool]]` of each
/// plugin granted the `agent` permission. The caller passes only enabled plugins.
pub fn agent_tool_specs<'a>(
    enabled: impl IntoIterator<Item = (&'a Path, &'a PluginManifest)>,
) -> Vec<DynamicToolSpec> {
    enabled
        .into_iter()
        .filter(|(_, manifest)| manifest.permissions.contains(&Permission::Agent))
        .flat_map(|(dir, manifest)| {
            manifest.agent.tool.iter().map(move |tool| DynamicToolSpec {
                plugin_dir: dir.to_path_buf(),
                plugin_id: manifest.id.clone(),
                tool_name: tool.name.clone(),
                description: tool.description.clone(),
                read_only: tool.read_only,
                input_schema: tool.input_schema.clone(),
            })
        })
        .collect()
}

/// Rebuilds the index from what is installed in `plugins_dir` and approved in `store`, for a
/// change made without a window (the CLI). Returns the number of tools now listed.
pub fn reconcile_agent_tools_index(
    home: &Path,
    plugins_dir: &Path,
    trusted_keys: &[String],
    store: Option<&Store>,
) -> Result<usize> {
    let (discovered, _) = discover_plugins(plugins_dir, trusted_keys, store);
    let specs = agent_tool_specs(
        discovered
            .iter()
            .filter(|p| {
                matches!(
                    p.initial_state,
                    PluginRuntimeState::PendingTrigger | PluginRuntimeState::Active
                )
            })
            .map(|p| (p.dir.as_path(), &p.manifest)),
    );
    plugin_tools::write_index_atomic(home, &specs)?;
    Ok(specs.len())
}

#[cfg(test)]
mod tests;
