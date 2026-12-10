//! Native `Cmd+D` (`Selection: Add Next Occurrence`) multi-occurrence selection and
//! simultaneous editing with single-step undo.

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{Color32, Context, Galley, Id, Key, Modifiers, Pos2, Rect, Stroke, Ui};

use crate::editor::files::Editor;
use crate::editor::view::select;
use crate::lsp::text::byte_at;

/// Active secondary occurrence ranges (character indices `start..end`, sorted & disjoint from primary).
#[derive(Debug, Default, Clone)]
pub struct MultiCursor {
    pub ranges: Vec<(usize, usize)>,
}

/// Snapshot taken before `TextEdit` runs when secondary occurrences are active.
#[derive(Debug, Clone)]
pub struct MultiSnapshot {
    primary: (usize, usize),
    old_text: String,
    secondary: Vec<(usize, usize)>,
}

fn word_bounds_at(text: &str, caret: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let pivot = if caret < chars.len() && is_word(chars[caret]) {
        caret
    } else if caret > 0 && caret <= chars.len() && is_word(chars[caret - 1]) {
        caret - 1
    } else {
        return None;
    };
    let mut start = pivot;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = pivot + 1;
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    (start < end).then_some((start, end))
}

fn find_occurrences(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let needle_chars = needle.chars().count();
    let mut out = Vec::new();
    let mut byte_idx = 0usize;
    let mut char_idx = 0usize;
    while let Some(rel) = haystack[byte_idx..].find(needle) {
        let match_byte = byte_idx + rel;
        char_idx += haystack[byte_idx..match_byte].chars().count();
        out.push((char_idx, char_idx + needle_chars));
        byte_idx = match_byte + needle.len();
        char_idx += needle_chars;
    }
    out
}

impl MultiCursor {
    /// Whether secondary cursors are placed.
    pub fn is_active(&self) -> bool {
        !self.ranges.is_empty()
    }

    pub fn clear(&mut self) {
        self.ranges.clear();
    }

    /// Alt+click: the selection the widget had before the click (`before`) stays as another
    /// cursor beside the clicked one (`now`); a click on an existing cursor takes it away.
    pub fn add_at_click(&mut self, before: (usize, usize), now: (usize, usize)) {
        if let Some(at) = self.ranges.iter().position(|r| *r == now) {
            self.ranges.remove(at);
            return;
        }
        if before != now && !self.ranges.contains(&before) {
            self.ranges.push(before);
            self.ranges.sort_by_key(|r| r.0);
        }
    }

    /// Consumes `Escape` to collapse secondary selections while keeping the primary caret.
    pub fn take_escape(&mut self, ui: &mut Ui) -> bool {
        if self.ranges.is_empty() {
            return false;
        }
        let escaped = ui.input_mut(|i| tiny_ui::input::take_key(i, Modifiers::NONE, Key::Escape));
        if escaped {
            self.ranges.clear();
        }
        escaped
    }

    pub fn snapshot(&self, ctx: &Context, id: Id, text: &str) -> Option<MultiSnapshot> {
        if self.ranges.is_empty() {
            return None;
        }
        let range = TextEditState::load(ctx, id)?.cursor.char_range()?;
        let (a, b): (usize, usize) = (range.primary.index.into(), range.secondary.index.into());
        Some(MultiSnapshot {
            primary: (a.min(b), a.max(b)),
            old_text: text.to_owned(),
            secondary: self.ranges.clone(),
        })
    }

    /// Replays the primary edit across all secondary ranges in `editor.text` and updates ranges.
    pub fn replay_edit(
        &mut self,
        ctx: &Context,
        id: Id,
        text: &mut String,
        snap: &MultiSnapshot,
    ) -> Option<usize> {
        let Some((edit_start, old_end, inserted)) =
            diff_single_edit(&snap.old_text, text, snap.primary)
        else {
            self.ranges.clear();
            return None;
        };
        let removed_chars = old_end.saturating_sub(edit_start);
        let rel_offset = edit_start.saturating_sub(snap.primary.0);
        let ins_chars = inserted.chars().count();
        let shift_pos = |val: usize, add: usize, sub: usize| -> usize {
            val.saturating_add(add).saturating_sub(sub)
        };

        let mut targets: Vec<(usize, usize)> = snap
            .secondary
            .iter()
            .map(|&(s, e)| {
                let target_s = (s + rel_offset).min(e);
                let target_e = if snap.primary.0 < snap.primary.1
                    && removed_chars == snap.primary.1 - snap.primary.0
                {
                    e
                } else {
                    (target_s + removed_chars).min(snap.old_text.chars().count())
                };
                if target_s > snap.primary.0 {
                    (
                        shift_pos(target_s, ins_chars, removed_chars),
                        shift_pos(target_e, ins_chars, removed_chars),
                    )
                } else {
                    (target_s, target_e)
                }
            })
            .collect();
        targets.sort_by_key(|b| std::cmp::Reverse(b.0));

        let mut primary_caret = edit_start + ins_chars;
        for &(t_start, t_end) in &targets {
            let b_from = byte_at(text, t_start);
            let b_to = byte_at(text, t_end);
            if b_from <= b_to && b_to <= text.len() {
                text.replace_range(b_from..b_to, &inserted);
                if t_start < edit_start {
                    primary_caret = shift_pos(primary_caret, ins_chars, t_end - t_start);
                }
            }
        }

        let mut all_old: Vec<(usize, bool)> = snap
            .secondary
            .iter()
            .map(|&(s, _)| (s + rel_offset, false))
            .collect();
        all_old.push((edit_start, true));
        all_old.sort_by_key(|&(pos, _)| pos);
        let mut total_added = 0usize;
        let mut total_removed = 0usize;
        let mut new_secondary = Vec::with_capacity(snap.secondary.len());
        for (old_pos, is_primary) in all_old {
            let new_pos = shift_pos(old_pos, total_added + ins_chars, total_removed);
            total_added += ins_chars;
            total_removed += removed_chars;
            if is_primary {
                primary_caret = new_pos;
            } else {
                new_secondary.push((new_pos, new_pos));
            }
        }
        self.ranges = new_secondary;
        let mut state = TextEditState::load(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(primary_caret))));
        state.store(ctx, id);
        Some(primary_caret)
    }

    pub fn paint(&self, ui: &Ui, galley: &Galley, origin: Pos2, accent: Color32) {
        if self.ranges.is_empty() {
            return;
        }
        let fill = accent.gamma_multiply(0.26);
        let caret_stroke = Stroke::new(1.5, accent);
        let clip = ui.clip_rect();
        let painter = ui.painter();
        for &(start, end) in &self.ranges {
            let c0 = galley.layout_from_cursor(CCursor::new(start));
            let c1 = galley.layout_from_cursor(CCursor::new(end));
            let Some(row) = galley.rows.get(c0.row) else {
                continue;
            };
            let x0 = origin.x + row.pos.x + row.x_offset(c0.column);
            let y0 = origin.y + row.min_y();
            let y1 = origin.y + row.max_y();
            if start == end {
                if y1 >= clip.min.y && y0 <= clip.max.y {
                    painter.line_segment([Pos2::new(x0, y0), Pos2::new(x0, y1)], caret_stroke);
                }
            } else if c0.row == c1.row {
                let x1 = origin.x + row.pos.x + row.x_offset(c1.column);
                let rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1.max(x0 + 2.0), y1));
                if clip.intersects(rect) {
                    painter.rect_filled(rect, 2.0, fill);
                }
            }
        }
    }
}

fn diff_single_edit(
    old_text: &str,
    new_text: &str,
    _primary: (usize, usize),
) -> Option<(usize, usize, String)> {
    if old_text == new_text {
        return None;
    }
    let old_chars: Vec<char> = old_text.chars().collect();
    let new_chars: Vec<char> = new_text.chars().collect();
    let mut prefix = 0usize;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix] == new_chars[prefix]
    {
        prefix += 1;
    }
    let mut old_end = old_chars.len();
    let mut new_end = new_chars.len();
    while old_end > prefix && new_end > prefix && old_chars[old_end - 1] == new_chars[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    let inserted: String = new_chars[prefix..new_end].iter().collect();
    Some((prefix, old_end, inserted))
}

/// `Cmd+D` (`Selection: Add Next Occurrence`): selects the word at the caret on first press,
/// then adds subsequent occurrences on repeated presses.
pub fn add_next_occurrence(ctx: &Context, editor: &mut Editor) -> bool {
    let Some(id) = editor.view.widget else {
        return add_next_headless(editor);
    };
    let state = TextEditState::load(ctx, id).unwrap_or_default();
    let (start, end) = state
        .cursor
        .char_range()
        .map(|r| {
            let (a, b): (usize, usize) = (r.primary.index.into(), r.secondary.index.into());
            (a.min(b), a.max(b))
        })
        .or_else(|| editor.cursor.map(|c| (c, c)))
        .unwrap_or((0, 0));

    if start == end {
        let Some((ws, we)) = word_bounds_at(&editor.text, start) else {
            return false;
        };
        editor.view.multi.clear();
        select(ctx, id, ws, we);
        editor.cursor = Some(we);
        ctx.request_repaint();
        return true;
    }

    let needle: String = editor.text.chars().skip(start).take(end - start).collect();
    let all = find_occurrences(&editor.text, &needle);
    if all.len() <= 1 {
        return false;
    }
    let is_taken =
        |cand: &(usize, usize)| *cand == (start, end) || editor.view.multi.ranges.contains(cand);
    let next = all
        .iter()
        .copied()
        .find(|cand| cand.0 >= end && !is_taken(cand))
        .or_else(|| all.iter().copied().find(|cand| !is_taken(cand)));
    let Some((ns, ne)) = next else {
        return false;
    };
    if !editor.view.multi.ranges.contains(&(start, end)) {
        editor.view.multi.ranges.push((start, end));
        editor.view.multi.ranges.sort_by_key(|r| r.0);
    }
    select(ctx, id, ns, ne);
    editor.cursor = Some(ne);
    let line = editor.text.chars().take(ns).filter(|c| *c == '\n').count() + 1;
    editor.scroll_to_line = u32::try_from(line).ok();
    ctx.request_repaint();
    true
}

fn add_next_headless(editor: &mut Editor) -> bool {
    let caret = editor.cursor.unwrap_or(0);
    let Some((ws, we)) = word_bounds_at(&editor.text, caret) else {
        return false;
    };
    let needle: String = editor.text.chars().skip(ws).take(we - ws).collect();
    let all = find_occurrences(&editor.text, &needle);
    if let Some(&(ns, ne)) = all.iter().find(|&&(s, _)| s >= we) {
        editor.view.multi.ranges.push((ws, we));
        editor.cursor = Some(ne);
        let _ = ns;
        return true;
    }
    false
}

/// Applies simultaneous replacement across `primary` and all `multi.ranges` as one undo step
/// (callable directly in headless tests as well).
#[cfg(test)]
pub fn replace_all_selected(editor: &mut Editor, primary: (usize, usize), replacement: &str) {
    let old = editor.text.clone();
    let b0 = byte_at(&editor.text, primary.0);
    let b1 = byte_at(&editor.text, primary.1);
    editor.text.replace_range(b0..b1, replacement);
    let snap = MultiSnapshot {
        primary,
        old_text: old,
        secondary: editor.view.multi.ranges.clone(),
    };
    let ctx = tiny_ui::typeface::test_context();
    let id = Id::unique("test-multi");
    let caret = editor
        .view
        .multi
        .replay_edit(&ctx, id, &mut editor.text, &snap);
    editor.cursor = caret;
    editor.typed(std::time::Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn multi_cursor_replaces_all_occurrences_and_undoes_in_one_step() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("demo.rs");
        std::fs::write(&path, "let count = 1;\nlet next = count + count;\n").unwrap();
        let mut ed = Editor::open(&path).unwrap();
        let all = find_occurrences(&ed.text, "count");
        assert_eq!(all.len(), 3);
        ed.view.multi.ranges = vec![all[0], all[1]];
        replace_all_selected(&mut ed, all[2], "total");
        assert_eq!(ed.text, "let total = 1;\nlet next = total + total;\n");

        // Single undo restores all three occurrences together.
        ed.undo(Instant::now());
        assert_eq!(ed.text, "let count = 1;\nlet next = count + count;\n");
    }

    #[test]
    fn alt_click_keeps_the_old_caret_and_a_second_click_takes_a_cursor_away() {
        let mut multi = MultiCursor::default();
        multi.add_at_click((2, 2), (9, 9));
        multi.add_at_click((9, 9), (5, 5));
        assert_eq!(multi.ranges, vec![(2, 2), (9, 9)]);
        multi.add_at_click((5, 5), (2, 2));
        assert_eq!(multi.ranges, vec![(9, 9)]);
    }
}
