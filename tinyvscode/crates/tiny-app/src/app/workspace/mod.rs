//! In-window `WorkspacePool`, warm `ParkedWorkspace` slots, multi-root helpers,
//! cross-workspace `JumpHistory`, and `--reuse-window` IPC handoff.

pub(crate) mod handoff;
mod multi_root;
mod parked_agent;
mod pool;
mod search;
mod switch;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use tiny_core::config::{FolderTerminals, Session, WorkspaceSpec};
use tiny_core::git::{Commit, Repo, Status};

use crate::agent::Agent;
use crate::editor::files::Node;
use crate::scm::diff::DiffState;
use crate::scm::panel::ScmRow;
use crate::shell::search_view::SearchState;
use crate::shell::watch::Poke;

use super::Selected;
use super::actions::BottomView;
use super::msg::Msg;
use super::tabs::{SideView, Tab};
use super::terminals::TermTab;

pub(crate) fn window_title(spec: &WorkspaceSpec) -> String {
    if spec.is_empty() {
        "tinyeditor".to_owned()
    } else {
        format!("tinyeditor - {}", spec.display_name())
    }
}

/// Maximum jump locations retained for `Go: Back` and `Go: Forward`.
pub(crate) const MAX_JUMP_ENTRIES: usize = 64;

/// Maximum unpinned warm workspaces kept in RAM simultaneously.
pub(crate) const MAX_WARM_WORKSPACES: usize = 8;

/// Secondary folder root in a multi-root workspace (`roots[1..]`).
pub(crate) struct FolderRoot {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) restricted: bool,
    pub(crate) repo: Option<Repo>,
    pub(crate) tree: Node,
}

/// Background event badge surfaced on a parked workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WorkspaceAttention {
    #[default]
    None,
    AgentFinished,
    PermissionNeeded,
}

impl WorkspaceAttention {
    pub(crate) fn badge_label(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::AgentFinished => Some("Agent done"),
            Self::PermissionNeeded => Some("Needs approval"),
        }
    }
}

/// Lightweight snapshot of a parked workspace for Welcome, Recent, and `TopBar` UI.
#[derive(Debug, Clone)]
pub(crate) struct ParkedSummary {
    pub(crate) key: String,
    pub(crate) spec: WorkspaceSpec,
    pub(crate) name: String,
    pub(crate) subtitle: String,
    pub(crate) shells: usize,
    pub(crate) has_lsp: bool,
    pub(crate) agent_busy: bool,
    pub(crate) dirty_tabs: usize,
    pub(crate) attention: WorkspaceAttention,
}

impl ParkedSummary {
    pub(crate) fn status_pill(&self) -> String {
        let mut parts = Vec::new();
        if self.shells > 0 {
            let noun = if self.shells == 1 { "shell" } else { "shells" };
            parts.push(format!("{} {noun}", self.shells));
        }
        if self.has_lsp {
            parts.push("LSP".to_owned());
        }
        if self.agent_busy {
            parts.push("Agent busy".to_owned());
        } else if let Some(attn) = self.attention.badge_label() {
            parts.push(attn.to_owned());
        }
        if self.dirty_tabs > 0 {
            parts.push(format!("{} unsaved", self.dirty_tabs));
        }
        parts.join(" · ")
    }
}

/// What an OS picker or path prompt will do with the chosen path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathPurpose {
    OpenFileOrFolder,
    OpenFolder,
    OpenFolderNewWindow,
    OpenWorkspaceFile,
    AddFolderToWorkspace,
    SaveAs,
    SaveWorkspaceAs,
}

/// Isolated state of a warm background workspace swapped off [`super::App`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors App's per-workspace boolean flags for an exact O(1) swap"
)]
pub(in crate::app) struct ParkedWorkspace {
    pub(in crate::app) spec: WorkspaceSpec,
    pub(in crate::app) root: PathBuf,
    pub(in crate::app) extra_roots: Vec<FolderRoot>,
    pub(in crate::app) repo: Option<Repo>,
    pub(in crate::app) restricted: bool,
    pub(in crate::app) shell_allowed: bool,
    pub(in crate::app) status: Status,
    pub(in crate::app) status_seen: bool,
    pub(in crate::app) changed_marks: HashSet<PathBuf>,
    pub(in crate::app) scm_rows: Vec<ScmRow>,
    pub(in crate::app) collapsed: [bool; 3],
    pub(in crate::app) commits: Vec<Commit>,
    pub(in crate::app) search: SearchState,
    pub(in crate::app) poller: Option<Sender<Poke>>,
    pub(in crate::app) focused: Arc<AtomicBool>,
    pub(in crate::app) tx: Sender<Msg>,
    pub(in crate::app) rx: Receiver<Msg>,
    pub(in crate::app) saved_session: Session,
    pub(in crate::app) saved_folder_terminals: FolderTerminals,
    pub(in crate::app) session_terminals: (Vec<String>, bool),
    pub(in crate::app) commit_message: String,
    pub(in crate::app) amend: bool,
    pub(in crate::app) selected: Option<Selected>,
    pub(in crate::app) diff: Option<DiffState>,
    pub(in crate::app) split: bool,
    pub(in crate::app) tree: Node,
    pub(in crate::app) tree_stale: bool,
    pub(in crate::app) tabs: Vec<Tab>,
    pub(in crate::app) active_tab: usize,
    pub(in crate::app) files: Vec<String>,
    pub(in crate::app) branches: Vec<String>,
    pub(in crate::app) lsp: super::servers::Servers,
    pub(in crate::app) diagnostics: BTreeMap<PathBuf, Arc<Vec<tiny_core::lsp::Diagnostic>>>,
    pub(in crate::app) lsp_diagnostics: BTreeMap<PathBuf, Vec<tiny_core::lsp::Diagnostic>>,
    pub(in crate::app) plugin_diagnostics:
        BTreeMap<(String, PathBuf), Vec<tiny_core::lsp::Diagnostic>>,
    pub(in crate::app) terminals: Vec<TermTab>,
    pub(in crate::app) active_terminal: usize,
    pub(in crate::app) next_terminal: u32,
    pub(in crate::app) next_terminal_group: u64,
    pub(in crate::app) show_terminal: bool,
    pub(in crate::app) bottom_view: BottomView,
    pub(in crate::app) show_sidebar: bool,
    pub(in crate::app) side_view: SideView,
    pub(in crate::app) closed_histories: Vec<(PathBuf, crate::editor::history::History)>,
    pub(in crate::app) file_journal: VecDeque<crate::editor::undo::Op>,
    pub(in crate::app) agent: Agent,
    pub(in crate::app) lsp_planned: bool,
    pub(in crate::app) highlight_offered: HashSet<String>,
    pub(in crate::app) parked_at: Instant,
    pub(in crate::app) attention: WorkspaceAttention,
}

impl ParkedWorkspace {
    pub(crate) fn dirty_tab_count(&self) -> usize {
        self.tabs
            .iter()
            .filter(|tab| matches!(tab, Tab::Editor(ed) if ed.dirty))
            .count()
    }

    pub(crate) fn agent_busy(&self) -> bool {
        self.agent.acp.client.is_some() && self.agent.acp.phase != crate::agent::AcpPhase::Idle
    }

    pub(crate) fn is_pinned_warm(&self) -> bool {
        self.dirty_tab_count() > 0
            || self.agent_busy()
            || self.attention == WorkspaceAttention::PermissionNeeded
    }

    pub(crate) fn has_lsp(&self) -> bool {
        !self.lsp.running.is_empty()
    }

    pub(crate) fn stop_lsp(&mut self) {
        self.lsp = super::servers::Servers::default();
        self.lsp_diagnostics.clear();
        self.diagnostics.clear();
    }

    /// Purges `egui` widget state (`TextEditState` + `ScrollArea`) for all editor tabs in this
    /// workspace when it is evicted or closed from the warm pool.
    pub(crate) fn release_ui_state(&mut self, ctx: &egui::Context) {
        for tab in &self.tabs {
            if let Tab::Editor(ed) = tab {
                crate::editor::view::release_tab_state(ctx, ed.id, ed.view.widget);
            }
        }
    }

    pub(crate) fn kill_shells(&mut self) -> Vec<u64> {
        let mut ids = Vec::with_capacity(self.terminals.len());
        for mut tab in self.terminals.drain(..) {
            ids.push(tab.terminal.daemon_id().unwrap_or(tab.id));
            tab.terminal.mark_kill_on_close();
        }
        self.active_terminal = 0;
        self.show_terminal = false;
        ids
    }

    pub(crate) fn current_folder_terminals(&self) -> FolderTerminals {
        super::terminals::build_folder_terminals(&self.terminals, self.active_terminal)
    }

    /// Saves `FolderTerminals` (with any `daemon_id`s assigned after parking and live `cwd`s)
    /// plus cold scrollback snapshots so warm->cold eviction and window exit never orphan shells.
    pub(crate) fn persist_terminals(&self, store: &tiny_core::config::Store) {
        if self.restricted || self.root.as_os_str().is_empty() {
            return;
        }
        let ft = self.current_folder_terminals();
        let _ = store.save_folder_terminals(&self.root, &ft);
        super::terminals::persist_terminal_snapshots(&self.terminals, store);
    }

    /// As [`Self::persist_terminals`], for a workspace evicted while the window is in use.
    /// The scrollback is taken here; compressing it and the store's commits (one per
    /// terminal, each waiting for the disk) run on a thread of their own, so an eviction
    /// does not hold up a frame.
    pub(crate) fn persist_terminals_off_thread(&self, store: &Arc<tiny_core::config::Store>) {
        if self.restricted || self.root.as_os_str().is_empty() {
            return;
        }
        let ft = self.current_folder_terminals();
        let texts = super::terminals::scrollback_texts(&self.terminals);
        let (store, root) = (Arc::clone(store), self.root.clone());
        std::thread::spawn(move || {
            let _ = store.save_folder_terminals(&root, &ft);
            super::terminals::save_scrollback_texts(texts, &store);
        });
    }

    pub(crate) fn summary(&self) -> ParkedSummary {
        ParkedSummary {
            key: self.spec.storage_key(),
            spec: self.spec.clone(),
            name: self.spec.display_name(),
            subtitle: self.spec.subtitle(),
            shells: self.terminals.len(),
            has_lsp: self.has_lsp(),
            agent_busy: self.agent_busy(),
            dirty_tabs: self.dirty_tab_count(),
            attention: self.attention,
        }
    }
}

/// One editor location in cross-workspace navigation history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JumpEntry {
    pub(crate) spec: WorkspaceSpec,
    pub(crate) path: PathBuf,
    pub(crate) line: u32,
}

///Bounded back/forward stack across files and workspaces.
#[derive(Debug, Default)]
pub(crate) struct JumpHistory {
    back: VecDeque<JumpEntry>,
    forward: Vec<JumpEntry>,
}

impl JumpHistory {
    pub(crate) fn record(&mut self, entry: JumpEntry) {
        if self.back.back() == Some(&entry) {
            return;
        }
        self.back.push_back(entry);
        while self.back.len() > MAX_JUMP_ENTRIES {
            self.back.pop_front();
        }
        self.forward.clear();
    }

    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub(crate) fn step_back(&mut self, current: Option<JumpEntry>) -> Option<JumpEntry> {
        let target = self.back.pop_back()?;
        if let Some(cur) = current
            && cur != target
        {
            self.forward.push(cur);
        }
        Some(target)
    }

    pub(crate) fn step_forward(&mut self, current: Option<JumpEntry>) -> Option<JumpEntry> {
        let target = self.forward.pop()?;
        if let Some(cur) = current
            && cur != target
        {
            self.back.push_back(cur);
            while self.back.len() > MAX_JUMP_ENTRIES {
                self.back.pop_front();
            }
        }
        Some(target)
    }
}

/// Whether `store` records `folder` as trusted; no store trusts nothing.
pub(crate) fn trusted_in(
    store: Option<&tiny_core::config::Store>,
    folder: &std::path::Path,
) -> bool {
    store.is_some_and(|store| store.is_trusted(folder).unwrap_or(false))
}
