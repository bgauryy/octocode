//! Dispatch for UX & navigation actions: in-buffer Find/Replace, workspace Replace All,
//! `:line[:col]` jumps, 2-pane `EditorSplit`, `Alt+Z` soft wrap, and LSP refactoring hooks.

use std::time::Instant;

use eframe::egui::text_edit::TextEditState;

use crate::editor::fileops::confined;
use crate::editor::view::put_cursor;

use super::super::App;
use super::super::actions::Action;
use super::super::msg::Msg;
use super::super::tabs::{SideView, Tab};
use super::super::terminals::TerminalDo;

impl App {
    pub(super) fn run_ux_action(&mut self, action: Action) {
        match action {
            Action::EditorFind { replace } => self.open_editor_find(replace),
            Action::FocusReplaceInFiles => {
                self.show_sidebar = true;
                self.side_view = SideView::Search;
                self.search.show_replace = true;
                self.search.focus = true;
            }
            Action::ReplaceInFiles => self.replace_in_files(),
            Action::GotoLineCol { line, column } => self.goto_line_col(line, column),
            Action::SplitEditor => self.toggle_split_editor(),
            Action::ToggleWordWrap => {
                self.ui_state.word_wrap ^= true;
                self.notify_editor_toggle_wrap(self.ui_state.word_wrap);
            }
            Action::FindReferences => self.lsp_find_references(),
            Action::LspNavigate(target) => self.lsp_navigate(target),
            Action::GoToBracket => self.go_to_bracket(),
            Action::SelectionStep { expand } => self.selection_step(expand),
            Action::RenameSymbol => self.lsp_start_rename(),
            Action::QuickFix => self.lsp_code_action(),
            Action::ApplyWorkspaceEdit(edit) => self.apply_workspace_edit(edit),
            other => self.run_dnd_action(other),
        }
    }

    fn notify_editor_toggle_wrap(&mut self, enabled: bool) {
        self.publish_editor_prefs();
        let state = if enabled { "enabled" } else { "disabled" };
        self.notify(format!("Word Wrap {state}"), false);
    }

    pub(crate) fn focused_tab_index(&self) -> usize {
        if self.ui_state.focused_pane == 1
            && let Some(sec) = self.ui_state.split_tab
            && sec < self.tabs.len()
        {
            sec
        } else {
            self.active_tab
        }
    }

    fn open_editor_find(&mut self, replace: bool) {
        if !replace && self.terminal_focused {
            self.terminal_do(TerminalDo::Find);
            return;
        }
        let target = self.focused_tab_index();
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(target) else {
            return;
        };
        let seed = editor.view.widget.and_then(|id| {
            let range = TextEditState::load(&self.ctx, id)?.cursor.char_range()?;
            let (a, b): (usize, usize) = (range.primary.index.into(), range.secondary.index.into());
            let (lo, hi) = (a.min(b), a.max(b));
            (lo < hi).then(|| editor.text.chars().skip(lo).take(hi - lo).collect())
        });
        editor.view.find.open_bar(replace, seed);
    }

    fn goto_line_col(&mut self, line: u32, column: u32) {
        let before = self.current_jump_entry();
        let target = self.focused_tab_index();
        let landed = match self.tabs.get_mut(target) {
            Some(Tab::Editor(editor)) => {
                let target_line = usize::try_from(line.max(1)).unwrap_or(1);
                let target_col = usize::try_from(column.max(1)).unwrap_or(1);
                let mut char_idx = 0usize;
                for (idx, raw) in editor.text.split_inclusive('\n').enumerate() {
                    if idx + 1 == target_line {
                        let clean = raw.strip_suffix('\n').unwrap_or(raw);
                        char_idx += (target_col - 1).min(clean.chars().count());
                        break;
                    }
                    char_idx += raw.chars().count();
                }
                let clamped = line.max(1);
                editor.scroll_to_line = Some(clamped);
                put_cursor(&self.ctx, editor, char_idx);
                clamped
            }
            Some(Tab::Viewer(viewer)) => viewer.goto_line(line),
            _ => return,
        };
        if let Some(cur) = before
            && cur.line.abs_diff(landed) >= 15
        {
            self.jump_history.record(cur);
        }
    }

    fn toggle_split_editor(&mut self) {
        if self.ui_state.split_tab.is_some() {
            self.ui_state.split_tab = None;
            self.ui_state.focused_pane = 0;
            return;
        }
        if self.tabs.len() < 2 {
            self.notify("Open at least two tabs to view them side by side", false);
            return;
        }
        let other = self
            .ui_state
            .tab_mru
            .iter()
            .rev()
            .copied()
            .find(|&i| i < self.tabs.len() && i != self.active_tab)
            .or_else(|| (0..self.tabs.len()).find(|&i| i != self.active_tab));
        self.ui_state.split_tab = other;
        self.ui_state.focused_pane = 1;
    }

    pub(super) fn lsp_find_references(&mut self) {
        let idx = self.focused_tab_index();
        let Some(Tab::Editor(ed)) = self.tabs.get_mut(idx) else {
            return;
        };
        let at = ed.cursor.unwrap_or(0);
        if !ed
            .view
            .lsp
            .send_now(crate::lsp::Ask::References { at }, &ed.text)
        {
            self.notify(
                "No active language server supports Go to References here",
                true,
            );
        }
    }

    pub(super) fn lsp_navigate(&mut self, target: tiny_core::lsp::NavTarget) {
        let idx = self.focused_tab_index();
        let Some(Tab::Editor(ed)) = self.tabs.get_mut(idx) else {
            return;
        };
        let at = ed.cursor.unwrap_or(0);
        if !ed
            .view
            .lsp
            .send_now(crate::lsp::Ask::Navigate { target, at }, &ed.text)
        {
            self.notify(
                format!(
                    "No active language server supports {} here",
                    target.command_label()
                ),
                true,
            );
        }
    }

    fn go_to_bracket(&mut self) {
        let before = self.current_jump_entry();
        let idx = self.focused_tab_index();
        let Some(Tab::Editor(ed)) = self.tabs.get_mut(idx) else {
            return;
        };
        if let Some(landed) = crate::editor::selection_expand::apply_goto_bracket(&self.ctx, ed)
            && let Some(cur) = before
            && cur.line.abs_diff(landed) >= 15
        {
            self.jump_history.record(cur);
        }
    }

    fn selection_step(&mut self, expand: bool) {
        let idx = self.focused_tab_index();
        if let Some(Tab::Editor(ed)) = self.tabs.get_mut(idx) {
            let _ = crate::editor::selection_expand::apply_step(&self.ctx, ed, expand);
        }
    }

    pub(super) fn lsp_start_rename(&mut self) {
        let idx = self.focused_tab_index();
        let Some(Tab::Editor(ed)) = self.tabs.get(idx) else {
            return;
        };
        let at = ed.cursor.unwrap_or(0);
        let word = identifier_around(&ed.text, at);
        if word.is_empty() {
            self.notify("Place the cursor on an identifier to rename it", true);
            return;
        }
        let path = ed.path.clone();
        self.replace_overlay(crate::shell::overlay::Overlay::new(
            crate::shell::overlay::OverlayKind::Prompt(
                crate::shell::overlay::NameFor::RenameSymbol {
                    path,
                    at,
                    current: word,
                },
            ),
        ));
    }

    pub(crate) fn lsp_submit_rename(
        &mut self,
        path: &std::path::Path,
        at: usize,
        new_name: String,
    ) {
        let Some(ed) = super::super::tabs::editor_mut(&mut self.tabs, path) else {
            return;
        };
        if !ed
            .view
            .lsp
            .send_now(crate::lsp::Ask::Rename { at, new_name }, &ed.text)
        {
            self.notify(
                "No active language server supports Rename Symbol here",
                true,
            );
        }
    }

    pub(super) fn lsp_code_action(&mut self) {
        let idx = self.focused_tab_index();
        let Some(Tab::Editor(ed)) = self.tabs.get_mut(idx) else {
            return;
        };
        let caret = ed.cursor.unwrap_or(0);
        let (start, end) = ed
            .view
            .widget
            .and_then(|id| TextEditState::load(&self.ctx, id)?.cursor.char_range())
            .map_or((caret, caret), |r| {
                let (a, b): (usize, usize) = (r.primary.index.into(), r.secondary.index.into());
                (a.min(b), a.max(b))
            });
        if !ed
            .view
            .lsp
            .send_now(crate::lsp::Ask::CodeAction { start, end }, &ed.text)
        {
            self.notify("No active language server supports Quick Fix here", true);
        }
    }

    pub(crate) fn on_lsp_references(&mut self, locs: Vec<tiny_core::lsp::Location>) {
        match locs.as_slice() {
            [] => self.notify("No references found", false),
            [only] => self.open_file_at(&only.path, Some(only.line), true),
            _ => self.replace_overlay(crate::shell::overlay::Overlay::new(
                crate::shell::overlay::OverlayKind::References(locs),
            )),
        }
    }

    pub(crate) fn on_lsp_locations(
        &mut self,
        target: tiny_core::lsp::NavTarget,
        locations: Vec<tiny_core::lsp::Location>,
    ) {
        match locations.as_slice() {
            [] => self.notify(
                format!("No {} found", target.title().to_ascii_lowercase()),
                false,
            ),
            [only] => self.open_file_at(&only.path, Some(only.line), true),
            _ => self.replace_overlay(crate::shell::overlay::Overlay::new(
                crate::shell::overlay::OverlayKind::Locations { target, locations },
            )),
        }
    }

    pub(crate) fn on_lsp_code_actions(&mut self, items: Vec<tiny_core::lsp::CodeActionItem>) {
        if items.is_empty() {
            self.notify("No quick fixes or code actions available here", false);
        } else {
            self.replace_overlay(crate::shell::overlay::Overlay::new(
                crate::shell::overlay::OverlayKind::CodeActions(items),
            ));
        }
    }

    pub(crate) fn on_lsp_rename(
        &mut self,
        result: anyhow::Result<Option<tiny_core::lsp::WorkspaceEdit>>,
    ) {
        match result {
            Ok(Some(edit)) => self.apply_workspace_edit(edit),
            Ok(None) => self.notify("Language server returned no rename edits", false),
            Err(err) => self.fail(err),
        }
    }

    pub(crate) fn apply_workspace_edit(&mut self, edit: tiny_core::lsp::WorkspaceEdit) {
        if self.restricted {
            self.notify("Trust this folder before applying workspace edits", true);
            return;
        }
        if edit.has_unsupported_resource_ops {
            self.notify(
                "Refused workspace edit containing unsupported file create/rename/delete operations",
                true,
            );
            return;
        }
        let mut validated = Vec::with_capacity(edit.changes.len());
        for (target, edits) in edit.changes {
            let Some((root, restricted)) = self.owning_root(&target) else {
                self.notify(
                    format!("Refused edit outside workspace roots: {}", target.display()),
                    true,
                );
                return;
            };
            if restricted {
                self.notify("Refused edit inside untrusted workspace root", true);
                return;
            }
            let rel = target.strip_prefix(root).unwrap_or(&target);
            let Ok(safe) = confined(root, rel) else {
                self.notify(
                    format!("Refused symlink/traversal edit path: {}", target.display()),
                    true,
                );
                return;
            };
            validated.push((safe, edits));
        }
        // Open tabs change in memory and save after the pause as usual; the files no tab has
        // open are read and written on a worker.
        let now = Instant::now();
        let mut open = 0usize;
        let mut closed = Vec::new();
        for (safe_path, edits) in validated {
            let tab = super::super::tabs::editor_mut(&mut self.tabs, &safe_path);
            if let Some(ed) = tab {
                ed.text = tiny_core::lsp::apply_text_edits(&ed.text, &edits);
                ed.changed(now);
                open += 1;
            } else {
                closed.push((safe_path, edits));
            }
        }
        self.spawn(move || {
            let written = closed
                .iter()
                .filter(|(path, edits)| {
                    std::fs::read_to_string(path).is_ok_and(|src| {
                        let updated = tiny_core::lsp::apply_text_edits(&src, edits);
                        crate::editor::files::write_file(path, updated.as_bytes()).is_ok()
                    })
                })
                .count();
            Msg::EditsApplied(open + written)
        });
    }
}

fn identifier_around(text: &str, caret: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut pos = caret.min(chars.len());
    if pos == chars.len() || !is_ident(chars[pos]) {
        if pos > 0 && is_ident(chars[pos - 1]) {
            pos -= 1;
        } else {
            return String::new();
        }
    }
    let mut start = pos;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let mut end = pos + 1;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    chars[start..end].iter().collect()
}
