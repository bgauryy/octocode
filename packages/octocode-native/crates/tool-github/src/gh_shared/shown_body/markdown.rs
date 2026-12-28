//! What a markdown body shows as code and which HTML comments it hides, as
//! GitHub's renderer reads it: block structure first (fenced blocks, HTML
//! comment blocks, paragraphs), then each paragraph's code spans and inline
//! comments. Where the reading is unsure, text counts as shown: a comment is
//! hidden only when the renderer surely hides it.
use memchr::memmem;
use std::collections::HashMap;
use std::ops::Range;

/// An HTML comment a renderer hides, as a byte range of the body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Hidden {
    /// A comment block filling whole lines: its indentation, the comment,
    /// trailing whitespace and the last line break go with it.
    Lines(Range<usize>),
    /// A comment inside a line, with the whitespace before it when the
    /// words around it keep their own (whitespace or the line end after it).
    Span(Range<usize>),
}

/// One reading of a body ([`Scan::of`]).
#[derive(Debug, Default)]
pub(super) struct Scan {
    /// Byte ranges shown as code, sorted and merged: fenced blocks (their
    /// fence lines included), lines indented as code, code spans.
    pub(super) code: Vec<Range<usize>>,
    /// Each fenced block's opening and closing fence line.
    pub(super) fences: Vec<Range<usize>>,
    /// The HTML comments a renderer hides, in order.
    pub(super) hidden: Vec<Hidden>,
}

/// One line: its text (a CR before the line break included) and where the
/// next line starts.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    next: usize,
}

/// An open fenced block: its fence byte, run length and the column its
/// fence starts at (a list item's marker counted), which bounds a closing
/// fence's indentation.
#[derive(Clone, Copy)]
struct Fence {
    marker: u8,
    len: usize,
    column: usize,
}

impl Scan {
    pub(super) fn of(text: &str) -> Self {
        let mut scan = Self::default();
        let bytes = text.as_bytes();
        let lines = lines(text);
        let mut fence: Option<Fence> = None;
        // The paragraph (any run of text lines) being read, from this byte.
        let mut run: Option<usize> = None;
        let mut at = 0;
        while let Some(line) = lines.get(at).copied() {
            let content = part(text, line.start..line.end);
            if let Some(open) = fence {
                scan.code.push(line.start..line.next);
                if closes(content, open) {
                    scan.fences.push(line.start..line.end);
                    fence = None;
                }
                at += 1;
                continue;
            }
            if let Some(open) = opens(content) {
                scan.flush(text, &lines, run.take(), line.start);
                scan.code.push(line.start..line.next);
                scan.fences.push(line.start..line.end);
                fence = Some(open);
                at += 1;
                continue;
            }
            if content.trim().is_empty() {
                scan.flush(text, &lines, run.take(), line.start);
                at += 1;
                continue;
            }
            if let Some(open) = block_comment_start(content).map(|offset| line.start + offset)
                && let Some(close) = comment_end(bytes, open, bytes.len(), true)
            {
                scan.flush(text, &lines, run.take(), line.start);
                let last = lines[at..]
                    .iter()
                    .position(|later| close <= later.end)
                    .map_or(lines.len() - 1, |offset| at + offset);
                let tail = part(text, close..lines[last].end);
                if tail.trim().is_empty() {
                    scan.hidden
                        .push(Hidden::Lines(line.start..lines[last].next));
                } else {
                    // The rest of the comment's last line is read as text.
                    scan.hidden.push(Hidden::Span(open..close));
                    run = Some(close);
                }
                at = last + 1;
                continue;
            }
            run.get_or_insert(line.start);
            at += 1;
        }
        scan.flush(text, &lines, run, text.len());
        scan.code.sort_by_key(|range| range.start);
        scan.code = merged(std::mem::take(&mut scan.code));
        scan
    }

    /// Reads the paragraph run from `start` (if any) to `end`: its code spans
    /// (which may cross its lines) and the comments it hides, each closed on
    /// the line it opens on. A line indented as code hides nothing.
    fn flush(&mut self, text: &str, lines: &[Line], start: Option<usize>, end: usize) {
        let Some(start) = start.filter(|start| *start < end) else {
            return;
        };
        let bytes = text.as_bytes();
        let ticks = tick_runs(bytes, start, end);
        let mut code_until = start;
        let first = lines.partition_point(|line| line.next <= start);
        for line in lines[first..].iter().take_while(|line| line.start < end) {
            let segment_start = line.start.max(start);
            let segment_end = line.end.min(end);
            let indented = indent(part(text, line.start..line.end)) >= 4;
            if indented {
                self.code.push(segment_start..segment_end);
            }
            let mut k = segment_start.max(code_until);
            while k < segment_end {
                match bytes[k] {
                    b'\\' => {
                        let escapes = bytes
                            .get(k + 1)
                            .is_some_and(|next| k + 1 < segment_end && next.is_ascii_punctuation());
                        k += if escapes { 2 } else { 1 };
                    }
                    b'`' => {
                        let n = bytes[k..end].iter().take_while(|b| **b == b'`').count();
                        match ticks.closer(n, k + n) {
                            Some(close) => {
                                self.code.push(k..close + n);
                                code_until = close + n;
                                k = code_until;
                            }
                            None => k += n,
                        }
                    }
                    b'<' if !indented && bytes[k..segment_end].starts_with(b"<!--") => {
                        match comment_end(bytes, k, segment_end, false) {
                            Some(close) => {
                                self.hidden.push(Hidden::Span(spaced(
                                    bytes,
                                    segment_start,
                                    k,
                                    close,
                                    segment_end,
                                )));
                                k = close;
                            }
                            None => k += 4,
                        }
                    }
                    _ => k += 1,
                }
            }
        }
    }
}

/// The lines of `text`.
fn lines(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let (end, next) = memchr::memchr(b'\n', &text.as_bytes()[start..])
            .map_or((text.len(), text.len()), |at| (start + at, start + at + 1));
        lines.push(Line { start, end, next });
        start = next;
    }
    lines
}

/// Columns of `line`'s leading whitespace; a tab reaches the next multiple
/// of four.
fn indent(line: &str) -> usize {
    let mut columns = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => columns += 1,
            b'\t' => columns += 4 - columns % 4,
            _ => break,
        }
    }
    columns
}

/// `line` past its blockquote markers (`>`, the space after one included),
/// each indented at most three columns, and the columns those took.
fn past_quotes(line: &str) -> (&str, usize) {
    let mut rest = line;
    let mut taken = 0;
    loop {
        let spaces = indent(rest);
        let trimmed = rest.trim_start_matches(' ');
        match trimmed.strip_prefix('>') {
            Some(after) if spaces <= 3 && !rest.starts_with('\t') => {
                let after_space = after.strip_prefix(' ');
                taken += spaces + 1 + usize::from(after_space.is_some());
                rest = after_space.unwrap_or(after);
            }
            _ => return (rest, taken),
        }
    }
}

/// `line` past one list item marker (`-`, `*`, `+`, `1.`, `1)` and the
/// space after it) indented at most three columns, and the columns taken.
fn past_list_marker(line: &str) -> (&str, usize) {
    let spaces = indent(line);
    if spaces > 3 || line.starts_with('\t') {
        return (line, 0);
    }
    let trimmed = line.trim_start_matches(' ');
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if trimmed.starts_with(['-', '*', '+']) {
        1
    } else if (1..=9).contains(&digits)
        && part(trimmed, digits..trimmed.len()).starts_with(['.', ')'])
    {
        digits + 1
    } else {
        return (line, 0);
    };
    match part(trimmed, marker..trimmed.len()).strip_prefix(' ') {
        Some(after) => (after, spaces + marker + 1),
        None => (line, 0),
    }
}

/// The fence `line` opens: three or more backticks (with no backtick after
/// them) or tildes, indented at most three columns inside its blockquote
/// and list item markers.
fn opens(line: &str) -> Option<Fence> {
    let (quoted, quote_columns) = past_quotes(line);
    let (item, item_columns) = past_list_marker(quoted);
    let spaces = indent(item);
    if spaces > 3 || item.starts_with('\t') {
        return None;
    }
    let rest = part(item, spaces..item.len());
    let marker = *rest
        .as_bytes()
        .first()
        .filter(|b| matches!(b, b'`' | b'~'))?;
    let len = rest.bytes().take_while(|b| *b == marker).count();
    if len < 3 || (marker == b'`' && part(rest, len..rest.len()).contains('`')) {
        return None;
    }
    Some(Fence {
        marker,
        len,
        column: quote_columns + item_columns + spaces,
    })
}

/// Whether `line` closes `fence`: its fence byte, at least as many, nothing
/// after them but whitespace, indented at most three columns past where the
/// opening fence starts.
fn closes(line: &str, fence: Fence) -> bool {
    let (quoted, quote_columns) = past_quotes(line);
    let spaces = indent(quoted);
    if quote_columns + spaces > fence.column + 3 {
        return false;
    }
    let rest = quoted.trim_start_matches([' ', '\t']);
    let len = rest.bytes().take_while(|b| *b == fence.marker).count();
    len >= fence.len && part(rest, len..rest.len()).trim().is_empty()
}

/// Where an HTML comment block starts in `line`: `<!--` after at most three
/// spaces.
fn block_comment_start(line: &str) -> Option<usize> {
    let spaces = line.bytes().take_while(|b| *b == b' ').count();
    (spaces <= 3 && part(line, spaces..line.len()).starts_with("<!--")).then_some(spaces)
}

/// The end (past `-->`) of the comment opening at `open`, ending before
/// `limit`: `<!-->` and `<!--->` end at once, any other at the first `-->`.
/// A `--!>` before it ends a comment where a reader's browser and the
/// renderer disagree, and an inline comment (`block` false) whose text ends
/// in `-` is shown as text: both are left as they are.
fn comment_end(bytes: &[u8], open: usize, limit: usize, block: bool) -> Option<usize> {
    let after = open + 4;
    let rest = bytes.get(after..limit)?;
    if rest.starts_with(b">") {
        return Some(after + 1);
    }
    if rest.starts_with(b"->") {
        return Some(after + 2);
    }
    let close = after + memmem::find(rest, b"-->")?;
    if memmem::find(&bytes[after..close + 3], b"--!>").is_some() {
        return None;
    }
    if !block && close > after && bytes[close - 1] == b'-' {
        return None;
    }
    Some(close + 3)
}

/// The inline comment `open..close` with the spaces before it (back to
/// `line_start`) when whitespace or the line's end follows it: the words
/// around it keep one space, a line keeps no trailing one it did not have.
fn spaced(
    bytes: &[u8],
    line_start: usize,
    open: usize,
    close: usize,
    line_end: usize,
) -> Range<usize> {
    let ends_word = close >= line_end || matches!(bytes[close], b' ' | b'\t' | b'\r');
    if !ends_word {
        return open..close;
    }
    let before = bytes[line_start..open]
        .iter()
        .rev()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count();
    open - before..close
}

/// The maximal backtick runs of `start..end`, by length.
struct TickRuns(HashMap<usize, Vec<usize>>);

fn tick_runs(bytes: &[u8], start: usize, end: usize) -> TickRuns {
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut at = start;
    while let Some(offset) = memchr::memchr(b'`', &bytes[at..end]) {
        let run = at + offset;
        let len = bytes[run..end].iter().take_while(|b| **b == b'`').count();
        runs.entry(len).or_default().push(run);
        at = run + len;
    }
    TickRuns(runs)
}

impl TickRuns {
    /// The first run of exactly `len` backticks at or past `from`: the end
    /// of a code span opened by `len` backticks.
    fn closer(&self, len: usize, from: usize) -> Option<usize> {
        let runs = self.0.get(&len)?;
        runs.get(runs.partition_point(|run| *run < from)).copied()
    }
}

/// `ranges`, sorted by start, with overlapping or touching ranges joined.
fn merged(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

/// Whether byte `at` lies in one of `code` (sorted, merged).
pub(super) fn in_code(code: &[Range<usize>], at: usize) -> bool {
    let index = code.partition_point(|range| range.end <= at);
    code.get(index).is_some_and(|range| range.start <= at)
}

/// The text of `range` in `text`: every range this module cuts lies on
/// ASCII bytes or line ends, so it is a whole run of chars (empty if not).
pub(super) fn part(text: &str, range: Range<usize>) -> &str {
    text.get(range).unwrap_or_default()
}
