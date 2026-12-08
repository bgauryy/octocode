//! True headless workspace server (`tinyeditor --headless [FOLDER]`, `T12` / `V9`).
//!
//! Serves the full workspace `MCP` socket (`read`, `edit`, `write`, `search`, `context`, `lsp`,
//! `diagnostics`, `wasm_eval`, `open`, `notify`) without calling `eframe::run_native` or loading
//! GUI / OpenGL / Metal / Wayland / Cocoa frameworks (`< 35 MiB` base RSS).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context as _, Result};
use eframe::egui;
use serde_json::json;
use tiny_agent::window::{LspAction, check_revision, file_revision};
use tiny_config::{Config, Store};

use super::Msg;
use crate::agent::lsp_tools::LspPlan;
use crate::agent::roots::{RootEntry, WorkspaceRoots};
use crate::agent::{Agent, Call};

/// Runs the headless workspace event loop until `TINYEDITOR_HEADLESS_MAX_SECS` elapses or the
/// process receives a termination signal.
#[expect(
    clippy::print_stderr,
    reason = "--headless prints its bound socket line when TINYEDITOR_HEADLESS_READY is set"
)]
pub(crate) fn run_headless(home: &Path, target: Option<PathBuf>, trust_flag: bool) -> Result<()> {
    tiny_config::ensure_home(home)?;
    let config = std::fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|t| Config::parse(&t).ok().map(|(c, _)| c))
        .unwrap_or_default();
    let store = Store::open(&home.join("state.redb")).ok().map(|(st, _)| st);

    let raw_target = target
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = raw_target
        .canonicalize()
        .with_context(|| format!("resolving headless folder {}", raw_target.display()))?;
    let trusted = trust_flag
        || store
            .as_ref()
            .and_then(|s| s.is_trusted(&root).ok())
            .unwrap_or(false);
    if trust_flag && let Some(st) = &store {
        let _ = st.trust(&root);
    }
    let restricted = !trusted;

    let name = root
        .file_name()
        .map_or_else(|| "root".to_owned(), |s| s.to_string_lossy().into_owned());
    let ws_roots = WorkspaceRoots {
        entries: vec![RootEntry::new(root.clone(), name, restricted)?],
        exclude_globs: config.exclude_globs.clone(),
    };

    let (tx, rx) = channel::<Msg>();
    let dummy_ctx = egui::Context::default();
    let mut agent = Agent::start_with_roots(home, ws_roots.clone(), tx, dummy_ctx)?;
    if let Some(sock) = agent.socket()
        && crate::env("HEADLESS_READY").is_some()
    {
        eprintln!("tinyeditor: headless ready socket={}", sock.display());
    }

    let max_run = crate::env("HEADLESS_MAX_SECS")
        .and_then(|s| s.into_string().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs);
    let started = std::time::Instant::now();
    let mut mem_buffers: HashMap<PathBuf, String> = HashMap::new();

    loop {
        if let Some(limit) = max_run
            && started.elapsed() >= limit
        {
            break;
        }
        let wait = max_run.map_or(Duration::from_millis(250), |limit| {
            limit
                .saturating_sub(started.elapsed())
                .min(Duration::from_millis(250))
        });
        match rx.recv_timeout(wait) {
            Ok(Msg::Agent(req)) => {
                if !req.ticket.take() {
                    continue;
                }
                serve_headless_call(
                    req.call,
                    &root,
                    restricted,
                    &ws_roots,
                    &mut mem_buffers,
                    &mut agent,
                );
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    agent.stop_socket();
    Ok(())
}

fn serve_headless_call(
    call: Call,
    root: &Path,
    restricted: bool,
    ws_roots: &WorkspaceRoots,
    mem_buffers: &mut HashMap<PathBuf, String>,
    agent: &mut Agent,
) {
    match call {
        Call::Text { full, reply } => {
            let hit = mem_buffers.get(&full).cloned().map(|t| (t, false));
            let _ = reply.send(hit);
        }
        Call::Unsaved { reply } => {
            let _ = reply.send(Vec::new());
        }
        Call::Edit {
            full,
            shown,
            edit,
            reply,
        } => {
            let res = if let Some(cur) = mem_buffers.get(&full).cloned() {
                (|| {
                    let rev = file_revision(cur.as_bytes());
                    check_revision(&rev, edit.expected_revision.as_deref(), &shown)?;
                    let next = edit.apply(&cur)?;
                    std::fs::write(&full, next.as_bytes())?;
                    let new_rev = file_revision(next.as_bytes());
                    mem_buffers.insert(full, next);
                    Ok(format!("Edited {shown} (revision: {new_rev})"))
                })()
                .map(Some)
                .transpose()
            } else {
                None
            };
            let _ = reply.send(res);
        }
        Call::Write {
            full,
            shown: _,
            content: _,
            expected_revision: _,
            reply,
        } => {
            mem_buffers.remove(&full);
            let _ = reply.send(None);
        }
        Call::Wrote { .. } => {}
        Call::Context { reply } => {
            let _ = reply.send(json!({
                "root": root.to_string_lossy(),
                "headless": true,
                "restricted": restricted,
                "tabs": [],
                "terminals": [],
            }));
        }
        Call::Diagnostics { reply, .. } => {
            let _ = reply.send(json!({
                "diagnostics": [],
                "total": 0,
                "serverStatus": if restricted { "restricted" } else { "headless" },
            }));
        }
        Call::Lsp { query, reply } => {
            let plan = if query.action == LspAction::Symbols {
                let roots = ws_roots
                    .entries
                    .iter()
                    .map(|e| (e.path.clone(), e.name.clone()))
                    .collect();
                LspPlan::Symbols {
                    roots,
                    exclude_globs: ws_roots.exclude_globs.clone(),
                    query: query.query,
                    limit: query.limit,
                }
            } else {
                LspPlan::Immediate(json!({
                    "result": serde_json::Value::Null,
                    "serverStatus": if restricted { "restricted" } else { "headless" },
                }))
            };
            let _ = reply.send(plan);
        }
        Call::Open { shown, reply, .. } => {
            let _ = reply.send(Ok(format!("headless: noted {shown}")));
        }
        Call::Notify { posted, answer, .. } => {
            let _ = posted.send(());
            let _ = answer.send(None);
        }
        Call::PluginTool(tc) => {
            let _ = tc.accepted.send(Err(anyhow::anyhow!(
                "plugin UI tools unavailable in --headless mode"
            )));
        }
        Call::Record(ev) => agent.activity.record(ev),
    }
}

#[cfg(test)]
#[path = "headless_tests.rs"]
mod tests;
