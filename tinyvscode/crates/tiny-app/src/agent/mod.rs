//! The window side of the MCP server: the socket coding agents reach through `tinyeditor --mcp`,
//! and the answers to their tool calls against this window.

mod acp;
mod acp_auth;
mod bridge;
pub(crate) mod changeset;
mod composer;
mod empty_chat;
mod context_files;
pub(crate) mod connect_cli;
mod connect_cli_stdio;
pub(crate) mod connections;
mod fs_access;
mod listen;
pub(crate) mod locks;
pub(crate) mod login;
pub(crate) mod lsp_tools;
pub(crate) mod manage_cli;
mod mcp_relay;
pub(crate) mod panel;
mod panel_chat;
mod remote_mcp;
pub(crate) mod revert;
pub(crate) mod roots;
mod sessions_view;
mod transcript;
mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use anyhow::Result;
use eframe::egui;
use serde_json::Value;
use tiny_agent::event::{ActivityLog, AgentEvent};
use tiny_agent::window::{DiagnosticsQuery, Edit, LspQuery, Notice};

use crate::app::Msg;

pub(crate) use acp::{AcpPhase, AcpSession, AgentTab, ChatEntry};
use bridge::Bridge;
use changeset::ChangesetTracker;
use listen::ListenerHandle;
use locks::FileLocks;
use lsp_tools::LspPlan;
use roots::WorkspaceRoots;
pub(crate) use ui::{handle, handle_call};

/// How long a connection waits for the UI thread to take a request.
const REPLY_WAIT: Duration = Duration::from_secs(3);
const ACCEPT_RETRY: Duration = Duration::from_millis(100);
const MAX_CONNECTIONS: usize = 32;
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// The source named on an agent's notifications when no `initialize` named its client.
const UNNAMED_CLIENT: &str = "agent";

/// Condition-variable pulse signalled whenever a language server publishes fresh diagnostics.
#[derive(Default)]
pub(crate) struct DiagPulse {
    seq: std::sync::Mutex<u64>,
    cvar: std::sync::Condvar,
}

impl DiagPulse {
    pub(crate) fn current(&self) -> u64 {
        *self.seq.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn bump(&self) {
        let mut guard = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = guard.wrapping_add(1);
        drop(guard);
        self.cvar.notify_all();
    }

    pub(crate) fn wait_since(&self, since: u64, timeout: Duration) {
        let deadline = std::time::Instant::now() + timeout;
        let mut guard = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        while *guard == since {
            let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            let (next, res) = self
                .cvar
                .wait_timeout(guard, rem)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
            if res.timed_out() {
                break;
            }
        }
    }
}

const PENDING: u8 = 0;
const TAKEN: u8 = 1;
const ABANDONED: u8 = 2;

/// Who owns a request: the UI thread once it takes it, or the connection once it stops waiting.
#[derive(Clone, Default)]
pub(crate) struct Ticket(Arc<AtomicU8>);

impl Ticket {
    pub(crate) fn take(&self) -> bool {
        self.0
            .compare_exchange(PENDING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(crate) fn abandon(&self) -> bool {
        self.0
            .compare_exchange(PENDING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// A request for the UI thread.
pub(crate) struct Request {
    pub(crate) ticket: Ticket,
    pub(crate) call: Call,
}

/// Confined calls routed from [`Bridge`] to the UI thread (`Active` or `Warm` workspace).
pub(crate) enum Call {
    Text {
        full: PathBuf,
        reply: Sender<Option<(String, bool)>>,
    },
    Unsaved {
        reply: Sender<Vec<(PathBuf, String)>>,
    },
    Edit {
        full: PathBuf,
        shown: String,
        edit: Edit,
        reply: Sender<Option<Result<String>>>,
    },
    Write {
        full: PathBuf,
        shown: String,
        content: String,
        expected_revision: Option<String>,
        reply: Sender<Option<Result<String>>>,
    },
    Wrote {
        created: bool,
    },
    Context {
        reply: Sender<Value>,
    },
    Diagnostics {
        query: DiagnosticsQuery,
        reply: Sender<Value>,
    },
    Lsp {
        query: LspQuery,
        reply: Sender<LspPlan>,
    },
    Open {
        full: PathBuf,
        shown: String,
        line: Option<usize>,
        diff: bool,
        reply: Sender<Result<String>>,
    },
    Notify {
        notice: Notice,
        client: String,
        posted: Sender<()>,
        answer: Sender<Option<String>>,
    },
    PluginTool(crate::host::worker::ToolCall),
    Record(AgentEvent),
}

/// The window's MCP server, activity log, and ACP state.
#[derive(Default)]
pub(crate) struct Agent {
    listener: ListenerHandle,
    roots: Arc<RwLock<WorkspaceRoots>>,
    locks: FileLocks,
    pub(crate) changesets: ChangesetTracker,
    pub(crate) diag_pulse: Arc<DiagPulse>,
    pub(crate) build_semaphore: Option<Arc<tiny_agent::exec::BuildSemaphore>>,
    bridge_meta: Option<(PathBuf, Sender<Msg>, egui::Context)>,
    pub(crate) waiting: HashMap<String, Sender<Option<String>>>,
    pub(crate) next: u64,
    pub(crate) activity: ActivityLog,
    pub(crate) tab: AgentTab,
    pub(crate) terminal_id: Option<u64>,
    pub(crate) acp: AcpSession,
    pub(crate) connections: connections::Connections,
}

impl Agent {
    /// Starts the `MCP` listener(s) for `roots` (`SingleFolder` or `MultiRoot`).
    pub(crate) fn start_with_roots(
        home: &Path,
        roots: WorkspaceRoots,
        tx: Sender<Msg>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let socket_roots = roots.socket_roots();
        let shared_roots = Arc::new(RwLock::new(roots));
        let locks = FileLocks::default();
        let changesets = ChangesetTracker::default();
        let diag_pulse = Arc::new(DiagPulse::default());
        let bridge = Bridge {
            home: home.to_owned(),
            roots: Arc::clone(&shared_roots),
            locks: locks.clone(),
            changesets: changesets.clone(),
            diag_pulse: Arc::clone(&diag_pulse),
            tx: tx.clone(),
            ctx: ctx.clone(),
        };
        let mut listener = ListenerHandle::default();
        listener.ensure_bound(home, &socket_roots, &bridge)?;
        Ok(Self {
            listener,
            roots: shared_roots,
            locks,
            changesets,
            diag_pulse,
            build_semaphore: None,
            bridge_meta: Some((home.to_owned(), tx, ctx)),
            waiting: HashMap::new(),
            next: 0,
            activity: ActivityLog::default(),
            tab: AgentTab::default(),
            terminal_id: None,
            acp: AcpSession::default(),
            connections: connections::Connections::default(),
        })
    }

    /// Builds a [`Bridge`] sharing this workspace's live roots, locks, and changeset tracker.
    pub(crate) fn make_bridge(&self, home: PathBuf, tx: Sender<Msg>, ctx: egui::Context) -> Bridge {
        Bridge {
            home,
            roots: Arc::clone(&self.roots),
            locks: self.locks.clone(),
            changesets: self.changesets.clone(),
            diag_pulse: Arc::clone(&self.diag_pulse),
            tx,
            ctx,
        }
    }

    /// Builds a confined [`Bridge`] rooted at a single worktree path (`AgentSandbox` slot).
    pub(crate) fn make_sandbox_bridge(
        &self,
        home: PathBuf,
        worktree_root: &Path,
        exclude_globs: Vec<String>,
        tx: Sender<Msg>,
        ctx: egui::Context,
    ) -> Bridge {
        let sb_roots = WorkspaceRoots::single(worktree_root, exclude_globs);
        Bridge {
            home,
            roots: Arc::new(RwLock::new(sb_roots)),
            locks: FileLocks::default(),
            changesets: self.changesets.clone(),
            diag_pulse: Arc::clone(&self.diag_pulse),
            tx,
            ctx,
        }
    }

    pub(crate) fn shared_build_semaphore(
        &mut self,
        max_slots: usize,
    ) -> Arc<tiny_agent::exec::BuildSemaphore> {
        Arc::clone(
            self.build_semaphore
                .get_or_insert_with(|| tiny_agent::exec::BuildSemaphore::new(max_slots)),
        )
    }

    pub(crate) fn roots_snapshot(&self) -> WorkspaceRoots {
        self.roots
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Updates live workspace roots + `exclude_globs` and binds sockets for any newly added root.
    pub(crate) fn update_roots(&mut self, next: WorkspaceRoots) {
        let socket_roots = next.socket_roots();
        *self.roots.write().unwrap_or_else(PoisonError::into_inner) = next;
        if self.listener.primary_socket().is_some()
            && let Some((home, tx, ctx)) = &self.bridge_meta
        {
            let bridge = Bridge {
                home: home.clone(),
                roots: Arc::clone(&self.roots),
                locks: self.locks.clone(),
                changesets: self.changesets.clone(),
                diag_pulse: Arc::clone(&self.diag_pulse),
                tx: tx.clone(),
                ctx: ctx.clone(),
            };
            let _ = self.listener.ensure_bound(home, &socket_roots, &bridge);
        }
    }

    /// Closes all MCP sockets and stops their accept threads while preserving Activity and ACP state.
    pub(crate) fn stop_socket(&mut self) {
        self.listener.stop();
    }

    /// Adopts a newly bound MCP listener while keeping existing Activity, changesets, and ACP state.
    pub(crate) fn adopt_socket(&mut self, mut started: Self) {
        self.stop_socket();
        self.listener = std::mem::take(&mut started.listener);
        self.roots = started.roots;
        self.locks = started.locks;
        self.diag_pulse = started.diag_pulse;
        self.bridge_meta = started.bridge_meta.take();
    }

    /// Primary socket path for `TINYEDITOR_SOCKET` in terminals and ACP sessions.
    pub(crate) fn socket(&self) -> Option<&Path> {
        self.listener.primary_socket()
    }

    pub(crate) fn answered(&mut self, key: &str, button: Option<String>) {
        if let Some(answer) = self.waiting.remove(key) {
            let _ = answer.send(button);
        }
    }
}

#[cfg(test)]
mod tests;
