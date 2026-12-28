//! One window over a file page's patch stream: where it ends and the
//! rows it shows.
use crate::gh_get_history_item::inventory::{
    WITHHELD, file_metadata, missing_patch_reason, patch_gap, source_readable_without_patch,
};
use crate::gh_get_history_item::util::{clean_char_cut, str_at};
use octocode_runtime_base::response::result::remove_nulls;
use serde_json::{Value, json};

/// One window over a file page's patch stream.
pub(super) struct PatchStream<'a> {
    pub(super) views: Vec<Option<String>>,
    /// The earlier file each repeated view names (`samePatchAs`).
    pub(super) same_as: &'a [Option<usize>],
    /// Whole-patch sizes of `matchString` views narrowed to hit hunks.
    pub(super) narrowed: &'a [Option<usize>],
    /// Hit-line starts of each narrowed view (`None`: not narrowed).
    pub(super) hits: &'a [Option<Vec<usize>>],
    /// New-side windows each view's context could not reach.
    pub(super) clipped: &'a [Vec<(usize, usize)>],
    pub(super) starts: &'a [usize],
    pub(super) lengths: &'a [usize],
    pub(super) offset: usize,
    pub(super) end: usize,
}

impl PatchStream<'_> {
    /// The rows this window shows, the files it leaves unfinished, and the
    /// clipped files it starts.
    #[expect(
        clippy::type_complexity,
        reason = "one caller destructures the three parts of a window together"
    )]
    pub(super) fn rows(
        self,
        files: &[Value],
    ) -> (Vec<Value>, Vec<String>, Vec<(String, Vec<(usize, usize)>)>) {
        let (offset, end) = (self.offset, self.end);
        let first_window = offset == 0;
        let mut rows = Vec::new();
        let mut unfinished = Vec::new();
        let mut clipped = Vec::new();
        for (i, (file, view)) in files.iter().zip(self.views).enumerate() {
            let (start, len) = (self.starts[i], self.lengths[i]);
            let mut row = file_metadata(file);
            let mut starts_view = true;
            match view {
                // Binary or oversized files have no patch: nothing to window, so
                // they are reported once, on the first window.
                None => {
                    if !first_window {
                        continue;
                    }
                    match missing_patch_reason(file) {
                        // A pure rename changes no content: its diff is empty.
                        None => row["patch"] = json!(""),
                        Some(reason) => mark_patchless(&mut row, file, reason),
                    }
                }
                Some(_) if len == 0 => match self.same_as[i] {
                    // Lossless dedupe: the earlier row of this page holds
                    // the identical patch text. The repeat is listed on the
                    // window that finishes delivering it, so it only ever
                    // names text the caller already has.
                    Some(earlier) => {
                        let delivered = self.starts[earlier] + self.lengths[earlier];
                        if delivered <= offset || delivered > end {
                            continue;
                        }
                        row["samePatchAs"] =
                            json!(str_at(&files[earlier], "/filename").unwrap_or(""));
                    }
                    None if first_window => row["patch"] = json!(""),
                    None => continue,
                },
                Some(view) => {
                    if start + len <= offset {
                        continue; // delivered by an earlier window
                    }
                    let local_start = offset.saturating_sub(start);
                    let local_end = end.saturating_sub(start).min(len);
                    if local_end < len {
                        unfinished.push(str_at(file, "/filename").unwrap_or("").to_owned());
                    }
                    // Files not reached yet are counted (`unfinished`), not
                    // shown as empty placeholder rows.
                    if local_end <= local_start {
                        continue;
                    }
                    starts_view = local_start == 0;
                    // The common whole-file case already owns the exact
                    // UTF-8 buffer. Only cut windows need a new allocation.
                    row["patch"] = Value::String(if local_start == 0 && local_end == len {
                        view
                    } else {
                        view.chars()
                            .skip(local_start)
                            .take(local_end - local_start)
                            .collect()
                    });
                    let cut = local_end < len;
                    if cut || local_start > 0 {
                        // Per-file coordinates only, without a window's
                        // `nextOffset`: the cursor `offset` continues is the
                        // page stream's (`PatchPage::cursor`), never a file's.
                        row["patchPagination"] =
                            octocode_runtime_base::response::pages::SpanFacts::local(
                                "chars",
                                local_start,
                                local_end - local_start,
                                len,
                            )
                            .to_value();
                    }
                }
            }
            // Only the text is shared. Equal excerpts can have different
            // full lengths and each file needs its own recovery windows.
            if let Some(full) = self.narrowed[i] {
                row["fullPatchChars"] = json!(full);
            }
            if starts_view && let Some(reason) = patch_gap(file) {
                mark_patchless(&mut row, file, reason);
            }
            if starts_view {
                // Every hit of the file, on the window that starts its
                // patch: a cut window still tells its reader how many
                // hits the walk holds, and a continuing one restates none.
                if let Some(hits) = &self.hits[i] {
                    row["matchCount"] = json!(hits.len());
                }
                if !self.clipped[i].is_empty() {
                    row["contextClipped"] = json!(true);
                    clipped.push((
                        str_at(file, "/filename").unwrap_or("").to_owned(),
                        self.clipped[i].clone(),
                    ));
                }
            }
            remove_nulls(&mut row);
            rows.push(row);
        }
        (rows, unfinished, clipped)
    }
}

/// A changed file shown without its patch says why (`patchUnavailable`):
/// that reason is the gap, and the row holding the file states it as its
/// declared partial reason (`exit::state_patch_gaps`). The diff is gone,
/// but a file whose source a read reaches (`source_readable_without_patch`)
/// leads to that read, so the limit is not terminal; a binary file's is. A
/// credential file's patch the path policy withheld is the whole served
/// answer for it: its path, status and counts are shown and nothing is
/// missing that a read could add.
pub(super) fn mark_patchless(row: &mut Value, file: &Value, reason: &'static str) {
    if reason != WITHHELD && !source_readable_without_patch(file) {
        octocode_runtime_base::response::paging::set_terminal(row);
    }
    row["patchUnavailable"] = json!(reason);
}

/// Share of a window (`num/den`) a whole-file boundary must fill before the
/// window ends there; below it the window packs on into the next file up
/// to its last line end, so a walk does not ship windows mostly empty.
const PACK_SHARE: (usize, usize) = (3, 4);

/// The stream as a window counts it: positions in chars, room in response
/// chars (each char as it escapes in a JSON string, in UTF-16 units, and
/// each file the window shows its row's header).
pub(super) struct Stream<'a> {
    pub(super) views: &'a [Option<String>],
    pub(super) starts: &'a [usize],
    pub(super) lengths: &'a [usize],
    /// Response chars of each file's row besides its patch text: its
    /// compact header and the comma before it.
    pub(super) headers: &'a [usize],
}

impl Stream<'_> {
    /// Response chars of the rows a window showing chars `from` to `to` of
    /// the stream publishes: each file's header and its escaped text.
    fn units(&self, from: usize, to: usize) -> usize {
        (0..self.lengths.len())
            .filter(|&i| self.lengths[i] > 0)
            .map(|i| {
                let (start, end) = (self.starts[i], self.starts[i] + self.lengths[i]);
                let (lo, hi) = (from.max(start), to.min(end));
                if lo >= hi {
                    return 0;
                }
                self.headers[i]
                    + self.views[i].as_deref().map_or(0, |view| {
                        view.chars()
                            .skip(lo - start)
                            .take(hi - lo)
                            .map(octocode_runtime_base::response::cut::escaped_units)
                            .sum()
                    })
            })
            .sum()
    }

    /// The stream position a window from `offset` reaches within `room`
    /// response chars: past every char whose text fits beside the headers
    /// of the files it shows, and past one char at least, so a walk always
    /// moves.
    pub(super) fn reach(&self, offset: usize, room: usize) -> usize {
        let mut used = 0;
        let mut at = offset;
        for i in (0..self.lengths.len()).filter(|&i| self.lengths[i] > 0) {
            let (start, end) = (self.starts[i], self.starts[i] + self.lengths[i]);
            if end <= at {
                continue;
            }
            let Some(view) = self.views[i].as_deref() else {
                continue;
            };
            used += self.headers[i];
            for ch in view.chars().skip(at - start) {
                let units = octocode_runtime_base::response::cut::escaped_units(ch);
                if used + units > room && at > offset {
                    return at;
                }
                used += units;
                at += 1;
            }
        }
        at
    }
}

/// Where a window that starts at stream position `offset` ends: the last
/// file end it holds whole, unless the next file is larger than a whole
/// window (it would never fit, so it starts at once) or that end fills less
/// than [`PACK_SHARE`] of the window (the window packs on into the next
/// file). The window holds `window` response chars of rows, as they
/// publish; positions count chars. A cut inside a file ends after the last line end
/// the window holds, or with none in reach at the shared clean cut (never
/// inside a redaction marker); a packed window whose next file has no line
/// end in reach keeps the file boundary.
pub(super) fn window_end(stream: &Stream<'_>, offset: usize, window: usize) -> usize {
    let Stream {
        views,
        starts,
        lengths,
        ..
    } = *stream;
    let total = lengths.iter().sum::<usize>();
    let stream_end = stream.reach(offset, window).min(total);
    if stream_end == total {
        return total;
    }
    let boundary = (0..lengths.len())
        .map(|i| starts[i] + lengths[i])
        .filter(|&file_end| file_end > offset && file_end <= stream_end)
        .max();
    let next_overflows = |at: usize| {
        (0..lengths.len())
            .find(|&i| starts[i] == at && lengths[i] > 0)
            .is_some_and(|i| stream.units(starts[i], starts[i] + lengths[i]) > window)
    };
    let (num, den) = PACK_SHARE;
    let filled = |at: usize| stream.units(offset, at) * den >= window * num;
    if let Some(at) = boundary.filter(|&at| !next_overflows(at) && filled(at)) {
        return at;
    }
    let Some(cut) =
        (0..lengths.len()).find(|&i| starts[i] < stream_end && starts[i] + lengths[i] > stream_end)
    else {
        return boundary.unwrap_or(stream_end);
    };
    let from = offset.max(starts[cut]) - starts[cut];
    let to = stream_end - starts[cut];
    let line_end = views[cut]
        .as_deref()
        .and_then(|view| {
            view.chars()
                .take(to)
                .enumerate()
                .skip(from)
                .filter(|(_, c)| *c == '\n')
                .last()
        })
        .map(|(at, _)| starts[cut] + at + 1);
    match (line_end, boundary) {
        (Some(at), _) => at,
        // Packing found no line end past the boundary: end on the file.
        (None, Some(at)) if !next_overflows(at) => at,
        // A cut inside a line is the shared cut's: never inside a marker.
        (None, _) => {
            let view = views[cut].as_deref().unwrap_or_default();
            starts[cut] + clean_char_cut(view, from, to)
        }
    }
}
