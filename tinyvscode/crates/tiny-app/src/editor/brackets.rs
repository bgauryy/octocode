//! Native Bracket Pair Colorization and Active Bracket Pair Guides.
//! Replaces Bracket Pair Colorizer / Indent Rainbow directly in the core layouter & painter.

use std::cell::Cell;

use eframe::egui::text::{CCursor, LayoutJob, LayoutSection};
use eframe::egui::{Color32, Galley, Pos2, Rect, Stroke, StrokeKind, Ui};

use crate::editor::highlight::CodeColors;

/// Maximum characters scanned in each direction from the caret when locating the innermost
/// enclosing bracket pair, bounding per-frame work to microseconds even on huge files.
const MAX_BRACKET_SCAN_CHARS: usize = 32_768;

type BracketCacheEntry = (usize, u64, usize, Option<(usize, usize, usize)>);

thread_local! {
    static BRACKET_CACHE: Cell<Option<BracketCacheEntry>> = const { Cell::new(None) };
    #[cfg(test)]
    static BRACKET_SCANS: Cell<usize> = const { Cell::new(0) };
}

/// FNV-1a over `bytes`: a fast, non-cryptographic text key for the editor's caches.
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn bracket_palette(colors: &CodeColors) -> [Color32; 4] {
    // Yellow, magenta, cyan, blue from the active theme's ANSI palette.
    [
        colors.ansi[2],
        colors.ansi[4],
        colors.ansi[5],
        colors.ansi[3],
    ]
}

const fn is_open_bracket(ch: char) -> bool {
    matches!(ch, '(' | '[' | '{')
}

const fn is_close_bracket(ch: char) -> bool {
    matches!(ch, ')' | ']' | '}')
}

const fn brackets_match(open: char, close: char) -> bool {
    matches!((open, close), ('(', ')') | ('[', ']') | ('{', '}'))
}

/// Colors brackets only inside `byte_window`, seeding initial nesting depth from prefix bytes
/// so large files never split tens of thousands of off-viewport `LayoutSection`s.
pub fn tint_brackets_in_range(
    job: &mut LayoutJob,
    text: &str,
    colors: &CodeColors,
    byte_window: std::ops::Range<usize>,
) {
    let palette = bracket_palette(colors);
    let mismatch_color = colors.ansi[0];
    let mut stack: Vec<char> = Vec::new();
    for &b in text
        .as_bytes()
        .get(..byte_window.start.min(text.len()))
        .unwrap_or(&[])
    {
        match b {
            b'(' | b'[' | b'{' => stack.push(char::from(b)),
            b')' | b']' | b'}'
                if stack
                    .last()
                    .copied()
                    .is_some_and(|open| brackets_match(open, char::from(b))) =>
            {
                stack.pop();
            }
            _ => {}
        }
    }
    let mut rebuilt: Vec<LayoutSection> = Vec::with_capacity(job.sections.len() + 32);

    for section in job.sections.drain(..) {
        let (base, sec_end): (usize, usize) = (
            section.byte_range.start.into(),
            section.byte_range.end.into(),
        );
        if section.format.color != colors.plain
            || sec_end <= byte_window.start
            || base >= byte_window.end
        {
            rebuilt.push(section);
            continue;
        }
        let slice = match text.get(base..sec_end) {
            Some(s)
                if s.bytes()
                    .any(|b| matches!(b, b'(' | b')' | b'[' | b']' | b'{' | b'}')) =>
            {
                s
            }
            _ => {
                rebuilt.push(section);
                continue;
            }
        };
        let mut run_start = 0usize;
        for (rel, ch) in slice.char_indices() {
            let color = if is_open_bracket(ch) {
                let c = palette[stack.len() % palette.len()];
                stack.push(ch);
                Some(c)
            } else if is_close_bracket(ch) {
                if let Some(top) = stack.last().copied()
                    && brackets_match(top, ch)
                {
                    stack.pop();
                    Some(palette[stack.len() % palette.len()])
                } else {
                    Some(mismatch_color)
                }
            } else {
                None
            };
            if let Some(bracket_color) = color {
                if run_start < rel {
                    let mut part = section.clone();
                    if run_start > 0 {
                        part.leading_space = 0.0;
                    }
                    part.byte_range = (base + run_start).into()..(base + rel).into();
                    rebuilt.push(part);
                }
                let end = rel + ch.len_utf8();
                let mut part = section.clone();
                if run_start > 0 || rel > 0 {
                    part.leading_space = 0.0;
                }
                part.byte_range = (base + rel).into()..(base + end).into();
                part.format.color = bracket_color;
                rebuilt.push(part);
                run_start = end;
            }
        }
        if run_start < slice.len() {
            let mut tail = section;
            if run_start > 0 {
                tail.leading_space = 0.0;
            }
            tail.byte_range = (base + run_start).into()..sec_end.into();
            rebuilt.push(tail);
        }
    }
    job.sections = rebuilt;
}

/// Finds `(open_char_idx, close_char_idx, depth)` of the innermost bracket pair enclosing or
/// immediately touching `caret_char`, ignoring brackets inside simple quotes and `//` comments.
pub fn enclosing_bracket_pair(text: &str, caret_char: usize) -> Option<(usize, usize, usize)> {
    if text.is_empty() {
        return None;
    }
    let hash = fnv1a64(text.as_bytes());
    if let Some((len, cached_hash, cached_caret, cached)) = BRACKET_CACHE.with(Cell::get)
        && len == text.len()
        && cached_hash == hash
        && cached_caret == caret_char
    {
        return cached;
    }
    #[cfg(test)]
    BRACKET_SCANS.with(|c| c.set(c.get() + 1));

    let found = scan_enclosing_bracket_pair(text, caret_char);
    BRACKET_CACHE.with(|c| c.set(Some((text.len(), hash, caret_char, found))));
    found
}

fn scan_enclosing_bracket_pair(text: &str, caret_char: usize) -> Option<(usize, usize, usize)> {
    let window_start = caret_char.saturating_sub(MAX_BRACKET_SCAN_CHARS);
    let (start_byte, _) = text.char_indices().nth(window_start)?;
    let slice = &text[start_byte..];
    let bytes = slice.as_bytes();
    let mut stack: Vec<(usize, char)> = Vec::new();
    let mut best_adjacent: Option<(usize, usize, usize)> = None;
    let mut best_enclosing: Option<(usize, usize, usize)> = None;
    let mut in_quote: Option<char> = None;
    let mut in_line_comment = false;
    let mut skip_next = false;

    for (offset, (rel_byte, ch)) in slice
        .char_indices()
        .take(2 * MAX_BRACKET_SCAN_CHARS)
        .enumerate()
    {
        if skip_next {
            skip_next = false;
            continue;
        }
        let i = window_start + offset;
        if ch == '\n' {
            in_line_comment = false;
            if in_quote != Some('`') {
                in_quote = None;
            }
            continue;
        }
        if in_line_comment {
            continue;
        }
        if let Some(q) = in_quote {
            if ch == '\\' {
                skip_next = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        if ch == '/' && bytes.get(rel_byte + 1) == Some(&b'/') {
            in_line_comment = true;
            skip_next = true;
            continue;
        }
        if matches!(ch, '"' | '`') {
            in_quote = Some(ch);
            continue;
        }
        if is_open_bracket(ch) {
            stack.push((i, ch));
        } else if is_close_bracket(ch)
            && let Some((open_idx, open_ch)) = stack.last().copied()
            && brackets_match(open_ch, ch)
        {
            stack.pop();
            let depth = stack.len();
            if matches!(caret_char, c if c == open_idx || c == open_idx + 1 || c == i || c == i + 1)
            {
                best_adjacent = Some((open_idx, i, depth));
            } else if open_idx < caret_char
                && caret_char <= i
                && best_enclosing.is_none_or(|(po, pc, _)| open_idx >= po && i <= pc)
            {
                best_enclosing = Some((open_idx, i, depth));
            }
        }
    }
    best_adjacent.or(best_enclosing)
}

/// Paints active bracket boxes and a 1 px vertical guide connecting multiline pairs.
pub fn paint_active_bracket_guide(
    ui: &Ui,
    galley: &Galley,
    origin: Pos2,
    text: &str,
    caret: Option<usize>,
    colors: &CodeColors,
) {
    let Some(caret_idx) = caret else {
        return;
    };
    let Some((open_idx, close_idx, depth)) = enclosing_bracket_pair(text, caret_idx) else {
        return;
    };
    let palette = bracket_palette(colors);
    let accent = palette[depth % palette.len()];
    let open_cur = galley.layout_from_cursor(CCursor::new(open_idx));
    let close_cur = galley.layout_from_cursor(CCursor::new(close_idx));
    let (Some(open_row), Some(close_row)) = (
        galley.rows.get(open_cur.row),
        galley.rows.get(close_cur.row),
    ) else {
        return;
    };

    let clip = ui.clip_rect();
    let painter = ui.painter();
    let box_stroke = Stroke::new(1.0, accent.gamma_multiply(0.75));
    for (row, col) in [(open_row, open_cur.column), (close_row, close_cur.column)] {
        let x0 = origin.x + row.pos.x + row.x_offset(col);
        let x1 = origin.x + row.pos.x + row.x_offset(col + 1);
        let rect = Rect::from_min_max(
            Pos2::new(x0, origin.y + row.min_y()),
            Pos2::new(x1.max(x0 + 6.0), origin.y + row.max_y()),
        );
        if clip.intersects(rect) {
            painter.rect_stroke(rect, 1.5, box_stroke, StrokeKind::Inside);
        }
    }

    if close_cur.row > open_cur.row {
        let guide_x = origin.x
            + (open_row.pos.x + open_row.x_offset(open_cur.column))
                .min(close_row.pos.x + close_row.x_offset(close_cur.column))
            + 2.0;
        let y_top = (origin.y + open_row.max_y()).max(clip.min.y);
        let y_bot = (origin.y + close_row.min_y()).min(clip.max.y);
        if y_bot > y_top && guide_x >= clip.min.x && guide_x <= clip.max.x {
            painter.line_segment(
                [Pos2::new(guide_x, y_top), Pos2::new(guide_x, y_bot)],
                Stroke::new(1.0, accent.gamma_multiply(0.45)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::theme::Theme;
    use eframe::egui::{FontId, TextFormat};

    #[test]
    fn bracket_colorization_cycles_depths_and_skips_strings_and_comments() {
        let colors = CodeColors::of(&Theme::dark());
        let text = "fn a() { let s = \"([{\"; /* } */ ([{}]) }";
        let mut job = LayoutJob::default();
        let font = FontId::monospace(13.0);
        // Simulate tokenizer output: code before string, string, comment, code after.
        job.append(
            &text[..17],
            0.0,
            TextFormat::simple(font.clone(), colors.plain),
        );
        job.append(
            &text[17..22],
            0.0,
            TextFormat::simple(font.clone(), colors.string),
        );
        job.append(
            &text[22..24],
            0.0,
            TextFormat::simple(font.clone(), colors.plain),
        );
        job.append(
            &text[24..31],
            0.0,
            TextFormat::simple(font.clone(), colors.comment),
        );
        job.append(&text[31..], 0.0, TextFormat::simple(font, colors.plain));

        tint_brackets_in_range(&mut job, text, &colors, 0..text.len());
        // String and comment sections keep their exact colors.
        let sec_str = |s: &LayoutSection| {
            let (a, b): (usize, usize) = (s.byte_range.start.into(), s.byte_range.end.into());
            &text[a..b]
        };
        assert!(
            job.sections
                .iter()
                .any(|s| sec_str(s) == "\"([{\"" && s.format.color == colors.string)
        );
        assert!(
            job.sections
                .iter()
                .any(|s| sec_str(s) == "/* } */" && s.format.color == colors.comment)
        );
        // Nested brackets in `([{}])` inside `{ ... }` get distinct depth colors.
        let palette = bracket_palette(&colors);
        let bracket_colors: Vec<Color32> = job
            .sections
            .iter()
            .filter(|s| matches!(sec_str(s), "(" | "[" | "{"))
            .map(|s| s.format.color)
            .collect();
        assert_eq!(
            bracket_colors,
            vec![palette[0], palette[0], palette[1], palette[2], palette[3]]
        );
    }

    #[test]
    fn enclosing_bracket_pair_finds_innermost_and_ignores_quoted_brackets() {
        let src = "fn demo() {\n    let x = \"}\";\n    call(foo[bar]);\n}\n";
        let bar_caret = src.find("bar").unwrap() + 1;
        let (open, close, depth) = enclosing_bracket_pair(src, bar_caret).unwrap();
        assert_eq!(&src[open..=close], "[bar]");
        assert_eq!(depth, 2);

        let body_caret = src.find("let x").unwrap();
        let (b_open, b_close, b_depth) = enclosing_bracket_pair(src, body_caret).unwrap();
        assert_eq!(src.chars().nth(b_open), Some('{'));
        assert_eq!(src.chars().nth(b_close), Some('}'));
        assert_eq!(b_depth, 0);

        // Unchanged frames reuse cached Some and None results without rescanning.
        BRACKET_SCANS.with(|c| c.set(0));
        let plain = "no brackets anywhere on this line\n".repeat(128);
        for _ in 0..32 {
            assert_eq!(enclosing_bracket_pair(&plain, 10), None);
        }
        assert_eq!(BRACKET_SCANS.with(Cell::get), 1);
    }
}
