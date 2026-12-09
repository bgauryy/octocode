//! Bounded Myers `O(ND)` shortest-edit-script line diff for local timeline snapshots.

use std::fmt::Write as _;
use std::path::Path;

const MAX_MYERS_CELLS: usize = 1_000_000;
const MAX_FALLBACK_D: isize = 512;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffOp {
    Equal,
    Delete,
    Insert,
}

fn find_myers_trace(
    old: &[&str],
    new: &[&str],
    max_dist: isize,
) -> Option<(isize, Vec<Vec<isize>>)> {
    let old_len = isize::try_from(old.len()).unwrap_or(0);
    let new_len = isize::try_from(new.len()).unwrap_or(0);
    let offset = usize::try_from(max_dist).unwrap_or(0);
    let mut frontier = vec![0isize; 2 * offset + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();

    for dist in 0..=max_dist {
        trace.push(frontier.clone());
        let mut diag = -dist;
        while diag <= dist {
            let idx = usize::try_from(diag + max_dist).unwrap_or(0);
            let mut pos_x =
                if diag == -dist || (diag != dist && frontier[idx - 1] < frontier[idx + 1]) {
                    frontier[idx + 1]
                } else {
                    frontier[idx - 1] + 1
                };
            let mut pos_y = pos_x - diag;
            while pos_x < old_len
                && pos_y < new_len
                && old[usize::try_from(pos_x).unwrap_or(0)]
                    == new[usize::try_from(pos_y).unwrap_or(0)]
            {
                pos_x += 1;
                pos_y += 1;
            }
            frontier[idx] = pos_x;
            if pos_x >= old_len && pos_y >= new_len {
                return Some((dist, trace));
            }
            diag += 2;
        }
    }
    None
}

fn myers_ops(old: &[&str], new: &[&str]) -> Vec<DiffOp> {
    if old.is_empty() {
        return vec![DiffOp::Insert; new.len()];
    }
    if new.is_empty() {
        return vec![DiffOp::Delete; old.len()];
    }
    let old_len = isize::try_from(old.len()).unwrap_or(0);
    let new_len = isize::try_from(new.len()).unwrap_or(0);
    let full_max = old_len + new_len;
    let max_dist = if old.len().saturating_mul(new.len()) <= MAX_MYERS_CELLS {
        full_max
    } else {
        full_max.min(MAX_FALLBACK_D)
    };
    let Some((end_dist, trace)) = find_myers_trace(old, new, max_dist) else {
        let mut fallback = vec![DiffOp::Delete; old.len()];
        fallback.extend(std::iter::repeat_n(DiffOp::Insert, new.len()));
        return fallback;
    };

    let mut ops = Vec::with_capacity(old.len() + new.len());
    let (mut cur_x, mut cur_y) = (old_len, new_len);
    for dist in (1..=end_dist).rev() {
        let prev_frontier = &trace[usize::try_from(dist).unwrap_or(0)];
        let diag = cur_x - cur_y;
        let idx = usize::try_from(diag + max_dist).unwrap_or(0);
        let prev_diag =
            if diag == -dist || (diag != dist && prev_frontier[idx - 1] < prev_frontier[idx + 1]) {
                diag + 1
            } else {
                diag - 1
            };
        let prev_x = prev_frontier[usize::try_from(prev_diag + max_dist).unwrap_or(0)];
        let prev_y = prev_x - prev_diag;
        while cur_x > prev_x && cur_y > prev_y {
            ops.push(DiffOp::Equal);
            cur_x -= 1;
            cur_y -= 1;
        }
        if cur_x == prev_x {
            ops.push(DiffOp::Insert);
            cur_y -= 1;
        } else {
            ops.push(DiffOp::Delete);
            cur_x -= 1;
        }
    }
    while cur_x > 0 && cur_y > 0 {
        ops.push(DiffOp::Equal);
        cur_x -= 1;
        cur_y -= 1;
    }
    ops.reverse();
    ops
}

/// Builds a unified diff comparing `snapshot_text` against `current_text` using common
/// prefix/suffix stripping plus Myers shortest-edit-script so multi-line insertions align cleanly.
pub fn local_snapshot_diff(file_path: &Path, snapshot_text: &str, current_text: &str) -> String {
    let name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let old_lines: Vec<&str> = snapshot_text.lines().collect();
    let new_lines: Vec<&str> = current_text.lines().collect();
    let mut prefix = 0usize;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut out = String::new();
    let _ = writeln!(out, "diff --git a/{name} b/{name}");
    let _ = writeln!(out, "--- a/{name} (snapshot)");
    let _ = writeln!(out, "+++ b/{name} (current)");
    let _ = writeln!(
        out,
        "@@ -1,{} +1,{} @@",
        old_lines.len().max(1),
        new_lines.len().max(1)
    );
    for &line in &old_lines[..prefix] {
        let _ = writeln!(out, " {line}");
    }
    let mid_old = &old_lines[prefix..old_lines.len() - suffix];
    let mid_new = &new_lines[prefix..new_lines.len() - suffix];
    let (mut old_idx, mut new_idx) = (0usize, 0usize);
    for op in myers_ops(mid_old, mid_new) {
        match op {
            DiffOp::Equal => {
                let _ = writeln!(out, " {}", mid_old[old_idx]);
                old_idx += 1;
                new_idx += 1;
            }
            DiffOp::Delete => {
                let _ = writeln!(out, "-{}", mid_old[old_idx]);
                old_idx += 1;
            }
            DiffOp::Insert => {
                let _ = writeln!(out, "+{}", mid_new[new_idx]);
                new_idx += 1;
            }
        }
    }
    for &line in &old_lines[old_lines.len() - suffix..] {
        let _ = writeln!(out, " {line}");
    }
    out
}
