//! A file read from disk becomes a tab, in its place among the restored session's.

use std::path::Path;

use anyhow::Result;

use crate::editor::files::Opened;

use super::App;
use super::tabs::Tab;

impl App {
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
        self.opening_paths.remove(path);
        let tab = match result {
            Ok(Opened::Editor(mut editor)) => {
                editor.scroll_to_line = line;
                self.restore_history(&mut editor);
                Tab::Editor(*editor)
            }
            Ok(Opened::Viewer(mut viewer)) => {
                viewer.scroll_to_line = line;
                Tab::Viewer(viewer)
            }
            Err(err) => {
                // A file of the last session that is gone is not worth a notice.
                if activate {
                    self.fail(err);
                }
                self.note_workspace_ready_if_due();
                return;
            }
        };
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
        let at = self.restored_place(&tab);
        if at <= self.active_tab && !self.tabs.is_empty() && !activate {
            self.active_tab += 1;
        }
        self.tabs.insert(at, tab);
        if activate {
            self.active_tab = at;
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
