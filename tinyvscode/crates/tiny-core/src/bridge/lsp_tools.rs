//! Connection-thread execution for [`LspPlan`] and pure `wasm_eval` (`T6`, `T7`, `T13`).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use tiny_agent::window::{CallContext, DiagnosticsQuery, LspAction, LspQuery, WasmEvalQuery};
use tiny_lsp::{Diagnostic, Location, Position, Server, Severity};

use super::bridge_impl::{Bridge, no_answer};
use super::roots::WorkspaceRoots;
use super::{ACCEPT_RETRY, Call};
use crate::plugin_host::tool_call::{JobTicket, TOOL_WAIT, ToolCall, await_tool};
use crate::symbols::scan_workspace_symbols_filtered;

/// Plan prepared on the UI thread in `O(1)` so `Bridge` executes symbol scans or awaits `LSP`
/// answers on its own connection thread without blocking UI rendering.
pub enum LspPlan {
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

pub fn execute_lsp_plan(plan: LspPlan, call: &CallContext) -> Result<Value> {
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
            let deadline = Instant::now() + timeout;
            let raw = loop {
                anyhow::ensure!(!call.is_cancelled(), "lsp cancelled");
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    bail!("language server `{server_name}` timed out")
                };
                match rx.recv_timeout(remaining.min(ACCEPT_RETRY)) {
                    Ok(res) => break res?,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        bail!("language server `{server_name}` disconnected before answering")
                    }
                }
            };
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
    call: &CallContext,
    notice: &tiny_agent::window::Notice,
    client: &str,
) -> Result<Option<String>> {
    let (answer, answers) = channel();
    let key = bridge
        .ask(|posted| Call::Notify {
            notice: notice.clone(),
            client: client.to_owned(),
            posted,
            answer,
        })
        .ok_or_else(|| no_answer("the notification was not posted"))?;
    while !call.is_cancelled() {
        match answers.recv_timeout(ACCEPT_RETRY) {
            Ok(answer) => return Ok(answer.filter(|_| !call.is_cancelled())),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                bail!("the window closed before the user answered")
            }
        }
    }
    bridge.tell(Call::WithdrawNotice(key));
    Ok(None)
}

pub(super) fn run_plugin_tool(
    bridge: &Bridge,
    plugin_id: &str,
    tool_name: &str,
    arguments: &serde_json::Map<String, Value>,
) -> Result<Value> {
    let ticket = JobTicket::default();
    let (reply, answer) = channel();
    bridge
        .ask(|accepted| {
            Call::PluginTool(ToolCall {
                plugin_id: plugin_id.to_owned(),
                tool_name: tool_name.to_owned(),
                arguments: Value::Object(arguments.clone()),
                ticket: ticket.clone(),
                reply,
                accepted,
            })
        })
        .ok_or_else(|| no_answer("the plugin tool did not run"))??;
    let raw = await_tool(&answer, &ticket, TOOL_WAIT)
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

pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let max_bytes = tiny_plugin::MAX_EVAL_WASM_BYTES;
    let out = crate::codec::decode_base64_bounded(input.as_bytes(), max_bytes)
        .map_err(|why| anyhow::anyhow!("`wasmBase64` {why} ({max_bytes} bytes)"))?;
    anyhow::ensure!(!out.is_empty(), "invalid `wasmBase64` length");
    Ok(out)
}

pub fn send_lsp_request(
    server: &mut Server,
    path: &Path,
    query: &LspQuery,
    tx: &Sender<Result<Value>>,
) {
    let pos = Position {
        line: u32::try_from(query.line.unwrap_or(1))
            .unwrap_or(u32::MAX)
            .saturating_sub(1),
        character: u32::try_from(query.column.unwrap_or(1))
            .unwrap_or(u32::MAX)
            .saturating_sub(1),
    };
    let (limit, reply) = (query.limit, tx.clone());
    let sent = match query.action {
        LspAction::Hover => server.hover(path, pos, move |res| {
            let _ = reply.send(
                res.map(|opt| opt.map_or(Value::Null, |h| json!({ "contents": h.markdown }))),
            );
        }),
        LspAction::Definition => server.definition_with(path, pos, move |res| {
            let _ = reply.send(res.map(|opt| opt.as_ref().map_or(Value::Null, loc_json)));
        }),
        LspAction::References => server.references(path, pos, move |res| {
            let _ = reply.send(
                res.map(|locs| json!(locs.iter().take(limit).map(loc_json).collect::<Vec<_>>())),
            );
        }),
        LspAction::DocumentSymbols => server.document_symbols(path, move |res| {
            let _ = reply.send(res.map(|syms| {
                json!(
                    syms.into_iter()
                        .take(limit)
                        .map(|s| json!({ "name": s.name, "kind": s.kind, "line": s.line }))
                        .collect::<Vec<_>>()
                )
            }));
        }),
        LspAction::Symbols => unreachable!("handled before document dispatch"),
    };
    if let Err(err) = sent {
        let _ = tx.send(Err(err));
    }
}

pub fn send_workspace_symbols(
    server: &mut Server,
    query: &LspQuery,
    tx: Sender<Result<Value>>,
) -> Result<tiny_lsp::RequestId> {
    let limit = query.limit;
    server.workspace_symbols(query.query.as_deref().unwrap_or(""), move |res| {
        let _ = tx.send(res.map(|items| {
            let arr: Vec<Value> = items
                .into_iter()
                .take(limit)
                .map(|s| {
                    json!({
                        "name": s.name, "kind": s.kind, "containerName": s.container_name,
                        "path": s.path.to_string_lossy(), "line": s.line, "column": s.column,
                    })
                })
                .collect();
            json!(arr)
        }));
    })
}

pub fn format_diagnostics_page<'a>(
    roots: &WorkspaceRoots,
    entries: impl Iterator<Item = (&'a Path, Option<i32>, &'a [Diagnostic])>,
    target: Option<&Path>,
    query: &DiagnosticsQuery,
    status: &str,
    running: &[String],
) -> Value {
    let mut items = Vec::new();
    for (path, version, list) in entries {
        if target.is_some_and(|only| path != only) {
            continue;
        }
        let Some(rel) = roots.relative_shown(path) else {
            continue;
        };
        for diag in list {
            let sev = match diag.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Information => "info",
                Severity::Hint => "hint",
            };
            if query.severity.as_deref().is_some_and(|f| sev != f) {
                continue;
            }
            items.push(json!({
                "path": rel, "line": diag.line, "column": diag.column,
                "endLine": diag.end_line, "endColumn": diag.end_column,
                "severity": sev, "message": diag.message, "version": version,
            }));
        }
    }
    let total = items.len();
    let start = query.offset.min(total);
    let end = start.saturating_add(query.limit).min(total);
    let page: Vec<Value> = items.into_iter().skip(start).take(end - start).collect();
    let mut out = json!({
        "diagnostics": page, "total": total, "serverStatus": status, "runningServers": running,
    });
    if end < total {
        out["nextOffset"] = json!(end);
    }
    out
}

fn loc_json(loc: &Location) -> Value {
    json!({ "path": loc.path.to_string_lossy(), "line": loc.line, "column": loc.column })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_diagnostics_page_preserves_schema_and_pagination() {
        let dir = tempfile::TempDir::new().unwrap();
        let roots = WorkspaceRoots::from_single(dir.path(), false).unwrap();
        let file = dir.path().join("src/lib.rs");
        let diags = vec![
            Diagnostic {
                line: 1,
                column: 2,
                end_line: 1,
                end_column: 5,
                severity: Severity::Error,
                message: "e1".into(),
            },
            Diagnostic {
                line: 2,
                column: 1,
                end_line: 2,
                end_column: 3,
                severity: Severity::Warning,
                message: "w1".into(),
            },
        ];
        let query = DiagnosticsQuery {
            path: None,
            severity: None,
            offset: 0,
            limit: 1,
            wait_for_diagnostics_ms: 0,
        };
        let running = vec!["rust-analyzer".to_owned()];
        let page = format_diagnostics_page(
            &roots,
            std::iter::once((file.as_path(), Some(3), diags.as_slice())),
            None,
            &query,
            "running",
            &running,
        );
        assert_eq!(page["total"], 2);
        assert_eq!(page["serverStatus"], "running");
        assert_eq!(page["runningServers"], json!(["rust-analyzer"]));
        assert_eq!(page["nextOffset"], 1);
        assert_eq!(page["diagnostics"].as_array().unwrap().len(), 1);
        assert_eq!(page["diagnostics"][0]["version"], 3);
        assert_eq!(page["diagnostics"][0]["severity"], "error");
    }
}
