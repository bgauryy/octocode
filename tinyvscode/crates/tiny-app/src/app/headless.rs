//! True headless workspace server (`tinyeditor --headless [FOLDER]`, `T12` / `V9`).
//!
//! Serves the full workspace `MCP` socket (`read`, `edit`, `write`, `search`, `context`, `lsp`,
//! `diagnostics`, `wasm_eval`, `open`, `notify`) without calling `eframe::run_native` or loading
//! GUI / OpenGL / Metal / Wayland / Cocoa frameworks (`< 35 MiB` base RSS).

#[path = "headless_lsp.rs"]
mod headless_lsp;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use eframe::egui;
use serde_json::json;
use tiny_agent::window::{ABSENT_REVISION, check_revision, file_revision};
use tiny_config::{Config, Store};

use self::headless_lsp::HeadlessLspManager;
use super::Msg;
use crate::agent::roots::{RootEntry, WorkspaceRoots};
use crate::agent::{Agent, Call};

/// Runs the headless workspace event loop until `TINYEDITOR_HEADLESS_MAX_SECS` elapses or the
/// process receives a termination signal.
pub(crate) fn run_headless(home: &Path, target: Option<PathBuf>, trust_flag: bool) -> Result<()> {
    let max_run = crate::env("HEADLESS_MAX_SECS")
        .and_then(|s| s.into_string().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs);
    run_headless_until(home, target, trust_flag, max_run, None)
}

#[expect(
    clippy::print_stderr,
    reason = "--headless prints its bound socket line when TINYEDITOR_HEADLESS_READY is set"
)]
fn run_headless_until(
    home: &Path,
    target: Option<PathBuf>,
    trust_flag: bool,
    max_run: Option<Duration>,
    stop: Option<&Arc<AtomicBool>>,
) -> Result<()> {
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
    let mut agent = Agent::start_with_roots(home, ws_roots.clone(), tx, dummy_ctx, false)?;
    if let Some(sock) = agent.socket()
        && crate::env("HEADLESS_READY").is_some()
    {
        eprintln!("tinyeditor: headless ready socket={}", sock.display());
    }

    let mut lsp = HeadlessLspManager::new(
        home.to_path_buf(),
        ws_roots.clone(),
        config.lsp,
        store,
        Arc::clone(&agent.diag_pulse),
    );
    let started = std::time::Instant::now();
    let mut mem_buffers: HashMap<PathBuf, String> = HashMap::new();
    let poll_step = if stop.is_some() {
        Duration::from_millis(50)
    } else {
        Duration::from_millis(250)
    };

    loop {
        if stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            break;
        }
        if let Some(limit) = max_run
            && started.elapsed() >= limit
        {
            break;
        }
        let wait = max_run.map_or(poll_step, |limit| {
            limit.saturating_sub(started.elapsed()).min(poll_step)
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
                    &mut lsp,
                    &mut agent,
                );
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    agent.stop_socket();
    lsp.shutdown();
    Ok(())
}

fn serve_headless_call(
    call: Call,
    root: &Path,
    restricted: bool,
    ws_roots: &WorkspaceRoots,
    mem_buffers: &mut HashMap<PathBuf, String>,
    lsp: &mut HeadlessLspManager,
    agent: &mut Agent,
) {
    match call {
        Call::Text { full, reply } => {
            let hit = mem_buffers.get(&full).cloned();
            lsp.sync_file(&full, hit.as_deref(), false, false);
            let _ = reply.send(hit.map(|t| (t, false)));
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
            let res = apply_headless_edit(ws_roots, mem_buffers, lsp, &full, &shown, &edit);
            let _ = reply.send(Some(res));
        }
        Call::Write {
            full,
            shown,
            content,
            expected_revision,
            reply,
        } => {
            let res = apply_headless_write(
                ws_roots,
                mem_buffers,
                lsp,
                &full,
                &shown,
                content,
                expected_revision.as_deref(),
            );
            let _ = reply.send(Some(res));
        }
        Call::Wrote { .. } | Call::WithdrawNotice(_) => {}
        Call::Context { reply } => {
            let _ = reply.send(json!({
                "root": root.to_string_lossy(),
                "headless": true,
                "restricted": restricted,
                "tabs": [],
                "terminals": [],
            }));
        }
        Call::Diagnostics { query, reply } => {
            let _ = reply.send(lsp.answer_diagnostics(&query));
        }
        Call::Lsp { query, reply } => {
            let mem_text = query
                .path
                .as_deref()
                .and_then(|raw| ws_roots.resolve(raw).ok())
                .and_then(|r| mem_buffers.get(&r.full).map(String::as_str));
            let _ = reply.send(lsp.prepare_lsp(&query, mem_text));
        }
        Call::Open { shown, reply, .. } => {
            let _ = reply.send(Ok(format!("headless: noted {shown}")));
        }
        Call::Notify { posted, answer, .. } => {
            let _ = posted.send(String::new());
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

fn apply_headless_edit(
    ws_roots: &WorkspaceRoots,
    mem_buffers: &mut HashMap<PathBuf, String>,
    lsp: &mut HeadlessLspManager,
    full: &Path,
    shown: &str,
    edit: &tiny_agent::window::Edit,
) -> Result<String> {
    let resolved = ws_roots.resolve(shown)?;
    let cur = std::fs::read_to_string(full)
        .ok()
        .or_else(|| mem_buffers.get(full).cloned())
        .with_context(|| format!("reading `{shown}`"))?;
    let rev = file_revision(cur.as_bytes());
    check_revision(&rev, edit.expected_revision.as_deref(), shown)?;
    let next = edit.apply(&cur)?;
    crate::editor::fileops::write_file(&resolved.root, &resolved.root_rel, next.as_bytes())?;
    let new_rev = file_revision(next.as_bytes());
    lsp.sync_file(full, Some(&next), true, true);
    mem_buffers.insert(full.to_path_buf(), next);
    Ok(format!("revision={new_rev}"))
}

fn apply_headless_write(
    ws_roots: &WorkspaceRoots,
    mem_buffers: &mut HashMap<PathBuf, String>,
    lsp: &mut HeadlessLspManager,
    full: &Path,
    shown: &str,
    content: String,
    expected_revision: Option<&str>,
) -> Result<String> {
    let resolved = ws_roots.resolve(shown)?;
    if full.symlink_metadata().is_ok() {
        let cur = std::fs::read_to_string(full)
            .ok()
            .or_else(|| mem_buffers.get(full).cloned())
            .with_context(|| format!("reading `{shown}`"))?;
        let rev = file_revision(cur.as_bytes());
        check_revision(&rev, expected_revision, shown)?;
    } else if let Some(exp) = expected_revision.filter(|value| *value != ABSENT_REVISION) {
        bail!("revision mismatch on `{shown}`: expected `{exp}`, but file does not exist yet");
    }
    crate::editor::fileops::save_content(
        &resolved.root,
        &resolved.root_rel,
        content.as_bytes(),
        expected_revision == Some(ABSENT_REVISION),
    )?;
    let new_rev = file_revision(content.as_bytes());
    lsp.sync_file(full, Some(&content), true, true);
    mem_buffers.insert(full.to_path_buf(), content);
    Ok(format!("revision={new_rev}"))
}

const MAX_HEADLESS_SYNC_BYTES: u64 = 512 * 1024;

fn record_diags(
    dm: &headless_lsp::DiagMap,
    pulse: &crate::agent::DiagPulse,
    epoch: u64,
    path: PathBuf,
    ver: Option<i32>,
    items: Vec<tiny_lsp::Diagnostic>,
) {
    let key = path.canonicalize().unwrap_or(path);
    let mut g = dm.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let ok = match (g.get(&key), ver) {
        (Some((pe, pv, _)), Some(v)) if *pe == epoch => pv.is_none_or(|old| v >= old),
        _ => true,
    };
    if ok {
        if items.is_empty() {
            g.remove(&key);
        } else {
            g.insert(key, (epoch, ver, items));
        }
        drop(g);
        pulse.bump();
    }
}

fn sync_slot(
    server: &mut tiny_lsp::Server,
    cat: &tiny_lsp::catalog::Catalog,
    path: &Path,
    text: Option<&str>,
    saved: bool,
    cap: bool,
) -> Result<()> {
    let owned;
    let body = match text {
        Some(t) => t,
        None if server.is_open(path) => return Ok(()),
        None => {
            if cap && !std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_HEADLESS_SYNC_BYTES) {
                return Ok(());
            }
            owned = std::fs::read_to_string(path)?;
            &owned
        }
    };
    if server.is_open(path) {
        server.change(path, body)?;
    } else {
        server.open_zero_copy(path, &cat.language_id(path), body)?;
    }
    if saved {
        let _ = server.save(path);
    }
    Ok(())
}

#[cfg(test)]
#[path = "headless_tests.rs"]
mod tests;
