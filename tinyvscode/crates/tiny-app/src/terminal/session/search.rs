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
        let mut hits = Vec::new();
        let mut row_text = String::with_capacity(cols);
        let mut byte_to_col: Vec<(usize, u16, u16)> = Vec::with_capacity(cols);

        for l in top..=bottom {
            searchable_row(
                &grid[Line(l)],
                cols,
                case_sensitive,
                &mut row_text,
                &mut byte_to_col,
            );
            let trimmed = row_text.trim_end_matches(' ');
            if trimmed.len() < needle_str.len() {
                continue;
            }
            if find_in_row(trimmed, needle_str, &byte_to_col, l, &mut hits) {
                return hits;
            }
        }
        hits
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

/// Writes the text of `row` into `row_text` (lower-cased unless `case_sensitive`) and, per
/// cell, where its text starts and the columns it covers into `byte_to_col`.
fn searchable_row(
    row: &Row<Cell>,
    cols: usize,
    case_sensitive: bool,
    row_text: &mut String,
    byte_to_col: &mut Vec<(usize, u16, u16)>,
) {
    row_text.clear();
    byte_to_col.clear();
    for c in 0..cols {
        let cell = &row[Column(c)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let start_b = row_text.len();
        let w = if cell.flags.contains(Flags::WIDE_CHAR) {
            2u16
        } else {
            1u16
        };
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
        if row_text.len() > start_b {
            byte_to_col.push((start_b, col_u16(c), col_u16(c) + w));
        }
    }
}

fn push_lowercase(text: &mut String, ch: char) {
    if ch.is_ascii() {
        text.push(ch.to_ascii_lowercase());
    } else {
        text.extend(ch.to_lowercase());
    }
}

/// Adds every match of `needle` in the text of line `l` to `hits`. Returns `true` when
/// [`MAX_HITS`] is reached.
fn find_in_row(
    trimmed: &str,
    needle: &str,
    byte_to_col: &[(usize, u16, u16)],
    l: i32,
    hits: &mut Vec<SearchMatch>,
) -> bool {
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
            if hits.len() >= MAX_HITS {
                return true;
            }
        }
        from = match_start
            + trimmed[match_start..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
    false
}
