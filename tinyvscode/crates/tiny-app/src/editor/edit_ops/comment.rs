//! Line and block comment toggles.

use super::{Block, Env, Sel, blank, leading_ws};
use crate::lsp::text::byte_at;

/// Comments out the touched lines with the language's line marker at their shallowest
/// indentation, or, when every non-blank one is already commented, takes the marker (and one
/// space after it) back off. A language with only block comments wraps the lines instead.
pub(super) fn toggle_line(block: &Block, sel: Sel, env: &Env<'_>) -> Option<(Block, Sel)> {
    let Some(marker) = env.line_comment else {
        return toggle_block(block, sel, env);
    };
    let (first, last) = block.touched(sel);
    let mut rows: Vec<usize> = (first..=last)
        .filter(|i| !blank(&block.lines[*i]))
        .collect();
    if rows.is_empty() {
        rows = (first..=last).collect();
    }
    let commented = rows.iter().all(|i| {
        let line = &block.lines[*i];
        line[byte_at(line, leading_ws(line))..].starts_with(marker)
    });
    if commented {
        Some(uncomment(block, sel, &rows, marker))
    } else {
        Some(comment(block, sel, &rows, marker))
    }
}

fn comment(block: &Block, sel: Sel, rows: &[usize], marker: &str) -> (Block, Sel) {
    let column = rows
        .iter()
        .map(|i| leading_ws(&block.lines[*i]))
        .min()
        .unwrap_or(0);
    let insert = format!("{marker} ");
    let width = insert.chars().count();
    let mut lines = block.lines.clone();
    for i in rows {
        let at = byte_at(&lines[*i], column);
        lines[*i].insert_str(at, &insert);
    }
    let after = block.with_lines(lines);
    let caret_only = sel.is_empty();
    let sel = block.map_sel(sel, &after, |(line, col)| {
        let moved = rows.contains(&line) && (col > column || (caret_only && col == column));
        (line, if moved { col + width } else { col })
    });
    (after, sel)
}

fn uncomment(block: &Block, sel: Sel, rows: &[usize], marker: &str) -> (Block, Sel) {
    let mut lines = block.lines.clone();
    let mut cut = vec![(0usize, 0usize); lines.len()];
    for i in rows {
        let line = &mut lines[*i];
        let ws = leading_ws(line);
        let start = byte_at(line, ws);
        let mut end = start + marker.len();
        if line[end..].starts_with(' ') {
            end += 1;
        }
        let removed = line[start..end].chars().count();
        line.replace_range(start..end, "");
        cut[*i] = (ws, removed);
    }
    let after = block.with_lines(lines);
    let sel = block.map_sel(sel, &after, |(line, col)| {
        let (ws, removed) = cut[line];
        if col >= ws + removed {
            (line, col - removed)
        } else {
            (line, col.min(ws))
        }
    });
    (after, sel)
}

/// Wraps the selection (or the caret line's text) in the language's block markers, or unwraps
/// it when it is already wrapped.
pub(super) fn toggle_block(block: &Block, sel: Sel, env: &Env<'_>) -> Option<(Block, Sel)> {
    let (open, close) = env.block_comment?;
    let (mut lo, mut hi) = sel.sorted();
    if lo == hi {
        let (line, _) = block.pos(lo);
        let text = block.lines[line].trim_end_matches('\r');
        let start = leading_ws(text);
        let end = text.chars().count();
        lo = block.offset((line, start));
        hi = block.offset((line, end.max(start)));
    }
    let chars: Vec<char> = block.text().chars().collect();
    let inner: String = chars[lo..hi].iter().collect();
    let replaced = match inner
        .strip_prefix(open)
        .and_then(|rest| rest.strip_suffix(close))
    {
        Some(body) => {
            let body = body.strip_prefix(' ').unwrap_or(body);
            body.strip_suffix(' ').unwrap_or(body).to_owned()
        }
        None => format!("{open} {inner} {close}"),
    };
    let mut out = chars[..lo].iter().collect::<String>();
    out.push_str(&replaced);
    out.extend(&chars[hi..]);
    let end = lo + replaced.chars().count();
    Some((
        Block::parse(&out, block.more_after),
        Sel {
            anchor: lo,
            head: end,
        },
    ))
}
