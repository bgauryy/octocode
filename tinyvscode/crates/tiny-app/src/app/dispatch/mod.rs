//! Carrying out the [`Action`]s of a frame, after the UI is drawn.

pub(in crate::app) mod dnd_actions;
mod format;
pub(in crate::app) mod lean_actions;
pub(in crate::app) mod replace;
pub(in crate::app) mod ux_actions;
mod workspace_actions;
mod workspace_edits;

use std::collections::VecDeque;
use std::path::Path;

use tiny_core::git::{Repo, SyncVerb};

use crate::app::themes::{FOLLOW_SETTINGS, Themes};
use crate::shell::overlay::{NameFor, Overlay, OverlayKind};
use crate::shell::web::WebTab;

use super::actions::{Action, BottomView};
use super::file_ops::reveal_in_file_manager;
use super::msg::Msg;
use super::tabs::{SideView, Tab};
use super::{App, Selected};

impl App {
    pub(crate) fn run_actions(&mut self) {
        let mut queue: VecDeque<Action> = std::mem::take(&mut self.actions).into();
        while let Some(action) = queue.pop_front() {
            if self.autosave_on()
                && matches!(
                    action,
                    Action::Named(..)
                        | Action::MoveEntry { .. }
                        | Action::CopyEntry { .. }
                        | Action::Duplicate(_)
                        | Action::ConfirmDelete(_)
                        | Action::Delete(_)
                )
            {
                self.save_all();
            }
            self.run_action(action, &mut queue);
        }
        self.activate_restored();
    }

    fn run_action(&mut self, action: Action, queue: &mut VecDeque<Action>) {
        match action {
            Action::Select(selected) => self.select_change(selected),
            Action::Stage(paths) => self.mutate("", move |repo| repo.stage(&paths)),
            Action::Unstage(paths) => self.mutate("", move |repo| repo.unstage(&paths)),
            Action::StageAll => self.mutate("", Repo::stage_all),
            Action::UnstageAll => self.mutate("", Repo::unstage_all),
            Action::ConfirmDiscard(changes) => self.confirm_discard = Some(changes),
            Action::Discard(changes) => {
                self.mutate("Changes discarded", move |repo| repo.discard(&changes));
            }
            Action::Patch(action) => self.patch(action),
            Action::Commit => self.commit(),
            Action::Sync(verb) => self.sync(verb),
            Action::Stash => self.mutate("Changes stashed", |repo| repo.stash("")),
            Action::PopStash => self.mutate("Stash applied", |repo| repo.pop_stash(0)),
            Action::Checkout(branch) => {
                self.with_repo(move |repo| {
                    let result = repo.checkout(&branch);
                    Msg::BranchSwitched {
                        branch,
                        notice: "Branch switched",
                        result,
                    }
                });
            }
            Action::CreateBranch(name) => {
                self.with_repo(move |repo| {
                    let result = repo.create_branch(&name);
                    Msg::BranchSwitched {
                        branch: name,
                        notice: "Branch created",
                        result,
                    }
                });
            }
            Action::OpenFile(path) => self.open_file_at(&path, None, true),
            Action::OpenFileAt(path, line) => self.open_file_at(&path, Some(line), true),
            Action::OpenAsText(path) => self.open_text(&path, None, true),
            Action::ShowCommit { hash, subject } => self.show_commit(hash, subject),
            Action::PreviewMarkdown => self.preview_tab(self.active_tab),
            Action::PreviewFile(path) => self.preview_file(&path),
            Action::GoToDefinition => self.go_to_definition(),
            Action::RestartLanguageServer => self.restart_lsp(),
            Action::TriggerSuggest => self.trigger_suggest(),
            Action::ShowProblems => self.show_problems(),
            Action::OpenExcerptSource(path, line) => self.open_file_at(&path, Some(line), false),
            Action::ShowDebugger => self.open_debug_sidebar(),
            Action::DebugStartContinue => self.debug_start_or_continue(),
            Action::DebugControl(command) => self.debug_control(command),
            Action::DebugToggleBreakpoint => self.debug_toggle_breakpoint(),
            Action::DebugBreakpointAt(path, line) => self.debug_breakpoint_at(&path, line),
            Action::ShowDebugConsole => self.open_debug_console(),
            Action::OpenBrowser(address) => self.open_browser(&address),
            Action::OpenSettings => self.open_settings(None),
            Action::OpenSettingsToml => self.open_settings_toml(),
            Action::OpenKeyboardShortcuts => self.open_keyboard_shortcuts(),
            Action::ProfileSettings(id) => self.open_settings(Some(id)),
            Action::ConnectSavedProfile {
                id,
                revision,
                login,
            } => self.connect_saved_profile(id, &revision, login),
            Action::Save => self.save_asked(self.active_tab),
            Action::Undo => self.undo(false),
            Action::Redo => self.undo(true),
            Action::OnDisk(path, choice) => self.on_disk(&path, choice),
            Action::UndoFileOperation => self.undo_file_operation(),
            Action::RestoreDeleted(item) => self.restore_deleted(item),
            Action::CloseTab => {
                if self.active_tab < self.tabs.len() {
                    self.ask_close_tab(self.active_tab);
                }
            }
            Action::CycleTab(forward) => self.cycle_tab(forward),
            Action::FocusSearch => {
                self.show_sidebar = true;
                self.side_view = SideView::Search;
                self.search.focus = true;
            }
            Action::Zoom(steps) => self.zoom(steps),
            Action::RunPlugin {
                plugin,
                command,
                title,
            } => self.run_plugin(plugin, command, title),
            Action::RunTask(name) => self.run_named_task(&name),
            Action::NextChange(forward) => self.next_change(forward),
            Action::Search => self.start_workspace_search(),
            Action::ToggleGroup(group) => {
                self.collapsed[group.index()] ^= true;
                self.rebuild_rows();
            }
            Action::CopyText(text) => {
                self.notify(format!("Copied {text}"), false);
                self.ctx.copy_text(text);
            }
            Action::Open(kind) => self.open_overlay(kind),
            Action::ShowView(view) => self.show_view(view),
            other => self.run_view_action(other, queue),
        }
    }

    fn run_view_action(&mut self, action: Action, queue: &mut VecDeque<Action>) {
        match action {
            Action::NewTerminal => self.new_terminal_tab(),
            Action::SplitTerminal => self.split_terminal(self.active_terminal),
            Action::RenameTerminal => self.rename_terminal(),
            Action::CloseTerminal => self.close_terminal(self.active_terminal),
            Action::ToggleTerminal => self.toggle_terminal(),
            Action::ToggleMaximizeTerminal => self.toggle_maximize_terminal(),
            Action::ToggleTerminalList => self.show_terminal_list = !self.show_terminal_list,
            Action::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
            Action::OpenCliChat => self.open_cli_chat(),
            Action::OpenApiSettings => self.open_api_settings(),
            Action::OpenAgent => {
                self.agent.cli_chat.open = false;
                self.open_agent();
            }
            Action::AttachEditorContext => self.attach_editor_context(),
            Action::OpenChatEditor => self.place_chat_in_editor(),
            Action::MoveChatToPanel => self.place_chat_in_panel(),
            Action::ToggleAgentPanel => self.toggle_right_panel(),
            Action::Refresh => self.refresh(),
            Action::Trust(folder) => self.trust(&folder),
            Action::ChooseTheme(name) => self.choose_theme(name),
            Action::NewFile(dir) => self.ask_name(NameFor::NewFile(dir)),
            Action::NewFolder(dir) => self.ask_name(NameFor::NewFolder(dir)),
            Action::Rename(path) => self.ask_name(NameFor::Rename(path)),
            Action::Named(what, name) => self.apply_name(what, &name),
            Action::Duplicate(path) => self.duplicate(&path),
            Action::ConfirmDelete(path) => self.ask_delete(path),
            Action::Delete(path) => self.delete(&path),
            Action::OnActive(command) => queue.extend(self.on_active(command)),
            Action::Reveal(path) => self.reveal(&path),
            Action::RevealInTree(path) => self.reveal_in_tree(&path),
            Action::OpenExternally(path) => self.open_externally(&path),
            Action::OpenInTerminal(dir) => self.open_in_terminal(&dir),
            Action::CloseTabAt(index) => self.ask_close_tab(index),
            Action::CloseOtherTabs(keep) => self.close_tabs(|index| index != keep, Some(keep)),
            Action::CloseTabsToRight(keep) => self.close_tabs_to_right(keep),
            Action::CloseAllTabs => self.close_tabs(|_| true, None),
            Action::SearchFor(text) => self.search_for(text),
            Action::Clipboard(clip) => self.editor_clipboard(clip),
            Action::Terminal(what) => self.terminal_do(what),
            Action::ConfirmPatch(action) => self.confirm_patch = Some(action),
            Action::RunPluginItem {
                plugin,
                command,
                title,
                call,
            } => self.run_plugin_item(plugin, command, title, call),
            action @ (Action::PluginUiEvent { .. }
            | Action::PluginShowView { .. }
            | Action::PluginOpenForm { .. }
            | Action::PluginSetEnabled { .. }
            | Action::PluginReload(_)
            | Action::PluginUninstall { .. }
            | Action::PluginInstall { .. }) => self.run_plugin_ui_action(action),
            other => self.run_workspace_action(other),
        }
    }

    fn select_change(&mut self, selected: Selected) {
        self.changed_marks.remove(&selected.change.path);
        if self.selected.as_ref() != Some(&selected) {
            self.diff = None;
            self.selected = Some(selected);
            self.load_diff();
            self.watch_selected();
        }
        match self.tabs.iter().position(|tab| matches!(tab, Tab::Diff)) {
            Some(index) => self.active_tab = index,
            None => self.open_tab(Tab::Diff),
        }
    }

    fn sync(&mut self, verb: SyncVerb) {
        self.notify(format!("{verb:?}…"), false);
        self.with_repo(move |repo| {
            Msg::Done(repo.sync(verb).map(|out| {
                if out.is_empty() {
                    format!("{verb:?} done")
                } else {
                    out
                }
            }))
        });
    }

    fn show_commit(&mut self, hash: String, subject: String) {
        let open = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, Tab::Commit(view) if view.hash == hash));
        match open {
            Some(index) => self.active_tab = index,
            None => self.with_repo(move |repo| {
                let result = repo.show(&hash);
                Msg::Commit {
                    hash,
                    subject,
                    result,
                }
            }),
        }
    }

    fn trigger_suggest(&mut self) {
        if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab)
            && editor
                .view
                .widget
                .is_some_and(|id| self.ctx.memory(|memory| memory.has_focus(id)))
        {
            editor.view.lsp.trigger_suggest();
            self.ctx.request_repaint();
        }
    }

    fn open_browser(&mut self, address: &str) {
        if crate::shell::web::EMBEDDED {
            self.open_tab(Tab::Web(WebTab::browser(address)));
        } else {
            self.notify("This build has no embedded web view", true);
        }
    }

    fn cycle_tab(&mut self, forward: bool) {
        let count = self.tabs.len();
        if count > 1 {
            let step = if forward { 1 } else { count - 1 };
            self.active_tab = (self.active_tab + step) % count;
        }
    }

    fn open_overlay(&mut self, kind: OverlayKind) {
        match &kind {
            OverlayKind::Files if self.workspace_spec.is_empty() => {
                return self.replace_overlay(Overlay::new(OverlayKind::Recent));
            }
            OverlayKind::Files => self.request_workspace_files(),
            OverlayKind::Branches => self.with_repo(|repo| Msg::Branches(repo.branches())),
            OverlayKind::Themes => {
                self.picker_themes = Themes::all(&self.home.join("themes"));
                self.theme_list = std::iter::once(FOLLOW_SETTINGS)
                    .chain(self.picker_themes.iter().map(|theme| theme.name.as_str()))
                    .map(str::to_owned)
                    .collect();
            }
            OverlayKind::Deleted => {
                let trash = self.trash_dir();
                self.spawn(move || Msg::Trash(crate::editor::undo::list_trash(&trash)));
            }
            OverlayKind::Commands
            | OverlayKind::Prompt(_)
            | OverlayKind::Recent
            | OverlayKind::OpenPath(_)
            | OverlayKind::Symbols
            | OverlayKind::FileSymbols
            | OverlayKind::GotoLine
            | OverlayKind::References(_)
            | OverlayKind::Locations { .. }
            | OverlayKind::CodeActions(_)
            | OverlayKind::Tasks
            | OverlayKind::Timeline
            | OverlayKind::Profiles => {}
        }
        if kind == OverlayKind::GotoLine {
            return self.replace_overlay(Overlay::with_query(OverlayKind::GotoLine, ":".into()));
        }
        self.replace_overlay(Overlay::new(kind));
    }

    fn new_terminal_tab(&mut self) {
        self.bottom_view = BottomView::Terminal;
        self.new_terminal(None, None);
    }

    fn refresh(&mut self) {
        self.refresh_status();
        self.tree.refresh();
        for extra in &mut self.extra_roots {
            extra.tree.refresh();
        }
        self.check_disk();
    }

    fn reveal(&mut self, path: &Path) {
        if let Err(err) = reveal_in_file_manager(path) {
            self.notify(format!("could not show {}: {err}", path.display()), true);
        }
    }

    fn open_externally(&mut self, path: &Path) {
        if let Err(err) = crate::shell::web::open_externally(&path.to_string_lossy()) {
            self.notify(format!("could not open {}: {err}", path.display()), true);
        }
    }

    fn open_in_terminal(&mut self, dir: &Path) {
        let is_restricted = self.owning_root(dir).map_or(self.restricted, |(_, r)| r);
        if is_restricted {
            self.notify("Trust this folder to open a terminal in it", true);
        } else {
            self.new_terminal_in(dir, None, None);
        }
    }

    fn close_tabs_to_right(&mut self, keep: usize) {
        self.close_tabs(|index| index > keep, Some(self.active_tab.min(keep)));
    }

    pub(in crate::app) fn search_for(&mut self, text: String) {
        self.show_sidebar = true;
        self.side_view = SideView::Search;
        self.search.query.text = text;
        self.start_workspace_search();
    }

    fn reveal_in_tree(&mut self, path: &Path) {
        self.show_sidebar = true;
        self.side_view = SideView::Files;
        if std::mem::take(&mut self.tree_stale) {
            self.tree.refresh();
            for extra in &mut self.extra_roots {
                extra.tree.refresh();
            }
        }
        if path.starts_with(&self.root) {
            self.tree.reveal(&self.ctx, path);
        } else {
            for extra in &mut self.extra_roots {
                if path.starts_with(&extra.path) {
                    extra.tree.reveal(&self.ctx, path);
                }
            }
        }
    }
}
