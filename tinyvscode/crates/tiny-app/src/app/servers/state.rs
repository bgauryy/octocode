//! What the window knows about its language servers. Three things are kept apart: a file's
//! *key* (its extension, or the catalog's name for it) picks a command; the command is the
//! server's *identity*, so keys with the same command share one process; and each document
//! opens with its own protocol language id (`.ts` and `.tsx` share a server, not an id).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::app::server_worker::{Jobs, LspJob};

/// A language server's identity in this window. The workspace root is the window's, and
/// `[lsp]` gives a server nothing but its command line, so the line's words (program,
/// arguments and the settings passed in them) decide: equal words, one process.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ServerId {
    words: Vec<String>,
}

impl ServerId {
    /// The identity of a command line. A line that does not split into words (an unclosed
    /// quote) is its own identity: starting it reports the problem.
    pub(crate) fn of(command: &str) -> Self {
        let words = tiny_lsp::split_command(command).unwrap_or_else(|_| vec![command.to_owned()]);
        Self { words }
    }

    /// The command line to start it with.
    pub(crate) fn command(&self) -> String {
        tiny_lsp::join_command(&self.words)
    }
}

impl fmt::Display for ServerId {
    /// The program's file name, for messages.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let program = self.words.first().map_or("", String::as_str);
        let name = std::path::Path::new(program)
            .file_name()
            .map_or_else(|| program.into(), |name| name.to_string_lossy());
        f.write_str(&name)
    }
}

/// A server that started: its generation, its job queue and what it can do. Dropping it
/// closes the queue, which ends the worker and shuts the server down.
pub(crate) struct Running {
    pub(crate) generation: u64,
    pub(crate) pid: Option<u32>,
    pub(crate) jobs: Jobs,
    pub(crate) capabilities: Arc<tiny_lsp::Capabilities>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.jobs.close();
    }
}

/// Which server and which document version the problems shown for a file came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Applied {
    pub(crate) generation: u64,
    pub(crate) version: Option<i32>,
}

/// The window's language servers.
#[derive(Default)]
pub(crate) struct Servers {
    /// Commands chosen in an earlier offer, by file key (read off the UI thread once).
    pub(crate) chosen: HashMap<String, String>,
    pub(crate) running: HashMap<ServerId, Running>,
    /// Servers starting, with the generation they will have.
    pub(crate) starting: HashMap<ServerId, u64>,
    /// Servers that did not start or that exited; a restart clears one.
    pub(crate) failed: HashSet<ServerId>,
    /// Keys whose stored choice is being read, or whose offer is being planned.
    pub(crate) resolving: HashSet<String>,
    /// Keys with no server in this window (nothing to offer, or the offer was shown).
    pub(crate) unserved: HashSet<String>,
    /// The server each open document was sent to.
    pub(crate) documents: HashMap<PathBuf, ServerId>,
    /// The source of the problems shown for each file.
    pub(crate) applied: HashMap<PathBuf, Applied>,
    /// Server generations that already emitted an `lsp_max_rss_mb` warning toast.
    pub(crate) rss_warned_generations: HashSet<u64>,
    /// When the memory of the servers was last checked.
    pub(crate) rss_checked: Option<std::time::Instant>,
    /// Headless `MCP` `lsp` queries waiting for a cold server auto-start (`<= 32` per server).
    pub(crate) pending_headless: HashMap<ServerId, Vec<LspJob>>,
    /// The last generation given out; each start takes the next.
    pub(crate) serial: u64,
}

impl Servers {
    /// Records that `path` was sent to `server`. The problems shown for it keep bounding
    /// which report is newer: a server counts a reopened file's versions on from where they
    /// were, and another server is another generation.
    pub(crate) fn sent(&mut self, path: &std::path::Path, server: ServerId) {
        self.documents.insert(path.to_owned(), server);
    }

    /// Forgets that `path` is open; returns the server it was sent to.
    pub(crate) fn closed(&mut self, path: &std::path::Path) -> Option<ServerId> {
        self.documents.remove(path)
    }

    /// Whether problems from `generation` come from a server the window still has.
    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.running
            .values()
            .any(|server| server.generation == generation)
            || self.starting.values().any(|&id| id == generation)
    }

    /// Whether problems from `generation` about `version` of a file are at least as new as
    /// those shown. A report without a version (a closed file's, from a workspace scan)
    /// always is; so is one from another server.
    pub(crate) fn is_newer(&self, path: &std::path::Path, incoming: Applied) -> bool {
        match (self.applied.get(path), incoming.version) {
            (Some(shown), Some(version)) if shown.generation == incoming.generation => {
                shown.version.is_none_or(|shown| version >= shown)
            }
            _ => true,
        }
    }
}
