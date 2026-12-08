//! Connection-thread execution for [`LspPlan`] and pure `wasm_eval` (`T6`, `T7`, `T13`).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use tiny_agent::window::WasmEvalQuery;

use super::Call;
use super::bridge::{Bridge, no_answer};
use super::roots::WorkspaceRoots;
use crate::app::symbols::scan_workspace_symbols_filtered;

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
        timeout: Duration,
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
            let (all, meta) = scan_workspace_symbols_filtered(
                &roots,
                &exclude_globs,
                (!needle.is_empty()).then_some(needle.as_str()),
            );
            let matching_total = all.len();
            let filtered: Vec<Value> = all
                .into_iter()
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
            timeout,
        } => {
            let raw = rx
                .recv_timeout(timeout)
                .map_err(|_| anyhow::anyhow!("language server `{server_name}` timed out"))??;
            let normalized = normalize_paths(raw, &roots);
            Ok(json!({
                "result": normalized,
                "serverStatus": "running",
                "server": server_name,
            }))
        }
    }
}

fn normalize_paths(val: Value, roots: &WorkspaceRoots) -> Value {
    match val {
        Value::Object(mut map) => {
            if let Some(Value::String(abs)) = map.get("path")
                && let Some(shown) = roots.relative_shown(Path::new(abs))
            {
                map.insert("path".to_owned(), Value::String(shown));
            }
            for v in map.values_mut() {
                let cur = std::mem::take(v);
                *v = normalize_paths(cur, roots);
            }
            Value::Object(map)
        }
        Value::Array(arr) => {
            Value::Array(arr.into_iter().map(|v| normalize_paths(v, roots)).collect())
        }
        other => other,
    }
}

pub(super) fn run_open(
    bridge: &Bridge,
    path: &str,
    line: Option<usize>,
    diff: bool,
) -> Result<String> {
    let resolved = bridge.resolve(path)?;
    if !diff && !resolved.full.is_file() {
        bail!("{path} is not a file of the open folder");
    }
    bridge
        .ask(|reply| Call::Open {
            full: resolved.full,
            shown: resolved.shown,
            line,
            diff,
            reply,
        })
        .unwrap_or_else(|| Err(no_answer("nothing was opened")))
}

pub(super) fn run_notify(
    bridge: &Bridge,
    notice: &tiny_agent::window::Notice,
    client: &str,
) -> Result<Option<String>> {
    let (answer, answers) = channel();
    bridge
        .ask(|posted| Call::Notify {
            notice: notice.clone(),
            client: client.to_owned(),
            posted,
            answer,
        })
        .ok_or_else(|| no_answer("the notification was not posted"))?;
    answers
        .recv()
        .map_err(|_| anyhow::anyhow!("the window closed before the user answered"))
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

pub(super) fn run_wasm_eval(bridge: &Bridge, query: &WasmEvalQuery) -> Result<Value> {
    let wasm_bytes = match (&query.wasm_base64, &query.wasm_path) {
        (Some(b64), None) => decode_base64(b64)?,
        (None, Some(rel)) => {
            let resolved = bridge.resolve(rel)?;
            let f = std::fs::File::open(&resolved.full)
                .with_context(|| format!("opening {}", resolved.shown))?;
            let max = u64::try_from(tiny_plugin::MAX_EVAL_WASM_BYTES).unwrap_or(2 << 20);
            let mut buf = Vec::new();
            f.take(max + 1)
                .read_to_end(&mut buf)
                .with_context(|| format!("reading {}", resolved.shown))?;
            buf
        }
        _ => bail!("provide exactly one of `wasmBase64` or `wasmPath`"),
    };
    let out = tiny_plugin::eval_pure(&wasm_bytes, &query.input_json)?;
    let parsed = serde_json::from_str(&out).unwrap_or(Value::String(out));
    Ok(json!({ "output": parsed }))
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        bail!("invalid `wasmBase64` length");
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks_exact(4) {
        let d0 = b64_sextet(chunk[0]).context("invalid base64 byte")?;
        let d1 = b64_sextet(chunk[1]).context("invalid base64 byte")?;
        let p2 = chunk[2] == b'=';
        let p3 = chunk[3] == b'=';
        if p2 && !p3 {
            bail!("invalid base64 padding");
        }
        let d2 = if p2 {
            0
        } else {
            b64_sextet(chunk[2]).context("invalid base64 byte")?
        };
        let d3 = if p3 {
            0
        } else {
            b64_sextet(chunk[3]).context("invalid base64 byte")?
        };
        let n =
            (u32::from(d0) << 18) | (u32::from(d1) << 12) | (u32::from(d2) << 6) | u32::from(d3);
        out.push(((n >> 16) & 0xff) as u8);
        if !p2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !p3 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

fn b64_sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}
