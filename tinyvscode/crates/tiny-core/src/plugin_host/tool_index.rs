//! The `MCP` plugin tool index (`<home>/plugins/.agent-tools.json`) that `tinyeditor --mcp` lists
//! without a window. The window and the `--plugin` CLI build it with the same function, so each
//! install, uninstall, approval or toggle leaves the index matching the enabled plugins.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use tiny_agent::plugin_tools::{self, DynamicToolSpec};
use tiny_config::Store;
use tiny_plugin::Permission;
use tiny_plugin::manifest::PluginManifest;

use super::triggers::{PluginRuntimeState, discover_plugins};

const LIFECYCLE_STAMP_FILE: &str = ".lifecycle";
static LOCAL_STAMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn path_nanos(path: &Path) -> u128 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Writes an atomic monotonic stamp in `<plugins_dir>/.lifecycle` so open editor windows detect
/// CLI or cross-window plugin installs, uninstalls, and grant toggles immediately.
pub fn touch_lifecycle_stamp(plugins_dir: &Path) {
    let _ = std::fs::create_dir_all(plugins_dir);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = LOCAL_STAMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = plugins_dir.join(format!(".lifecycle.tmp.{}.{seq}", std::process::id()));
    let dest = plugins_dir.join(LIFECYCLE_STAMP_FILE);
    let body = format!("{nanos}:{}:{seq}\n", std::process::id());
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, &dest);
    }
}

/// Fast (`~2 stat` + tiny read) fingerprint of installed plugins, lifecycle changes, and `.agent-tools.json`.
pub fn plugins_stamp(home: &Path, plugins_dir: &Path) -> u128 {
    let stamp_path = plugins_dir.join(LIFECYCLE_STAMP_FILE);
    let stamp_hash = std::fs::read(&stamp_path).map_or(0u128, |bytes| {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325u128, |acc, &b| {
            (acc ^ u128::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    });
    let dir_ns = path_nanos(plugins_dir);
    let idx_ns = path_nanos(&home.join(plugin_tools::AGENT_TOOLS_INDEX_REL));
    stamp_hash ^ dir_ns.rotate_left(17) ^ idx_ns.rotate_left(41)
}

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
    touch_lifecycle_stamp(plugins_dir);
    Ok(specs.len())
}

#[cfg(test)]
mod tests;
