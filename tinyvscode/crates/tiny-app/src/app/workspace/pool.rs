//! Warm workspace pool maintenance (`workspace_warm_lsp` LRU, idle LSP TTL, background
//! event/terminal polling) and cross-workspace `JumpHistory` navigation on [`App`].

use std::time::Duration;

use tiny_agent::acp::AcpEvent;

use super::{JumpEntry, MAX_WARM_WORKSPACES, ParkedSummary, ParkedWorkspace, WorkspaceAttention};
use crate::agent::AcpPhase;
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

    /// Captures the active editor's current `(WorkspaceSpec, PathBuf, line)` for `JumpHistory`.
    pub(crate) fn current_jump_entry(&self) -> Option<JumpEntry> {
        if self.workspace_spec.is_empty() {
            return None;
        }
        let Tab::Editor(editor) = self.tabs.get(self.active_tab)? else {
            return None;
        };
        let line = editor.cursor.map_or(1, |char_idx| {
            let prefix: String = editor.text.chars().take(char_idx).collect();
            u32::try_from(prefix.bytes().filter(|&b| b == b'\n').count() + 1).unwrap_or(1)
        });
        Some(JumpEntry {
            spec: self.workspace_spec.clone(),
            path: editor.path.clone(),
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
            evicted.stop_lsp();
        }
    }

    /// Drains background messages and PTY events for all parked workspaces without cross-talk.
    pub(crate) fn poll_parked_workspaces(&mut self) {
        let mut notices: Vec<String> = Vec::new();
        let mut forwarded: Vec<Msg> = Vec::new();
        for parked in &mut self.parked_workspaces {
            while let Ok(msg) = parked.rx.try_recv() {
                match msg {
                    Msg::Acp(ev) => match ev {
                        AcpEvent::TurnFinished { .. } => {
                            parked.agent.acp.phase = AcpPhase::Idle;
                            parked.attention = WorkspaceAttention::AgentFinished;
                            notices.push(format!(
                                "[{}] Coding agent finished",
                                parked.spec.display_name()
                            ));
                        }
                        AcpEvent::PermissionRequest { .. } => {
                            parked.attention = WorkspaceAttention::PermissionNeeded;
                            notices.push(format!(
                                "[{}] Coding agent needs permission",
                                parked.spec.display_name()
                            ));
                        }
                        AcpEvent::Exited(_) | AcpEvent::Error(_) => {
                            parked.agent.acp.phase = AcpPhase::Idle;
                        }
                        _ => {}
                    },
                    win_msg @ (Msg::HandoffOpen { .. }
                    | Msg::PickedPath { .. }
                    | Msg::PluginWork { .. }
                    | Msg::PluginHost { .. }
                    | Msg::PluginActivated { .. }
                    | Msg::PluginUpdated(_)
                    | Msg::PluginStaged(_)
                    | Msg::Plugins(..)) => forwarded.push(win_msg),
                    _ => {}
                }
            }
            for idx in (0..parked.terminals.len()).rev() {
                let tab = &mut parked.terminals[idx];
                tab.terminal.set_visible(false);
                tab.terminal.pump(&self.theme.terminal);
                if tab.terminal.exited() {
                    parked.terminals.remove(idx);
                }
            }
        }
        for msg in forwarded {
            self.take(msg);
        }
        for text in notices {
            self.notify(text, false);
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
        if let Some(p) = self
            .parked_workspaces
            .iter_mut()
            .find(|p| p.spec.storage_key() == key)
        {
            p.kill_shells();
        }
    }

    pub(crate) fn close_parked_workspace(&mut self, key: &str) {
        if let Some(idx) = self
            .parked_workspaces
            .iter()
            .position(|p| p.spec.storage_key() == key)
        {
            let mut removed = self.parked_workspaces.remove(idx);
            removed.stop_lsp();
            removed.kill_shells();
        }
    }
}
