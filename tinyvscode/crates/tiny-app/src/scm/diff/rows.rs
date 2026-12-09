//! The rows of the two layouts, made once per diff: the unified view lists every line, the
//! side-by-side view pairs removed lines with the added lines that replaced them.

use tiny_core::git::{FileDiff, LineKind};

/// One row of the unified view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Hunk(usize),
    Line(usize, usize),
}

/// One row of the side-by-side view: a removed line beside the added line that replaced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SplitRow {
    Hunk(usize),
    Pair {
        hunk: usize,
        left: Option<usize>,
        right: Option<usize>,
    },
}

pub(super) fn unified_rows(diff: &FileDiff) -> Vec<Row> {
    let mut rows = Vec::new();
    for (h, hunk) in diff.hunks.iter().enumerate() {
        rows.push(Row::Hunk(h));
        rows.extend((0..hunk.lines.len()).map(|l| Row::Line(h, l)));
    }
    rows
}

/// Pairs each run of removed lines with the run of added lines that follows it.
pub(super) fn split_rows(diff: &FileDiff) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    for (h, hunk) in diff.hunks.iter().enumerate() {
        rows.push(SplitRow::Hunk(h));
        let mut index = 0;
        while index < hunk.lines.len() {
            if hunk.lines[index].kind == LineKind::Context {
                rows.push(SplitRow::Pair {
                    hunk: h,
                    left: Some(index),
                    right: Some(index),
                });
                index += 1;
                continue;
            }
            let run = |kind: LineKind, from: usize| {
                hunk.lines[from..]
                    .iter()
                    .take_while(|line| line.kind == kind)
                    .count()
            };
            let removed = run(LineKind::Removed, index);
            let added = run(LineKind::Added, index + removed);
            for offset in 0..removed.max(added) {
                rows.push(SplitRow::Pair {
                    hunk: h,
                    left: (offset < removed).then_some(index + offset),
                    right: (offset < added).then_some(index + removed + offset),
                });
            }
            index += removed + added;
        }
    }
    rows
}

#[cfg(test)]
pub(super) mod tests {
    use tiny_core::git::parse_diff;

    use super::*;
    use crate::scm::diff::DiffState;

    pub(in crate::scm::diff) const DIFF: &str = "\
--- a/f
+++ b/f
@@ -1,5 +1,5 @@
 keep
-old one
-old two
+new one
 middle
+only added
@@ -20,2 +20,1 @@
 tail
-gone
";

    #[test]
    fn unified_rows_list_every_hunk_and_line_once() {
        let state = DiffState::new(parse_diff(DIFF));
        let hunks = state
            .rows
            .iter()
            .filter(|row| matches!(row, Row::Hunk(_)))
            .count();
        let lines = state
            .rows
            .iter()
            .filter(|row| matches!(row, Row::Line(..)))
            .count();
        assert_eq!(hunks, state.diff.hunks.len());
        assert_eq!(
            lines,
            state
                .diff
                .hunks
                .iter()
                .map(|hunk| hunk.lines.len())
                .sum::<usize>()
        );
    }

    #[test]
    fn split_rows_pair_removed_with_added_and_cover_each_line_once() {
        let state = DiffState::new(parse_diff(DIFF));
        let first: Vec<_> = state
            .split_rows
            .iter()
            .filter_map(|row| match row {
                SplitRow::Pair {
                    hunk: 0,
                    left,
                    right,
                } => Some((*left, *right)),
                _ => None,
            })
            .collect();
        assert_eq!(
            first,
            [
                (Some(0), Some(0)), // keep
                (Some(1), Some(3)), // old one | new one
                (Some(2), None),    // old two |
                (Some(4), Some(4)), // middle
                (None, Some(5)),    //         | only added
            ]
        );

        // Every changed line appears on exactly one side, context on both.
        for (h, hunk) in state.diff.hunks.iter().enumerate() {
            for (l, line) in hunk.lines.iter().enumerate() {
                let (mut lefts, mut rights) = (0, 0);
                for row in &state.split_rows {
                    if let SplitRow::Pair { hunk, left, right } = row
                        && *hunk == h
                    {
                        lefts += usize::from(*left == Some(l));
                        rights += usize::from(*right == Some(l));
                    }
                }
                let expected = match line.kind {
                    LineKind::Context => (1, 1),
                    LineKind::Removed => (1, 0),
                    LineKind::Added => (0, 1),
                };
                assert_eq!((lefts, rights), expected, "hunk {h} line {l}");
            }
        }
    }
}
