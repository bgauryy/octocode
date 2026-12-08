//! Dispatch for UX & navigation actions: in-buffer Find/Replace, workspace Replace All,
//! `:line[:col]` jumps, 2-pane `EditorSplit`, `Alt+Z` soft wrap, and LSP refactoring hooks.

use std::time::Instant;

use eframe::egui::text_edit::TextEditState;

use crate::editor::fileops::confined;
use crate::editor::view::put_cursor;

use super::super::App;
use super::super::actions::Action;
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

    fn replace_in_files(&mut self) {
        if self.restricted {
            self.notify("Trust this folder before running Replace in Files", true);
            return;
        }
        let query = self.search.effective_query();
        if query.text.is_empty() {
            return;
        }
        let replacement = self.search.replace_text.clone();
        let rel_paths = self.search.matched_paths();
        if rel_paths.is_empty() {
            return;
        }
        let now = Instant::now();
        let (mut total_hits, mut saved_files, mut dirty_tabs, mut failed_files) = (0, 0, 0, 0);
        for rel in rel_paths {
            let full = self.resolve_workspace_path(&rel);
            let Some((root, _)) = self.owning_root(&full) else {
                continue;
            };
            let Ok(safe_path) = confined(root, full.strip_prefix(root).unwrap_or(&full)) else {
                continue;
            };
            if let Some(ed) = self.tabs.iter_mut().find_map(|t| match t {
                Tab::Editor(ed) if ed.path == safe_path => Some(ed),
                _ => None,
            }) {
                if let Ok((replaced, count)) =
                    tiny_search::replace_all_text(&ed.text, &query, &replacement)
                    && count > 0
                {
                    ed.text = replaced;
                    ed.changed(now);
                    total_hits += count;
                    if ed.save(false).is_ok() {
                        saved_files += 1;
                    } else {
                        dirty_tabs += 1;
                    }
                }
                continue;
            }
            if let Ok(src) = std::fs::read_to_string(&safe_path)
                && let Ok((replaced, count)) =
                    tiny_search::replace_all_text(&src, &query, &replacement)
                && count > 0
            {
                if crate::editor::files::write_file(&safe_path, replaced.as_bytes()).is_ok() {
                    total_hits += count;
                    saved_files += 1;
                } else {
                    failed_files += 1;
                }
            }
        }
        let msg = if dirty_tabs == 0 && failed_files == 0 {
            format!("Replaced {total_hits} occurrences across {saved_files} saved files")
        } else {
            format!(
                "Replaced {total_hits} occurrences: {saved_files} saved, {dirty_tabs} unsaved tab(s), {failed_files} failed"
            )
        };
        self.notify(msg, dirty_tabs > 0 || failed_files > 0);
        self.start_workspace_search();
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
        let Some(Tab::Editor(ed)) = self
            .tabs
            .iter_mut()
            .find(|t| matches!(t, Tab::Editor(e) if e.path == path))
        else {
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

    pub(crate) fn on_lsp_references(&mut self, locs: Vec<tiny_lsp::Location>) {
        match locs.as_slice() {
            [] => self.notify("No references found", false),
            [only] => self.open_file_at(&only.path, Some(only.line), true),
            _ => self.replace_overlay(crate::shell::overlay::Overlay::new(
                crate::shell::overlay::OverlayKind::References(locs),
            )),
        }
    }

    pub(crate) fn on_lsp_code_actions(&mut self, items: Vec<tiny_lsp::CodeActionItem>) {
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
        result: anyhow::Result<Option<tiny_lsp::WorkspaceEdit>>,
    ) {
        match result {
            Ok(Some(edit)) => self.apply_workspace_edit(edit),
            Ok(None) => self.notify("Language server returned no rename edits", false),
            Err(err) => self.fail(err),
        }
    }

    pub(crate) fn apply_workspace_edit(&mut self, edit: tiny_lsp::WorkspaceEdit) {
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
        let now = Instant::now();
        let mut touched = 0usize;
        for (safe_path, edits) in validated {
            let mut handled_open = false;
            for tab in &mut self.tabs {
                if let Tab::Editor(ed) = tab
                    && ed.path == safe_path
                {
                    ed.text = tiny_lsp::apply_text_edits(&ed.text, &edits);
                    ed.changed(now);
                    let _ = ed.save(false);
                    touched += 1;
                    handled_open = true;
                }
            }
            if !handled_open && let Ok(src) = std::fs::read_to_string(&safe_path) {
                let updated = tiny_lsp::apply_text_edits(&src, &edits);
                if crate::editor::files::write_file(&safe_path, updated.as_bytes()).is_ok() {
                    touched += 1;
                }
            }
        }
        self.notify(format!("Applied edits across {touched} file(s)"), false);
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
