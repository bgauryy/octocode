//! Pure-Rust bounded LCS hunk extraction and per-hunk rejection patcher for [`super`].

use std::ops::Range;

use tiny_core::git::LineKind;

use super::{CONTEXT_LINES, MAX_DP_CELLS, ReviewHunk};

/// Reverts only hunk `hunk_idx` in `after_text` back to `before_text`, preserving all other
/// hunks and exact line endings. Returns `None` if `hunk_idx` is out of range.
pub(crate) fn reject_hunk_in_text(before: &str, after: &str, hunk_idx: usize) -> Option<String> {
    let b: Vec<&str> = before.split_inclusive('\n').collect();
    let a: Vec<&str> = after.split_inclusive('\n').collect();
    let h = diff_hunks(&b, &a).into_iter().nth(hunk_idx)?;
    let mut out = String::with_capacity(after.len());
    out.extend(a[..h.new.start].iter().copied());
    out.extend(b[h.old.start..h.old.end].iter().copied());
    out.extend(a[h.new.end..].iter().copied());
    Some(out)
}

fn diff_ops(before: &[&str], after: &[&str]) -> Vec<LineKind> {
    let pre = before.iter().zip(after).take_while(|(x, y)| x == y).count();
    let (bn, an, mut suf) = (before.len(), after.len(), 0);
    while suf < (bn - pre).min(an - pre) && before[bn - 1 - suf] == after[an - 1 - suf] {
        suf += 1;
    }
    let (lhs, rhs) = (&before[pre..bn - suf], &after[pre..an - suf]);
    let (lhs_len, rhs_len, mut ops) = (lhs.len(), rhs.len(), vec![LineKind::Context; pre]);
    if lhs_len > 0
        && rhs_len > 0
        && lhs_len
            .checked_mul(rhs_len)
            .is_some_and(|p| p <= MAX_DP_CELLS)
    {
        let (width, mut dp) = (rhs_len + 1, vec![0u32; (lhs_len + 1) * (rhs_len + 1)]);
        for row in (0..lhs_len).rev() {
            for col in (0..rhs_len).rev() {
                let best = dp[(row + 1) * width + col].max(dp[row * width + col + 1]);
                let diag = dp[(row + 1) * width + col + 1] + 1;
                dp[row * width + col] = if lhs[row] == rhs[col] { diag } else { best };
            }
        }
        let (mut row, mut col) = (0, 0);
        while row < lhs_len || col < rhs_len {
            if row < lhs_len && col < rhs_len && lhs[row] == rhs[col] {
                ops.push(LineKind::Context);
                (row, col) = (row + 1, col + 1);
            } else if row < lhs_len
                && (col == rhs_len || dp[(row + 1) * width + col] >= dp[row * width + col + 1])
            {
                ops.push(LineKind::Removed);
                row += 1;
            } else {
                ops.push(LineKind::Added);
                col += 1;
            }
        }
    } else {
        ops.resize(ops.len() + lhs_len, LineKind::Removed);
        ops.resize(ops.len() + rhs_len, LineKind::Added);
    }
    ops.resize(ops.len() + suf, LineKind::Context);
    ops
}

pub(super) fn diff_hunks(before: &[&str], after: &[&str]) -> Vec<ReviewHunk> {
    let ops = diff_ops(before, after);
    let mut pos = Vec::with_capacity(ops.len() + 1);
    let mut spans: Vec<Range<usize>> = Vec::new();
    let (mut oi, mut ni) = (0usize, 0usize);
    for (i, &kind) in ops.iter().enumerate() {
        pos.push((oi, ni));
        oi += usize::from(kind != LineKind::Added);
        ni += usize::from(kind != LineKind::Removed);
        if kind != LineKind::Context {
            let s = i.saturating_sub(CONTEXT_LINES);
            let e = (i + 1 + CONTEXT_LINES).min(ops.len());
            match spans.last_mut() {
                Some(last) if s <= last.end => last.end = last.end.max(e),
                _ => spans.push(s..e),
            }
        }
    }
    pos.push((oi, ni));
    let mut out = Vec::with_capacity(spans.len());
    for sp in spans {
        let mut lines = Vec::with_capacity(sp.len());
        for k in sp.clone() {
            let (kind, (o, n)) = (ops[k], pos[k]);
            let (raw, num) = match kind {
                LineKind::Added => (after[n], n),
                LineKind::Removed => (before[o], o),
                LineKind::Context => (before[o], n),
            };
            let ln = u32::try_from(num + 1).unwrap_or(u32::MAX);
            lines.push((kind, ln, raw.trim_end_matches(['\r', '\n']).to_owned()));
        }
        let old = pos[sp.start].0..pos[sp.end].0;
        let new = pos[sp.start].1..pos[sp.end].1;
        out.push(ReviewHunk { old, new, lines });
    }
    out
}

/// The changed lines of `after` against `before`, hunk by hunk with their context: each
/// line's kind, its number and its text (the inline diff of an agent's edit in the chat).
pub(crate) fn line_hunks(before: &str, after: &str) -> Vec<Vec<(LineKind, u32, String)>> {
    let b: Vec<&str> = before.split_inclusive('\n').collect();
    let a: Vec<&str> = after.split_inclusive('\n').collect();
    diff_hunks(&b, &a)
        .into_iter()
        .map(|hunk| hunk.lines)
        .collect()
}
