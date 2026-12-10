//! The connection to one language server: starting it, the JSON-RPC transport over its
//! standard input and output, the reader thread, the requests the editor sends and the ones
//! the server sends back.

mod command;
mod documents;
mod events;
mod nav;
mod semantic;
pub use semantic::{SemanticOptions, SemanticToken};
mod reader;
mod requests;
mod server;
mod server_requests;
pub(crate) mod transport;
mod uri;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

pub use command::{join_command, quote_word, split_command};
pub use documents::EditDelta;
pub use events::{EventInbox, OnServerEvent, ProgressCancel, ServerEvent, ServerReply};
use reader::{Pending, RawDiagnostics};
pub use requests::FormatOptions;
use transport::Outbox;
pub use uri::{path_of, uri};

use crate::features::Capabilities;

/// How long a server gets to answer `initialize`.
pub const START_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a server gets to answer a request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a dropped server gets to exit after `shutdown` and `exit` before its process
/// group is killed. A thread of its own waits; the caller never does.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

/// A problem a server reported in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// 1-based line.
    pub line: u32,
    /// 1-based column, in UTF-16 units as the protocol counts them.
    pub column: u32,
    /// Where the problem ends (exclusive), counted as `line` and `column` are.
    pub end_line: u32,
    pub end_column: u32,
    pub severity: Severity,
    pub message: String,
}

/// A place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    /// 1-based line.
    pub line: u32,
    /// 1-based column, in UTF-16 units.
    pub column: u32,
}

/// Called from the reader thread with a file, the document version the problems were
/// computed for (`None` when the server did not say) and all its current problems (an empty
/// list clears them). A version older than the one last sent describes text the editor no
/// longer shows.
pub type OnDiagnostics = Box<dyn Fn(PathBuf, Option<i32>, Vec<Diagnostic>) + Send>;

/// Called once when the connection to the server ends: its output ended or could not be
/// read, or its input could not be written. See [`Server::on_exit`].
pub type OnExit = Box<dyn FnOnce() + Send>;

/// Called on the reader thread whenever the server sends `workspace/inlayHint/refresh`.
pub type OnRefresh = std::sync::Arc<dyn Fn() + Send + Sync>;

/// A request sent with a callback, for [`Server::cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RequestId(u64);

/// A running language server.
pub struct Server {
    /// The process; taken by `Drop`, which hands it to a thread that retires it.
    child: Option<Child>,
    /// Every message to the server goes through this queue, so nothing waits for its input.
    outbox: Outbox,
    pending: Pending,
    next_id: u64,
    /// The open files: the version and text the server was last told (see
    /// [`documents`]).
    documents: HashMap<PathBuf, documents::Document>,
    /// The last version each closed file had: opened again, it counts on from there, so a
    /// report about an earlier open is always older than any about the new one.
    closed_versions: HashMap<PathBuf, i32>,
    /// Raw LSP diagnostic JSON objects per file, forwarded in `textDocument/codeAction` context.
    raw_diagnostics: RawDiagnostics,
    capabilities: Capabilities,
}

#[cfg(test)]
mod tests;
