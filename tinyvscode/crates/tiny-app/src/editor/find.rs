//! In-buffer Find & Replace bar (`Cmd/Ctrl+F` Find, `Cmd/Ctrl+Alt+F` Replace).
//!
//! Uses [`tiny_search::find_spans`] so smart-case, whole-word, and regex behavior match
//! workspace search identically. `Replace` and `Replace All` commit through `Editor::changed`
//! so `Cmd/Ctrl+Z` undoes `Replace All` in a single step.

use std::time::Instant;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Color32, Galley, Id, Key, Margin, Modifiers, Pos2, RichText, Ui};
use tiny_search::{Query, find_spans};

use crate::editor::files::Editor;
use crate::look::design::{self, IconButton};
use crate::look::icons;

#[derive(Debug, Default)]
pub struct BufferFindState {
    pub open: bool,
    pub show_replace: bool,
    focus_query: bool,
    pub query: Query,
    pub replace_with: String,
    pub active: usize,
    cached_key: Option<(u64, Query)>,
    /// Matched `(byte_start, byte_end, char_start, char_end)` spans in `editor.text`.
    matches: Vec<(usize, usize, usize, usize)>,
    error: Option<String>,
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent per-frame button/key intents collected from the find bar UI"
)]
struct BarIntents {
    jump_to_active: bool,
    close_now: bool,
    replace_one: bool,
    replace_all: bool,
}

impl BufferFindState {
    pub fn open_bar(&mut self, with_replace: bool, seed: Option<String>) {
        self.open = true;
        self.show_replace |= with_replace;
        self.focus_query = true;
        if let Some(seed) = seed.filter(|s| !s.is_empty() && !s.contains('\n')) {
            self.query.text = seed;
            self.cached_key = None;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_query = false;
    }

    pub fn refresh(&mut self, text: &str, text_hash: u64) {
        if !self.open || self.query.text.is_empty() {
            self.matches.clear();
            self.error = None;
            self.cached_key = None;
            return;
        }
        let key = (text_hash, self.query.clone());
        if self.cached_key.as_ref() == Some(&key) {
            return;
        }
        match find_spans(text, &self.query) {
            Ok(byte_spans) => {
                self.matches = byte_spans_to_chars(text, &byte_spans);
                if self.matches.is_empty() {
                    self.active = 0;
                } else {
                    self.active = self.active.min(self.matches.len() - 1);
                }
                self.error = None;
            }
            Err(err) => {
                self.matches.clear();
                self.active = 0;
                self.error = Some(err.to_string());
            }
        }
        self.cached_key = Some(key);
    }

    pub fn show_bar(&mut self, ui: &mut Ui, editor_text: &mut String, dirty: &mut EditorEdit<'_>) {
        if !self.open {
            return;
        }
        let mut intents = self.draw_find_rows(ui);
        self.refresh(editor_text, super::view::hash_str(editor_text));
        if intents.replace_one {
            self.apply_replace_one(ui.ctx(), editor_text, dirty);
            intents.jump_to_active = true;
        } else if intents.replace_all {
            self.apply_replace_all(ui.ctx(), editor_text, dirty);
        }
        if intents.jump_to_active {
            self.focus_active_match(editor_text, dirty);
        }
        if intents.close_now {
            self.close();
            if let Some(id) = dirty.widget {
                ui.ctx().memory_mut(|m| m.request_focus(id));
            }
        }
    }

    fn draw_find_rows(&mut self, ui: &mut Ui) -> BarIntents {
        let mut out = BarIntents::default();
        egui::Frame::NONE
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(Margin::symmetric(design::PAD, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let toggle_lbl =
                        [icons::COLLAPSED, icons::EXPANDED][usize::from(self.show_replace)];
                    if ui
                        .add(IconButton::new(toggle_lbl, "Toggle Replace"))
                        .clicked()
                    {
                        self.show_replace = !self.show_replace;
                    }
                    let q_edit = ui.add(
                        egui::TextEdit::singleline(&mut self.query.text)
                            .hint_text("Find")
                            .desired_width(210.0),
                    );
                    if std::mem::take(&mut self.focus_query) {
                        q_edit.request_focus();
                    }
                    if q_edit.changed() {
                        self.cached_key = None;
                        out.jump_to_active = true;
                    }
                    if q_edit.has_focus() {
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            out.close_now = true;
                        } else if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                            self.step_match(false);
                            out.jump_to_active = true;
                        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                            self.step_match(true);
                            out.jump_to_active = true;
                        }
                    }
                    for (flag, lbl, tip) in [
                        (&mut self.query.match_case, "Aa", "Match Case"),
                        (&mut self.query.whole_word, "ab", "Match Whole Word"),
                        (&mut self.query.regex, ".*", "Use Regular Expression"),
                    ] {
                        if ui.add(IconButton::toggle(lbl, tip, *flag)).clicked() {
                            *flag = !*flag;
                            self.cached_key = None;
                            out.jump_to_active = true;
                        }
                    }
                    ui.label(self.status_label(ui));
                    for (icon, tip, forward) in [
                        (icons::PREVIOUS, "Previous Match (Shift+Enter)", false),
                        (icons::NEXT, "Next Match (Enter)", true),
                    ] {
                        if ui.add(IconButton::new(icon, tip)).clicked() {
                            self.step_match(forward);
                            out.jump_to_active = true;
                        }
                    }
                    if ui
                        .add(IconButton::new(icons::CLOSE, "Close (Escape)"))
                        .clicked()
                    {
                        out.close_now = true;
                    }
                });
                if self.show_replace {
                    ui.horizontal(|ui| {
                        ui.add_space(design::ICON_BUTTON + design::UNIT);
                        let r_edit = ui.add(
                            egui::TextEdit::singleline(&mut self.replace_with)
                                .hint_text("Replace")
                                .desired_width(210.0),
                        );
                        if r_edit.has_focus()
                            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                        {
                            out.close_now = true;
                        }
                        if ui
                            .add_enabled(!self.matches.is_empty(), egui::Button::new("Replace"))
                            .clicked()
                        {
                            out.replace_one = true;
                        }
                        if ui
                            .add_enabled(!self.matches.is_empty(), egui::Button::new("Replace All"))
                            .clicked()
                        {
                            out.replace_all = true;
                        }
                    });
                }
            });
        out
    }

    fn status_label(&self, ui: &Ui) -> RichText {
        if let Some(err) = &self.error {
            RichText::new(err)
                .size(design::SMALL)
                .color(ui.visuals().error_fg_color)
        } else if self.query.text.is_empty() {
            RichText::new("").size(design::SMALL)
        } else if self.matches.is_empty() {
            RichText::new("No results")
                .size(design::SMALL)
                .color(ui.visuals().weak_text_color())
        } else {
            RichText::new(format!("{}/{}", self.active + 1, self.matches.len()))
                .size(design::SMALL)
                .color(ui.visuals().weak_text_color())
        }
    }

    pub fn paint_highlights(&self, ui: &Ui, galley: &Galley, origin: Pos2, accent: Color32) {
        if !self.open || self.matches.is_empty() {
            return;
        }
        let painter = ui.painter();
        let passive = accent.gamma_multiply(0.24);
        let active_fill = accent.gamma_multiply(0.50);
        for (idx, &(_, _, c_start, c_end)) in self.matches.iter().enumerate() {
            let p1 = galley.pos_from_cursor(CCursor::new(c_start));
            let p2 = galley.pos_from_cursor(CCursor::new(c_end));
            if (p1.min.y - p2.min.y).abs() < 1.0 {
                let rect =
                    egui::Rect::from_min_max(origin + p1.min.to_vec2(), origin + p2.max.to_vec2());
                if ui.clip_rect().intersects(rect) {
                    painter.rect_filled(
                        rect,
                        2.0,
                        if idx == self.active {
                            active_fill
                        } else {
                            passive
                        },
                    );
                }
            }
        }
    }

    fn step_match(&mut self, forward: bool) {
        let len = self.matches.len();
        if len == 0 {
            return;
        }
        self.active = if forward {
            (self.active + 1) % len
        } else {
            (self.active + len - 1) % len
        };
    }

    fn focus_active_match(&self, text: &str, dirty: &mut EditorEdit<'_>) {
        let Some(&(b_start, _, c_start, _)) = self.matches.get(self.active) else {
            return;
        };
        *dirty.cursor = Some(c_start);
        let line =
            u32::try_from(text[..b_start].bytes().filter(|&b| b == b'\n').count() + 1).unwrap_or(1);
        *dirty.scroll_to_line = Some(line);
    }

    fn apply_replace_one(
        &mut self,
        ctx: &egui::Context,
        text: &mut String,
        dirty: &mut EditorEdit<'_>,
    ) {
        let Some(&(b_start, b_end, c_start, _)) = self.matches.get(self.active) else {
            return;
        };
        text.replace_range(b_start..b_end, &self.replace_with);
        dirty.mark_changed(ctx, c_start + self.replace_with.chars().count());
        self.cached_key = None;
        self.refresh(text, super::view::hash_str(text));
    }

    fn apply_replace_all(
        &mut self,
        ctx: &egui::Context,
        text: &mut String,
        dirty: &mut EditorEdit<'_>,
    ) {
        if let Ok((replaced, count)) =
            tiny_search::replace_all_text(text, &self.query, &self.replace_with)
            && count > 0
        {
            *text = replaced;
            dirty.mark_changed(ctx, (*dirty.cursor).unwrap_or(0).min(text.chars().count()));
            self.cached_key = None;
            self.refresh(text, super::view::hash_str(text));
        }
    }
}

pub struct EditorEdit<'a> {
    pub widget: Option<Id>,
    pub cursor: &'a mut Option<usize>,
    pub scroll_to_line: &'a mut Option<u32>,
    pub dirty_flag: &'a mut bool,
    pub revision: &'a mut u64,
}

impl<'a> EditorEdit<'a> {
    pub fn from_editor(editor: &'a mut Editor) -> (&'a mut String, Self) {
        let widget = editor.view.widget;
        (
            &mut editor.text,
            Self {
                widget,
                cursor: &mut editor.cursor,
                scroll_to_line: &mut editor.scroll_to_line,
                dirty_flag: &mut editor.dirty,
                revision: &mut editor.revision,
            },
        )
    }

    fn mark_changed(&mut self, ctx: &egui::Context, caret_chars: usize) {
        *self.cursor = Some(caret_chars);
        *self.dirty_flag = true;
        *self.revision = self.revision.wrapping_add(1);
        if let Some(id) = self.widget {
            let mut state = TextEditState::load(ctx, id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(caret_chars))));
            state.store(ctx, id);
        }
    }
}

pub fn show_editor_find_bar(ui: &mut Ui, editor: &mut Editor) {
    if !editor.view.find.open {
        return;
    }
    let mut find = std::mem::take(&mut editor.view.find);
    let prev_rev = editor.revision;
    {
        let (text, mut edit) = EditorEdit::from_editor(editor);
        find.show_bar(ui, text, &mut edit);
    }
    if editor.revision != prev_rev {
        editor.changed(Instant::now());
    }
    editor.view.find = find;
}

fn byte_spans_to_chars(text: &str, spans: &[(usize, usize)]) -> Vec<(usize, usize, usize, usize)> {
    let mut out = Vec::with_capacity(spans.len());
    let mut byte_pos = 0usize;
    let mut char_pos = 0usize;
    for &(b_start, b_end) in spans {
        if b_start < byte_pos || b_end > text.len() {
            continue;
        }
        char_pos += text[byte_pos..b_start].chars().count();
        let c_start = char_pos;
        char_pos += text[b_start..b_end].chars().count();
        let c_end = char_pos;
        byte_pos = b_end;
        out.push((b_start, b_end, c_start, c_end));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_find_maps_utf8_byte_spans_to_char_indices_and_steps() {
        let text = "const café = 1;\nconst café_2 = café;\n";
        let mut find = BufferFindState::default();
        find.open_bar(true, Some("café".into()));
        find.query.whole_word = true;
        find.refresh(text, 7);
        assert_eq!(find.matches.len(), 2);
        find.step_match(true);
        assert_eq!(find.active, 1);
        find.step_match(true);
        assert_eq!(find.active, 0);
    }
}
