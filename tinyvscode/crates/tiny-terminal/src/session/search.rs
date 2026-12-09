//! Text of the scrollback: smart-case search for the Find bar, and the plain text kept as cold
//! history.

use std::borrow::Cow;

use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};

use super::{SearchMatch, Terminal, col_u16};

/// The most matches one search returns.
const MAX_HITS: usize = 2_000;

impl Terminal {
    /// Searches scrollback and visible screen lines using smart-case matching (case-sensitive
    /// when `query` contains an uppercase character; case-insensitive otherwise).
    ///
    /// Scans newest-to-oldest so the visible screen and recent output are never hidden behind
    /// `MAX_HITS` early scrollback lines, and builds UTF-8 byte-to-column maps strictly on rows
    /// that actually match `needle`. Returned matches are ordered `(abs_line, col_start)` ascending.
    pub fn search(&self, query: &str) -> Vec<SearchMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let case_sensitive = query.chars().any(char::is_uppercase);
        let needle = if case_sensitive {
            Cow::Borrowed(query)
        } else {
            Cow::Owned(query.to_lowercase())
        };
        let needle_str = needle.as_ref();
        if needle_str.is_empty() {
            return Vec::new();
        }

        let term = self.term.lock();
        let grid = term.grid();
        let top = term.topmost_line().0;
        let bottom = term.bottommost_line().0;
        let cols = term.columns();
        let mut rev_hits = Vec::new();
        let mut row_hits = Vec::new();
        let mut row_text = String::with_capacity(cols);
        let mut byte_to_col: Vec<(usize, u16, u16)> = Vec::new();

        for l in (top..=bottom).rev() {
            let row = &grid[Line(l)];
            extract_row_text(row, cols, case_sensitive, &mut row_text);
            let trimmed = row_text.trim_end_matches(' ');
            if trimmed.len() < needle_str.len() || !trimmed.contains(needle_str) {
                continue;
            }
            build_byte_to_col(row, cols, case_sensitive, &mut byte_to_col);
            row_hits.clear();
            find_in_row(trimmed, needle_str, &byte_to_col, l, &mut row_hits);
            for hit in row_hits.drain(..).rev() {
                rev_hits.push(hit);
                if rev_hits.len() >= MAX_HITS {
                    rev_hits.reverse();
                    return rev_hits;
                }
            }
        }
        rev_hits.reverse();
        rev_hits
    }

    /// Exports up to `max_lines` of scrollback + visible screen text for cold persistence in
    /// `state.redb`.
    pub fn export_scrollback_text(&self, max_lines: usize) -> String {
        let term = self.term.lock();
        let grid = term.grid();
        let top = term.topmost_line().0;
        let bottom = term.bottommost_line().0;
        let start = top.max(bottom.saturating_sub(i32::try_from(max_lines).unwrap_or(i32::MAX)));
        let cols = term.columns();
        let mut out = Vec::new();

        for l in start..=bottom {
            let row = &grid[Line(l)];
            let mut line = String::new();
            for c in 0..cols {
                let cell = &row[Column(c)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                line.push(cell.c);
                if let Some(zw) = cell.zerowidth() {
                    line.extend(zw);
                }
            }
            out.push(line.trim_end().to_owned());
        }
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out.join("\n")
    }
}

/// Finds the rightmost non-blank column of `row` so trailing padding cells are skipped upfront.
fn occupied_cols(row: &Row<Cell>, cols: usize) -> usize {
    let mut end = cols;
    while end > 0 {
        let cell = &row[Column(end - 1)];
        if cell.c != ' '
            || cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            || cell.zerowidth().is_some()
        {
            break;
        }
        end -= 1;
    }
    end
}

/// Extracts only the searchable text of `row` without building per-cell column spans.
fn extract_row_text(row: &Row<Cell>, cols: usize, case_sensitive: bool, row_text: &mut String) {
    row_text.clear();
    let occ = occupied_cols(row, cols);
    for c in 0..occ {
        let cell = &row[Column(c)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        if case_sensitive {
            row_text.push(cell.c);
            if let Some(zw) = cell.zerowidth() {
                row_text.extend(zw);
            }
        } else {
            push_lowercase(row_text, cell.c);
            if let Some(zw) = cell.zerowidth() {
                for &z in zw {
                    push_lowercase(row_text, z);
                }
            }
        }
    }
}

/// Builds `(byte_offset, col_start, col_end)` strictly for rows that matched `needle`.
fn build_byte_to_col(
    row: &Row<Cell>,
    cols: usize,
    case_sensitive: bool,
    byte_to_col: &mut Vec<(usize, u16, u16)>,
) {
    byte_to_col.clear();
    let occ = occupied_cols(row, cols);
    let mut byte_cursor = 0usize;
    for c in 0..occ {
        let cell = &row[Column(c)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let start_b = byte_cursor;
        let w = if cell.flags.contains(Flags::WIDE_CHAR) {
            2u16
        } else {
            1u16
        };
        byte_cursor += char_search_bytes(cell.c, case_sensitive);
        if let Some(zw) = cell.zerowidth() {
            for &z in zw {
                byte_cursor += char_search_bytes(z, case_sensitive);
            }
        }
        if byte_cursor > start_b {
            byte_to_col.push((start_b, col_u16(c), col_u16(c) + w));
        }
    }
}

fn char_search_bytes(ch: char, case_sensitive: bool) -> usize {
    if case_sensitive || ch.is_ascii() {
        ch.len_utf8()
    } else {
        ch.to_lowercase().map(char::len_utf8).sum()
    }
}

fn push_lowercase(text: &mut String, ch: char) {
    if ch.is_ascii() {
        text.push(ch.to_ascii_lowercase());
    } else {
        text.extend(ch.to_lowercase());
    }
}

/// Collects every match of `needle` on line `l` in left-to-right column order.
fn find_in_row(
    trimmed: &str,
    needle: &str,
    byte_to_col: &[(usize, u16, u16)],
    l: i32,
    hits: &mut Vec<SearchMatch>,
) {
    let mut from = 0;
    while let Some(rel) = trimmed[from..].find(needle) {
        let match_start = from + rel;
        let match_end = match_start + needle.len();
        let col_start = byte_to_col
            .partition_point(|&(b, _, _)| b <= match_start)
            .saturating_sub(1);
        let col_end_idx = byte_to_col
            .partition_point(|&(b, _, _)| b < match_end)
            .saturating_sub(1);
        if let (Some(&(_, cs, _)), Some(&(_, _, ce))) =
            (byte_to_col.get(col_start), byte_to_col.get(col_end_idx))
        {
            hits.push(SearchMatch {
                abs_line: l,
                col_start: cs,
                col_end: ce.max(cs + 1),
            });
        }
        from = match_start
            + trimmed[match_start..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
}
