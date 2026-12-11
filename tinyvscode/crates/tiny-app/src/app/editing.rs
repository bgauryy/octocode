//! Editing files: saving (by hand and autosave), undo, edits on disk, the selection, and undo histories across tabs.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::Context;

use crate::editor::files::Editor;
use crate::shell::menu::PluginCall;

use super::App;
use super::msg::{Clip, Msg};
use super::tabs::{SideView, Tab};

#[cfg(test)]
mod preview_tests;

impl App {
    /// Whether a file open as text has a live preview: Markdown, and a page or a picture
    /// written as text (HTML, SVG).
    pub(crate) fn has_live_preview(path: &Path) -> bool {
        crate::markdown::preview::is_markdown(path)
            || super::dispatch::lean_actions::is_live_html(path)
    }

    /// Shows the preview of the file open as text at `path`, with its tab on show beside it.
    pub(super) fn preview_file(&mut self, path: &Path) {
        let open = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, Tab::Editor(editor) if editor.path == path));
        if let Some(index) = open {
            self.active_tab = index;
            self.ui_state.focused_pane = 0;
            self.ui_state.record_active(index, self.tabs.len());
            self.preview_tab(index);
        }
    }

    /// Shows the Markdown or HTML/SVG file in tab `index` as a live-reloading page beside it.
    pub(super) fn preview_tab(&mut self, index: usize) {
        let Some(Tab::Editor(editor)) = self.tabs.get(index) else {
            return self.notify("Open a Markdown or HTML file to preview it", true);
        };
        let is_md = crate::markdown::preview::is_markdown(&editor.path);
        let is_html = super::dispatch::lean_actions::is_live_html(&editor.path);
        if !is_md && !is_html {
            return self.notify("Live preview supports Markdown, HTML and SVG files", true);
        }
        if !crate::shell::web::EMBEDDED {
            return self.notify("This build has no embedded web view for the preview", true);
        }
        // A page or an SVG can carry scripts; a folder that is not trusted does not run its own.
        if is_html && self.restricted_at(&editor.path) {
            return self.notify("Trust this folder to preview its HTML and SVG files", true);
        }
        let path = editor.path.clone();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let html = if is_md {
            crate::markdown::preview::to_html(&editor.text, &name, &self.theme)
        } else {
            super::dispatch::lean_actions::render_live_html(&path, &editor.text)
        };
        self.open_live_html_preview(&path, html);
    }

    /// Whether edits are saved without asking: after a pause, when their tab or the window
    /// is left, and when a tab or the window closes.
    pub(crate) fn autosave_on(&self) -> bool {
        self.config.autosave_ms > 0
    }

    /// Saves the editor of tab `index` when it has unsaved edits (`explicit`: the user asked,
    /// so it is written even without them). Returns whether no unsaved edits are left.
    pub(crate) fn save_tab(&mut self, index: usize, explicit: bool) -> bool {
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return true;
        };
        if !editor.dirty && !explicit {
            return true;
        }
        let before = editor.save_error.clone();
        match editor.save(explicit) {
            Ok(()) => {
                let deltas = editor.take_lsp_deltas();
                let fallback =
                    (!self.lsp.documents.contains_key(&editor.path)).then(|| editor.buf.snapshot());
                let (path, text) = (editor.path.clone(), editor.text.clone());
                self.saved_with_deltas(&path, &text, deltas, fallback);
                true
            }
            Err(err) => {
                // A failure repeated by a save after a pause is not announced again: the bar
                // above the editor says it.
                if explicit || before.as_deref() != Some(format!("{err:#}").as_str()) {
                    self.fail(err);
                }
                false
            }
        }
    }

    /// Saves every editor with unsaved edits. Returns whether all of them were saved.
    pub(crate) fn save_all(&mut self) -> bool {
        let mut all = true;
        for index in 0..self.tabs.len() {
            all &= self.save_tab(index, false);
        }
        all
    }

    /// What follows a save: a preview of the saved file follows it, local timeline records a
    /// snapshot, and its language server, status and settings update.
    pub(super) fn saved(&mut self, path: &Path, text: &str) {
        self.saved_with_deltas(path, text, Vec::new(), Some(std::sync::Arc::from(text)));
    }

    pub(super) fn saved_with_deltas(
        &mut self,
        path: &Path,
        text: &str,
        deltas: Vec<tiny_core::lsp::EditDelta>,
        fallback_text: Option<std::sync::Arc<str>>,
    ) {
        crate::editor::timeline::record_local_save_async(
            self.home.clone(),
            path.to_path_buf(),
            text.to_owned(),
        );
        if let Some(rel) = self.rel_posix(path) {
            self.symbol_index.update_file(path, &rel, text);
        }
        if !deltas.is_empty() || self.lsp.documents.contains_key(path) {
            self.lsp_sync_delta(path, deltas, fallback_text, true);
        } else {
            self.lsp_sync_ref(path, text, true);
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let is_md = crate::markdown::preview::is_markdown(path);
        let is_html = super::dispatch::lean_actions::is_live_html(path);
        for tab in &mut self.tabs {
            if let Tab::Web(web) = tab
                && web.page_of() == Some(path)
            {
                if is_md {
                    web.set_page(crate::markdown::preview::to_html(text, &name, &self.theme));
                } else if is_html {
                    web.set_page(super::dispatch::lean_actions::render_live_html(path, text));
                }
            }
        }
        // The change the save makes came from this window: it gets no "changed elsewhere" dot.
        self.own_action = true;
        self.refresh_status();
        self.check_config();
        let rel = self.rel_posix(path);
        self.emit_plugin_event(
            "file:saved",
            rel.as_deref(),
            None,
            serde_json::json!({ "path": rel }),
        );
    }

    /// Saves edits that are due: after the pause since their last keystroke, and those of the
    /// editor that was on show or had the keyboard last frame and is left now. Asks for a
    /// frame when the next save is due, so an idle window draws nothing otherwise.
    pub(super) fn autosave(&mut self, ctx: &Context) {
        if !self.autosave_on() {
            return;
        }
        let shown = match self.tabs.get(self.active_tab) {
            Some(Tab::Editor(editor)) => {
                let keyboard = editor
                    .view
                    .widget
                    .is_some_and(|widget| ctx.memory(|memory| memory.has_focus(widget)));
                Some((editor.id, keyboard))
            }
            _ => None,
        };
        if let Some((left, had_keyboard)) = self.last_editor
            && (shown.map(|(id, _)| id) != Some(left)
                || (had_keyboard && !shown.is_some_and(|(_, keyboard)| keyboard)))
            && let Some(index) = self
                .tabs
                .iter()
                .position(|tab| matches!(tab, Tab::Editor(editor) if editor.id == left))
        {
            self.autosave_tab(index);
        }
        self.last_editor = shown;
        let (now, delay) = (
            Instant::now(),
            Duration::from_millis(self.config.autosave_ms),
        );
        let mut next: Option<Duration> = None;
        for index in 0..self.tabs.len() {
            let Some(Tab::Editor(editor)) = self.tabs.get(index) else {
                continue;
            };
            match editor.save_due_in(now, delay) {
                Some(Duration::ZERO) => self.autosave_tab(index),
                Some(wait) => next = Some(next.map_or(wait, |next| next.min(wait))),
                None => {}
            }
        }
        if let Some(wait) = next {
            ctx.request_repaint_after(wait);
        }
    }

    /// Undo (or redo) for the text on show. The text box with the keyboard, if it is not the
    /// editor's, keeps the keys for its own undo; see [`App::shortcuts`].
    pub(super) fn undo(&mut self, redo: bool) {
        // In the Files view, Undo is for files (they have no redo).
        if self.show_sidebar
            && self.side_view == SideView::Files
            && crate::editor::files::tree_focused(&self.ctx)
        {
            if !redo {
                self.undo_file_operation();
            }
            return;
        }
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let now = Instant::now();
        let cursor = if redo {
            editor.redo(now)
        } else {
            editor.undo(now)
        };
        let limited = editor.undo_limited();
        match cursor {
            Some(at) => crate::editor::view::put_cursor(&self.ctx, editor, at),
            None if limited => {
                self.notify("Undo and Redo are not kept for files over 1 MiB", false);
            }
            None if redo => self.notify("Nothing to redo", false),
            None => self.notify("Nothing to undo", false),
        }
    }

    /// Carries out the choice made in the bar of an editor whose edits are not on disk.
    pub(super) fn on_disk(&mut self, path: &Path, choice: crate::editor::view::OnDisk) {
        use crate::editor::view::OnDisk;
        let Some(index) = super::tabs::editor_index(&self.tabs, path) else {
            return;
        };
        if choice == OnDisk::Close {
            // Unsaved edits of a deleted file still ask first.
            return self.ask_close_tab(index);
        }
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        let result = match choice {
            OnDisk::KeepMine => editor.keep_mine(),
            OnDisk::Reload => editor.reload(),
            OnDisk::Retry | OnDisk::Recreate => editor.save(true),
            OnDisk::Close => return,
        };
        match result {
            Ok(()) => {
                let (path, text) = (editor.path.clone(), editor.text.clone());
                if choice == OnDisk::Reload {
                    self.lsp_sync(&path, text, true);
                } else {
                    self.saved(&path, &text);
                }
            }
            Err(err) => self.fail(err),
        }
    }

    /// Puts what a plugin returned in place of the text that was selected when its menu
    /// entry was chosen, as one step of undo.
    pub(super) fn replace_selection(&mut self, title: &str, call: &PluginCall, text: &str) {
        let wanted = call.path.as_ref().map(|path| self.root.join(path));
        let editor = self.tabs.iter_mut().find_map(|tab| match tab {
            Tab::Editor(editor) if Some(&editor.path) == wanted.as_ref() => Some(editor),
            _ => None,
        });
        let replaced = match (editor, &call.selection) {
            (Some(editor), Some(selection)) => {
                crate::editor::view::replace(&self.ctx, editor, selection, text)
            }
            _ => Err("its file is no longer open"),
        };
        if let Err(why) = replaced {
            self.notify(format!("{title} replaced nothing: {why}"), true);
        }
    }

    /// Cut, copy, paste and select all for the editor on show. Copy and cut take the
    /// selection directly; paste gives the text widget the focus and the system's request.
    /// When another text field (the chat composer, a search box) had the focus last, the
    /// action goes to that field instead.
    pub(super) fn editor_clipboard(&mut self, clip: Clip) {
        let editor_widget = match self.tabs.get(self.active_tab) {
            Some(Tab::Editor(editor)) => editor.view.widget,
            _ => None,
        };
        if let Some(field) = last_text_focus(&self.ctx).filter(|id| Some(*id) != editor_widget) {
            return text_field_clipboard(&self.ctx, field, clip);
        }
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) else {
            return;
        };
        let Some(widget) = editor.view.widget else {
            return;
        };
        self.ctx.memory_mut(|memory| memory.request_focus(widget));
        let command = match clip {
            // The selection is known here: copying does not wait for the widget's focus.
            Clip::Cut | Clip::Copy => {
                crate::editor::view::copy_selection(&self.ctx, editor, clip == Clip::Cut);
                return self.ctx.request_repaint();
            }
            // Only the system can read the clipboard: the widget pastes when it gets it.
            Clip::Paste => egui::ViewportCommand::RequestPaste,
            Clip::SelectAll => {
                let end = editor.text.chars().count();
                crate::editor::view::select(&self.ctx, widget, 0, end);
                return self.ctx.request_repaint();
            }
        };
        self.ctx.send_viewport_cmd(command);
    }

    /// Keeps the undo history of a closed tab's file, releasing its full-file text buffer and
    /// `egui` widget state immediately. Untouched files retain nothing.
    pub(super) fn keep_history(&mut self, mut editor: Editor) {
        const KEPT: usize = 8;
        crate::editor::view::release_tab_state(&self.ctx, editor.id, editor.view.widget);
        if editor.dirty || !editor.history.has_steps() {
            return;
        }
        editor.history.park();
        self.closed_histories
            .retain(|(path, _)| *path != editor.path);
        self.closed_histories.push((editor.path, editor.history));
        if self.closed_histories.len() > KEPT {
            self.closed_histories.remove(0);
        }
    }

    /// Gives a file that opens again the undo history its closed tab had, when the file's
    /// text is the one that history ends with: it never applies to a file changed since.
    pub(super) fn restore_history(&mut self, editor: &mut Editor) {
        let Some(at) = self
            .closed_histories
            .iter()
            .position(|(path, _)| *path == editor.path)
        else {
            return;
        };
        let (_, mut history) = self.closed_histories.remove(at);
        if history.unpark(&editor.text) {
            editor.history = history;
        }
    }

    /// Gives each open editor and viewer the language the plugins now give its file. An
    /// editor is colored again on its next frame; a viewer's file can be large, so it is
    /// colored on a background thread.
    pub(super) fn recolor_tabs(&mut self) {
        let mut jobs = Vec::new();
        for tab in &mut self.tabs {
            match tab {
                Tab::Editor(editor) => {
                    let language = self.languages.shared(&editor.path);
                    if editor.language.as_deref() != language.as_deref() {
                        editor.language = language;
                    }
                }
                Tab::Viewer(viewer) => {
                    let language = self.languages.shared(&viewer.path);
                    if !viewer.colored_in(language.as_deref()) {
                        jobs.push((viewer.path.clone(), viewer.recolor_job(language)));
                    }
                }
                Tab::Diff
                | Tab::Output { .. }
                | Tab::Web(_)
                | Tab::Commit(_)
                | Tab::MultiReview(_)
                | Tab::Chat
                | Tab::Settings(_)
                | Tab::Welcome => {}
            }
        }
        for (path, job) in jobs {
            self.spawn(move || Msg::Recolored(path, job()));
        }
    }
}

fn last_text_focus_key() -> egui::Id {
    egui::Id::unique("tiny-last-text-focus")
}

/// Keeps the last text field that had the keyboard focus. Opening a menu takes the focus away,
/// so the Edit menu needs to know which field Cut, Copy and Paste were meant for.
pub(super) fn remember_text_focus(ctx: &Context) {
    let Some(focused) = ctx.memory(egui::Memory::focused) else {
        return;
    };
    if egui::text_edit::TextEditState::load(ctx, focused).is_some() {
        ctx.data_mut(|data| data.insert_temp(last_text_focus_key(), focused));
    }
}

/// The text field [`remember_text_focus`] kept, while it still has an edit state.
pub(crate) fn last_text_focus(ctx: &Context) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp::<egui::Id>(last_text_focus_key()))
        .filter(|id| egui::text_edit::TextEditState::load(ctx, *id).is_some())
}

/// Cut, copy, paste or select all for a plain text field, from a menu. The menu's click takes
/// the focus away, which in egui also drops the field's selection; [`restore_text_field`] gives
/// both back until egui delivers the system's clipboard event to the field.
pub(crate) fn text_field_clipboard(ctx: &Context, field: egui::Id, clip: Clip) {
    let range = match clip {
        // The field clamps the end to its text when it next lays out.
        Clip::SelectAll => Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(usize::MAX),
        )),
        Clip::Cut | Clip::Copy | Clip::Paste => {
            selection_at_frame_start(ctx, field).or_else(|| {
                egui::text_edit::TextEditState::load(ctx, field)
                    .and_then(|state| state.cursor.char_range())
            })
        }
    };
    let command = match clip {
        Clip::Cut => Some(egui::ViewportCommand::RequestCut),
        Clip::Copy => Some(egui::ViewportCommand::RequestCopy),
        Clip::Paste => Some(egui::ViewportCommand::RequestPaste),
        Clip::SelectAll => None,
    };
    let pending = PendingClip {
        field,
        range,
        asked: ctx.cumulative_frame_nr(),
    };
    ctx.data_mut(|data| data.insert_temp(pending_clip_key(), pending));
    restore(ctx, field, range);
    if let Some(command) = command {
        ctx.send_viewport_cmd(command);
    }
    ctx.request_repaint();
}

/// A menu's clipboard action waiting for its field to get the focus and the event back.
#[derive(Clone, Copy)]
struct PendingClip {
    field: egui::Id,
    range: Option<egui::text::CCursorRange>,
    asked: u64,
}

fn pending_clip_key() -> egui::Id {
    egui::Id::unique("tiny-pending-clip-field")
}

/// Frames from a menu's Cut, Copy or Paste to the clipboard event: eframe runs the request
/// after painting the next frame and delivers the event on the one after.
const CLIP_EVENT_FRAMES: u64 = 2;

fn restore(ctx: &Context, field: egui::Id, range: Option<egui::text::CCursorRange>) {
    ctx.memory_mut(|memory| memory.request_focus(field));
    if let (Some(range), Some(mut state)) =
        (range, egui::text_edit::TextEditState::load(ctx, field))
    {
        state.cursor.set_char_range(Some(range));
        state.store(ctx, field);
    }
}

/// Runs before the panels each frame: keeps the focus and selection of the field a menu's
/// clipboard action was meant for until its event arrives, so the field reads the event.
/// Another click, key or typed text ends the wait; so does an empty clipboard's missing paste.
pub(super) fn restore_text_field(ctx: &Context) {
    let Some(pending) = ctx.data(|data| data.get_temp::<PendingClip>(pending_clip_key())) else {
        return;
    };
    let (clip, other) = ctx.input(|input| {
        let clip = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
            )
        });
        let other = input.pointer.any_pressed()
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)
                )
            });
        (clip, other)
    });
    let waiting = ctx.cumulative_frame_nr() <= pending.asked + CLIP_EVENT_FRAMES;
    if other || (!clip && !waiting) {
        return ctx.data_mut(|data| data.remove::<PendingClip>(pending_clip_key()));
    }
    let focused = ctx.memory(|memory| memory.has_focus(pending.field));
    if clip || !focused {
        restore(ctx, pending.field, pending.range);
    }
    if clip {
        ctx.data_mut(|data| data.remove::<PendingClip>(pending_clip_key()));
    }
    ctx.request_repaint();
}

fn right_click_selection_key() -> egui::Id {
    egui::Id::unique("tiny-right-click-selection")
}

fn frame_selection_key() -> egui::Id {
    egui::Id::unique("tiny-frame-selection")
}

/// The focused field's selection as this frame began, before any widget moved it. A menu's
/// click ends the field's focus within the frame, and egui's next pass drops its selection.
fn selection_at_frame_start(ctx: &Context, field: egui::Id) -> Option<egui::text::CCursorRange> {
    ctx.data(|data| data.get_temp::<(egui::Id, egui::text::CCursorRange)>(frame_selection_key()))
        .filter(|(focused, _)| *focused == field)
        .map(|(_, range)| range)
}

/// Runs before the panels each frame: records the focused field's selection, and keeps it
/// through a right click. egui moves the caret to any press, the secondary button's too, so
/// the context menu's Cut and Copy would find nothing selected; the next frame puts it back.
pub(super) fn keep_text_selection(ctx: &Context) {
    let kept = ctx.data_mut(|data| {
        let kept =
            data.get_temp::<(egui::Id, egui::text::CCursorRange)>(right_click_selection_key());
        data.remove::<(egui::Id, egui::text::CCursorRange)>(right_click_selection_key());
        kept
    });
    if let Some((field, range)) = kept {
        restore(ctx, field, Some(range));
        ctx.request_repaint();
    }
    let selection = ctx.memory(egui::Memory::focused).and_then(|field| {
        egui::text_edit::TextEditState::load(ctx, field)
            .and_then(|state| state.cursor.char_range())
            .map(|range| (field, range))
    });
    let right_press = ctx.input(|input| {
        input.pointer.button_pressed(egui::PointerButton::Secondary)
            && !input.pointer.button_pressed(egui::PointerButton::Primary)
    });
    ctx.data_mut(|data| {
        match selection {
            Some(selection) => {
                data.insert_temp(frame_selection_key(), selection);
            }
            None => data.remove::<(egui::Id, egui::text::CCursorRange)>(frame_selection_key()),
        }
        if let Some(selection) = selection.filter(|(_, range)| right_press && !range.is_empty()) {
            data.insert_temp(right_click_selection_key(), selection);
        }
    });
}
