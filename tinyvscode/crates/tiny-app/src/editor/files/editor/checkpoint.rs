//! Capture only changed dirty revisions; recovery never silently overwrites disk content.
use super::{Editor, History, MAX_EDITOR_BYTES, PieceBuffer, Stamp, next_editor_id, stamp};
use anyhow::{Result, ensure};
use egui::{Context, Id, text_edit::TextEditState};
use std::{path::Path, sync::Arc, time::Instant};
use tiny_core::config::EditorCheckpoint;

impl Editor {
    pub(crate) fn checkpoint(&self, ctx: &Context) -> EditorCheckpoint {
        let id = self
            .view
            .widget
            .unwrap_or_else(|| Id::unique(("editor-text", self.id)));
        let selection = TextEditState::load(ctx, id)
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                (
                    usize::from(r.primary.index) + self.view.sel_offset,
                    usize::from(r.secondary.index) + self.view.sel_offset,
                )
            });
        let mut cached = self.checkpoint_text.borrow_mut();
        if self.dirty {
            if cached.as_ref().is_none_or(|(rev, _)| *rev != self.revision) {
                *cached = Some((self.revision, Arc::from(self.text.as_str())));
            }
        } else {
            *cached = None;
        }
        EditorCheckpoint {
            cursor: self.cursor,
            selection,
            scroll_y: self.view.last_scroll_y,
            baseline: self.stamp.map(Stamp::identity),
            blob: None,
            draft: cached.as_ref().map(|(_, text)| Arc::clone(text)),
        }
    }

    pub(crate) fn recover(path: &Path, state: &EditorCheckpoint) -> Result<Self> {
        let text = state
            .draft
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("file and recovery draft are missing"))?;
        ensure!(
            text.len() as u64 <= MAX_EDITOR_BYTES,
            "recovery draft exceeds editor limit"
        );
        Ok(Self::from_text(path, String::new(), stamp(path)))
    }

    pub(crate) fn restore_checkpoint(&mut self, ctx: &Context, state: &EditorCheckpoint) {
        if let Some(text) = &state.draft {
            self.text = text.to_string();
            self.changed(Instant::now());
            self.disk_changed = self.stamp.map(Stamp::identity) != state.baseline;
            self.deleted = self.stamp.is_none();
            self.stamp = state.baseline.map(Stamp::from_identity);
            // A recovered draft is saved only on an explicit user action.
            self.edited_at = None;
        }
        if let Some(cursor) = state.cursor {
            let cursor = cursor.min(self.buf.len_chars());
            crate::editor::view::set_cursor(ctx, self, cursor, false);
        }
        if let Some((primary, secondary)) = state.selection {
            let id = Id::unique(("editor-text", self.id));
            let mut widget = TextEditState::load(ctx, id).unwrap_or_default();
            widget
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(primary.min(self.buf.len_chars())),
                    egui::text::CCursor::new(secondary.min(self.buf.len_chars())),
                )));
            widget.store(ctx, id);
        }
        self.view.restore_scroll_y = Some(state.scroll_y.max(0.0));
    }
}

impl Editor {
    pub(super) fn from_text(path: &Path, text: String, stamp: Option<Stamp>) -> Self {
        let buf = PieceBuffer::from_text(&text);
        Self {
            path: path.to_owned(),
            history: History::new(&text),
            text,
            buf,
            pending_deltas: Vec::new(),
            dirty: false,
            stamp,
            overwrite: false,
            disk_changed: false,
            deleted: false,
            save_error: None,
            edited_at: None,
            id: next_editor_id(),
            scroll_to_line: None,
            view: crate::editor::view::Cache::default(),
            cursor: None,
            revision: 0,
            checkpoint_text: std::cell::RefCell::default(),
            language: crate::editor::highlight::builtin_shared(path),
            saving: false,
            history_current: true,
            save_gate: Arc::default(),
        }
    }
}
