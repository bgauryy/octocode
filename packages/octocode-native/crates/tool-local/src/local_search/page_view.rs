//! One page of a scan as its own small dense scan ([`PageView`]): the files
//! the page shows, each holding only its shown rows, with what each needs of
//! its rows on other pages ([`EntryFacts`]) and the scan's totals.
//!
//! A page builds it from the files it is cut from once the page is cut
//! ([`PageView::dense`]): a fresh scan's, or the files a continuation of a
//! seekable stored scan reads from its row offset on
//! ([`PageView::stored_window`]). Every later stage (verification,
//! projection, cursor, settle) reads only the view, so a stored page and
//! the fresh page of the same call are one code path and show the same row.

use super::layout::Layout;
use super::rows::HitWindow;
use octocode_engine::num::saturating_u32;
use octocode_engine::types::{TextSearchFile, TextSearchMatch, TextSearchResult};
use std::cmp::Reverse;

/// The page's files and rows: `parsed` holds the page's files in page
/// order, each with only its shown rows (in rank order), and `layout.shown`
/// names every row of each, `(i, 0..rows)`. `facts[i]` is what file `i`'s
/// entry needs of the rows the page does not hold.
pub(super) struct PageView {
    pub(super) parsed: TextSearchResult,
    pub(super) layout: Layout,
    pub(super) facts: Vec<EntryFacts>,
    pub(super) totals: Totals,
}

/// What one file entry of a page needs of its file's rows on other pages:
/// its pagination (`total`, the shown rank range)
/// and, when context windows merge, the windows of other rows that border
/// a shown row (see [`neighbours`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct EntryFacts {
    /// The file's rows on every page.
    pub(super) total: u32,
    /// The shown rows' rank range in the file, within `total`.
    pub(super) start: u32,
    pub(super) end: u32,
    /// Windows of the file's rows outside the shown range that a shown
    /// row's owned lines depend on, one per line.
    pub(super) neighbours: Vec<HitWindow>,
}

/// What the whole scan holds, for the page's cursor and totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Totals {
    /// Files matched.
    pub(super) files: u32,
}

impl PageView {
    /// The page `layout` cut from the whole scan `parsed`, and each page
    /// file's index in `parsed`.
    pub(super) fn dense(parsed: TextSearchResult, mut layout: Layout) -> (Self, Vec<usize>) {
        let TextSearchResult { mut files, stats } = parsed;
        let totals = Totals {
            files: saturating_u32(files.len()),
        };
        let shown = std::mem::take(&mut layout.shown);
        let mut page = Vec::with_capacity(shown.len());
        let mut facts = Vec::with_capacity(shown.len());
        let mut indexes = Vec::with_capacity(shown.len());
        for (index, rows) in shown {
            let Some(file) = files.get_mut(index) else {
                continue;
            };
            let total = file.matches.len();
            let end = rows.end.min(total);
            let start = rows.start.min(end);
            let windows = layout
                .merge_context
                .map(|context| windows_of(&file.matches, context));
            facts.push(entry_facts(&file.matches, windows.as_deref(), start..end));
            let mut entry = header_of(file);
            entry.matches = file.matches.drain(start..end).collect();
            layout.shown.push((page.len(), 0..entry.matches.len()));
            page.push(entry);
            indexes.push(index);
        }
        (
            Self {
                parsed: TextSearchResult { files: page, stats },
                layout,
                facts,
                totals,
            },
            indexes,
        )
    }
}

/// `file` without its rows (its path and counts moved out of it).
pub(super) fn header_of(file: &mut TextSearchFile) -> TextSearchFile {
    TextSearchFile {
        sort_time: file.sort_time,
        term_counts: std::mem::take(&mut file.term_counts),
        path: std::mem::take(&mut file.path),
        match_count: file.match_count,
        counted: file.counted,
        matches: Vec::new(),
        source: file.source,
    }
}

/// The facts of the entry showing `rows[shown]` (see [`EntryFacts`]);
/// `windows` are every row's windows when context merges.
pub(super) fn entry_facts(
    rows: &[TextSearchMatch],
    windows: Option<&[HitWindow]>,
    shown: std::ops::Range<usize>,
) -> EntryFacts {
    EntryFacts {
        total: saturating_u32(rows.len()),
        start: saturating_u32(shown.start),
        end: saturating_u32(shown.end),
        neighbours: windows.map_or_else(Vec::new, |windows| {
            neighbours(windows, &by_line(windows), shown)
        }),
    }
}

/// Each row's context window, as its stored value holds it.
pub(super) fn windows_of(
    rows: &[TextSearchMatch],
    context: octocode_engine::types::SearchContext,
) -> Vec<HitWindow> {
    rows.iter().map(|row| HitWindow::of(row, context)).collect()
}

/// Row indexes of `windows` ordered by line (stable).
pub(super) fn by_line(windows: &[HitWindow]) -> Vec<usize> {
    let mut order = (0..windows.len()).collect::<Vec<_>>();
    order.sort_by_key(|&row| windows[row].line);
    order
}

/// The order windows at one line are chosen in: the one covering most
/// lines first (see `project_files`).
fn window_key(window: &HitWindow) -> (u32, Reverse<u32>, u32, u32) {
    (
        window.line,
        Reverse(window.matched_last),
        window.first,
        window.last,
    )
}

/// The windows of rows outside `shown` that decide which lines each shown
/// row owns ([`super::rows::owned_lines`]): at each shown row's line, and at
/// the nearest line before and after it held by a row outside `shown`, the
/// first such row's window by [`window_key`]. Owned lines read only the
/// nearest window before and after a row among every row of the file, one
/// window per line; these are the windows that can be that nearest one, so
/// the page decides ownership as if it held every row.
/// `by_line` is [`by_line`] of `windows`.
pub(super) fn neighbours(
    windows: &[HitWindow],
    by_line: &[usize],
    shown: std::ops::Range<usize>,
) -> Vec<HitWindow> {
    let group = |line: u32| {
        (
            by_line.partition_point(|&row| windows[row].line < line),
            by_line.partition_point(|&row| windows[row].line <= line),
        )
    };
    let other = |(low, high): (usize, usize)| {
        by_line[low..high]
            .iter()
            .filter(|&&row| !shown.contains(&row))
            .map(|&row| windows[row])
            .min_by_key(window_key)
    };
    let mut lines = windows[shown.clone()]
        .iter()
        .map(|window| window.line)
        .collect::<Vec<_>>();
    lines.sort_unstable();
    lines.dedup();
    let mut out = Vec::new();
    // Nearest other line before each shown line: a line whose rows are
    // all shown is itself a shown line, whose answer is already known.
    let mut before = std::collections::HashMap::<u32, Option<HitWindow>>::new();
    for &line in &lines {
        let (low, _) = group(line);
        out.extend(other(group(line)));
        let found = low.checked_sub(1).and_then(|at| {
            let previous = windows[by_line[at]].line;
            other(group(previous)).or_else(|| before.get(&previous).copied().flatten())
        });
        before.insert(line, found);
        out.extend(found);
    }
    let mut after = std::collections::HashMap::<u32, Option<HitWindow>>::new();
    for &line in lines.iter().rev() {
        let (_, high) = group(line);
        let found = by_line.get(high).and_then(|&row| {
            let following = windows[row].line;
            other(group(following)).or_else(|| after.get(&following).copied().flatten())
        });
        after.insert(line, found);
        out.extend(found);
    }
    out.sort_unstable_by_key(window_key);
    out.dedup_by_key(|window| window.line);
    out
}

/// The files a continuation of a seekable stored scan cuts its page from:
/// those from the one holding the page's row offset on, as far as the page
/// needs (see [`PageView::stored_window`]).
pub(super) struct StoredWindow {
    pub(super) parsed: TextSearchResult,
    /// Rows of the first file (as the window holds it) before the page's
    /// offset.
    pub(super) start_row: usize,
    /// The window reaches the scan's last row.
    pub(super) ended: bool,
    /// Rows whose value redaction changed.
    pub(super) redacted: super::verify::Redacted,
    /// Window files (by index) that had a key-block scan.
    pub(super) key_scans: Vec<usize>,
    /// Each window file's first row's rank in the file, and the file's rows:
    /// a window may hold only some of a file's rows.
    pub(super) ranks: Vec<(u32, u32)>,
    /// The scan's files and rows.
    pub(super) total_files: u32,
    pub(super) total_rows: usize,
}

impl PageView {
    /// State each entry's rank range and row total in its whole file, where
    /// the window it was cut from held only some of the file's rows
    /// (`ranks`, by window file; `indexes`, each entry's window file).
    pub(super) fn ranked_in_files(&mut self, indexes: &[usize], ranks: &[(u32, u32)]) {
        for (facts, index) in self.facts.iter_mut().zip(indexes) {
            if let Some((base, total)) = ranks.get(*index) {
                facts.start = facts.start.saturating_add(*base);
                facts.end = facts.end.saturating_add(*base);
                facts.total = *total;
            }
        }
    }

    /// The files of the seekable scan `packed` a page starting at row
    /// `offset` is cut from: the frame holding that row, then each next one
    /// until `holds`, shown each frame's file and the rows of it before the
    /// page, says the frames so far hold the page. A file's consecutive
    /// frames join into one file. With `whole_files` (context windows merge,
    /// so a page's entry facts read every row of its files), each file in
    /// the window is read whole. A page's view (its entry facts) is derived
    /// from the window as on a fresh page, so a continuation cuts at its own
    /// call's budget. `None` when `packed` is not seekable, a frame is not
    /// exactly its encoding, or `cancelled`.
    pub(super) fn stored_window(
        packed: &super::packed::Packed,
        (offset, whole_files): (usize, bool),
        holds: &mut dyn FnMut(&TextSearchFile, usize) -> bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<StoredWindow> {
        let index = packed.index()?;
        let frames = packed.frame_files()?;
        let mut first = index
            .starts
            .partition_point(|start| *start as usize <= offset)
            .saturating_sub(1);
        if whole_files {
            while first > 0 && frames.get(first - 1) == frames.get(first) {
                first -= 1;
            }
        }
        let start_row =
            offset.saturating_sub(index.starts.get(first).map_or(0, |start| *start as usize));
        let mut files: Vec<TextSearchFile> = Vec::new();
        let mut redacted = super::verify::Redacted::new();
        let mut key_scans = Vec::new();
        let mut ranks = Vec::new();
        let mut at = first;
        let mut held = false;
        packed.entries_from(saturating_u32(first), cancelled, &mut |entry| {
            let file_of = frames.get(at).copied();
            at += 1;
            let joins = at - 1 > first && frames.get(at - 2).copied() == file_of;
            // A held window reads on only to finish the file it is in.
            if held && !(whole_files && joins) {
                return false;
            }
            for row in &entry.redacted {
                if let Some(hit) = entry.file.matches.get(*row as usize) {
                    redacted.insert((entry.file.path.clone(), hit.line, hit.column));
                }
            }
            let skip = if at - 1 == first { start_row } else { 0 };
            if !held {
                held = holds(&entry.file, skip);
            }
            match files.last_mut().filter(|_| joins) {
                Some(last) => last.matches.extend(entry.file.matches),
                None => {
                    if entry.key_scan {
                        key_scans.push(files.len());
                    }
                    ranks.push((entry.facts.start, entry.facts.total));
                    files.push(entry.file);
                }
            }
            true
        })?;
        Some(StoredWindow {
            parsed: TextSearchResult {
                files,
                stats: packed.stats().clone(),
            },
            start_row,
            ended: at >= index.starts.len(),
            redacted,
            key_scans,
            ranks,
            total_files: index.total_files,
            total_rows: index.total_rows as usize,
        })
    }
}

/// `files` (the scan ordered and ranked, in page order) as a seekable scan:
/// each file's rows in rank order, in frames of about half a page each (rows
/// priced by `price` until they pass half of `budget`, so a page reads at
/// most a frame's rows besides its own), with which rows redaction
/// changed (`redacted`) and whether the file had a key-block scan
/// (`key_scans`, by path). A page at any row offset reads the frames from
/// the one holding it on, whatever budget cut the pages before. `None` past
/// `max_raw` raw bytes, or once `cancelled`.
pub(super) fn encode_files(
    files: &[&TextSearchFile],
    stats: &octocode_engine::types::TextSearchStats,
    (price, budget): (&dyn Fn(&TextSearchMatch) -> usize, usize),
    (redacted, key_scans): (&super::verify::Redacted, &std::collections::HashSet<String>),
    (max_raw, cancelled): (usize, &dyn Fn() -> bool),
) -> Option<super::packed::Encoded> {
    use super::packed::{FrameWriter, PageIndex};
    // Pre-index redacted coordinates by borrowed path so encoding hundreds of
    // thousands of rows never clones `file.path` per row.
    let mut redacted_by_path: std::collections::HashMap<
        &str,
        std::collections::HashSet<(u32, u32)>,
    > = std::collections::HashMap::new();
    for (path, line, column) in redacted {
        redacted_by_path
            .entry(path.as_str())
            .or_default()
            .insert((*line, *column));
    }
    let total_files = files.len();
    let mut out = FrameWriter::new(total_files, max_raw);
    let mut starts = Vec::new();
    let mut rows_before = 0usize;
    let mut flags_buf: Vec<u32> = Vec::new();
    for (index, file) in files.iter().copied().enumerate() {
        let coords = redacted_by_path.get(file.path.as_str());
        let has_key_scan = !key_scans.is_empty() && key_scans.contains(&file.path);
        // Frames of about a page: a frame closes once its rows pass the
        // budget; a row-less file is one empty frame.
        let mut chunks = Vec::new();
        let (mut from, mut used) = (0usize, 0usize);
        for (at, row) in file.matches.iter().enumerate() {
            used = used.saturating_add(price(row));
            if used > budget / 2 {
                chunks.push(from..at + 1);
                (from, used) = (at + 1, 0);
            }
        }
        if from < file.matches.len() || chunks.is_empty() {
            chunks.push(from..file.matches.len());
        }
        for chunk in chunks {
            starts.push(saturating_u32(rows_before + chunk.start));
            let facts = EntryFacts {
                total: saturating_u32(file.matches.len()),
                start: saturating_u32(chunk.start),
                end: saturating_u32(chunk.end),
                neighbours: Vec::new(),
            };
            let rows = &file.matches[chunk];
            flags_buf.clear();
            if let Some(coords) = coords {
                flags_buf.extend(
                    rows.iter()
                        .enumerate()
                        .filter(|(_, hit)| coords.contains(&(hit.line, hit.column)))
                        .map(|(row, _)| saturating_u32(row)),
                );
            }
            out.entry(
                (index, file),
                rows,
                &facts,
                (&flags_buf, has_key_scan),
                cancelled,
            )?;
        }
        rows_before += file.matches.len();
    }
    let index = PageIndex {
        starts: starts.into_boxed_slice(),
        total_files: saturating_u32(total_files),
        total_rows: saturating_u32(rows_before),
    };
    Some(out.finish(index, stats.clone()))
}

#[cfg(test)]
mod tests;
