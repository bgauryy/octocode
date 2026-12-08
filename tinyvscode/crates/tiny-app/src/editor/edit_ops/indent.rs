//! Tab and Shift+Tab.

use super::{Block, Env, Sel, blank};

/// Tab: with lines selected, one level more on each non-blank one (the selection keeps covering
/// them); otherwise one level replaces the selection at the caret.
pub(super) fn indent(block: &Block, sel: Sel, env: &Env<'_>) -> (Block, Sel) {
    let unit = env.indent.unit();
    let (first, last) = block.touched(sel);
    let (lo, hi) = sel.sorted();
    if first == last && block.pos(hi).0 == block.pos(lo).0 {
        return insert_at(block, sel, &unit);
    }
    let width = unit.chars().count();
    let mut lines = block.lines.clone();
    let mut grew = vec![false; lines.len()];
    for index in first..=last {
        if !blank(&lines[index]) {
            lines[index].insert_str(0, &unit);
            grew[index] = true;
        }
    }
    let after = block.with_lines(lines);
    // A selection end at the start of a line stays there, so whole lines stay selected.
    let sel = block.map_sel(sel, &after, |(line, column)| {
        if grew[line] && column > 0 {
            (line, column + width)
        } else {
            (line, column)
        }
    });
    (after, sel)
}

/// One level of `unit` in place of the selection, the caret after it.
fn insert_at(block: &Block, sel: Sel, unit: &str) -> (Block, Sel) {
    let (lo, hi) = sel.sorted();
    let mut text: Vec<char> = block.text().chars().collect();
    text.splice(lo..hi, unit.chars());
    let caret = lo + unit.chars().count();
    let text: String = text.into_iter().collect();
    (Block::parse(&text, block.more_after), Sel::caret(caret))
}

/// Shift+Tab: one level less on each touched line: a leading tab, or up to one level of spaces.
pub(super) fn outdent(block: &Block, sel: Sel, env: &Env<'_>) -> Option<(Block, Sel)> {
    let width = usize::from(env.indent.columns());
    let (first, last) = block.touched(sel);
    let mut lines = block.lines.clone();
    let mut removed = vec![0usize; lines.len()];
    for index in first..=last {
        let line = &mut lines[index];
        let take = if line.starts_with('\t') {
            1
        } else {
            line.chars().take(width).take_while(|c| *c == ' ').count()
        };
        line.drain(..take);
        removed[index] = take;
    }
    if removed.iter().all(|n| *n == 0) {
        return None;
    }
    let after = block.with_lines(lines);
    let sel = block.map_sel(sel, &after, |(line, column)| {
        (line, column - column.min(removed[line]))
    });
    Some((after, sel))
}
