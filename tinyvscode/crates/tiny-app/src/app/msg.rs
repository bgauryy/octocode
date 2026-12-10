//! Results background threads send back, and what file operations did.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use tiny_core::git::{Commit, FileDiff, Status};
use tiny_core::notify::Notification;
use tiny_core::plugin::Plugin;
use tiny_core::plugin::package::StagedInstall;

use crate::editor::files::Opened;
use crate::host::ops_ui::HostUiRequest;
use crate::host::triggers::DiscoveredPlugin;
use crate::host::worker::WorkerReply;
use crate::lsp::offer::Plan;

use super::Selected;

/// Results sent back by background threads.
pub enum Msg {
    Status(Result<Status>),
    Diff(Selected, Result<FileDiff>),
    /// A git command that changed something finished; the text is shown as a notice.
    Done(Result<String>),
    /// A git checkout or branch creation finished; `git:branch-switched` fires only on `Ok`.
    BranchSwitched {
        branch: String,
        notice: &'static str,
        result: Result<()>,
    },
    Committed(Result<()>),
    /// Background work with nothing to show unless it failed.
    Quiet(Result<()>),
    /// A plugin worker's reply, tagged with the instance (generation) that produced it.
    PluginWork {
        plugin: String,
        generation: u64,
        reply: WorkerReply,
    },
    /// A message a plugin's host sent while that instance (generation) ran.
    PluginHost {
        plugin: String,
        generation: u64,
        msg: Box<Msg>,
    },
    PluginActivated {
        id: String,
        /// The instance the activation was started for.
        generation: u64,
        result: Box<Result<Plugin>>,
    },
    /// A plugin install or uninstall finished changing its files.
    PluginUpdated(Box<super::plugins::Updated>),
    PluginDiagnostics {
        plugin: String,
        path: Option<PathBuf>,
        diagnostics: Vec<tiny_core::lsp::Diagnostic>,
    },
    PluginOpenForm {
        plugin: String,
        title: String,
        html: String,
    },
    PluginShowPanel {
        plugin: String,
        view: String,
    },
    PluginRefreshView {
        plugin: String,
        view: String,
    },
    PluginOpenFile {
        path: PathBuf,
        line: Option<u32>,
    },
    PluginStaged(Result<Box<StagedInstall>>),
    HostUi(HostUiRequest),
    /// A plugin asks to run a command line in a terminal.
    PluginTerminal {
        plugin: String,
        command: String,
    },
    /// A plugin posted a notification (`tiny.notify`), checked and keyed by its host.
    PluginNotification(Box<Notification>),
    /// A viewer's text colored in the language the plugins now give it.
    Recolored(PathBuf, crate::editor::files::Recolored),
    /// The plugin of a highlighting offer was written, or could not be.
    HighlightAdded {
        title: String,
        result: std::io::Result<PathBuf>,
    },
    /// Matches a running search found, with the number of that search.
    SearchBatch(u64, Vec<tiny_core::search::Match>),
    SearchDone {
        generation: u64,
        result: Result<tiny_core::search::Summary>,
        took: Duration,
    },
    Log(Result<Vec<Commit>>),
    /// The diff of a commit, to show in a tab.
    Commit {
        hash: String,
        subject: String,
        result: Result<String>,
    },
    /// A language server was started (or could not be) as generation `generation`.
    LspStarted {
        server: super::servers::ServerId,
        generation: u64,
        result: Result<tiny_core::lsp::Server>,
    },
    /// The connection to a running language server ended.
    LspExited {
        server: super::servers::ServerId,
        generation: u64,
    },
    /// All the problems a language server of `generation` now sees in a file, for the
    /// document `version` it names (`None`: it did not say).
    Diagnostics {
        generation: u64,
        path: PathBuf,
        version: Option<i32>,
        diagnostics: Vec<tiny_core::lsp::Diagnostic>,
    },
    Definition(Result<Option<tiny_core::lsp::Location>>),
    /// Language servers above `lsp_max_rss_mb`: generation, name and MiB.
    LspRss(Vec<(u64, String, u64)>),
    /// A language server missed an edit to this file: send it the whole text again.
    LspResync(PathBuf),
    LspSynced {
        generation: u64,
        path: PathBuf,
        revision: u64,
        version: i32,
    },
    LspEvents(u64, tiny_core::lsp::EventInbox),
    LspEditApplied {
        reply: tiny_core::lsp::ServerReply,
        files: usize,
        errors: Vec<String>,
    },
    /// A language server requested `workspace/inlayHint/refresh`.
    LspInlayRefresh(super::servers::ServerId),
    /// An editor's question for its file's language server, or the server's answer.
    Lsp(PathBuf, crate::lsp::Event),
    /// A file read from disk, to show in a tab.
    Opened {
        /// The file that was asked for.
        path: PathBuf,
        result: Result<Opened>,
        /// The line (1-based) to show first.
        line: Option<u32>,
        /// Whether to switch to the new tab.
        activate: bool,
    },
    Branches(Result<Vec<String>>),
    /// Who last changed the caret's line, for the status bar.
    Blame {
        key: super::blame::BlameKey,
        blame: Option<tiny_core::git::LineBlame>,
    },
    Files(Result<Vec<PathBuf>>),
    LastMessage(Result<String>),
    Plugins(Vec<DiscoveredPlugin>, Vec<(PathBuf, String)>),
    /// A file was created, renamed, duplicated or deleted, or could not be.
    FileDone(Result<FileDone>),
    /// A file operation was taken back, or could not be (it then goes back on the journal).
    FileUndone(crate::editor::undo::Op, Result<crate::editor::undo::Undone>),
    /// What the trash holds, newest first, for "File: Restore Deleted…".
    Trash(Vec<crate::editor::undo::Trashed>),
    /// What a delete would remove, for the question that comes before it: the number of
    /// files in a folder, `None` for a file.
    AskDelete {
        path: PathBuf,
        files: Option<usize>,
    },
    /// A tool call of a coding agent, for the UI thread to answer.
    Agent(crate::agent::Request),
    /// A streamed event from the running `ACP` v1 agent child process.
    Acp(u64, tiny_core::agent::acp::AcpEvent),
    /// Imports rewritten after a rename: files written on the worker, and new text for open tabs.
    ImportsRewritten {
        written: usize,
        for_tabs: Vec<(PathBuf, String)>,
    },
    /// What a worker found on disk for the open files that changed or went away.
    DiskSeen(Vec<crate::editor::files::DiskSeen>),
    /// A language server's workspace edit landed in this many files.
    EditsApplied {
        files: usize,
        errors: Vec<String>,
    },
    /// A save after a pause finished writing `revision` of `path`.
    Saved {
        path: PathBuf,
        revision: u64,
        /// The user asked for this save: a failure is always announced.
        explicit: bool,
        /// The file's stamp as the write left it; `None` when a newer save was on disk.
        result: Result<Option<tiny_core::fs::save::Stamp>>,
    },
    /// A Replace All finished writing the files no tab has open.
    Replaced {
        token: std::sync::Arc<std::sync::atomic::AtomicBool>,
        outcome: super::dispatch::replace::Outcome,
    },
    ReplaceCandidate(Box<super::dispatch::replace::Candidate>),
    /// A worker finished an agent changeset's Review or Revert.
    AgentChangeset(Box<crate::agent::revert::ChangesetWork>),
    /// The grouped language-server offer planned for this folder.
    LspPlan(Vec<Plan>),
    /// A file's key has no server: the offer for it, or `None` when there is nothing to offer.
    LspFileOffer {
        key: String,
        offer: Option<Box<Plan>>,
    },
    /// A file's key has a server: chosen in an earlier offer, or found installed (`found` says
    /// where, for the status bar). Start it like an `[lsp]` entry.
    LspChosen {
        key: String,
        command: String,
        found: Option<&'static str>,
    },
    /// Path chosen from an off-thread native OS file/folder dialog.
    PickedPath {
        purpose: super::workspace::PathPurpose,
        path: PathBuf,
    },
    /// Single-window CLI handoff (`tinyeditor -r <path>`).
    HandoffOpen {
        target: Option<PathBuf>,
        trust: bool,
    },
    /// Root folder's initial directory entries loaded off-thread after Frame 1.
    RootTreeLoaded {
        root: PathBuf,
        tree: crate::editor::files::Node,
    },
    /// Subfolder's directory entries loaded off-thread after UI expansion.
    FolderChildrenLoaded {
        folder: PathBuf,
        children: Vec<crate::editor::files::Node>,
    },
    /// Off-thread workspace symbol scan finished (`Cmd/Ctrl+T`).
    SymbolsLoaded {
        generation: u64,
        symbols: Vec<super::symbols::WorkspaceSymbol>,
        meta: super::symbols::SymbolScanMeta,
    },
    /// Off-thread workspace task discovery finished (`Cmd/Ctrl+Shift+B`).
    TasksLoaded(Vec<super::tasks_runner::TaskEntry>),
    /// Off-thread unified file timeline loaded (`View: Show File Timeline`).
    TimelineLoaded {
        path: PathBuf,
        entries: Vec<crate::editor::timeline::TimelineEntry>,
    },
    /// Off-thread `Developer: Open Process Explorer` report ready to show.
    ProcessExplorer(String),
}

/// What a file operation did, with the full paths it made or removed.
pub enum FileDone {
    Created(PathBuf),
    CreatedFolder(PathBuf),
    Renamed {
        from: PathBuf,
        to: PathBuf,
    },
    Duplicated(PathBuf),
    Copied {
        path: PathBuf,
        is_dir: bool,
    },
    BatchImported {
        items: Vec<(PathBuf, bool)>,
    },
    /// Moved into the app's trash, from where Undo brings it back.
    Deleted {
        path: PathBuf,
        trashed: PathBuf,
    },
}

/// What the editor's menu does with the clipboard and the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Cut,
    Copy,
    Paste,
    SelectAll,
}
