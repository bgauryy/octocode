//! A file read from disk becomes a tab, in its place among the restored session's.

use std::path::Path;

use anyhow::Result;

use crate::editor::files::Opened;

use super::tabs::Tab;
use super::{App, Msg};

impl Tab {
    fn reveal_line(&mut self, ctx: &egui::Context, line: Option<u32>, activate: bool) {
        let Some(line) = line else { return };
        match self {
            Self::Editor(editor) => {
                let last = u32::try_from(editor.buf.len_lines()).unwrap_or(u32::MAX);
                let line = line.clamp(1, last.max(1));
                let (_, at) = editor.buf.line_start_offsets((line - 1) as usize);
                editor.scroll_to_line = Some(line);
                crate::editor::view::set_cursor(ctx, editor, at, activate);
            }
            Self::Viewer(viewer) => {
                viewer.goto_line(line);
            }
            _ => {}
        }
    }
}

impl App {
    /// Shows a file as text in a tab, at `line` (1-based) when given. The file is read on a
    /// background thread; `activate` switches to its tab when it arrives.
    pub(crate) fn open_text(&mut self, full: &Path, line: Option<u32>, activate: bool) {
        let full = full.to_owned();
        let existing = self.tabs.iter().position(|tab| {
            matches!(tab, Tab::Editor(_) | Tab::Viewer(_))
                && tab.path().is_some_and(|open| open == full)
        });
        if let Some(index) = existing {
            self.tabs[index].reveal_line(&self.ctx, line, activate);
            if activate {
                self.active_tab = index;
                self.ui_state.record_active(index, self.tabs.len());
            }
            return;
        }
        // Asked again before the first read came back: one tab is enough.
        if let Some((pending_line, pending_activate)) = self.opening_paths.get_mut(&full) {
            *pending_line = line.or(*pending_line);
            *pending_activate |= activate;
            return;
        }
        self.opening_paths.insert(full.clone(), (line, activate));
        self.opening += 1;
        let language = self.languages.shared(&full);
        self.spawn(move || Msg::Opened {
            result: crate::editor::files::open(&full, language),
            path: full,
            line,
            activate,
        });
    }

    /// A file read for a tab: it goes back to its place among the restored session's tabs,
    /// or last, and is switched to when `activate`.
    pub(super) fn on_opened(
        &mut self,
        path: &Path,
        result: Result<Opened>,
        line: Option<u32>,
        activate: bool,
    ) {
        self.opening = self.opening.saturating_sub(1);
        let (line, activate) = self.opening_paths.remove(path).unwrap_or((line, activate));
        let recovery = self.restore_editors.remove(path);
        let result = match (result, recovery.as_ref()) {
            (Err(_), Some(state)) if state.draft.is_some() => {
                crate::editor::files::Editor::recover(path, state)
                    .map(|ed| Opened::Editor(Box::new(ed)))
            }
            (result, _) => result,
        };
        let mut tab = match result {
            Ok(Opened::Editor(mut editor)) => {
                self.restore_history(&mut editor);
                if let Some(state) = &recovery {
                    editor.restore_checkpoint(&self.ctx, state);
                }
                Tab::Editor(*editor)
            }
            Ok(Opened::Viewer(viewer)) => Tab::Viewer(viewer),
            Err(err) => {
                if let Some(state) = recovery {
                    self.restore_editors.insert(path.to_owned(), state);
                }
                // A file of the last session that is gone is not worth a notice.
                if activate {
                    self.fail(err);
                }
                self.note_workspace_ready_if_due();
                return;
            }
        };
        tab.reveal_line(&self.ctx, line, activate);
        if let Tab::Editor(editor) = &tab {
            self.lsp_sync_ref(&editor.path, &editor.text, false);
        }
        let rel = self.rel_posix(path);
        self.emit_plugin_event(
            "file:opened",
            rel.as_deref(),
            None,
            serde_json::json!({ "path": rel }),
        );
        if activate && self.plugins_loaded {
            self.offer_highlighting(path);
        }
        let open_in_split = self
            .ui_state
            .pending_split_path
            .as_deref()
            .is_some_and(|p| p == path);
        if open_in_split {
            self.ui_state.pending_split_path = None;
        }
        let at = self.restored_place(&tab);
        if at <= self.active_tab && !self.tabs.is_empty() && (!activate || open_in_split) {
            self.active_tab += 1;
        }
        if let Some(s) = &mut self.ui_state.split_tab
            && at <= *s
        {
            *s += 1;
        }
        if let Some(p) = &mut self.ui_state.preview_tab
            && at <= *p
        {
            *p += 1;
        }
        self.tabs.insert(at, tab);
        if open_in_split && self.tabs.len() >= 2 && at != self.active_tab {
            self.ui_state.split_tab = Some(at);
            self.ui_state.focused_pane = 1;
            self.ui_state.record_active(at, self.tabs.len());
        } else if activate || open_in_split {
            self.active_tab = at;
            self.ui_state.record_active(at, self.tabs.len());
        }
        self.note_workspace_ready_if_due();
    }

    /// Where an opened tab goes: a file of the restored session back to its place among the
    /// others of that session; any other file last.
    fn restored_place(&self, tab: &Tab) -> usize {
        let rank = |path: Option<&Path>| {
            path.and_then(|path| {
                self.restore_order
                    .iter()
                    .position(|known| known.as_deref() == Some(path))
            })
        };
        // Restored web tabs are already in place, in their saved order: the
        // n-th of them holds the n-th place the session kept for a web tab.
        let mut web_places = self
            .restore_order
            .iter()
            .enumerate()
            .filter_map(|(place, known)| known.is_none().then_some(place));
        match rank(tab.path()) {
            Some(mine) => self
                .tabs
                .iter()
                .take_while(|other| {
                    let theirs = match other {
                        Tab::Web(web) if web.preview_of.is_none() => web_places.next(),
                        other => rank(other.path()),
                    };
                    theirs.is_none_or(|theirs| theirs < mine)
                })
                .count(),
            None => self.tabs.len(),
        }
    }
}
