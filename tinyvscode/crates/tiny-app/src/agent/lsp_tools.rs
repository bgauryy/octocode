//! Connection-thread execution for [`LspPlan`] returned by `Active` or `Warm` workspaces.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use super::Call;
use super::bridge::{Bridge, no_answer};
use super::roots::WorkspaceRoots;
use crate::app::symbols::scan_workspace_symbols_with_meta;

/// Plan prepared on the UI thread in `O(1)` so `Bridge` executes symbol scans or awaits `LSP`
/// answers on its own connection thread without blocking UI rendering.
pub(crate) enum LspPlan {
    Immediate(Value),
    Symbols {
        roots: Vec<(PathBuf, String)>,
        exclude_globs: Vec<String>,
        query: Option<String>,
        limit: usize,
    },
    Dispatched {
        server_name: String,
        roots: WorkspaceRoots,
        rx: Receiver<Result<Value>>,
    },
}

pub(crate) fn execute_lsp_plan(plan: LspPlan) -> Result<Value> {
    match plan {
        LspPlan::Immediate(val) => Ok(val),
        LspPlan::Symbols {
            roots,
            exclude_globs,
            query,
            limit,
        } => {
            let needle = query.unwrap_or_default().to_ascii_lowercase();
            let (all, meta) = scan_workspace_symbols_with_meta(&roots, &exclude_globs);
            let matching_total = all
                .iter()
                .filter(|sym| {
                    needle.is_empty()
                        || sym.name.to_ascii_lowercase().contains(&needle)
                        || sym.rel_path.to_ascii_lowercase().contains(&needle)
                })
                .count();
            let filtered: Vec<Value> = all
                .into_iter()
                .filter(|sym| {
                    needle.is_empty()
                        || sym.name.to_ascii_lowercase().contains(&needle)
                        || sym.rel_path.to_ascii_lowercase().contains(&needle)
                })
                .take(limit)
                .map(|sym| {
                    json!({
                        "name": sym.name,
                        "kind": sym.kind,
                        "path": sym.rel_path,
                        "line": sym.line,
                    })
                })
                .collect();
            let result_capped = matching_total > filtered.len();
            Ok(json!({
                "symbols": filtered,
                "count": filtered.len(),
                "totalMatched": matching_total,
                "truncated": meta.truncated() || result_capped,
                "scannedFiles": meta.scanned_files,
                "unreadFiles": meta.unread_files,
            }))
        }
        LspPlan::Dispatched {
            server_name,
            roots,
            rx,
        } => {
            let raw = rx
                .recv_timeout(tiny_lsp::REQUEST_TIMEOUT)
                .map_err(|_| anyhow::anyhow!("language server `{server_name}` timed out"))??;
            let normalized = if let Some(abs_path) = raw.get("path").and_then(Value::as_str) {
                let shown = roots
                    .relative_shown(Path::new(abs_path))
                    .unwrap_or_else(|| abs_path.to_owned());
                let mut cloned = raw;
                cloned["path"] = json!(shown);
                cloned
            } else {
                raw
            };
            Ok(json!({
                "result": normalized,
                "serverStatus": "running",
                "server": server_name,
            }))
        }
    }
}

pub(super) fn run_plugin_tool(
    bridge: &Bridge,
    plugin_id: &str,
    tool_name: &str,
    arguments: &serde_json::Map<String, Value>,
) -> Result<Value> {
    let ticket = crate::host::worker::JobTicket::default();
    let (reply, answer) = channel();
    bridge
        .ask(|accepted| {
            Call::PluginTool(crate::host::worker::ToolCall {
                plugin_id: plugin_id.to_owned(),
                tool_name: tool_name.to_owned(),
                arguments: Value::Object(arguments.clone()),
                ticket: ticket.clone(),
                reply,
                accepted,
            })
        })
        .ok_or_else(|| no_answer("the plugin tool did not run"))??;
    let raw = crate::host::worker::await_tool(&answer, &ticket, crate::host::worker::TOOL_WAIT)
        .with_context(|| format!("plugin `{plugin_id}` tool `{tool_name}`"))?;
    Ok(serde_json::from_str(&raw).unwrap_or(Value::String(raw)))
}
