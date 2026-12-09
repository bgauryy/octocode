//! Structural `Selection: Expand Selection`, `Selection: Shrink Selection`, and `Go to Bracket`.
//!
//! Uses bounded `±32 KiB` structural scanning (identifiers, dotted/scoped paths, string literals,
//! balanced `()` / `[]` / `{}` pairs, trimmed/full lines, indentation blocks, and buffer bounds)
//! so expansion stays microsecond-fast on `16 MiB` files without requiring a heavy AST runtime.

use eframe::egui::Context;

use super::brackets::{TextVersion, enclosing_bracket_pair};
use super::edit_ops::keys::selection as current_selection;
use super::files::Editor;
use super::view::{put_cursor, select};

mod language;
use language::language_range;

const MAX_SCAN_CHARS: usize = 32_768;
const MAX_HISTORY_DEPTH: usize = 32;

/// Per-editor stack of previous `(lo, hi)` character selections for `Shrink Selection`.
#[derive(Debug, Default)]
pub struct SelectionStack {
    revision: u64,
    last_range: Option<(usize, usize)>,
    history: Vec<(usize, usize)>,
    language: Option<std::sync::Arc<tiny_core::grammar::Language>>,
}

impl SelectionStack {
    pub fn clear(&mut self) {
        self.last_range = None;
        self.history.clear();
    }

    pub fn expand(
        &mut self,
        text: &str,
        revision: u64,
        cur: (usize, usize),
    ) -> Option<(usize, usize)> {
        if self.revision != revision || self.last_range != Some(cur) {
            self.revision = revision;
            self.history.clear();
        }
        let ordinary = next_structural_range(text, cur.0, cur.1);
        let structural = self
            .language
            .as_ref()
            .and_then(|lang| language_range(text, cur, lang));
        let next = ordinary
            .into_iter()
            .chain(structural)
            .min_by_key(|(a, b)| b - a)?;
        if self.history.len() >= MAX_HISTORY_DEPTH {
            self.history.remove(0);
        }
        self.history.push(cur);
        self.last_range = Some(next);
        Some(next)
    }

    pub fn shrink(&mut self, revision: u64, cur: (usize, usize)) -> Option<(usize, usize)> {
        if self.revision != revision || self.last_range != Some(cur) {
            self.clear();
            return None;
        }
        let prev = self.history.pop()?;
        self.last_range = Some(prev);
        Some(prev)
    }
}

/// Applies `Expand Selection` (`expand = true`) or `Shrink Selection` (`expand = false`) on `editor`.
pub(crate) fn apply_step(ctx: &Context, editor: &mut Editor, expand: bool) -> bool {
    let Some(id) = editor.view.widget else {
        return false;
    };
    let caret = editor.cursor.unwrap_or(0);
    let cur = current_selection(ctx, editor).unwrap_or((caret, caret));
    editor.view.selection_stack.language = editor.language.clone();
    let target = if expand {
        editor
            .view
            .selection_stack
            .expand(&editor.text, editor.revision, cur)
    } else {
        editor.view.selection_stack.shrink(editor.revision, cur)
    };
    let Some((lo, hi)) = target else {
        return false;
    };
    editor.cursor = Some(hi);
    let offset = editor.view.sel_offset;
    select(
        ctx,
        id,
        lo.saturating_sub(offset),
        hi.saturating_sub(offset),
    );
    ctx.memory_mut(|m| m.request_focus(id));
    true
}

/// Jumps the caret to the matching or innermost enclosing bracket, returning the 1-based target line.
pub(crate) fn apply_goto_bracket(ctx: &Context, editor: &mut Editor) -> Option<u32> {
    let caret = editor.cursor.unwrap_or(0);
    let target = if let Some(language) = editor.language.as_deref() {
        let (open, end) = language_range(&editor.text, (caret, caret), language)?;
        if caret == open || caret == open + 1 {
            end - 1
        } else {
            open
        }
    } else {
        matching_bracket_target(&editor.text, caret, (editor.id, editor.revision))?
    };
    let line = editor.buf.char_to_line(target).saturating_add(1);
    editor.scroll_to_line = Some(line);
    put_cursor(ctx, editor, target);
    Some(line)
}

/// Computes the target character index for `Go to Bracket` from `caret`.
pub fn matching_bracket_target(text: &str, caret: usize, version: TextVersion) -> Option<usize> {
    let (open, close, _) = enclosing_bracket_pair(text, caret, version)?;
    if caret == open {
        Some(close)
    } else if caret == close || caret == close + 1 {
        Some(open)
    } else if caret == open + 1 {
        Some(close)
    } else {
        Some(open)
    }
}

/// Returns the tightest structural `(start_char, end_char)` strictly containing `lo..hi`.
pub fn next_structural_range(text: &str, lo: usize, hi: usize) -> Option<(usize, usize)> {
    if text.is_empty() {
        return None;
    }
    let win_start = lo.saturating_sub(MAX_SCAN_CHARS);
    let (start_byte, _) = text.char_indices().nth(win_start)?;
    let max_take = hi
        .saturating_sub(win_start)
        .saturating_add(MAX_SCAN_CHARS)
        .max(2 * MAX_SCAN_CHARS);
    let chars: Vec<char> = text[start_byte..].chars().take(max_take).collect();
    if chars.is_empty() {
        return None;
    }
    let rel_lo = lo.saturating_sub(win_start).min(chars.len());
    let rel_hi = hi.saturating_sub(win_start).min(chars.len());

    let mut candidates: Vec<(usize, usize)> = Vec::with_capacity(24);
    collect_word_and_chain(&chars, rel_lo, rel_hi, win_start, &mut candidates);
    collect_quotes_and_brackets(&chars, rel_lo, rel_hi, win_start, &mut candidates);
    collect_line_and_indent(&chars, rel_lo, rel_hi, win_start, &mut candidates);

    let total_chars = if win_start == 0 && chars.len() < max_take {
        chars.len()
    } else {
        text.chars().count()
    };
    candidates.push((0, total_chars));

    candidates
        .into_iter()
        .filter(|&(s, e)| s <= lo && hi <= e && (s < lo || e > hi))
        .min_by_key(|&(s, e)| (e - s, lo - s))
}

fn collect_word_and_chain(
    chars: &[char],
    rel_lo: usize,
    rel_hi: usize,
    base: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut probe = rel_lo.min(chars.len().saturating_sub(1));
    if !is_word(chars[probe]) && rel_lo > 0 && is_word(chars[rel_lo - 1]) {
        probe = rel_lo - 1;
    }
    if is_word(chars[probe]) {
        let mut ws = probe;
        while ws > 0 && is_word(chars[ws - 1]) {
            ws -= 1;
        }
        let mut we = probe + 1;
        while we < chars.len() && is_word(chars[we]) {
            we += 1;
        }
        if ws <= rel_lo && rel_hi <= we {
            out.push((base + ws, base + we));
        }
    }
    let is_chain = |c: char| is_word(c) || matches!(c, '.' | ':' | '-');
    let mut cs = rel_lo;
    while cs > 0 && is_chain(chars[cs - 1]) {
        cs -= 1;
    }
    let mut ce = rel_hi;
    while ce < chars.len() && is_chain(chars[ce]) {
        ce += 1;
    }
    if cs < ce {
        out.push((base + cs, base + ce));
    }
}

fn collect_quotes_and_brackets(
    chars: &[char],
    rel_lo: usize,
    rel_hi: usize,
    base: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let mut stack: Vec<(usize, char)> = Vec::new();
    let mut in_quote: Option<(usize, char)> = None;
    let mut in_comment = false;
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if ch == '\n' {
            in_comment = false;
            if in_quote.is_some_and(|(_, q)| q != '`') {
                in_quote = None;
            }
            idx += 1;
            continue;
        }
        if in_comment {
            idx += 1;
            continue;
        }
        if let Some((q_open, q_ch)) = in_quote {
            if ch == '\\' {
                idx += 2;
                continue;
            }
            if ch == q_ch {
                if q_open < rel_lo && rel_hi <= idx {
                    out.push((base + q_open + 1, base + idx));
                }
                if q_open <= rel_lo && rel_hi <= idx + 1 {
                    out.push((base + q_open, base + idx + 1));
                }
                in_quote = None;
            }
            idx += 1;
            continue;
        }
        if ch == '/' && chars.get(idx + 1) == Some(&'/') {
            in_comment = true;
            idx += 2;
            continue;
        }
        if matches!(ch, '"' | '`' | '\'') && !looks_like_lifetime(chars, idx) {
            in_quote = Some((idx, ch));
            idx += 1;
            continue;
        }
        if matches!(ch, '(' | '[' | '{') {
            stack.push((idx, ch));
        } else if matches!(ch, ')' | ']' | '}')
            && let Some((open, open_ch)) = stack.last().copied()
            && matches!((open_ch, ch), ('(', ')') | ('[', ']') | ('{', '}'))
        {
            stack.pop();
            if open < rel_lo && rel_hi <= idx {
                let (ts, te) = trim_inner(chars, open + 1, idx);
                if ts < te && ts <= rel_lo && rel_hi <= te {
                    out.push((base + ts, base + te));
                }
                out.push((base + open + 1, base + idx));
            }
            if open <= rel_lo && rel_hi <= idx + 1 {
                out.push((base + open, base + idx + 1));
            }
        }
        idx += 1;
    }
}

fn looks_like_lifetime(chars: &[char], idx: usize) -> bool {
    chars[idx] == '\''
        && chars
            .get(idx + 1)
            .is_some_and(|c| c.is_alphabetic() || *c == '_')
        && chars.get(idx + 2) != Some(&'\'')
}

fn trim_inner(chars: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && chars[start].is_whitespace() {
        start += 1;
    }
    while end > start && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    (start, end)
}

fn collect_line_and_indent(
    chars: &[char],
    rel_lo: usize,
    rel_hi: usize,
    base: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let mut ls = rel_lo;
    while ls > 0 && chars[ls - 1] != '\n' {
        ls -= 1;
    }
    let mut le = rel_hi;
    while le < chars.len() && chars[le] != '\n' {
        le += 1;
    }
    let (ts, te) = trim_inner(chars, ls, le);
    if ts < te && ts <= rel_lo && rel_hi <= te {
        out.push((base + ts, base + te));
    }
    out.push((base + ls, base + le));

    let indent_of = |line_start: usize, line_end: usize| -> Option<usize> {
        let slice = &chars[line_start..line_end];
        if slice.iter().all(|c| c.is_whitespace()) {
            return None;
        }
        Some(slice.iter().take_while(|&&c| c == ' ' || c == '\t').count())
    };
    let Some(min_indent) = indent_of(ls, le).filter(|&n| n > 0) else {
        return;
    };
    let mut block_s = ls;
    while block_s > 0 {
        let prev_end = block_s - 1;
        let mut prev_s = prev_end;
        while prev_s > 0 && chars[prev_s - 1] != '\n' {
            prev_s -= 1;
        }
        if indent_of(prev_s, prev_end).is_none_or(|ind| ind >= min_indent) {
            block_s = prev_s;
        } else {
            break;
        }
    }
    let mut block_e = le;
    while block_e < chars.len() {
        let next_s = block_e + 1;
        if next_s >= chars.len() {
            break;
        }
        let mut next_e = next_s;
        while next_e < chars.len() && chars[next_e] != '\n' {
            next_e += 1;
        }
        if indent_of(next_s, next_e).is_none_or(|ind| ind >= min_indent) {
            block_e = next_e;
        } else {
            break;
        }
    }
    let (_, trimmed_e) = trim_inner(chars, block_s, block_e);
    if trimmed_e > block_s {
        out.push((base + block_s, base + trimmed_e));
    }
}

#[cfg(test)]
mod tests;
