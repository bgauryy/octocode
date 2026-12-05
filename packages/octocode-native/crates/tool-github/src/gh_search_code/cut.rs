//! A row's hit lines cut to some of its hits, when its whole listing takes
//! more than its share of the response page ([`super::part`]): a run of them,
//! and with several keywords the lines holding every keyword first
//! ([`Ranked`]). The row lists those and states its `matchCount`; its
//! `readHits` read, a ghGetFileContent match read of the line ranges the cut
//! leaves, lists every other hit line and its context exactly once: there,
//! only the hits inside a range count, and each hit's context stays inside
//! its range.
use super::lines::{FileHits, Window};
use std::ops::Range;

/// The hits of a file a cut row lists, by index into its hit lines in
/// source order ([`Cut::lists`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cut {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) keep: Keep,
}

/// Which hits a [`Cut`] lists besides its window `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keep {
    /// The hits `start..end`.
    Run,
    /// The hits of `start..end` that hold every keyword.
    Every,
    /// Every hit holding every keyword, and the hits `start..end`.
    EveryAnd,
}

/// The source lines a cut row leaves to its `readHits` read: the inclusive
/// line ranges between the runs of hits it lists, in file order. Only the
/// hits inside a range count there and their context stays inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Unlisted {
    ranges: Vec<(u32, u32)>,
    /// Every hit line of the file, listed or not, ascending: the row states
    /// them all (`matchedLines`).
    hits: Vec<u32>,
}

impl Unlisted {
    /// The widest ranges a file of `line_count` lines can leave: what a
    /// read lead costs at most, measured before the run is known.
    pub(super) fn widest(line_count: u32) -> Self {
        Self {
            ranges: vec![(1, line_count), (line_count, line_count)],
            hits: Vec::new(),
        }
    }

    /// Every hit line of the cut file, ascending.
    pub(super) fn hits(&self) -> &[u32] {
        &self.hits
    }

    /// The read's inclusive line ranges, in file order.
    pub(super) fn ranges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.ranges.iter().copied()
    }
}

/// The most line ranges one read takes (ghGetFileContent's `ranges`): a cut
/// that would leave more is never offered.
pub(super) const MAX_RANGES: usize =
    octocode_runtime_base::contracts::query_limits::gh_get_file_content::RANGES_MAX_ITEMS;

/// Whether each hit of `matched` holds every keyword: none of `partial`.
pub(super) fn holds_every(matched: &[u32], partial: &[u32]) -> Vec<bool> {
    matched
        .iter()
        .map(|hit| partial.binary_search(hit).is_err())
        .collect()
}

/// A file's hits in the order its cuts list them ([`Ranked::cut`]).
pub(super) struct Ranked<'a> {
    matched: &'a [u32],
    best: u32,
    /// The indexes of the hits holding every keyword and of the rest, set
    /// only when the file holds hits of both.
    every: Vec<usize>,
    some: Vec<usize>,
    /// The lines of `every`.
    every_lines: Vec<u32>,
}

impl<'a> Ranked<'a> {
    /// `matched` (ascending) of which `partial` hold only some keywords,
    /// anchored on `best`.
    pub(super) fn new(matched: &'a [u32], partial: &[u32], best: u32) -> Self {
        let flags = holds_every(matched, partial);
        let (every, some): (Vec<usize>, Vec<usize>) =
            (0..matched.len()).partition(|&hit| flags[hit]);
        let split = !every.is_empty() && !some.is_empty();
        let (every, some) = if split {
            (every, some)
        } else {
            (Vec::new(), Vec::new())
        };
        let every_lines = every.iter().map(|&hit| matched[hit]).collect();
        Self {
            matched,
            best,
            every,
            some,
            every_lines,
        }
    }

    /// The cut listing `count` of the hits. A file whose hits all hold every
    /// keyword (or none does) lists a run around the anchor ([`Cut::around`]).
    /// Else the lines holding every keyword come first: up to their number,
    /// a run of them around the anchor (one of them); past it, all of them
    /// and a run of the rest centered on the anchor.
    pub(super) fn cut(&self, count: usize) -> Cut {
        if self.every.is_empty() {
            return Cut::around(self.matched, self.best, count);
        }
        let count = count.max(1);
        if count <= self.every.len() {
            let run = Cut::around(&self.every_lines, self.best, count);
            return Cut {
                start: self.every[run.start],
                end: self.every[run.end - 1] + 1,
                keep: Keep::Every,
            };
        }
        let rest = (count - self.every.len()).min(self.some.len());
        let anchor = self
            .some
            .partition_point(|&hit| self.matched[hit] < self.best);
        let first = anchor.saturating_sub(rest / 2).min(self.some.len() - rest);
        Cut {
            start: self.some[first],
            end: self.some[first + rest - 1] + 1,
            keep: Keep::EveryAnd,
        }
    }
}

impl Cut {
    /// The run of hits `start..end`.
    pub(super) fn run(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            keep: Keep::Run,
        }
    }

    /// The run of `count` hits (at least one, at most all of `matched`) a
    /// row lists: the first `count`, or, when the anchor hit `best` lies
    /// past them, `count` hits from the anchor on (the last `count` when
    /// fewer follow it), so the hit a read anchors on stays listed.
    pub(super) fn around(matched: &[u32], best: u32, count: usize) -> Self {
        let total = matched.len();
        let count = count.clamp(1, total.max(1));
        let anchor = matched.iter().position(|&hit| hit == best).unwrap_or(0);
        let start = if anchor < count {
            0
        } else {
            anchor.min(total.saturating_sub(count))
        };
        Self::run(start, (start + count).min(total))
    }

    /// Whether the cut lists hit `hit`; `every` says which hits hold every
    /// keyword ([`holds_every`]).
    pub(super) fn lists(self, hit: usize, every: &[bool]) -> bool {
        let inside = (self.start..self.end).contains(&hit);
        match self.keep {
            Keep::Run => inside,
            Keep::Every => inside && every[hit],
            Keep::EveryAnd => inside || every[hit],
        }
    }

    /// The runs of consecutive hits the cut lists, in order, of a file of
    /// `every.len()` hits.
    pub(super) fn segments(self, every: &[bool]) -> Vec<Range<usize>> {
        let total = every.len();
        let scope = match self.keep {
            Keep::Run | Keep::Every => self.start.min(total)..self.end.min(total),
            Keep::EveryAnd => 0..total,
        };
        let mut segments: Vec<Range<usize>> = Vec::new();
        for hit in scope.filter(|&hit| self.lists(hit, every)) {
            match segments.last_mut() {
                Some(last) if last.end == hit => last.end = hit + 1,
                _ => segments.push(hit..hit + 1),
            }
        }
        segments
    }

    /// Whether the segments hold every one of `total` hits: the row is
    /// listed whole.
    fn whole(segments: &[Range<usize>], total: usize) -> bool {
        matches!(segments, [only] if only.start == 0 && only.end >= total)
    }

    /// The source lines a run of hits `run` lists, `first..end` (exclusive
    /// end): from its first hit's window, less the lines the previous hit's
    /// window holds, up to its last hit's window end or the next hit's line,
    /// whichever comes first. A line before `first` lies in an earlier hit's
    /// window and a line from `end` on in a later hit's window, each clipped
    /// to the range left to it, so the read lists each exactly once.
    pub(super) fn span(
        run: &Range<usize>,
        matched: &[u32],
        window: Window,
        line_count: u32,
    ) -> (u32, u32) {
        let after = u32::try_from(window.after).unwrap_or(u32::MAX);
        let before = u32::try_from(window.before).unwrap_or(u32::MAX);
        let window_end = |hit: usize| matched[hit].saturating_add(after).min(line_count);
        let first = match run.start {
            0 => 1,
            start => matched[start].min(
                window_end(start - 1)
                    .saturating_add(1)
                    .max(matched[start].saturating_sub(before)),
            ),
        };
        let end = if run.end >= matched.len() {
            line_count.saturating_add(1)
        } else {
            matched[run.end].min(window_end(run.end - 1).saturating_add(1))
        };
        (first, end)
    }

    /// The lines `segments` (of a file of `total` hits) leave to the read:
    /// before the first, between each two and after the last, each range
    /// set when hits lie there.
    pub(super) fn gaps(
        segments: &[Range<usize>],
        spans: &[(u32, u32)],
        total: usize,
        line_count: u32,
    ) -> Vec<(u32, u32)> {
        let mut ranges = Vec::with_capacity(segments.len() + 1);
        if let (Some(segment), Some(&(first, _))) = (segments.first(), spans.first())
            && segment.start > 0
        {
            ranges.push((1, first.saturating_sub(1)));
        }
        ranges.extend(
            spans
                .windows(2)
                .map(|pair| (pair[0].1, pair[1].0.saturating_sub(1))),
        );
        if let (Some(segment), Some(&(_, end))) = (segments.last(), spans.last())
            && segment.end < total
        {
            ranges.push((end, line_count));
        }
        ranges
    }

    /// The indexes into `lines` (numbered `"<line>:<text>"` rows, ascending)
    /// each of `spans` lists.
    pub(super) fn listed(lines: &[String], spans: &[(u32, u32)]) -> Vec<Range<usize>> {
        spans
            .iter()
            .map(|&(first, end)| {
                let from = lines.partition_point(|line| number(line) < first);
                let to = lines.partition_point(|line| number(line) < end);
                from..to.max(from)
            })
            .collect()
    }

    /// `hits` listing only this cut, and the lines it leaves to the read;
    /// `None` when `hits` lists no lines or the cut holds all of them.
    pub(super) fn apply(self, hits: &FileHits, window: Window) -> Option<(FileHits, Unlisted)> {
        let FileHits::Lines {
            lines,
            matched,
            subsets,
            best,
            total,
            line_count,
            declared,
            redacted,
        } = hits
        else {
            return None;
        };
        let super::lines::Subsets { partial, windowed } = subsets.as_ref();
        let count = u32::try_from(*line_count).unwrap_or(u32::MAX);
        let every = holds_every(matched, partial);
        let segments = self.segments(&every);
        if segments.is_empty() || Self::whole(&segments, matched.len()) {
            return None;
        }
        let spans = segments
            .iter()
            .map(|run| Self::span(run, matched, window, count))
            .collect::<Vec<_>>();
        let unlisted = Unlisted {
            ranges: Self::gaps(&segments, &spans, matched.len(), count),
            hits: matched.clone(),
        };
        let lines = Self::listed(lines, &spans)
            .into_iter()
            .flat_map(|range| lines[range].iter().cloned())
            .collect::<Vec<_>>();
        // The long lines it still lists windows of.
        let windowed = windowed
            .iter()
            .copied()
            .filter(|windowed| {
                lines
                    .binary_search_by_key(&windowed.line, |entry| number(entry))
                    .is_ok()
            })
            .collect();
        // The redactions the listed lines still show.
        let shown = lines
            .iter()
            .map(|line| octocode_runtime_base::security::placeholders(line))
            .sum::<usize>()
            .min(*redacted);
        let matched = segments
            .iter()
            .flat_map(|run| matched[run.clone()].iter().copied())
            .collect::<Vec<_>>();
        let partial = partial
            .iter()
            .copied()
            .filter(|hit| matched.binary_search(hit).is_ok())
            .collect();
        // A declaration or section is listed with the hits that state it.
        let declared = declared
            .iter()
            .filter(|declared| matched.binary_search(&declared.hit).is_ok())
            .cloned()
            .collect();
        Some((
            FileHits::Lines {
                lines,
                matched,
                subsets: Box::new(super::lines::Subsets { partial, windowed }),
                declared,
                best: *best,
                total: *total,
                line_count: *line_count,
                redacted: shown,
            },
            unlisted,
        ))
    }
}

/// The source line a numbered entry lists, a hit's or its context's.
pub(super) fn number(line: &str) -> u32 {
    octocode_runtime_base::response::numbered::numbered_row(line)
        .and_then(|row| u32::try_from(row.line).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
