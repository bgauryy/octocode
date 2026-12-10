//! Switching workspaces in place (`Active` <-> `Warm` <-> `Cold`).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Instant;

use tiny_core::config::{FolderTerminals, WorkspaceSpec};
use tiny_core::git::{Repo, Status};

use crate::agent::Agent;
use crate::editor::files::Node;
use crate::shell::search_view::SearchState;
use crate::shell::watch::{Poke, watch_repo};

use super::{ParkedWorkspace, WorkspaceAttention};
use crate::app::App;
use crate::app::actions::BottomView;
use crate::app::tabs::{SideView, Tab};

impl App {
    /// Switches this window in place to `target` (`Active` -> `Warm`, `target` -> `Active`).
    pub(crate) fn switch_workspace(&mut self, target: WorkspaceSpec) {
        self.switch_workspace_inner(target, true);
    }

    pub(super) fn switch_workspace_inner(&mut self, target: WorkspaceSpec, record_jump: bool) {
        if target.storage_key() == self.workspace_spec.storage_key() {
            return;
        }
        if record_jump && let Some(cur) = self.current_jump_entry() {
            self.jump_history.record(cur);
        }
        self.overlay = None;
        self.menu = None;
        self.ui_state.excerpts = None;
        self.ui_state.replacement = None;
        self.park_current_workspace();

        if target.is_empty() {
            self.install_welcome_workspace();
            self.rebind_plugins_for_workspace();
            self.update_viewport_title();
            self.ctx.request_repaint();
            return;
        }

        let target_key = target.storage_key();
        if let Some(idx) = self
            .parked_workspaces
            .iter()
            .position(|p| p.spec.storage_key() == target_key)
        {
            let parked = self.parked_workspaces.remove(idx);
            self.install_parked_workspace(parked);
        } else {
            self.open_cold_workspace(target);
        }
        self.rebind_plugins_for_workspace();
        if let Some(store) = &self.store {
            let _ = store.record_recent(&self.workspace_spec);
        }
        self.enforce_warm_budgets();
        self.update_viewport_title();
        self.ctx.request_repaint();
    }

    /// Closes the current folder/workspace and returns the window to `Tab::Welcome`.
    pub(crate) fn close_workspace_to_welcome(&mut self) {
        if !self.workspace_spec.is_empty() {
            self.ui_state.workspace_close = Some(self.workspace_spec.storage_key());
        }
    }

    /// Parks the active workspace into `self.parked_workspaces` if non-empty.
    fn park_current_workspace(&mut self) {
        if self.workspace_spec.is_empty() {
            for tab in &self.tabs {
                if let Tab::Web(web) = tab {
                    web.place(None);
                }
            }
            self.tabs.clear();
            self.active_tab = 0;
            return;
        }
        if self.autosave_on() {
            self.save_all();
        }
        let view_session = self.session();
        self.save_session(false);
        for tab in &mut self.tabs {
            match tab {
                Tab::Web(web) => web.place(None),
                Tab::Editor(ed) => ed.park_caches(),
                _ => {}
            }
        }
        for term in &mut self.terminals {
            term.terminal.set_visible(false);
            term.view.park();
        }
        self.focused.store(false, Ordering::Relaxed);
        self.search.cancel_running();
        self.files = Arc::default();
        self.branches = Vec::new();

        let (fresh_tx, fresh_rx) = channel();
        let fresh_focused = Arc::new(AtomicBool::new(self.was_focused));
        let old_tx = std::mem::replace(&mut self.tx, fresh_tx);
        let old_rx = std::mem::replace(&mut self.rx, fresh_rx);
        let old_focused = std::mem::replace(&mut self.focused, fresh_focused);

        let spec = std::mem::take(&mut self.workspace_spec);
        let key = spec.storage_key();
        self.parked_workspaces
            .retain(|existing| existing.spec.storage_key() != key);

        let parked = ParkedWorkspace {
            pending_opened: Vec::new(),
            restore_split: self.ui_state.restore_split.take(),
            opening_paths: std::mem::take(&mut self.opening_paths),
            restore_order: std::mem::take(&mut self.restore_order),
            restore_active: self.restore_active.take(),
            view_session,
            spec,
            root: std::mem::take(&mut self.root),
            extra_roots: std::mem::take(&mut self.extra_roots),
            repo: self.repo.take(),
            restricted: self.restricted,
            shell_allowed: self.shell_allowed,
            status: std::mem::take(&mut self.status),
            status_seen: self.status_seen,
            changed_marks: std::mem::take(&mut self.changed_marks),
            scm_rows: std::mem::take(&mut self.scm_rows),
            collapsed: self.collapsed,
            commits: std::mem::take(&mut self.commits),
            search: std::mem::take(&mut self.search),
            poller: self.poller.take(),
            focused: old_focused,
            tx: old_tx,
            rx: old_rx,
            saved_session: std::mem::take(&mut self.saved_session),
            restore_editors: std::mem::take(&mut self.restore_editors),
            saved_folder_terminals: std::mem::take(&mut self.saved_folder_terminals),
            session_terminals: std::mem::take(&mut self.session_terminals),
            commit_message: std::mem::take(&mut self.commit_message),
            amend: self.amend,
            selected: self.selected.take(),
            diff: self.diff.take(),
            split: self.split,
            tree: std::mem::replace(&mut self.tree, Node::empty()),
            tree_stale: self.tree_stale,
            tabs: std::mem::take(&mut self.tabs),
            active_tab: self.active_tab,
            files: std::mem::take(&mut self.files),
            branches: std::mem::take(&mut self.branches),
            lsp: std::mem::take(&mut self.lsp),
            diagnostics: std::mem::take(&mut self.diagnostics),
            lsp_diagnostics: std::mem::take(&mut self.lsp_diagnostics),
            plugin_diagnostics: std::mem::take(&mut self.plugin_diagnostics),
            terminals: std::mem::take(&mut self.terminals),
            active_terminal: self.active_terminal,
            next_terminal: self.next_terminal,
            next_terminal_group: self.next_terminal_group,
            show_terminal: self.show_terminal,
            bottom_view: self.bottom_view,
            show_sidebar: self.show_sidebar,
            side_view: self.side_view,
            closed_histories: std::mem::take(&mut self.closed_histories),
            file_journal: std::mem::take(&mut self.file_journal),
            agent: std::mem::take(&mut self.agent),
            debugger: std::mem::take(&mut self.ui_state.debugger),
            lsp_planned: self.lsp_planned,
            highlight_offered: std::mem::take(&mut self.highlight_offered),
            parked_at: Instant::now(),
            attention: WorkspaceAttention::None,
        };
        self.parked_workspaces.push(parked);
    }

    fn install_parked_workspace(&mut self, mut parked: ParkedWorkspace) {
        parked.attention = WorkspaceAttention::None;
        parked.focused.store(self.was_focused, Ordering::Relaxed);
        if let Some(poller) = &parked.poller {
            let _ = poller.send(Poke::Now);
        }
        self.ui_state.restore_split = parked.restore_split;
        self.ui_state.split_tab = parked.view_session.split_tab;
        self.ui_state.split_ratio = parked.view_session.split_ratio;
        self.ui_state.focused_pane = parked.view_session.focused_pane;
        self.workspace_spec = parked.spec;
        self.root = parked.root;
        self.extra_roots = parked.extra_roots;
        self.repo = parked.repo;
        self.restricted = parked.restricted;
        self.shell_allowed = parked.shell_allowed;
        self.status = parked.status;
        self.status_seen = parked.status_seen;
        self.changed_marks = parked.changed_marks;
        self.scm_rows = parked.scm_rows;
        self.collapsed = parked.collapsed;
        self.commits = parked.commits;
        self.search = parked.search;
        self.poller = parked.poller;
        self.focused = parked.focused;
        self.tx = parked.tx;
        self.rx = parked.rx;
        self.saved_session = parked.saved_session;
        self.restore_editors = parked.restore_editors;
        self.saved_folder_terminals = parked.saved_folder_terminals;
        self.session_terminals = parked.session_terminals;
        self.commit_message = parked.commit_message;
        self.amend = parked.amend;
        self.selected = parked.selected;
        self.diff = parked.diff;
        self.split = parked.split;
        self.tree = parked.tree;
        self.tree_stale = parked.tree_stale;
        self.tabs = parked.tabs;
        for tab in &mut self.tabs {
            if let Tab::Editor(ed) = tab {
                ed.unpark_caches();
            }
        }
        self.active_tab = parked.active_tab;
        self.files = parked.files;
        self.branches = parked.branches;
        self.lsp = parked.lsp;
        self.diagnostics = parked.diagnostics;
        self.lsp_diagnostics = parked.lsp_diagnostics;
        self.plugin_diagnostics = parked.plugin_diagnostics;
        self.terminals = parked.terminals;
        self.active_terminal = parked.active_terminal;
        self.next_terminal = parked.next_terminal;
        self.next_terminal_group = parked.next_terminal_group;
        self.show_terminal = parked.show_terminal;
        self.bottom_view = parked.bottom_view;
        self.show_sidebar = parked.show_sidebar;
        self.side_view = parked.side_view;
        self.closed_histories = parked.closed_histories;
        self.file_journal = parked.file_journal;
        self.agent = parked.agent;
        self.ui_state.debugger = parked.debugger;
        self.agent.build_semaphore = Some(Arc::clone(&self.build_semaphore));
        self.lsp_planned = parked.lsp_planned;
        self.highlight_offered = parked.highlight_offered;
        self.opening_paths = parked.opening_paths;
        self.opening = self.opening_paths.len();
        self.restore_order = parked.restore_order;
        self.restore_active = parked.restore_active;
        self.restore_diff = None;
        for msg in parked.pending_opened {
            self.take(msg);
        }
        self.reconcile_lsp();
    }

    pub(crate) fn install_welcome_workspace(&mut self) {
        for tab in &self.tabs {
            if let Tab::Editor(ed) = tab {
                crate::editor::view::release_tab_state(&self.ctx, ed.id, ed.view.widget);
            }
        }
        self.agent.stop_socket();
        self.workspace_spec = WorkspaceSpec::NoWorkspace;
        self.root = PathBuf::new();
        self.extra_roots.clear();
        self.repo = None;
        self.restricted = false;
        self.shell_allowed = false;
        self.status = Status::default();
        self.status_seen = false;
        self.changed_marks.clear();
        self.scm_rows = crate::scm::panel::rows(&Status::default(), [false; 3], 0);
        self.commits.clear();
        self.search = SearchState::default();
        self.poller = None;
        self.tabs = vec![Tab::Welcome];
        self.active_tab = 0;
        self.files = Arc::default();
        self.branches.clear();
        self.lsp = crate::app::servers::Servers::default();
        self.diagnostics.clear();
        self.lsp_diagnostics.clear();
        self.plugin_diagnostics.clear();
        self.terminals.clear();
        self.active_terminal = 0;
        self.show_terminal = false;
        self.show_sidebar = false;
        self.agent = Agent::default();
        self.tree = Node::empty();
    }

    fn open_cold_workspace(&mut self, spec: WorkspaceSpec) {
        let Some(raw_first) = spec.primary_root().map(PathBuf::from) else {
            self.install_welcome_workspace();
            return;
        };
        let first_folder = raw_first.canonicalize().unwrap_or(raw_first);
        let trusted = super::trusted_in(self.store.as_deref(), &first_folder);
        let repo = Repo::discover_as(&first_folder, !trusted).ok();
        let root = match &spec {
            WorkspaceSpec::SingleFolder(_) => repo
                .as_ref()
                .map_or(first_folder.as_path(), Repo::root)
                .to_owned(),
            WorkspaceSpec::MultiRoot { .. } | WorkspaceSpec::NoWorkspace => first_folder,
        };
        let normalized_spec = match spec {
            WorkspaceSpec::SingleFolder(_) => WorkspaceSpec::SingleFolder(root.clone()),
            other => other,
        };
        let (tx, rx) = channel();
        let focused = Arc::new(AtomicBool::new(self.was_focused));
        let poller = repo.clone().map(|r| {
            let (poke, pokes) = channel();
            let (tx_c, ctx_c, foc_c) = (tx.clone(), self.ctx.clone(), Arc::clone(&focused));
            let pause = Arc::clone(&self.refresh_min_secs);
            std::thread::spawn(move || watch_repo(&r, &pokes, &foc_c, &pause, &tx_c, &ctx_c));
            poke
        });

        self.workspace_spec = normalized_spec.clone();
        self.root.clone_from(&root);
        self.repo = repo;
        self.restricted = !trusted;
        self.shell_allowed = false;
        self.status = Status::default();
        self.status_seen = false;
        self.changed_marks = HashSet::new();
        self.scm_rows = crate::scm::panel::rows(&Status::default(), [false; 3], 0);
        self.collapsed = [false; 3];
        self.commits = Vec::new();
        self.search = SearchState::default();
        self.poller = poller;
        self.focused = focused;
        self.tx = tx;
        self.rx = rx;
        self.commit_message.clear();
        self.amend = false;
        self.selected = None;
        self.diff = None;
        self.tree = if self.repo.is_some() {
            Node::root_lazy(&root)
        } else {
            Node::root(&root)
        };
        self.tree_stale = false;
        self.tabs = Vec::new();
        self.active_tab = 0;
        self.files = Arc::default();
        self.branches = Vec::new();
        self.lsp = crate::app::servers::Servers::default();
        self.diagnostics = BTreeMap::new();
        self.lsp_diagnostics = BTreeMap::new();
        self.plugin_diagnostics = BTreeMap::new();
        self.terminals = Vec::new();
        self.active_terminal = 0;
        self.next_terminal = 1;
        self.next_terminal_group = 1;
        self.show_terminal = trusted;
        self.bottom_view = BottomView::Terminal;
        self.show_sidebar = true;
        self.side_view = if self.repo.is_some() {
            SideView::SourceControl
        } else {
            SideView::Files
        };
        self.closed_histories = Vec::new();
        self.file_journal = VecDeque::new();
        self.agent = Agent::default();
        self.lsp_planned = false;
        self.highlight_offered = HashSet::new();
        self.opening = 0;
        self.opening_paths.clear();
        self.restore_order.clear();
        self.saved_folder_terminals = FolderTerminals::default();
        self.restore_diff = None;
        self.restore_active = None;

        self.rebuild_extra_roots();
        self.apply_agent();
        self.restore_cold_checkpoint();

        self.plan_lsp_offers();
    }
}
