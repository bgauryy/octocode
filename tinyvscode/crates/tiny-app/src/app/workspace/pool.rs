//! Warm workspace pool maintenance (`workspace_warm_lsp` LRU, idle LSP TTL, background
//! event/terminal polling) and cross-workspace `JumpHistory` navigation on [`App`].

use std::sync::Arc;
use std::time::Duration;

use tiny_core::agent::acp::AcpEvent;

use super::{JumpEntry, MAX_WARM_WORKSPACES, ParkedSummary, ParkedWorkspace, WorkspaceAttention};
use crate::app::App;
use crate::app::msg::Msg;
use crate::app::tabs::Tab;

impl App {
    /// Number of currently parked (`Warm`) workspaces in this window.
    pub(crate) fn parked_count(&self) -> usize {
        self.parked_workspaces.len()
    }

    /// Summaries of all currently parked (`Warm`) workspaces, most recently parked first.
    pub(crate) fn parked_summaries(&self) -> Vec<ParkedSummary> {
        self.parked_workspaces
            .iter()
            .rev()
            .map(ParkedWorkspace::summary)
            .collect()
    }

    /// Summary of a specific workspace key if it is currently warm in this window.
    pub(crate) fn parked_summary_for(&self, key: &str) -> Option<ParkedSummary> {
        self.parked_workspaces
            .iter()
            .find(|p| p.spec.storage_key() == key)
            .map(ParkedWorkspace::summary)
    }

    /// Captures the focused text/viewer tab's `(WorkspaceSpec, PathBuf, line)` for `JumpHistory`.
    pub(crate) fn current_jump_entry(&self) -> Option<JumpEntry> {
        if self.workspace_spec.is_empty() {
            return None;
        }
        let (path, line) = match self.tabs.get(self.focused_tab_index())? {
            Tab::Editor(editor) => {
                let line = editor
                    .cursor
                    .map_or(1, |char_idx| editor.buf.char_to_line(char_idx));
                (editor.path.clone(), line)
            }
            Tab::Viewer(viewer) => {
                let line = viewer
                    .selected_range()
                    .and_then(|r| u32::try_from(*r.start() + 1).ok())
                    .or(viewer.scroll_to_line)
                    .unwrap_or(1);
                (viewer.path.clone(), line)
            }
            _ => return None,
        };
        Some(JumpEntry {
            spec: self.workspace_spec.clone(),
            path,
            line,
        })
    }

    pub(crate) fn jump_back(&mut self) {
        let cur = self.current_jump_entry();
        if let Some(target) = self.jump_history.step_back(cur) {
            self.apply_jump(target);
        }
    }

    pub(crate) fn jump_forward(&mut self) {
        let cur = self.current_jump_entry();
        if let Some(target) = self.jump_history.step_forward(cur) {
            self.apply_jump(target);
        }
    }

    fn apply_jump(&mut self, entry: JumpEntry) {
        if entry.spec.storage_key() != self.workspace_spec.storage_key() {
            self.switch_workspace_inner(entry.spec, false);
        }
        self.open_file_at(&entry.path, Some(entry.line), true);
    }

    /// Enforces `workspace_warm_lsp` LRU, idle LSP TTL, and total warm slot cap.
    pub(crate) fn enforce_warm_budgets(&mut self) {
        let idle_limit = Duration::from_secs(self.config.workspace_lsp_idle_secs);
        let max_lsp = self.config.workspace_warm_lsp;
        let mut kept_lsp = 0usize;
        for parked in self.parked_workspaces.iter_mut().rev() {
            if !parked.has_lsp() {
                continue;
            }
            if parked.parked_at.elapsed() >= idle_limit || kept_lsp >= max_lsp {
                parked.stop_lsp();
            } else {
                kept_lsp += 1;
            }
        }
        while self.parked_workspaces.len() > MAX_WARM_WORKSPACES {
            let Some(evict_idx) = self
                .parked_workspaces
                .iter()
                .position(|p| !p.is_pinned_warm())
            else {
                break;
            };
            let mut evicted = self.parked_workspaces.remove(evict_idx);
            if let Some(store) = &self.store {
                evicted.persist_terminals_off_thread(store);
            }
            evicted.release_ui_state(&self.ctx);
            evicted.agent.stop_socket();
            evicted.stop_lsp();
        }
    }

    /// Saves `FolderTerminals` and cold snapshots for every warm parked workspace before exit.
    pub(crate) fn persist_parked_workspaces(&self) {
        let Some(store) = &self.store else {
            return;
        };
        for parked in &self.parked_workspaces {
            parked.persist_terminals(store);
        }
    }

    /// Drains background messages and PTY events for all parked workspaces without cross-talk.
    #[cfg(test)]
    pub(crate) fn poll_parked_workspaces(&mut self) {
        for idx in 0..self.parked_workspaces.len() {
            let _ = self.poll_parked_workspace_slice(idx, usize::MAX);
        }
        self.pump_parked_terminals();
    }

    /// Drains up to `limit` queued messages from `parked_workspaces[index]`, returning
    /// `(processed_count, hit_limit)`.
    pub(crate) fn poll_parked_workspace_slice(
        &mut self,
        index: usize,
        limit: usize,
    ) -> (usize, bool) {
        if index >= self.parked_workspaces.len() || limit == 0 {
            return (0, false);
        }
        let mut notices: Vec<String> = Vec::new();
        let mut forwarded: Vec<Msg> = Vec::new();
        let mut deferred_plugin_tools: Vec<crate::host::worker::ToolCall> = Vec::new();
        let catalog = self.lsp_offers.catalog();
        let mut count = 0usize;
        let mut hit_limit = false;
        {
            let parked = &mut self.parked_workspaces[index];
            while count < limit {
                let Ok(msg) = parked.rx.try_recv() else {
                    break;
                };
                count += 1;
                match msg {
                    Msg::Agent(req) => {
                        let mut env = super::parked_agent::ParkedAgentEnv {
                            home: &self.home,
                            config_lsp: &self.config.lsp,
                            catalog: &catalog,
                            notifications: &mut self.notifications,
                            active_waiting: &mut self.agent.waiting,
                            next_notify_seq: &mut self.agent.next,
                            notices: &mut notices,
                            deferred_plugin_tools: &mut deferred_plugin_tools,
                        };
                        super::parked_agent::handle_parked(&mut env, parked, req);
                    }
                    Msg::Diagnostics {
                        generation,
                        path,
                        version,
                        diagnostics,
                    } => {
                        let incoming = crate::app::servers::Applied {
                            generation,
                            version,
                        };
                        if parked.lsp.is_current(generation) && parked.lsp.is_newer(&path, incoming)
                        {
                            parked.lsp.applied.insert(path.clone(), incoming);
                            if diagnostics.is_empty() {
                                parked.lsp_diagnostics.remove(&path);
                                parked.diagnostics.remove(&path);
                            } else {
                                parked
                                    .lsp_diagnostics
                                    .insert(path.clone(), diagnostics.clone());
                                parked.diagnostics.insert(path, Arc::new(diagnostics));
                            }
                        }
                    }
                    Msg::Status(Ok(status)) => {
                        parked.scm_rows = crate::scm::panel::rows(&status, parked.collapsed, 0);
                        parked.status = status;
                        parked.status_seen = true;
                    }
                    Msg::Acp(generation, ev) => {
                        parked.note_agent_event(generation, ev, &mut notices);
                    }
                    win_msg @ (Msg::HandoffOpen { .. }
                    | Msg::PickedPath { .. }
                    | Msg::PluginUpdated(_)
                    | Msg::PluginStaged(_)
                    | Msg::Plugins(..)) => forwarded.push(win_msg),
                    _ => {}
                }
            }
            if count == limit {
                hit_limit = true;
            }
        }
        for msg in forwarded {
            self.take(msg);
        }
        for call in deferred_plugin_tools {
            let _ = call.accepted.send(Err(anyhow::anyhow!(
                "plugin MCP tools run against the active workspace; switch the window to this workspace first"
            )));
        }
        for text in notices {
            self.notify(text, false);
        }
        (count, hit_limit)
    }

    pub(crate) fn pump_parked_terminals(&mut self) {
        let mut dead_ids = Vec::new();
        let palette = crate::terminal::ansi_palette(&self.theme.terminal);
        for parked in &mut self.parked_workspaces {
            for idx in (0..parked.terminals.len()).rev() {
                let tab = &mut parked.terminals[idx];
                tab.terminal.set_visible(false);
                if !tab.terminal.pump(&palette) && !tab.terminal.exited() {
                    continue;
                }
                let next_title = tab
                    .terminal
                    .smart_title(tab.custom_title.as_deref(), &tab.fallback_title);
                if tab.title != next_title {
                    tab.title = next_title;
                }
                if tab.terminal.exited() {
                    let was_active = parked.active_terminal == idx;
                    let removed = parked.terminals.remove(idx);
                    let closed_group = removed.group_id;
                    dead_ids.push(removed.terminal.daemon_id().unwrap_or(removed.id));
                    if parked.terminals.is_empty() {
                        parked.active_terminal = 0;
                        parked.show_terminal = false;
                    } else if was_active {
                        let left = idx.checked_sub(1).filter(|&i| {
                            parked
                                .terminals
                                .get(i)
                                .is_some_and(|t| t.group_id == closed_group)
                        });
                        let right = (idx < parked.terminals.len())
                            .then_some(idx)
                            .filter(|&i| parked.terminals[i].group_id == closed_group);
                        parked.active_terminal = left
                            .or(right)
                            .or_else(|| {
                                parked
                                    .terminals
                                    .iter()
                                    .position(|t| t.group_id == closed_group)
                            })
                            .unwrap_or_else(|| idx.min(parked.terminals.len() - 1));
                    } else if parked.active_terminal > idx {
                        parked.active_terminal -= 1;
                    }
                }
            }
        }
        if !dead_ids.is_empty()
            && let Some(store) = self.store.clone()
        {
            self.spawn(move || {
                for id in dead_ids {
                    let _ = store.remove_terminal_snapshot(id);
                }
                Msg::Quiet(Ok(()))
            });
        }
    }

    pub(crate) fn stop_parked_lsp(&mut self, key: &str) {
        if let Some(p) = self
            .parked_workspaces
            .iter_mut()
            .find(|p| p.spec.storage_key() == key)
        {
            p.stop_lsp();
        }
    }

    pub(crate) fn kill_parked_shells(&mut self, key: &str) {
        let mut cleanup = None;
        if let Some(p) = self
            .parked_workspaces
            .iter_mut()
            .find(|p| p.spec.storage_key() == key)
        {
            let ids = p.kill_shells();
            if let Some(store) = &self.store {
                p.persist_terminals(store);
                cleanup = Some((Arc::clone(store), ids));
            }
        }
        if let Some((store, ids)) = cleanup {
            self.spawn(move || {
                for id in ids {
                    let _ = store.remove_terminal_snapshot(id);
                }
                Msg::Quiet(Ok(()))
            });
        }
    }

    pub(crate) fn close_parked_workspace(&mut self, key: &str) {
        if let Some(idx) = self
            .parked_workspaces
            .iter()
            .position(|p| p.spec.storage_key() == key)
        {
            let mut removed = self.parked_workspaces.remove(idx);
            removed.release_ui_state(&self.ctx);
            removed.agent.stop_socket();
            removed.stop_lsp();
            let ids = removed.kill_shells();
            if let Some(store) = &self.store {
                removed.persist_terminals(store);
                let store_bg = Arc::clone(store);
                self.spawn(move || {
                    for id in ids {
                        let _ = store_bg.remove_terminal_snapshot(id);
                    }
                    Msg::Quiet(Ok(()))
                });
            }
        }
    }
}

impl ParkedWorkspace {
    fn note_agent_event(&mut self, generation: u64, event: AcpEvent, notices: &mut Vec<String>) {
        let Some(session) = self
            .agent
            .connections
            .session_for(&mut self.agent.acp, generation)
        else {
            return;
        };
        let notice = match &event {
            AcpEvent::TurnFinished { .. } => {
                Some((WorkspaceAttention::AgentFinished, "Coding agent finished"))
            }
            AcpEvent::PermissionRequest { kind, .. } => Some((
                WorkspaceAttention::PermissionNeeded,
                match kind {
                    tiny_core::agent::acp::PromptKind::Question => "Coding agent asked a question",
                    tiny_core::agent::acp::PromptKind::Permission => {
                        "Coding agent needs permission"
                    }
                },
            )),
            _ => None,
        };
        if let Some((attention, message)) = notice {
            self.attention = attention;
            notices.push(format!("[{}] {message}", self.spec.display_name()));
        }
        session.push_pending_event(event);
    }
}
