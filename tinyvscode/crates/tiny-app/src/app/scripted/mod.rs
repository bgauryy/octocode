//! Scripted runs (`TINYEDITOR_SMOKE`): putting the window in a state and reporting state lines.

mod bench;
mod resource_bench;
mod scroll_bench;
mod steps;

use tiny_core::git::{DiffKind, PatchAction};

use crate::scm::diff::DiffAction;
use crate::shell::overlay::Overlay;

use super::actions::Action;
use super::file_ops::Unsaved;
use super::tabs::{SideView, Tab};
use super::terminals::TerminalDo;
use super::{App, Selected};

/// What a scripted step comes to.
pub(super) enum Scripted {
    /// An action, carried out as a click's would be.
    Act(Action),
    /// It did its work (or said why it could not).
    Done,
    /// No step has this name.
    Unknown,
}

impl App {
    /// Puts the window in the state a scripted run asked for. See [`crate::shell::smoke`].
    pub(super) fn apply_smoke(&mut self) {
        let Some(smoke) = &mut self.smoke else { return };
        let (select, staged, split) = (smoke.select.take(), smoke.staged, smoke.split);
        let (file, overlay, query) = (smoke.file.take(), smoke.overlay.take(), smoke.query.take());
        let (lines, type_text) = (std::mem::take(&mut smoke.lines), smoke.type_text.take());
        let (view, menu) = (smoke.view.take(), smoke.menu.take());
        self.split = split;
        if crate::shell::smoke::gallery_requested() {
            // The page is the picture: it gets the room of the side bar and the terminal.
            self.show_sidebar = false;
            self.show_terminal = false;
        }
        if let Some(spec) = menu {
            self.open_scripted_menu(&spec);
        }
        if let Some(view) = view.as_deref().and_then(SideView::from_id) {
            self.show_sidebar = false;
            self.actions.push(Action::ShowView(view));
            if view == SideView::Search
                && overlay.is_none()
                && let Some(text) = query.clone()
            {
                self.search.query.text = text;
                self.actions.push(Action::Search);
            }
        }
        if let Some(path) = file {
            let raw = path.to_string_lossy();
            let (file_part, line) = crate::editor::files::split_line(&raw);
            match line {
                Some(line) if !self.resolve_workspace_path(&path).exists() => {
                    self.actions.push(Action::OpenFileAt(
                        std::path::PathBuf::from(file_part),
                        line,
                    ));
                }
                _ => self.actions.push(Action::OpenFile(path)),
            }
        }
        if let Some(path) = select {
            let kind = if staged {
                DiffKind::Staged
            } else {
                DiffKind::Unstaged
            };
            let change = self
                .status
                .changes
                .iter()
                .find(|change| change.path == path)
                .cloned();
            match change {
                Some(change) => {
                    self.smoke_lines = lines;
                    self.actions.push(Action::Select(Selected { change, kind }));
                }
                None => self.notify(format!("{} has no changes", path.display()), true),
            }
        }
        if let Some(text) = type_text
            && let Some(tab) = self.terminals.get(self.active_terminal)
        {
            tab.terminal.write(text.into_bytes());
        }
        if let Some(kind) = overlay {
            self.actions.push(Action::Open(kind.clone()));
            self.run_actions();
            self.overlay = Some(Overlay::with_query(kind, query.unwrap_or_default()));
        }
    }

    /// One line for a scripted run's log: the question, overlay, menu, workspace, warm pool,
    /// tabs, terminals, theme and the last notice.
    pub(crate) fn smoke_state(&self) -> String {
        let question = if let Some(unsaved) = &self.unsaved {
            match unsaved {
                Unsaved::Tab(path) => format!("unsaved-tab:{}", path.display()),
                Unsaved::Quit => "unsaved-quit".to_owned(),
            }
        } else if self.confirm_discard.is_some() {
            "discard".to_owned()
        } else if self.confirm_delete.is_some() {
            "delete".to_owned()
        } else if self.confirm_patch.is_some() {
            "patch".to_owned()
        } else if self.ask_stage_all {
            "stage-all".to_owned()
        } else if self.ask_terminal.is_some() {
            "plugin-terminal".to_owned()
        } else if self.confirm_close_terminal.is_some() {
            "close-terminal".to_owned()
        } else {
            "none".to_owned()
        };
        let dirty = self
            .tabs
            .iter()
            .filter(|tab| matches!(tab, Tab::Editor(editor) if editor.dirty))
            .count();
        let disk_changed = self
            .tabs
            .iter()
            .filter(|tab| matches!(tab, Tab::Editor(editor) if editor.disk_changed))
            .count();
        let deleted = self
            .tabs
            .iter()
            .filter(|tab| matches!(tab, Tab::Editor(editor) if editor.deleted))
            .count();
        let right = if self.show_agent_panel
            && (!self.show_plugin_right
                || !self.has_right_plugin_views()
                || self.ui_state.right_panel_focus == crate::app::ui_state::RightPanelFocus::Agent)
        {
            match self.agent.tab {
                crate::agent::AgentTab::Activity => "activity",
                crate::agent::AgentTab::Chat => "acp",
            }
        } else if self.show_plugin_right && self.has_right_plugin_views() {
            "plugin"
        } else {
            "none"
        };
        let active_diff = matches!(self.tabs.get(self.active_tab), Some(Tab::Diff));
        format!(
            "workspace={:?} roots={} warm={} question={question} overlay={:?} menu={} \
             tabs={} dirty={dirty} disk_changed={disk_changed} deleted={deleted} \
             terminals={} matches={} right={right} diff={active_diff} theme={:?} \
             quitting={} notice={:?}",
            self.workspace_spec.display_name(),
            self.workspace_spec.roots().len(),
            self.parked_workspaces.len(),
            self.overlay.as_ref().map(Overlay::kind),
            self.menu.is_some(),
            self.tabs.len(),
            self.terminals.len(),
            self.search.match_count(),
            self.theme.name,
            self.quitting,
            self.notifications.latest_notice(),
        )
    }

    #[expect(
        clippy::print_stderr,
        reason = "a scripted run reports each step on standard error"
    )]
    pub(super) fn smoke_action(&mut self, action: &str) {
        eprintln!("tinyeditor: smoke: before {action}: {}", self.smoke_state());
        let ctx = self.ctx.clone();
        if action.starts_with("scroll:") {
            self.start_scroll_bench();
        }
        if let Some(queued) = self
            .smoke
            .as_mut()
            .and_then(|smoke| smoke.queue_input(&ctx, action))
        {
            if let Err(err) = queued {
                eprintln!("tinyeditor: smoke: FAILED {action}: {err}");
                self.notify(err, true);
            }
            return;
        }
        let (name, argument) = action.split_once(':').unwrap_or((action, ""));
        let scripted = match self.scripted_action(name, argument) {
            Some(scripted) => scripted,
            None if name == "cli-send" => self.scripted_cli_send(argument),
            None if name == "chat-mode" => self.scripted_chat_mode(argument),
            None => self.scripted_step(name, argument),
        };
        match scripted {
            Scripted::Act(action) => self.actions.push(action),
            Scripted::Done => {}
            Scripted::Unknown => {
                eprintln!("tinyeditor: smoke: FAILED unknown action {action}");
                self.notify(format!("unknown scripted action {action}"), true);
            }
        }
    }

    fn scripted_action(&self, name: &str, argument: &str) -> Option<Scripted> {
        let paths = || {
            self.selected
                .iter()
                .map(|selected| selected.change.path.clone())
                .collect()
        };
        Some(Scripted::Act(match name {
            "stage-lines" => Action::Patch(DiffAction::Lines(PatchAction::Stage)),
            "unstage-lines" => Action::Patch(DiffAction::Lines(PatchAction::Unstage)),
            "discard-lines" => Action::Patch(DiffAction::Lines(PatchAction::Discard)),
            "stage-hunk" => Action::Patch(DiffAction::Hunk(
                argument.parse().unwrap_or(0),
                PatchAction::Stage,
            )),
            "new-terminal" => Action::NewTerminal,
            "split-terminal" => Action::SplitTerminal,
            "find-terminal" => Action::Terminal(TerminalDo::Find),
            "open-agent" => Action::OpenAgent,
            "open-cli-chat" => Action::OpenCliChat,
            "open-settings" => Action::OpenSettings,
            "api-settings" => Action::OpenApiSettings,
            "stash" => Action::Stash,
            "pop-stash" => Action::PopStash,
            "preview-markdown" | "preview-html" => Action::PreviewMarkdown,
            "process-explorer" => Action::OpenProcessExplorer,
            "bisect-start" => Action::StartPluginBisect,
            "add-next-occurrence" => Action::AddNextOccurrence,
            "run-tests" => Action::RunTests,
            "problems" => Action::ShowProblems,
            "browser" => Action::OpenBrowser(argument.to_owned()),
            "next-change" => Action::NextChange(true),
            "task" => Action::RunTask(argument.to_owned()),
            "stage-file" => Action::Stage(paths()),
            "unstage-file" => Action::Unstage(paths()),
            "save" => Action::Save,
            "undo" => Action::Undo,
            "undo-file" => Action::UndoFileOperation,
            "redo" => Action::Redo,
            "close-folder" => Action::CloseWorkspace,
            "welcome" => Action::OpenWelcome,
            _ => return None,
        }))
    }
}
