//! The source lines behind a transformed view, so its pages count raw lines.
use crate::source_view::extraction::OMISSION_LINE;

/// The lines behind a transformed view (the standard view drops blank and
/// comment lines) in the unit a raw read of the same selection pages in:
/// each view line's 1-based line of the selected text, ascending, and that
/// text's line count. A whole-file view's selected text is the source.
pub(in crate::source_view) struct SourceLines {
    pub(in crate::source_view) lines: Vec<usize>,
    pub(in crate::source_view) total: usize,
}

impl SourceLines {
    /// The 0-based raw line a line page resumes at to show the view line
    /// at 0-based `view_line` next: the raw line behind it, or the source
    /// end past the last view line.
    pub(in crate::source_view) fn raw_offset(&self, view_line: usize) -> usize {
        self.lines
            .get(view_line)
            .map_or(self.total, |line| line - 1)
    }

    /// The source line of every line of a gutter-numbered view (`N:…`);
    /// `None` when a line carries no plain number or the numbers do not
    /// ascend.
    pub(in crate::source_view) fn of_gutter(view: &str, total: usize) -> Option<Self> {
        let mut lines = Vec::new();
        for record in view.split_inclusive('\n') {
            let line = octocode_runtime_base::response::numbered::plain_line(record)
                .and_then(|line| usize::try_from(line).ok())?;
            if lines.last().is_some_and(|last| *last >= line) || line > total {
                return None;
            }
            lines.push(line);
        }
        Some(Self { lines, total })
    }

    /// Map a compact selection's visible rows to their positions in the raw
    /// selection. The line pager skips separators in both views. A removed
    /// comment still counts in the raw selection, but an omission never does.
    pub(in crate::source_view) fn of_selected_gutter(
        view: &str,
        selected: &[usize],
    ) -> Option<Self> {
        let mut source = selected
            .iter()
            .copied()
            .filter(|&line| line != OMISSION_LINE)
            .enumerate();
        let mut lines = Vec::new();
        for record in view.split_inclusive('\n') {
            if octocode_runtime_base::response::numbered::is_separator(record) {
                continue;
            }
            let wanted = octocode_runtime_base::response::numbered::plain_line(record)
                .and_then(|line| usize::try_from(line).ok())?;
            let (at, _) = source.find(|&(_, line)| line == wanted)?;
            lines.push(at + 1);
        }
        let total = lines.last().copied().unwrap_or_default() + source.count();
        Some(Self { lines, total })
    }
}
