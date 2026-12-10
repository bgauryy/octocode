//! UI-free workspace `MCP` / `ACP` bridge (`Bridge`, `ListenerHandle`, `WorkspaceRoots`,
//! `FileLocks`, `DiagPulse`, `Ticket`, `Call`, `LspPlan`) driven through abstract `DispatchFn`
//! and `WakeFn` ports instead of GUI toolkit handles.

pub mod bridge_impl;
pub mod fs_access;
pub mod listen;
pub mod locks;
pub mod lsp_queries;
mod lsp_refactor;
pub mod lsp_tools;
pub mod ocr;
pub mod roots;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;
use tiny_agent::event::AgentEvent;
use tiny_agent::window::{CancelToken, DiagnosticsQuery, Edit, LspQuery, Notice};

pub use bridge_impl::{Bridge, no_answer, shown};
pub use listen::ListenerHandle;
pub use locks::FileLocks;
pub use lsp_queries::{format_diagnostics_page, send_lsp_request, send_workspace_symbols};
pub use lsp_tools::{LspPlan, decode_base64, execute_lsp_plan};
pub use roots::{ResolvedPath, RootEntry, WorkspaceRoots};

use crate::plugin_host::tool_call::ToolCall;

/// Maximum file size (`64 MiB`) read through workspace `Bridge` / `Viewer` operations.
pub const MAX_VIEWER_BYTES: u64 = 64 << 20;
/// How long a connection waits for the workspace owner to take a request.
pub const REPLY_WAIT: Duration = Duration::from_secs(3);
pub const ACCEPT_RETRY: Duration = Duration::from_millis(100);
pub const MAX_CONNECTIONS: usize = 32;
pub const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
pub const UNNAMED_CLIENT: &str = "agent";

/// UI-agnostic wakeup callback (`ctx.request_repaint()` in GUI windows, no-op in `--headless`).
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;
/// UI-agnostic request dispatcher (`tx.send(Msg::Agent(req))` in GUI, `tx.send(req)` in `--headless`).
pub type DispatchFn = Arc<dyn Fn(Request) -> bool + Send + Sync>;

/// Returns a zero-cost no-op wakeup callback for headless/test bridges.
pub fn noop_wake() -> WakeFn {
    Arc::new(|| {})
}

/// Condition-variable pulse signalled whenever a language server publishes fresh diagnostics.
#[derive(Default)]
pub struct DiagPulse {
    seq: Mutex<u64>,
    cvar: Condvar,
}

impl DiagPulse {
    pub fn current(&self) -> u64 {
        *self.seq.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn bump(&self) {
        let mut guard = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = guard.wrapping_add(1);
        drop(guard);
        self.cvar.notify_all();
    }

    pub fn wait_since(&self, since: u64, timeout: Duration, cancel: &CancelToken) {
        let deadline = Instant::now() + timeout;
        let mut guard = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        while *guard == since && !cancel.is_cancelled() {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, _) = self
                .cvar
                .wait_timeout(guard, rem.min(ACCEPT_RETRY))
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
        }
    }
}

const PENDING: u8 = 0;
const TAKEN: u8 = 1;
const ABANDONED: u8 = 2;

/// Atomic ownership ticket between a socket connection thread and the workspace owner loop.
#[derive(Clone, Default)]
pub struct Ticket(Arc<AtomicU8>);

impl Ticket {
    pub fn take(&self) -> bool {
        self.0
            .compare_exchange(PENDING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn abandon(&self) -> bool {
        self.0
            .compare_exchange(PENDING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// A confined workspace request dispatched from [`Bridge`] to the owning workspace loop.
pub struct Request {
    pub ticket: Ticket,
    pub call: Call,
}

/// Confined calls routed from [`Bridge`] to the active, warm, or headless workspace owner.
pub enum Call {
    Debug {
        args: Value,
        cancel: CancelToken,
        reply: Sender<Result<Value>>,
    },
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
        posted: Sender<String>,
        answer: Sender<Option<String>>,
    },
    WithdrawNotice(String),
    PluginTool(ToolCall),
    Record(AgentEvent),
}
