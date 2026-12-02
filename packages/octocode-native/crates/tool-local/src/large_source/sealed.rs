//! The secret edits of a streamed source, recorded in its one hash pass.
//!
//! A source above the whole-file ceiling is never held whole, so its secret scan
//! runs as it streams: the pass judges the source in chunks with the read's own
//! scanner (line-preserving, as an in-memory read redacts its whole source) and
//! records each redaction as an [`Edit`]: the source bytes it hides and the
//! placeholder shown instead. The scanner judges what that read's scanner
//! judges: the text with each private-key line the pass closed shown as its
//! placeholder ([`KeyLines`]), so a block's marker left in the text names no
//! other line a key's. A chunk is committed only up to a clean edge, one
//! no redaction crosses; a redaction that reaches the chunk's end may continue, so
//! the edge waits behind it until it ends, however long it is. Every window of the
//! source is then sealed from those edits (`apply`) and its pages are cut from
//! the sealed text, never scanned again, so no secret depends on how far a page
//! looks back.

use super::edit_map::make_room;
use super::error::ReadError;
use octocode_io::memo::Reservation;
use octocode_runtime_base::security::scan::ContentScan;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// One redaction: source bytes `range` show as `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Edit {
    pub(super) range: Range<usize>,
    pub(super) text: Box<str>,
}

impl Edit {
    /// About how many bytes this holds.
    pub(super) fn weight(&self) -> usize {
        std::mem::size_of::<Self>() + self.text.len()
    }
}

/// The sizes of one recorder's judgements.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// New text one judgement takes in. Sizes the work, never the result.
    pub(super) chunk: usize,
    /// Text judged past an edge, and kept before it as context: a bounded
    /// secret starting before an edge ends inside it.
    pub(super) overlap: usize,
}

impl Limits {
    pub(super) const REAL: Self = Self {
        chunk: 1024 * 1024,
        overlap: 256 * 1024,
    };
}

const _: () = assert!(Limits::REAL.overlap >= octocode_security::LONGEST_BOUNDED_MATCH);

/// Why a recording did not end in edits.
#[derive(Debug)]
pub(super) enum RecordError {
    /// The memory budget has no room to hold the edits recorded so far.
    Refused,
    /// The scanner refused the source, as its message.
    Failed(String),
}

impl From<RecordError> for ReadError {
    fn from(error: RecordError) -> Self {
        match error {
            RecordError::Refused => Self::Refused,
            RecordError::Failed(message) => Self::Failed(message),
        }
    }
}

/// The lines of a source a private-key block replaces, as its pass found them
/// so far: each line's source bytes with the bytes of its placeholder line
/// (in order), and the source byte the pass's lines are closed up to.
#[derive(Clone, Copy)]
pub(super) struct KeyLines<'a> {
    pub(super) lines: &'a [(Range<usize>, usize)],
    pub(super) closed: usize,
}

/// Cross-chunk state for an unclosed multi-line quoted dotenv assignment value
/// (`"`, `'`, or `` ` ``) so continuation lines past a chunk edge stay hidden
/// without buffering the entire value in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DotenvQuoteState {
    InQuote { quote: char, escaped: bool },
    ClosingLineTail,
}

/// Only the line breaks of `slice`, in order, preserving `\r\n` vs `\n` so
/// line numbers match `dotenv_values_hidden`.
fn line_breaks_only(slice: &str) -> String {
    slice
        .split_inclusive('\n')
        .filter_map(|line| {
            line.strip_suffix("\r\n")
                .map(|_| "\r\n")
                .or_else(|| line.strip_suffix('\n').map(|_| "\n"))
        })
        .collect()
}

/// Byte offset within `line` where a dotenv assignment's value begins,
/// matching `dotenv_line()` in `octocode_runtime_base::security::content`.
fn dotenv_value_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    if bytes
        .get(i)
        .is_some_and(|b| matches!(b, b' ' | b'+' | b'-'))
    {
        i += 1;
    }
    while bytes.get(i).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        i += 1;
    }
    if bytes
        .get(i..)
        .is_some_and(|rest| rest.starts_with(b"export"))
        && bytes.get(i + 6).is_some_and(|b| matches!(b, b' ' | b'\t'))
    {
        i += 6;
        while bytes.get(i).is_some_and(|b| matches!(b, b' ' | b'\t')) {
            i += 1;
        }
    }
    let key_start = i;
    if !bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        return None;
    }
    i += 1;
    while bytes
        .get(i)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    {
        i += 1;
    }
    if i == key_start {
        return None;
    }
    while bytes.get(i).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        i += 1;
    }
    if bytes.get(i) != Some(&b'=') {
        return None;
    }
    i += 1;
    while bytes.get(i).is_some_and(|b| matches!(b, b' ' | b'\t')) {
        i += 1;
    }
    Some(i)
}

/// If a dotenv assignment starting in `text[from..to]` opens a multi-line
/// quoted value (`"`, `'`, or `` ` ``) that is still unclosed at `to`, returns
/// `(value_start, state_at_to)`.
fn open_dotenv_quote_at(text: &str, from: usize, to: usize) -> Option<(usize, DotenvQuoteState)> {
    let mut pos = from;
    if pos > 0 && text.as_bytes().get(pos - 1) != Some(&b'\n') {
        let rel = text.get(pos..to)?.find('\n')?;
        pos += rel + 1;
    }
    while pos < to {
        let rest = text.get(pos..to)?;
        let line_len = rest.find('\n').map_or(rest.len(), |nl| nl + 1);
        let line = rest.get(..line_len).unwrap_or(rest);
        let line_body = line.trim_end_matches(['\r', '\n']);
        if let Some(val_rel) = dotenv_value_start(line_body)
            && let Some(quote) = line_body
                .get(val_rel..)
                .and_then(|v| v.chars().next())
                .filter(|c| matches!(c, '"' | '\'' | '`'))
        {
            let val_start = pos + val_rel;
            let after_open = val_start + quote.len_utf8();
            match advance_dotenv_quote(
                text.get(after_open..to).unwrap_or_default(),
                DotenvQuoteState::InQuote {
                    quote,
                    escaped: false,
                },
            ) {
                (None, state) => return Some((val_start, state)),
                (Some(rel_end), _) => {
                    let close_end = after_open + rel_end;
                    pos = text
                        .get(close_end..to)
                        .and_then(|tail| tail.find('\n'))
                        .map_or(to, |nl| close_end + nl + 1);
                    continue;
                }
            }
        }
        pos += line_len;
    }
    None
}
/// Advance an open multi-line dotenv quote across `slice`. Returns
/// `(Some(close_end), _)` when the closing quote and its line end both fall
/// inside `slice`, or `(None, next_state)` when the value remains open past
/// `slice`.
fn advance_dotenv_quote(slice: &str, state: DotenvQuoteState) -> (Option<usize>, DotenvQuoteState) {
    match state {
        DotenvQuoteState::InQuote { quote, mut escaped } => {
            for (at, c) in slice.char_indices() {
                let hit = c == quote && !(escaped && quote == '"');
                escaped = quote == '"' && c == '\\' && !escaped;
                if hit {
                    let after = at + c.len_utf8();
                    return match slice.get(after..).and_then(|rest| rest.find('\n')) {
                        Some(rel_nl) => {
                            let line_end = slice
                                .get(..after + rel_nl)
                                .unwrap_or_default()
                                .trim_end_matches([' ', '\t', '\r'])
                                .len();
                            (Some(line_end), DotenvQuoteState::ClosingLineTail)
                        }
                        None => (None, DotenvQuoteState::ClosingLineTail),
                    };
                }
            }
            (None, DotenvQuoteState::InQuote { quote, escaped })
        }
        DotenvQuoteState::ClosingLineTail => match slice.find('\n') {
            Some(nl) => {
                let line_end = slice
                    .get(..nl)
                    .unwrap_or_default()
                    .trim_end_matches([' ', '\t', '\r'])
                    .len();
                (Some(line_end), DotenvQuoteState::ClosingLineTail)
            }
            None => (None, DotenvQuoteState::ClosingLineTail),
        },
    }
}

/// Judges a source as it streams and records its edits, each held against the
/// memory budget (through `held`) from the moment it is recorded.
pub(super) struct Recorder {
    limits: Limits,
    path: PathBuf,
    is_dotenv: bool,
    /// Decoded text not yet committed, behind the context kept before it.
    text: String,
    /// Source byte `text` starts at.
    at: usize,
    /// Bytes of `text` before this are context: judged again, never recorded.
    owned: usize,
    /// The end of a character the last piece cut.
    pending: Vec<u8>,
    /// Where decoding replaced invalid bytes: (text offset after the
    /// replacement, the source offset from `at` it stands for).
    shifts: Vec<(usize, usize)>,
    /// The text length a judgement waits for.
    due: usize,
    /// Active multi-line dotenv quote carried across a committed chunk edge.
    dotenv_quote: Option<DotenvQuoteState>,
    edits: Vec<Edit>,
    held: Reservation<'static>,
    failed: Option<RecordError>,
}

// Test-only count of the bytes decoding moved inside `pending`.
#[cfg(test)]
thread_local!(static COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

#[cfg(test)]
fn copied(bytes: usize) {
    COPIED.with(|total| total.set(total.get() + bytes));
}

#[cfg(not(test))]
fn copied(_: usize) {}

impl Recorder {
    pub(super) fn new(path: &Path, limits: Limits, held: Reservation<'static>) -> Self {
        Self {
            limits,
            is_dotenv: octocode_runtime_base::security::is_dotenv_path(path),
            path: path.to_path_buf(),
            text: String::new(),
            at: 0,
            owned: 0,
            pending: Vec::new(),
            shifts: Vec::new(),
            due: limits.chunk + 2 * limits.overlap,
            dotenv_quote: None,
            edits: Vec::new(),
            held,
            failed: None,
        }
    }

    /// Take the source's next `bytes`, judging when a chunk is due.
    pub(super) fn feed(
        &mut self,
        bytes: &[u8],
        scan: &(impl ContentScan + ?Sized),
        keys: KeyLines<'_>,
    ) {
        if self.failed.is_some() {
            return;
        }
        self.decode(bytes);
        if self.text.len() >= self.due {
            self.judge(scan, false, keys);
        }
    }

    /// The source ended: its edits, in order, with the room they and the shared
    /// copy made of them are held in (given back when it drops), or the
    /// scanner's refusal or the budget's.
    pub(super) fn finish(
        mut self,
        scan: &(impl ContentScan + ?Sized),
        keys: KeyLines<'_>,
    ) -> Result<(Vec<Edit>, Reservation<'static>), RecordError> {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            self.push_lossy(rest.len());
        }
        if self.failed.is_none() {
            self.judge(scan, true, keys);
        }
        if let Some(error) = self.failed {
            return Err(error);
        }
        // The shared list is a copy beside these edits while it is built.
        let copy: usize = self.edits.iter().map(Edit::weight).sum();
        if !self.held.grow(copy) {
            return Err(RecordError::Refused);
        }
        Ok((self.edits, self.held))
    }

    fn push_lossy(&mut self, bad: usize) {
        let source = self.source_at(self.text.len()) - self.at + bad;
        self.text.push('\u{fffd}');
        self.shifts.push((self.text.len(), source));
    }

    fn decode(&mut self, bytes: &[u8]) {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        if let Ok(text) = simdutf8::basic::from_utf8(&buf) {
            self.text.push_str(text);
            copied(0);
            buf.clear();
            self.pending = buf;
            return;
        }
        let mut at = 0;
        while at < buf.len() {
            match std::str::from_utf8(&buf[at..]) {
                Ok(text) => {
                    self.text.push_str(text);
                    at = buf.len();
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    self.text
                        .push_str(std::str::from_utf8(&buf[at..at + valid]).unwrap_or_default());
                    at += valid;
                    let Some(bad) = error.error_len() else { break };
                    self.push_lossy(bad);
                    at += bad;
                }
            }
        }
        // Only a character the piece cut remains: a few bytes.
        copied(buf.len() - at);
        buf.drain(..at);
        self.pending = buf;
    }

    /// The source byte text offset `at` stands for.
    fn source_at(&self, at: usize) -> usize {
        let index = self.shifts.partition_point(|(from, _)| *from <= at);
        match index.checked_sub(1) {
            Some(index) => {
                let (from, source) = self.shifts[index];
                self.at + source + (at - from)
            }
            None => self.at + at,
        }
    }

    /// The text offset source byte `source` is read at: the inverse of
    /// [`Self::source_at`], within the text.
    fn text_at(&self, source: usize) -> usize {
        let from = source.saturating_sub(self.at);
        let index = self.shifts.partition_point(|(_, at)| *at <= from);
        let at = match index.checked_sub(1) {
            Some(index) => {
                let (text, at) = self.shifts[index];
                text.saturating_add(from - at)
            }
            None => from,
        };
        self.boundary(at)
    }

    /// The text up to `end` as the scanner judges it, with where it differs
    /// from the text: each stretch of a private-key line of `keys` shown as
    /// that line's placeholder, behind the line's own lead, its line break
    /// kept. Each entry is the stretch's text bytes and where its
    /// replacement starts in the judged text.
    fn keyed(&self, end: usize, keys: KeyLines<'_>) -> (std::borrow::Cow<'_, str>, Vec<Keyed>) {
        let text = self.text.get(..end).unwrap_or_default();
        let (from, to) = (self.at, self.source_at(end));
        let first = keys.lines.partition_point(|(line, _)| line.end <= from);
        let mut judged = String::new();
        let mut keyed: Vec<Keyed> = Vec::new();
        let mut copied = 0;
        let placeholder = octocode_runtime_base::security::key_fragment_placeholder();
        for (line, shown) in keys.lines[first..]
            .iter()
            .take_while(|(line, _)| line.start < to)
        {
            let start = self.text_at(line.start.max(from));
            let stop = self.text_at(line.end).min(end);
            if stop <= start {
                continue;
            }
            // The line's bytes before its key stay the source's own: the
            // placeholder line is that lead, the placeholder and a line break.
            let lead = shown.saturating_sub(placeholder.len() + 1);
            let whole = line.start >= from && text.is_char_boundary(start + lead);
            let broken = usize::from(
                text.as_bytes()
                    .get(start..stop)
                    .is_some_and(|line| line.ends_with(b"\n")),
            );
            let lead = if whole {
                lead.min(stop - start - broken)
            } else {
                0
            };
            judged.push_str(text.get(copied..start + lead).unwrap_or_default());
            keyed.push(Keyed {
                raw: start + lead..stop - broken,
                at: judged.len(),
                len: placeholder.len(),
            });
            judged.push_str(&placeholder);
            copied = stop - broken;
        }
        if keyed.is_empty() {
            return (text.into(), keyed);
        }
        judged.push_str(text.get(copied..).unwrap_or_default());
        (judged.into(), keyed)
    }

    fn boundary(&self, mut at: usize) -> usize {
        at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// A line start within an overlap before `at`, else `at`.
    fn line_edge(&self, at: usize) -> usize {
        let from = self.boundary(at.saturating_sub(self.limits.overlap));
        self.text.as_bytes()[from..at]
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(at, |newline| from + newline + 1)
    }

    fn push_fresh_and_advance(&mut self, fresh: Vec<Edit>, edge: usize, last: bool) {
        // Held before they are kept: the list's room, then each placeholder.
        let text: usize = fresh.iter().map(|edit| edit.text.len()).sum();
        if make_room(&mut self.edits, fresh.len(), &mut self.held).is_err() || !self.held.grow(text)
        {
            self.failed = Some(RecordError::Refused);
            return;
        }
        self.edits.extend(fresh);
        if last {
            return;
        }
        let keep = self.line_edge(edge);
        let keep = if keep == edge {
            self.boundary(edge.saturating_sub(self.limits.overlap))
        } else {
            keep
        };
        let source = self.source_at(keep);
        self.text.drain(..keep);
        // Re-base: the kept text starts at source byte `source`.
        let dropped = source - self.at;
        self.shifts = self
            .shifts
            .iter()
            .filter(|(from, _)| *from > keep)
            .map(|(from, at)| (from - keep, at - dropped))
            .collect();
        self.at = source;
        self.owned = edge - keep;
        self.due = self.text.len().max(self.owned) + self.limits.chunk;
    }

    fn judge(&mut self, scan: &(impl ContentScan + ?Sized), last: bool, keys: KeyLines<'_>) {
        // A line still open is judged with the lines closed before it once
        // it closes, when the pass knows whether a key block replaces it;
        // one longer than an overlap is judged as it passes.
        let closed = self.text_at(keys.closed);
        let len = if last || self.text.len() - closed > self.limits.overlap {
            self.text.len()
        } else {
            closed
        };
        let initial_edge = if last {
            len
        } else {
            self.line_edge(self.boundary(len.saturating_sub(self.limits.overlap)))
        };

        let mut prefix_edits: Vec<Edit> = Vec::new();
        let mut scan_from = 0usize;
        if let Some(state) = self.dotenv_quote {
            if initial_edge <= self.owned && !last {
                self.due = self.text.len() + self.limits.chunk;
                return;
            }
            let slice = self.text.get(self.owned..initial_edge).unwrap_or_default();
            match advance_dotenv_quote(slice, state) {
                (None, next_state) => {
                    let end = if last && matches!(next_state, DotenvQuoteState::ClosingLineTail) {
                        self.owned + slice.trim_end_matches([' ', '\t', '\r']).len()
                    } else {
                        initial_edge
                    };
                    if self.owned < end {
                        let span = self.text.get(self.owned..end).unwrap_or_default();
                        let mut replacement = line_breaks_only(span);
                        if last && end == len && !span.ends_with('\n') {
                            replacement.push_str(
                                &octocode_runtime_base::security::dotenv_value_placeholder(),
                            );
                        }
                        prefix_edits.push(Edit {
                            range: self.source_at(self.owned)..self.source_at(end),
                            text: replacement.into(),
                        });
                    }
                    self.dotenv_quote = (!last).then_some(next_state);
                    self.push_fresh_and_advance(prefix_edits, initial_edge, last);
                    return;
                }
                (Some(rel_end), _) => {
                    let close_end = self.owned + rel_end;
                    if self.owned < close_end {
                        let breaks = line_breaks_only(
                            self.text.get(self.owned..close_end).unwrap_or_default(),
                        );
                        prefix_edits.push(Edit {
                            range: self.source_at(self.owned)..self.source_at(close_end),
                            text: breaks.into(),
                        });
                    }
                    self.dotenv_quote = None;
                    scan_from = close_end;
                }
            }
        }

        let found: Vec<(Range<usize>, String)> = if scan_from >= len {
            Vec::new()
        } else if scan_from == 0 {
            let (judged, keyed) = self.keyed(len, keys);
            match scan.redact_source_lines(&judged, &self.path) {
                Ok((clean, true)) => align(&judged, &clean)
                    .into_iter()
                    .filter_map(|(range, text)| Some((unkeyed(&keyed, range)?, text)))
                    .collect(),
                Ok((_, false)) => Vec::new(),
                Err(error) => {
                    self.failed = Some(RecordError::Failed(error.1));
                    return;
                }
            }
        } else {
            let tail = self.text.get(scan_from..len).unwrap_or_default();
            match scan.redact_source_lines(tail, &self.path) {
                Ok((clean, true)) => align(tail, &clean)
                    .into_iter()
                    .map(|(range, text)| (range.start + scan_from..range.end + scan_from, text))
                    .collect(),
                Ok((_, false)) => Vec::new(),
                Err(error) => {
                    self.failed = Some(RecordError::Failed(error.1));
                    return;
                }
            }
        };

        // For dotenv files, an unclosed multi-line quoted assignment that
        // extends past `initial_edge` is committed up to `initial_edge` and
        // its open quote state carried to the next chunk, keeping memory
        // bounded while never leaking continuation lines.
        let own_floor = self.owned.max(scan_from);
        if self.is_dotenv
            && !last
            && initial_edge > own_floor
            && let Some((open_start, next_state)) =
                open_dotenv_quote_at(&self.text, own_floor, initial_edge)
        {
            let mut fresh = prefix_edits;
            for (range, text) in found {
                if range.start >= open_start {
                    break;
                }
                if range.end <= own_floor {
                    continue;
                }
                let start = range.start.max(own_floor);
                fresh.push(Edit {
                    range: self.source_at(start)..self.source_at(range.end),
                    text: text.into(),
                });
            }
            let placeholder = octocode_runtime_base::security::dotenv_value_placeholder();
            let breaks =
                line_breaks_only(self.text.get(open_start..initial_edge).unwrap_or_default());
            fresh.push(Edit {
                range: self.source_at(open_start)..self.source_at(initial_edge),
                text: format!("{placeholder}{breaks}").into(),
            });
            self.dotenv_quote = Some(next_state);
            self.push_fresh_and_advance(fresh, initial_edge, false);
            return;
        }

        let mut edge = initial_edge;
        // No edit is cut: an edge inside one moves before it.
        for (range, _) in found.iter().rev() {
            if range.start < edge && range.end > edge {
                edge = range.start;
            }
        }
        if edge <= self.owned {
            // A redaction from the owned text's start reaches past the overlap:
            // it may go on, so the judgement waits for more of it.
            self.due = self.text.len() + self.limits.chunk;
            return;
        }
        let mut fresh = prefix_edits;
        let own_floor = self.owned.max(scan_from);
        for (range, text) in found {
            if range.end <= own_floor || range.start >= edge {
                continue;
            }
            // A match that starts in the context was not whole in the judgement
            // that owned its start: its owned part is hidden.
            let start = range.start.max(own_floor);
            fresh.push(Edit {
                range: self.source_at(start)..self.source_at(range.end),
                text: text.into(),
            });
        }
        self.push_fresh_and_advance(fresh, edge, last);
    }
}

/// A stretch of a recorder's text the scanner judged as a key line's
/// placeholder ([`Recorder::keyed`]).
struct Keyed {
    /// The text bytes the placeholder stands for.
    raw: Range<usize>,
    /// Where the placeholder starts in the judged text, and its length.
    at: usize,
    len: usize,
}

/// The text bytes `range` of the judged text stands for: an end inside a
/// placeholder is that end of the stretch it replaced. `None` for a range
/// wholly inside one, which a key line's own placeholder already shows.
fn unkeyed(keyed: &[Keyed], range: Range<usize>) -> Option<Range<usize>> {
    let place = |at: usize, end: bool| {
        let index = keyed.partition_point(|stretch| stretch.at + stretch.len <= at);
        match keyed.get(index) {
            Some(stretch) if stretch.at < at || (stretch.at == at && !end) => {
                if end {
                    stretch.raw.end
                } else {
                    stretch.raw.start
                }
            }
            // Past every stretch before `index`: as far past the last one's
            // bytes as past its placeholder.
            _ => match index.checked_sub(1).and_then(|before| keyed.get(before)) {
                Some(stretch) => stretch.raw.end + (at - (stretch.at + stretch.len)),
                None => at,
            },
        }
    };
    let within = keyed
        .iter()
        .any(|stretch| stretch.at <= range.start && range.end <= stretch.at + stretch.len);
    let (start, end) = (place(range.start, false), place(range.end, true));
    (!within && start <= end).then_some(start..end)
}

/// What the edits inside a span of source bytes do to its length: the source
/// bytes they replace and the placeholder bytes they show. A placeholder can be
/// shorter or longer than its source (a structural value such as `"a":"b"`
/// becomes a longer marker), so neither is netted against the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shift {
    pub(super) removed: usize,
    pub(super) added: usize,
}

impl Shift {
    /// The sealed length of `len` bytes holding these edits' sources; `None`
    /// when they do not (an edit outside the span it was counted in).
    pub(super) fn apply(self, len: usize) -> Option<usize> {
        len.checked_add(self.added)?.checked_sub(self.removed)
    }
}

/// The [`Shift`] of the edits inside source bytes `span`.
pub(super) fn shift(edits: &[Edit], span: Range<usize>) -> Shift {
    let first = edits.partition_point(|edit| edit.range.start < span.start);
    edits
        .get(first..)
        .unwrap_or_default()
        .iter()
        .take_while(|edit| edit.range.end <= span.end)
        .fold(Shift::default(), |shift, edit| Shift {
            removed: shift.removed + edit.range.len(),
            added: shift.added + edit.text.len(),
        })
}

/// The keyed offset (counted from source byte `range_start`, a line start, with
/// each private-key line as its placeholder) of the sealed offset `sealed`. An
/// offset inside a placeholder is its edit's start. `None` when the edits and
/// key lines are not in order without overlap, as the pass records them.
pub(super) fn keyed_offset(
    edits: &[Edit],
    key_lines: &[(Range<usize>, usize)],
    range_start: usize,
    sealed: usize,
) -> Option<usize> {
    let (mut raw, mut keyed, mut shown) = (range_start, 0usize, 0usize);
    let mut edits = edits[edits.partition_point(|edit| edit.range.start < range_start)..]
        .iter()
        .peekable();
    let mut keys = key_lines[key_lines.partition_point(|(line, _)| line.start < range_start)..]
        .iter()
        .peekable();
    loop {
        let next_edit = edits.peek().map(|edit| edit.range.start);
        let next_key = keys.peek().map(|(line, _)| line.start);
        let next = match (next_edit, next_key) {
            (Some(edit), Some(key)) => edit.min(key),
            (Some(at), None) | (None, Some(at)) => at,
            (None, None) => return Some(keyed + (sealed - shown)),
        };
        let plain = next.checked_sub(raw)?;
        if sealed <= shown + plain {
            return Some(keyed + (sealed - shown));
        }
        (keyed, shown, raw) = (keyed + plain, shown + plain, next.max(raw));
        if next_key == Some(next) && next_edit != Some(next) {
            let Some((line, placeholder)) = keys.next() else {
                continue;
            };
            if sealed < shown + placeholder {
                return Some(keyed + (sealed - shown));
            }
            (keyed, shown, raw) = (keyed + placeholder, shown + placeholder, line.end);
        } else if let Some(edit) = edits.next() {
            if sealed < shown + edit.text.len() {
                return Some(keyed);
            }
            (keyed, shown, raw) = (
                keyed + edit.range.len(),
                shown + edit.text.len(),
                edit.range.end.max(raw),
            );
        }
    }
}

/// The redactions turning `raw` into `clean`, a line-preserving redaction of it:
/// each placeholder with the bytes it stands for. A line whose placeholders cannot
/// be placed on its bytes is one edit from its first changed byte to its last.
pub(super) fn align(raw: &str, clean: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (raw_line, clean_line) in raw.split_inclusive('\n').zip(clean.split_inclusive('\n')) {
        if raw_line != clean_line {
            line_edits(raw_line, clean_line, at, &mut out);
        }
        at += raw_line.len();
    }
    out
}

fn line_edits(raw: &str, clean: &str, at: usize, out: &mut Vec<(Range<usize>, String)>) {
    let prefix = raw
        .char_indices()
        .zip(clean.chars())
        .find(|((_, a), b)| a != b)
        .map_or(raw.len().min(clean.len()), |((index, _), _)| index);
    let prefix = clean.floor_char_boundary(prefix);
    let room = raw.len().min(clean.len()) - prefix;
    let suffix = raw
        .bytes()
        .rev()
        .zip(clean.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let mut suffix = suffix;
    while !raw.is_char_boundary(raw.len() - suffix) || !clean.is_char_boundary(clean.len() - suffix)
    {
        suffix -= 1;
    }
    let (Some(raw_mid), Some(clean_mid)) = (
        raw.get(prefix..raw.len() - suffix),
        clean.get(prefix..clean.len() - suffix),
    ) else {
        // Edges off a character boundary: the whole line is one edit.
        out.push((at..at + raw.len(), clean.to_owned()));
        return;
    };
    let base = at + prefix;
    match place(raw_mid, clean_mid) {
        Some(edits) => out.extend(
            edits
                .into_iter()
                .map(|(range, text)| (base + range.start..base + range.end, text)),
        ),
        None => out.extend(
            resync(raw_mid, clean_mid)
                .into_iter()
                .map(|(range, text)| (base + range.start..base + range.end, text)),
        ),
    }
}

/// `clean`'s replacements of `raw` (a line's differing middles) when [`place`]
/// cannot read its placeholders (a scanner's own form, no pattern's): every run
/// of [`SYNC_BYTES`] or more bytes the two share in order is the source's own,
/// and the bytes between two runs are one replacement, so each value hidden is
/// its own edit. A stretch with no run in reach (a value longer than
/// [`SECRET_REACH`], or the middle's tail) is one replacement. Applied to
/// `raw`, the edits give `clean`, whatever runs they keep.
fn resync(raw: &str, clean: &str) -> Vec<(Range<usize>, String)> {
    let (r, c) = (raw.as_bytes(), clean.as_bytes());
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    loop {
        while i < r.len() && j < c.len() && r[i] == c[j] {
            (i, j) = (i + 1, j + 1);
        }
        // The shared bytes before a mismatch end on the same character edge.
        while !raw.is_char_boundary(i) || !clean.is_char_boundary(j) {
            (i, j) = (i - 1, j - 1);
        }
        if i == r.len() && j == c.len() {
            return out;
        }
        // The nearest source run that `clean` shows again within a
        // placeholder's reach.
        let sync = (i..=r.len().min(i + SECRET_REACH))
            .filter(|&at| at + SYNC_BYTES <= r.len() && raw.is_char_boundary(at))
            .find_map(|at| {
                let reach = c.get(j..(j + PLACEHOLDER_REACH + SYNC_BYTES).min(c.len()))?;
                let found = memchr::memmem::find(reach, &r[at..at + SYNC_BYTES])?;
                Some((at, j + found))
            });
        match sync.filter(|&(at, to)| (at, to) != (i, j)) {
            Some((at, to)) => {
                out.push((i..at, clean.get(j..to).unwrap_or_default().to_owned()));
                (i, j) = (at, to);
            }
            None => {
                out.push((i..r.len(), clean.get(j..).unwrap_or_default().to_owned()));
                return out;
            }
        }
    }
}

/// Bytes the source and a scanner's text must share in a row for [`resync`] to
/// take them as the source's own.
const SYNC_BYTES: usize = 8;
/// The most text a scanner's placeholder [`resync`] reads past takes.
const PLACEHOLDER_REACH: usize = 1024;
/// The most source bytes a value [`resync`] reads past takes.
const SECRET_REACH: usize = 64 * 1024;

/// The placeholders of `clean` on the bytes of `raw` they stand for, the text
/// between them matched in order; `None` when it does not match.
fn place(raw: &str, clean: &str) -> Option<Vec<(Range<usize>, String)>> {
    let marks: Vec<Range<usize>> = octocode_security::placeholder_regex()
        .find_iter(clean)
        .map(|found| found.range())
        .collect();
    if marks.is_empty() {
        return None;
    }
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let lead = clean.get(..marks.first()?.start)?;
    let mut pos = raw.strip_prefix(lead).map(|_| lead.len())?;
    let mut join = false;
    for (index, mark) in marks.iter().enumerate() {
        let tail_end = marks.get(index + 1).map_or(clean.len(), |next| next.start);
        let between = clean.get(mark.end..tail_end)?;
        let placeholder = clean.get(mark.clone())?;
        let end = if index + 1 == marks.len() {
            let end = raw.len().checked_sub(between.len())?;
            (raw.get(end..)? == between && end >= pos).then_some(end)?
        } else if between.is_empty() {
            // Adjacent placeholders: one edit shows both.
            pos
        } else {
            let from = raw.ceil_char_boundary(pos + 1);
            from + raw.get(from..)?.find(between)?
        };
        match edits.last_mut() {
            Some((range, text)) if join => {
                range.end = end;
                text.push_str(placeholder);
            }
            _ => edits.push((pos..end, placeholder.to_owned())),
        }
        join = between.is_empty() && index + 1 < marks.len();
        pos = end + between.len();
    }
    Some(edits)
}

/// `edits` less their bytes on lines a private-key block replaces: such a line
/// shows only its placeholder. An edit cut by one keeps its placeholder.
pub(super) fn outside_key_lines(
    edits: Vec<Edit>,
    key_lines: &[(Range<usize>, usize)],
) -> Vec<Edit> {
    if key_lines.is_empty() {
        return edits;
    }
    let mut out = Vec::with_capacity(edits.len());
    for edit in edits {
        let mut range = edit.range.clone();
        let first = key_lines.partition_point(|(line, _)| line.end <= range.start);
        for (line, _) in key_lines[first..]
            .iter()
            .take_while(|(line, _)| line.start < edit.range.end)
        {
            if line.start <= range.start {
                range.start = range.start.max(line.end);
            } else {
                // The bytes past this key line stay hidden by the same edit.
                if range.start < line.start {
                    out.push(Edit {
                        range: range.start..line.start,
                        text: edit.text.clone(),
                    });
                }
                range.start = line.end;
            }
        }
        if range.start < range.end {
            out.push(Edit {
                range,
                text: edit.text,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
