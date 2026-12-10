//! Apply only the changed UTF-8 span of a viewport edit to the complete buffer.
use super::{Editor, Instant};

pub(super) fn apply_window_diff(
    editor: &mut Editor,
    win_start_byte: usize,
    old_win: &str,
    new_win: &str,
) {
    let lhs = old_win.as_bytes();
    let rhs = new_win.as_bytes();
    let mut prefix = 0usize;
    let max_p = lhs.len().min(rhs.len());
    while prefix < max_p && lhs[prefix] == rhs[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old_win.is_char_boundary(prefix) || !new_win.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let max_s = (lhs.len() - prefix).min(rhs.len() - prefix);
    let mut suffix = 0usize;
    while suffix < max_s && lhs[lhs.len() - 1 - suffix] == rhs[rhs.len() - 1 - suffix] {
        suffix += 1;
    }
    while suffix > 0
        && (!old_win.is_char_boundary(lhs.len() - suffix)
            || !new_win.is_char_boundary(rhs.len() - suffix))
    {
        suffix -= 1;
    }
    let global_start = win_start_byte + prefix;
    let global_end = win_start_byte + (lhs.len() - suffix);
    let replacement = &new_win[prefix..rhs.len() - suffix];
    editor.apply_byte_edit(global_start..global_end, replacement, Instant::now());
}
