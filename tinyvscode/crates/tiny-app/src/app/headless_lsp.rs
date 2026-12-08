//! Lazy, trusted-only `tiny_lsp::Server` manager for `--headless` mode (`T7` / `T12` / `V9`).

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};
use tiny_agent::window::{DiagnosticsQuery, LspAction, LspQuery};
use tiny_config::Store;
use tiny_lsp::catalog::Catalog;
use tiny_lsp::{Diagnostic, Server};

use crate::agent::DiagPulse;
use crate::agent::lsp_tools::{
    LspPlan, format_diagnostics_page, send_lsp_request, send_workspace_symbols,
};
use crate::agent::roots::WorkspaceRoots;
use crate::app::servers::ServerId;
use crate::lsp::offer;

const MAX_SERVERS: usize = 2;
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);

pub(super) type DiagMap = Arc<Mutex<BTreeMap<PathBuf, (u64, Option<i32>, Vec<Diagnostic>)>>>;
type Slot = (ServerId, u64, Server, Instant);

pub(super) struct HeadlessLspManager {
    home: PathBuf,
    roots: WorkspaceRoots,
    cfg: BTreeMap<String, String>,
    store: Option<Store>,
    cat: OnceCell<Arc<Catalog>>,
    pulse: Arc<DiagPulse>,
    diags: DiagMap,
    servers: Vec<Slot>,
    failed: HashSet<ServerId>,
    serial: u64,
}

impl HeadlessLspManager {
    pub(super) fn new(
        home: PathBuf,
        roots: WorkspaceRoots,
        cfg: BTreeMap<String, String>,
        store: Option<Store>,
        pulse: Arc<DiagPulse>,
    ) -> Self {
        Self {
            home,
            roots,
            cfg,
            store,
            cat: OnceCell::new(),
            pulse,
            diags: Arc::new(Mutex::new(BTreeMap::new())),
            servers: Vec::new(),
            failed: HashSet::new(),
            serial: 0,
        }
    }

    fn restricted(&self) -> bool {
        self.roots.entries.first().is_none_or(|e| e.restricted)
    }

    fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(
            self.cat
                .get_or_init(|| Arc::new(Catalog::embedded().clone())),
        )
    }

    fn resolve_cmd(&self, path: &Path, auto: bool) -> Option<String> {
        if self.restricted() {
            return None;
        }
        let cat = self.catalog();
        let key = offer::file_key(&cat, path).unwrap_or_else(|| {
            path.extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        });
        if key.is_empty() {
            return None;
        }
        let root = self
            .roots
            .entries
            .first()
            .map_or(Path::new("."), |e| &e.path);
        offer::command_for(&self.cfg, |k| self.store.as_ref()?.server_choice(k), &key).or_else(
            || {
                let ctx = auto.then(|| offer::find_context(root, &self.home, true))?;
                offer::auto_command_for_file(&cat, &ctx, path)
            },
        )
    }

    fn reap(&mut self) {
        let mut dead = Vec::new();
        self.servers.retain_mut(|s| {
            let alive = !s.2.has_exited();
            if !alive {
                dead.push(s.1);
            }
            alive
        });
        if !dead.is_empty() {
            self.diags
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|_, (e, _, _)| !dead.contains(e));
        }
    }

    fn ensure(&mut self, cmd: &str) -> Result<usize, String> {
        self.reap();
        let id = ServerId::of(cmd);
        if let Some(i) = self.servers.iter().position(|s| s.0 == id) {
            self.servers[i].3 = Instant::now();
            return Ok(i);
        }
        if self.failed.contains(&id) {
            return Err(format!("language server `{id}` failed previously"));
        }
        while self.servers.len() >= MAX_SERVERS {
            let Some((i, _)) = self.servers.iter().enumerate().min_by_key(|(_, s)| s.3) else {
                break;
            };
            let ev = self.servers.remove(i);
            self.diags
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|_, (e, _, _)| *e != ev.1);
            retire([ev]);
        }
        self.serial = self.serial.saturating_add(1);
        let epoch = self.serial;
        let (dm, pulse) = (Arc::clone(&self.diags), Arc::clone(&self.pulse));
        let on_diag: tiny_lsp::OnDiagnostics =
            Box::new(move |p, v, items| super::record_diags(&dm, &pulse, epoch, p, v, items));
        let folders: Vec<_> = self
            .roots
            .entries
            .iter()
            .filter(|e| !e.restricted)
            .map(|e| (e.path.clone(), e.name.clone()))
            .collect();
        let root = self
            .roots
            .entries
            .first()
            .map_or(Path::new("."), |e| &e.path);
        match Server::start_roots(cmd, root, &folders, on_diag) {
            Ok(server) => {
                self.servers.push((id, epoch, server, Instant::now()));
                Ok(self.servers.len() - 1)
            }
            Err(err) => {
                self.failed.insert(id);
                Err(format!("{err:#}"))
            }
        }
    }

    pub(super) fn sync_file(&mut self, path: &Path, text: Option<&str>, saved: bool, spawn: bool) {
        if self.restricted() || (!spawn && self.servers.is_empty()) {
            return;
        }
        self.reap();
        let idx = if spawn && let Some(cmd) = self.resolve_cmd(path, false) {
            self.ensure(&cmd).ok()
        } else {
            self.resolve_cmd(path, true)
                .and_then(|c| self.servers.iter().position(|s| s.0 == ServerId::of(&c)))
        };
        if let Some(i) = idx {
            let cat = self.catalog();
            self.servers[i].3 = Instant::now();
            let _ = super::sync_slot(&mut self.servers[i].2, &cat, path, text, saved, true);
        }
    }

    pub(super) fn answer_diagnostics(&mut self, query: &DiagnosticsQuery) -> Value {
        self.reap();
        let status = match (self.restricted(), self.servers.is_empty()) {
            (true, _) => "restricted",
            (false, false) => "running",
            (false, true) => "none",
        };
        let target = query
            .path
            .as_deref()
            .and_then(|raw| self.roots.resolve(raw).ok().map(|r| r.full));
        if query.path.is_some() && target.is_none() {
            return json!({ "diagnostics": [], "total": 0, "serverStatus": status });
        }
        let t = target.map(|p| p.canonicalize().unwrap_or(p));
        let r: Vec<String> = self.servers.iter().map(|s| s.0.to_string()).collect();
        let g = self.diags.lock().unwrap_or_else(PoisonError::into_inner);
        let rows = g
            .iter()
            .map(|(p, (_, v, it))| (p.as_path(), *v, it.as_slice()));
        format_diagnostics_page(&self.roots, rows, t.as_deref(), query, status, &r)
    }

    pub(super) fn prepare_lsp(&mut self, query: &LspQuery, mem_text: Option<&str>) -> LspPlan {
        self.reap();
        if query.action == LspAction::Symbols {
            return self.prepare_symbols(query);
        }
        let target = (|| -> Result<(PathBuf, usize), (&'static str, Option<String>)> {
            if self.restricted() {
                return Err(("restricted", None));
            }
            let raw = query.path.as_deref().ok_or(("invalid", None))?;
            let res = self.roots.resolve(raw).map_err(|_| ("not_found", None))?;
            let cmd = self
                .resolve_cmd(&res.full, true)
                .ok_or(("unconfigured", None))?;
            let idx = self.ensure(&cmd).map_err(|e| ("failed", Some(e)))?;
            Ok((res.full, idx))
        })();
        let (path, idx) = match target {
            Ok(ok) => ok,
            Err((status, err)) => return err_plan(status, err),
        };
        let cat = self.catalog();
        let slot = &mut self.servers[idx];
        slot.3 = Instant::now();
        let (tx, rx) = channel();
        match super::sync_slot(&mut slot.2, &cat, &path, mem_text, false, false) {
            Err(e) => {
                let _ = tx.send(Err(e));
            }
            Ok(()) => send_lsp_request(&mut slot.2, &path, query, &tx),
        }
        LspPlan::Dispatched {
            server_name: slot.0.to_string(),
            roots: self.roots.clone(),
            rx,
            timeout: tiny_lsp::REQUEST_TIMEOUT,
        }
    }

    fn prepare_symbols(&mut self, query: &LspQuery) -> LspPlan {
        if !self.restricted()
            && let Some(slot) = self
                .servers
                .iter_mut()
                .find(|s| s.2.capabilities().workspace_symbol)
        {
            slot.3 = Instant::now();
            let (tx, rx) = channel();
            return match send_workspace_symbols(&mut slot.2, query, tx) {
                Ok(_) => LspPlan::Dispatched {
                    server_name: slot.0.to_string(),
                    roots: self.roots.clone(),
                    rx,
                    timeout: tiny_lsp::REQUEST_TIMEOUT,
                },
                Err(e) => err_plan("failed", Some(format!("{e:#}"))),
            };
        }
        let roots = self
            .roots
            .entries
            .iter()
            .map(|e| (e.path.clone(), e.name.clone()))
            .collect();
        LspPlan::Symbols {
            roots,
            exclude_globs: self.roots.exclude_globs.clone(),
            query: query.query.clone(),
            limit: query.limit,
        }
    }

    pub(super) fn shutdown(&mut self) {
        retire(self.servers.drain(..));
    }
}

impl Drop for HeadlessLspManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn err_plan(status: &str, err: Option<String>) -> LspPlan {
    let mut val = json!({ "result": Value::Null, "serverStatus": status });
    if let Some(msg) = err {
        val["error"] = Value::String(msg);
    }
    LspPlan::Immediate(val)
}

fn retire(servers: impl IntoIterator<Item = Slot>) {
    let list: Vec<Slot> = servers.into_iter().collect();
    let waiters: Vec<_> = list
        .iter()
        .map(|s| {
            let (tx, rx) = channel();
            s.2.on_exit(Box::new(move || {
                let _ = tx.send(());
            }));
            rx
        })
        .collect();
    drop(list);
    for rx in waiters {
        let _ = rx.recv_timeout(SHUTDOWN_WAIT);
    }
}
