//! True zero-GUI headless workspace server (`tinyeditor --headless [FOLDER]`, `T12` / `V9`).
//!
//! Serves the full workspace `MCP` socket (`read`, `edit`, `write`, `search`, `context`, `lsp`,
//! `diagnostics`, `wasm_eval`, `open`, `notify`, `ask`) without loading any GUI toolkit.

#[path = "lsp.rs"]
mod headless_lsp;
mod plugins;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde_json::json;
use tiny_agent::changeset::ChangesetTracker;
use tiny_agent::event::ActivityLog;
use tiny_config::{Config, Store};

use self::headless_lsp::HeadlessLspManager;
use self::plugins::HeadlessPluginHost;
use crate::bridge::{
    Bridge, Call, DiagPulse, FileLocks, ListenerHandle, Request, RootEntry, WorkspaceRoots,
    noop_wake,
};

/// Runs the headless workspace event loop until `TINYEDITOR_HEADLESS_MAX_SECS` elapses or the
/// process receives a termination signal.
pub fn run_headless(home: &Path, target: Option<PathBuf>, trust_flag: bool) -> Result<()> {
    let max_run = crate::app_env("HEADLESS_MAX_SECS")
        .and_then(|s| s.into_string().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs);
    run_headless_until(home, target, trust_flag, max_run, None)
}

#[expect(
    clippy::print_stderr,
    reason = "--headless prints its bound socket line when TINYEDITOR_HEADLESS_READY is set"
)]
pub fn run_headless_until(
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
    let store = open_store(home).map(Arc::new);
    let (root, restricted, ws_roots) =
        resolve_headless_workspace(target, trust_flag, store.as_deref(), &config)?;

    let (tx, rx) = channel::<Request>();
    let diag_pulse = Arc::new(DiagPulse::default());
    let bridge = Bridge {
        home: home.to_path_buf(),
        worktree: false,
        has_plugin_host: true,
        roots: Arc::new(RwLock::new(ws_roots.clone())),
        locks: FileLocks::default(),
        changesets: ChangesetTracker::default(),
        diag_pulse: Arc::clone(&diag_pulse),
        dispatch: Arc::new(move |req| tx.send(req).is_ok()),
        wake: noop_wake(),
    };
    let mut listener = ListenerHandle::default();
    listener.ensure_bound(home, &ws_roots.socket_roots(), &bridge)?;
    if let Some(sock) = listener.primary_socket()
        && crate::app_env("HEADLESS_READY").is_some()
    {
        eprintln!("tinyeditor: headless ready socket={}", sock.display());
    }

    let mut lsp = HeadlessLspManager::new(
        home.to_path_buf(),
        ws_roots.clone(),
        config.lsp.clone(),
        store.clone(),
        Arc::clone(&diag_pulse),
    );
    let mut plugins =
        HeadlessPluginHost::new(home.to_path_buf(), root.clone(), restricted, config, store);
    let mut activity = ActivityLog::default();
    let mut debugger = tiny_lsp::dap::controller::Debugger::default();
    // Files the bridge was left to write, until it says it has.
    let mut written: Vec<PathBuf> = Vec::new();
    let started = std::time::Instant::now();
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
        debugger.poll();
        let wait = max_run.map_or(poll_step, |limit| {
            limit.saturating_sub(started.elapsed()).min(poll_step)
        });
        match rx.recv_timeout(wait) {
            Ok(req) => {
                if !req.ticket.take() {
                    continue;
                }
                serve_headless_call(
                    req.call,
                    &root,
                    restricted,
                    &bridge.changesets,
                    &mut lsp,
                    &mut plugins,
                    &mut activity,
                    &mut written,
                    &mut debugger,
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    listener.stop();
    plugins.shutdown();
    lsp.shutdown();
    Ok(())
}

/// The state store of `home`, as the window opens it. `None` when it cannot be opened: a
/// headless run then trusts only what `--trust` says.
fn open_store(home: &Path) -> Option<Store> {
    Store::open(home).ok().map(|(store, _)| store)
}

fn resolve_headless_workspace(
    target: Option<PathBuf>,
    trust_flag: bool,
    store: Option<&Store>,
    config: &Config,
) -> Result<(PathBuf, bool, WorkspaceRoots)> {
    let raw_target = target
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let root = raw_target
        .canonicalize()
        .with_context(|| format!("resolving headless folder {}", raw_target.display()))?;
    let trusted = trust_flag
        || store
            .and_then(|s| s.is_trusted(&root).ok())
            .unwrap_or(false);
    if trust_flag && let Some(st) = store {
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
    Ok((root, restricted, ws_roots))
}

#[expect(
    clippy::too_many_arguments,
    reason = "dispatches one headless workspace Call against LSP, plugins, activity, and changesets"
)]
fn serve_headless_call(
    call: Call,
    root: &Path,
    restricted: bool,
    changesets: &ChangesetTracker,
    lsp: &mut HeadlessLspManager,
    plugins: &mut HeadlessPluginHost,
    activity: &mut ActivityLog,
    written: &mut Vec<PathBuf>,
    debugger: &mut tiny_lsp::dap::controller::Debugger,
) {
    match call {
        Call::Text { full, reply } => {
            lsp.sync_file(&full, None, false, false);
            let _ = reply.send(None);
        }
        Call::Unsaved { reply } => {
            let _ = reply.send(Vec::new());
        }
        // No file is open in a tab here, so every edit is the bridge's to make on disk: it
        // holds the file's lock, keeps the size limit, and records the changeset and the
        // timeline, as it does for a window's closed files. The servers hear of it after.
        Call::Edit { full, reply, .. } | Call::Write { full, reply, .. } => {
            if !written.contains(&full) {
                written.push(full);
            }
            let _ = reply.send(None);
        }
        Call::Wrote { .. } => {
            for path in written.drain(..) {
                lsp.sync_file(&path, None, true, true);
            }
        }
        Call::WithdrawNotice(_) => {}
        Call::Context { reply } => {
            let leases: Vec<_> = changesets
                .active_leases()
                .into_iter()
                .map(|(full, owner, secs)| {
                    let rel = full.strip_prefix(root).map_or_else(
                        |_| full.to_string_lossy().into_owned(),
                        |p| p.to_string_lossy().into_owned(),
                    );
                    json!({ "path": rel, "owner": owner, "expiresInSecs": secs })
                })
                .collect();
            let _ = reply.send(json!({
                "root": root.to_string_lossy(),
                "headless": true,
                "restricted": restricted,
                "tabs": [],
                "terminals": [],
                "leases": leases,
            }));
        }
        Call::Diagnostics { query, reply } => {
            let _ = reply.send(lsp.answer_diagnostics(&query));
        }
        Call::Debug {
            args,
            cancel,
            reply,
        } => {
            let result = if cancel.is_cancelled() {
                Err(anyhow::anyhow!("debug cancelled"))
            } else {
                debugger.tool(&args, root.to_path_buf(), !restricted, noop_wake())
            };
            let _ = reply.send(result);
        }
        Call::Lsp { query, reply } => {
            let _ = reply.send(lsp.prepare_lsp(&query));
        }
        Call::Open { shown, reply, .. } => {
            let _ = reply.send(Ok(format!("headless: noted {shown}")));
        }
        Call::Notify { posted, answer, .. } => {
            let _ = posted.send(String::new());
            let _ = answer.send(None);
        }
        Call::PluginTool(tc) => plugins.handle_tool_call(tc),
        Call::Record(ev) => activity.record(ev),
    }
}

const MAX_HEADLESS_SYNC_BYTES: u64 = 512 * 1024;

fn record_diags(
    dm: &headless_lsp::DiagMap,
    pulse: &DiagPulse,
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
    let body = if let Some(text) = text {
        text
    } else {
        if cap && !std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_HEADLESS_SYNC_BYTES) {
            return Ok(());
        }
        owned = std::fs::read_to_string(path)?;
        &owned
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
mod tests;

#[cfg(test)]
mod store_tests {
    /// The store is a file named `state.redb` in the home, the one the window reads: a headless
    /// run must neither make a folder of that name nor miss what the window saved there.
    #[test]
    fn headless_opens_the_same_store_file_as_the_window() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("project");
        std::fs::create_dir(&folder).unwrap();
        let store = super::open_store(home.path()).expect("a fresh home has a store");
        store.trust(&folder).unwrap();
        drop(store);
        assert!(home.path().join("state.redb").is_file());
        let again = super::open_store(home.path()).expect("the same file opens again");
        assert!(again.is_trusted(&folder).unwrap());
    }
}
