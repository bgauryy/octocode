//! Moving, copying and deleting whole lines.

use super::{Block, Sel};

/// Swaps the touched lines with the line above them.
pub(super) fn move_up(block: &Block, sel: Sel) -> Option<(Block, Sel)> {
    let (first, last) = block.touched(sel);
    if first == 0 {
        return None;
    }
    let mut lines = block.lines.clone();
    lines[first - 1..=last].rotate_left(1);
    let after = block.with_lines(lines);
    let sel = block.map_sel(sel, &after, |(line, col)| (line - 1, col));
    Some((after, sel))
}

/// Swaps the touched lines with the line below them.
pub(super) fn move_down(block: &Block, sel: Sel) -> Option<(Block, Sel)> {
    let (first, last) = block.touched(sel);
    if last + 1 >= block.real() {
        return None;
    }
    let mut lines = block.lines.clone();
    lines[first..=last + 1].rotate_right(1);
    let after = block.with_lines(lines);
    let sel = block.map_sel(sel, &after, |(line, col)| (line + 1, col));
    Some((after, sel))
}

/// Copies the touched lines above (`up`: the selection stays on the upper copy) or below them
/// (the selection moves to the new copy).
pub(super) fn copy(block: &Block, sel: Sel, up: bool) -> (Block, Sel) {
    let (first, last) = block.touched(sel);
    let count = last - first + 1;
    let mut lines = block.lines.clone();
    let copied: Vec<String> = lines[first..=last].to_vec();
    let at = last + 1;
    lines.splice(at..at, copied);
    let after = block.with_lines(lines);
    let sel = block.map_sel(sel, &after, |(line, col)| {
        if up { (line, col) } else { (line + count, col) }
    });
    (after, sel)
}

/// Deletes the touched lines; the caret goes to the line that takes their place.
pub(super) fn delete(block: &Block, sel: Sel) -> (Block, Sel) {
    let (first, last) = block.touched(sel);
    let mut lines = block.lines.clone();
    lines.drain(first..=last);
    if lines.is_empty() {
        lines.push(String::new());
    }
    let after = block.with_lines(lines);
    let (_, column) = block.pos(sel.head);
    let line = first.min(after.real().saturating_sub(1));
    let len = after.lines[line].trim_end_matches('\r').chars().count();
    let caret = Sel::caret(after.offset((line, column.min(len))));
    (after, caret)
}
