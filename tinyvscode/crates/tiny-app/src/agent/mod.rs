//! The window side of the MCP server: the socket coding agents reach through `tinyeditor --mcp`,
//! and the answers to their tool calls against this window.
//!
//! [`Agent::start`] listens on the window's socket ([`tiny_agent::socket`]) and serves each
//! connection on a thread of its own with [`tiny_agent::mcp::serve_connection`]. Its
//! [`Window`] is a [`Bridge`]: what needs the window's state (an open editor's text, saving it,
//! tabs, notifications) goes to the UI thread as a [`Msg::Agent`] with a reply channel, and
//! [`handle`] answers it there. The UI thread never waits for a connection.
//!
//! The rules:
//!
//! - **Fail closed.** A request the UI thread has not taken within [`REPLY_WAIT`] is given up,
//!   and the UI thread then does nothing with it ([`Ticket`]). A read falls back to the disk;
//!   edit, write, context, open and notify return an error saying nothing was changed.
//! - **The UI thread does only what it may.** It answers from the open editors, saves the file
//!   being edited, opens tabs and posts notifications. Reading and writing files that no editor
//!   holds, and searching, happen on the connection's thread.
//! - **Confined.** Every path goes through `fileops`' confinement; a write never lands outside
//!   the root, in `.git` or through a link, and a read never follows a link out.
//! - **No focus taken.** `open` shows the file as text (previews too); while the user types, the
//!   tab opens in the background and a notice names it.

mod acp;
mod bridge;
mod fs_access;
mod listen;
pub(crate) mod panel;
mod panel_chat;
mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use anyhow::{Context as _, Result};
use eframe::egui;
use serde_json::Value;
use tiny_agent::event::{ActivityLog, AgentEvent};
use tiny_agent::window::{Edit, Notice};

use crate::app::Msg;

pub(crate) use acp::{AcpPhase, AcpSession, AgentTab};
use bridge::Bridge;
use listen::listen;
pub(crate) use ui::handle;

/// How long a connection waits for the UI thread to take a request.
const REPLY_WAIT: Duration = Duration::from_secs(3);
#[cfg(unix)]
/// The pause before accepting again after the socket refused a connection (too many open
/// files), so a lasting failure does not spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);
#[cfg(unix)]
/// Concurrent agent connections one window serves at once, and how long writing one reply
/// may block on a stalled client.
const MAX_CONNECTIONS: usize = 32;
#[cfg(unix)]
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// The source named on an agent's notifications when no `initialize` named its client.
const UNNAMED_CLIENT: &str = "agent";

const PENDING: u8 = 0;
const TAKEN: u8 = 1;
const ABANDONED: u8 = 2;

/// Who owns a request: the UI thread once it takes it, or the connection once it stops waiting.
/// Exactly one of them wins, so a request given up is never carried out.
#[derive(Clone, Default)]
pub(crate) struct Ticket(Arc<AtomicU8>);

impl Ticket {
    /// The UI thread takes the request; `false` when the connection gave up.
    pub(crate) fn take(&self) -> bool {
        self.0
            .compare_exchange(PENDING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// The connection gives up; `false` when the UI thread took it first and will answer.
    pub(crate) fn abandon(&self) -> bool {
        self.0
            .compare_exchange(PENDING, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// A request for the UI thread.
pub(crate) struct Request {
    ticket: Ticket,
    call: Call,
}

/// Paths are relative to the root and have passed `fileops`' confinement.
enum Call {
    /// The open editor's text of the file and whether it has unsaved edits; `None` when no
    /// editor holds it.
    Text {
        relative: PathBuf,
        reply: Sender<Option<(String, bool)>>,
    },
    /// The editors with unsaved edits: file relative to the root, and text.
    Unsaved {
        reply: Sender<Vec<(PathBuf, String)>>,
    },
    /// Applies the edit to the open editor and saves; `None` when no editor holds the file.
    Edit {
        relative: PathBuf,
        edit: Edit,
        reply: Sender<Option<Result<String>>>,
    },
    /// Replaces the open editor's text and saves; `None` when no editor holds the file.
    Write {
        relative: PathBuf,
        content: String,
        reply: Sender<Option<Result<String>>>,
    },
    /// A file was written on disk for an agent; `created` when it is new.
    Wrote {
        created: bool,
    },
    Context {
        reply: Sender<Value>,
    },
    Open {
        relative: PathBuf,
        line: Option<usize>,
        diff: bool,
        reply: Sender<Result<String>>,
    },
    /// Posts the notification (`posted` answers at once) and sends the user's choice to
    /// `answer` later.
    Notify {
        notice: Notice,
        /// The agent client, as it named itself; [`UNNAMED_CLIENT`] when it did not.
        client: String,
        posted: Sender<()>,
        answer: Sender<Option<String>>,
    },
    /// Queues a tool call of an enabled `agent`-permitted plugin through its one activation path.
    PluginTool(crate::host::worker::ToolCall),
    /// Records an `MCP` or `ACP` tool step in the window's Activity view.
    Record(AgentEvent),
}

/// The window's MCP server, activity log, and ACP state.
#[derive(Default)]
pub(crate) struct Agent {
    /// Removed when the window closes.
    socket: Option<PathBuf>,
    /// Agent notifications by key, with where the user's choice goes.
    waiting: HashMap<String, Sender<Option<String>>>,
    /// The number in the next notification's key.
    next: u64,
    /// Newest-first log of `MCP` and `ACP` tool calls against this window.
    pub(crate) activity: ActivityLog,
    /// Which tab the right-hand Agent panel is showing.
    pub(crate) tab: AgentTab,
    /// Terminal tab id started by `Cmd+L` when `protocol = "terminal"`.
    pub(crate) terminal_id: Option<u64>,
    /// Live `ACP` v1 session state when `protocol = "acp"`.
    pub(crate) acp: AcpSession,
}

impl Agent {
    /// Listens on the socket of the window serving `root`, in `home`'s run folder, and serves
    /// each connection on a thread of its own.
    pub(crate) fn start(
        home: &Path,
        root: &Path,
        tx: Sender<Msg>,
        ctx: egui::Context,
    ) -> Result<Self> {
        // `<home>/run/`, or a short folder of this user's when the home's path is too long.
        let path = tiny_agent::socket::bind_path(home, root, std::process::id())?;
        let bridge = Bridge {
            home: home.to_owned(),
            root: root.to_owned(),
            real_root: root
                .canonicalize()
                .with_context(|| format!("resolving {}", root.display()))?,
            tx,
            ctx,
        };
        listen(&path, bridge)?;
        Ok(Self {
            socket: Some(path),
            waiting: HashMap::new(),
            next: 0,
            activity: ActivityLog::default(),
            tab: AgentTab::default(),
            terminal_id: None,
            acp: AcpSession::default(),
        })
    }

    /// Closes the MCP socket while preserving the Activity log and any open agent session.
    pub(crate) fn stop_socket(&mut self) {
        if let Some(path) = self.socket.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Adopts a newly bound MCP socket while keeping existing Activity and ACP state.
    pub(crate) fn adopt_socket(&mut self, mut started: Self) {
        self.stop_socket();
        self.socket = started.socket.take();
    }

    /// The socket this window listens on, for `TINYEDITOR_SOCKET` in its terminals.
    pub(crate) fn socket(&self) -> Option<&Path> {
        self.socket.as_deref()
    }

    /// The user answered the agent notification with this key: a button's id, or `None` when
    /// it was closed.
    pub(crate) fn answered(&mut self, key: &str, button: Option<String>) {
        if let Some(answer) = self.waiting.remove(key) {
            // The agent may have stopped waiting; then nobody needs the answer.
            let _ = answer.send(button);
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        if let Some(path) = &self.socket {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests;
