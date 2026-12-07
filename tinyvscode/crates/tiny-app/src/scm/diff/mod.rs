//! The diff of one file: unified or side by side, with hunk and line actions.

mod colors;
mod paint;
mod rows;
mod view;

use std::collections::BTreeSet;

use eframe::egui::FontId;
use eframe::egui::text::LayoutJob;
use tiny_git::{FileDiff, LineKind, PatchAction};

use self::rows::{Row, SplitRow, split_rows, unified_rows};
pub(crate) use self::view::show;
use crate::editor::highlight::{self, CodeColors, Language, State};
use crate::look::theme::Theme;

/// Characters reserved for one line-number column.
pub(crate) const NUMBER_CHARS: f32 = 6.0;

/// A count of rows or characters as a length in points (this diff's and a commit's).
#[expect(
    clippy::cast_precision_loss,
    reason = "a count past 2^24 rounds to a nearby point; no row or line is drawn that far out"
)]
pub(crate) fn points(count: usize) -> f32 {
    count as f32
}

/// A diff prepared for display, with the user's line selection.
pub struct DiffState {
    pub diff: FileDiff,
    rows: Vec<Row>,
    split_rows: Vec<SplitRow>,
    /// Selected changed lines as (hunk, line).
    pub selected: BTreeSet<(usize, usize)>,
    longest_line: usize,
    /// The hunk "next change" last went to.
    at_hunk: Option<usize>,
    /// A hunk to bring to the top of the view on the next frame.
    scroll_to: Option<usize>,
    /// Where the tokenizer stands at the start of each line (per hunk, per line), worked out
    /// once per diff and language so a block comment colors the lines below it.
    starts: Option<(Option<&'static Language>, Vec<Vec<State>>)>,
}

/// What the user asked for in the diff view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffAction {
    Hunk(usize, PatchAction),
    /// Apply the current line selection.
    Lines(PatchAction),
}

impl DiffState {
    pub fn new(diff: FileDiff) -> Self {
        let rows = unified_rows(&diff);
        let split_rows = split_rows(&diff);
        let longest_line = diff
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| line.text.chars().count())
            .max()
            .unwrap_or(0);
        Self {
            diff,
            rows,
            split_rows,
            selected: BTreeSet::new(),
            longest_line,
            at_hunk: None,
            scroll_to: None,
            starts: None,
        }
    }

    /// Moves to the next (or previous) hunk and scrolls it into view. `false` when there is
    /// none in that direction: the caller then moves to another file.
    pub fn step_hunk(&mut self, forward: bool) -> bool {
        let count = self.diff.hunks.len();
        let target = match (self.at_hunk, forward) {
            (None, true) => Some(0),
            (None, false) => count.checked_sub(1),
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => at.checked_sub(1),
        };
        match target.filter(|hunk| *hunk < count) {
            Some(hunk) => {
                self.at_hunk = Some(hunk);
                self.scroll_to = Some(hunk);
                true
            }
            None => false,
        }
    }

    /// Works out the tokenizer's state at the start of every line for `language`, unless it
    /// is known for that language already. The old side (context and removed lines) and the
    /// new side (context and added lines) are followed apart, and each hunk starts afresh:
    /// the lines between hunks are not in the diff.
    fn line_starts(&mut self, language: Option<&'static Language>) {
        let fresh = self.starts.as_ref().is_none_or(|(known, _)| {
            known.map(std::ptr::from_ref) != language.map(std::ptr::from_ref)
        });
        if !fresh {
            return;
        }
        let font = FontId::monospace(1.0);
        let colors = CodeColors::of(&Theme::dark());
        let mut scratch = LayoutJob::default();
        let starts = self
            .diff
            .hunks
            .iter()
            .map(|hunk| {
                let (mut old, mut new) = (State::Code, State::Code);
                hunk.lines
                    .iter()
                    .map(|line| {
                        let at = if line.kind == LineKind::Removed {
                            old
                        } else {
                            new
                        };
                        scratch.sections.clear();
                        scratch.text.clear();
                        let after = highlight::append_line(
                            &mut scratch,
                            language,
                            &line.text,
                            at,
                            &font,
                            &colors,
                        );
                        match line.kind {
                            LineKind::Removed => old = after,
                            LineKind::Added => new = after,
                            LineKind::Context => (old, new) = (after, after),
                        }
                        at
                    })
                    .collect()
            })
            .collect();
        self.starts = Some((language, starts));
    }

    /// Whether the line is an added or removed one, which a click can select.
    fn is_change(&self, hunk: usize, line: usize) -> bool {
        self.diff.hunks[hunk].lines[line].kind != LineKind::Context
    }

    /// Selects or deselects one changed line. Context lines cannot be selected.
    pub fn toggle(&mut self, hunk: usize, line: usize) {
        let is_change = self
            .diff
            .hunks
            .get(hunk)
            .and_then(|hunk| hunk.lines.get(line))
            .is_some_and(|line| line.kind != LineKind::Context);
        if is_change && !self.selected.remove(&(hunk, line)) {
            self.selected.insert((hunk, line));
        }
    }

    /// The selection grouped per hunk, as `tiny_git::Repo::apply_lines` takes it.
    pub fn selection(&self) -> Vec<(usize, Vec<usize>)> {
        let mut grouped: Vec<(usize, Vec<usize>)> = Vec::new();
        for &(hunk, line) in &self.selected {
            match grouped.last_mut() {
                Some((last, lines)) if *last == hunk => lines.push(line),
                _ => grouped.push((hunk, vec![line])),
            }
        }
        grouped
    }
}

#[cfg(test)]
mod tests {
    use tiny_git::parse_diff;

    use super::rows::tests::DIFF;
    use super::*;

    #[test]
    fn selection_groups_lines_per_hunk_and_skips_context() {
        let mut state = DiffState::new(parse_diff(DIFF));
        state.toggle(0, 0); // context: ignored
        state.toggle(1, 1);
        state.toggle(0, 3);
        state.toggle(0, 1);
        assert_eq!(state.selection(), [(0, vec![1, 3]), (1, vec![1])]);
        state.toggle(0, 3);
        assert_eq!(state.selection(), [(0, vec![1]), (1, vec![1])]);
    }
}
