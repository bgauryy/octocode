//! Numbered source content (docs/TOOL_DATA_CONTRACT.md).
//!
//! Agents read a read's `content` as the response gives it, so it carries
//! its own source line numbers, `cat -n`-like:
//! `<line>\t<text>` per line, no padding. Line-omission markers between
//! non-adjacent windows are separated by one `--` line. Inside one window
//! of a line page, an empty line (`\n` alone) is left out unless it is the
//! window's first or last line or a matched line: a number the gutter skips
//! inside a window is exactly such a line, so every window rebuilds from its
//! rows byte for byte, and counts (`totalLines`, line pagination) still name
//! source lines.
//! Only views whose lines map one-to-one onto original source lines are
//! numbered; transformed views (`contentView`) and content whose lines do
//! not align with `sourceLineRanges` stay verbatim. A byte page (a window
//! of a line too long for one page) is numbered the same way, so a walk
//! keeps one format: each row that starts a source line carries its
//! gutter, and a page that opens inside a line states `continuesLine` and
//! leaves that first row bare. Byte offsets count the source text, never
//! the gutters. A byte page of match windows joined by byte-gap markers
//! does not map onto lines and stays verbatim beside its
//! `sourceLineRanges`.

mod view;
use crate::id::ToolId;
use serde_json::Value;
pub use view::tab_gutter;

/// Separator between the line number and the source text.
pub const SEPARATOR: char = '\t';

/// Append one gutter line: `<line>\t<record>` (`record` keeps its own
/// line ending, if any).
pub fn push_numbered(output: &mut String, line: impl std::fmt::Display, record: &str) {
    use std::fmt::Write as _;
    let _ = write!(output, "{line}{SEPARATOR}");
    output.push_str(record);
}

/// The line between two non-adjacent numbered windows (grep's group
/// separator): the numbers on either side state the lines it skips.
pub const GAP: &str = "--\n";

/// Response chars (UTF-16 units inside the published JSON string) of source
/// line `line` numbered as [`push_numbered`] writes it: its gutter
/// (`<line>\t`, the tab escaped) and `record` escaped. The one measure of a
/// numbered row: a reader that sizes its line pages counts each line with
/// it, so a page is cut in the unit the response page is counted in.
#[must_use]
pub fn row_units(line: u64, record: &str) -> usize {
    use octocode_engine::json_size::string_body_units;
    u64_decimal_digits(line)
        .saturating_add(SEPARATOR_JSON_UNITS)
        .saturating_add(string_body_units(record))
}

/// Response chars of the [`GAP`] line a numbered page shows where a
/// line-omission marker stood between two windows.
#[must_use]
pub fn gap_units() -> usize {
    octocode_engine::json_size::string_body_units(GAP)
}

/// `SEPARATOR` (`\t`) serializes in a JSON string as `\t`: 2 UTF-16 units.
const SEPARATOR_JSON_UNITS: usize = 2;

/// Number `content` whose lines are exactly the 1-based inclusive source
/// `ranges`, in order, with one line-omission marker between non-adjacent
/// windows. `None` when the content does not map onto the ranges.
#[must_use]
#[cfg(test)]
fn number_lines(content: &str, ranges: &[(u64, u64)]) -> Option<String> {
    number_lines_with_order(content, ranges, Layout::default())
}

/// How a line read's rows publish.
#[derive(Clone, Copy, Default)]
struct Layout<'a> {
    /// A ranked read: its windows may run backwards, each behind a gap.
    reordered: bool,
    /// The content opens inside its first line, whose first row is a later
    /// piece of it and takes no gutter.
    continues: bool,
    /// Empty lines inside a window are left out ([`EMPTY_LINE`]), except the
    /// matched ones listed here (sorted); `None`: every line is shown.
    blanks: Option<&'a [u64]>,
    /// Every line of the source ends in `\r\n` ([`CRLF`]): each row shows
    /// its line without the `\r`, and a `\r\n` line alone is empty.
    crlf: bool,
}

/// One published piece of a numbered read.
enum Row<'a> {
    /// The `--` line between two windows.
    Gap,
    /// A source line behind its gutter.
    Numbered(u64, &'a str),
    /// A source line behind its gutter whose `\r\n` ending shows as `\n`:
    /// the text before the ending.
    Unreturned(u64, &'a str),
    /// The continued piece of a line that opened on an earlier page.
    Bare(&'a str),
}

/// The record of an empty source line: what a skipped number inside one
/// window of a numbered read stands for. A line of whitespace, or one
/// ending in `\r\n`, is not empty and is always shown.
pub const EMPTY_LINE: &str = "\n";

/// The key under which a reader marks a line read of a source whose every
/// line ends in `\r\n`: numbering shows each row without its `\r` (the
/// reader states the line ending once). The key is never published.
pub const CRLF: &str = "crlf";

/// Walk `content` as the numbered rows of `ranges`,
/// handing each published row to `emit`. `None` when the content does not
/// map onto the ranges.
fn walk_rows<'a>(
    content: &'a str,
    ranges: &[(u64, u64)],
    layout: Layout<'_>,
    mut emit: impl FnMut(Row<'a>),
) -> Option<()> {
    if ranges.is_empty() {
        return None;
    }
    let mut records: Vec<&str> = content.split_inclusive('\n').collect();
    // A page cut at a gap starts or ends on its marker: the gutter shows
    // the jump, so the edge marker carries nothing.
    while records
        .first()
        .is_some_and(|record| omission_span(record).is_some())
    {
        records.remove(0);
    }
    while records
        .last()
        .is_some_and(|record| omission_span(record).is_some())
    {
        records.pop();
    }
    let mut index = 0;
    let mut prev_end: Option<u64> = None;
    for &(start, end) in ranges {
        if start < 1
            || end < start
            || (!layout.reordered && prev_end.is_some_and(|prev| start <= prev))
        {
            return None;
        }
        if (layout.reordered || prev_end.is_some_and(|prev| start > prev + 1))
            && records
                .get(index)
                .is_some_and(|record| omission_span(record).is_some())
        {
            emit(Row::Gap);
            index += 1;
        }
        prev_end = Some(end);
        for line in start..=end {
            let record = *records.get(index)?;
            // A byte-window marker is not a source line.
            if record.starts_with("... [") && record.contains(" omitted] ...") {
                return None;
            }
            let interior = line != start && line != end;
            let body = record
                .strip_suffix("\r\n")
                .filter(|_| layout.crlf && layout.blanks.is_some());
            let empty = record == EMPTY_LINE || body.is_some_and(str::is_empty);
            let blank = layout
                .blanks
                .is_some_and(|matched| interior && empty && matched.binary_search(&line).is_err());
            if layout.continues && index == 0 {
                emit(Row::Bare(record));
            } else if !blank {
                emit(match body {
                    Some(body) => Row::Unreturned(line, body),
                    None => Row::Numbered(line, record),
                });
            }
            index += 1;
        }
    }
    (index == records.len()).then_some(())
}

fn number_lines_with_order(
    content: &str,
    ranges: &[(u64, u64)],
    layout: Layout<'_>,
) -> Option<String> {
    let mut output = String::with_capacity(content.len() + content.len() / 8 + 8);
    walk_rows(content, ranges, layout, |row| match row {
        Row::Gap => output.push_str(GAP),
        Row::Numbered(line, record) => push_numbered(&mut output, line, record),
        Row::Unreturned(line, body) => {
            push_numbered(&mut output, line, body);
            output.push('\n');
        }
        Row::Bare(record) => output.push_str(record),
    })?;
    Some(output)
}

/// Why a span of source lines between two shown windows is not shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Omitted {
    /// The read did not ask for it (lines between ranges or match windows).
    NotRequested,
    /// A classified read did not select it.
    NotSelected,
}

impl Omitted {
    const fn words(self) -> &'static str {
        match self {
            Self::NotRequested => "not requested",
            Self::NotSelected => "not selected",
        }
    }
}

/// The one line-omission marker between two non-adjacent windows of a read
/// (`... [lines A-B not requested] ...`), so readers never mistake a gap for
/// contiguous source. [`omission_span`] reads back every kind.
pub fn omission_marker(start: usize, end: usize, why: Omitted) -> String {
    let words = why.words();
    if start == end {
        format!("... [line {start} {words}] ...\n")
    } else {
        format!("... [lines {start}-{end} {words}] ...\n")
    }
}

/// Whether `record` is a line-omission marker or a [`GAP`]: a separator
/// between windows, not a source row.
pub fn is_separator(record: &str) -> bool {
    record == GAP || omission_span(record).is_some()
}

/// `(start, end)` of an [`omission_marker`] of any kind.
fn omission_span(record: &str) -> Option<(u64, u64)> {
    let inner = record
        .trim_end_matches(['\n', '\r'])
        .strip_prefix("... [")?
        .strip_suffix("] ...")?;
    let inner = [Omitted::NotRequested, Omitted::NotSelected]
        .into_iter()
        .find_map(|why| inner.strip_suffix(why.words())?.strip_suffix(' '))?;
    if let Some(span) = inner.strip_prefix("lines ") {
        let (start, end) = span.split_once('-')?;
        Some((start.parse().ok()?, end.parse().ok()?))
    } else {
        let line = inner.strip_prefix("line ")?.parse().ok()?;
        Some((line, line))
    }
}

fn ranges_of(value: &Value) -> Option<Vec<(u64, u64)>> {
    value
        .as_array()?
        .iter()
        .map(|range| {
            Some((
                range.get("line")?.as_u64()?,
                range.get("endLine")?.as_u64()?,
            ))
        })
        .collect()
}

/// A transformed view: its lines are not the source's.
fn is_transformed(data: &Value) -> bool {
    data.get("contentView")
        .and_then(Value::as_str)
        .is_some_and(|view| view != "none")
}

/// The line a byte page's content opens inside (`continuesLine`).
fn continued_line(data: &Value) -> Option<u64> {
    data.get("continuesLine").and_then(Value::as_u64)
}

/// Number one file-read row in place. The numbers replace `sourceLineRanges`;
/// `matchedLines` still distinguishes hits from returned context.
fn number_file_row(data: &mut Value) -> bool {
    let Some(row) = FileRow::of(data) else {
        return false;
    };
    let Some(numbered) = data
        .get("content")
        .and_then(Value::as_str)
        .and_then(|content| number_lines_with_order(content, &row.ranges, row.layout()))
    else {
        return false;
    };
    let Some(map) = data.as_object_mut() else {
        return false;
    };
    map.insert("content".into(), Value::String(numbered));
    map.remove("sourceLineRanges");
    true
}

/// A raw line read's row as numbering reads it.
struct FileRow {
    /// Its windows' source lines.
    ranges: Vec<(u64, u64)>,
    /// The matched lines an empty one stays for (sorted); `None`: its empty
    /// lines all stay (a byte page, whose offsets count the bytes it shows).
    matched: Option<Vec<u64>>,
    reordered: bool,
    continues: bool,
    /// The reader marked the source's lines as all ending in `\r\n`
    /// ([`CRLF`]).
    crlf: bool,
}

impl FileRow {
    /// `None` when the row is no raw line read: [`number_file_row`] leaves
    /// it verbatim.
    fn of(data: &Value) -> Option<Self> {
        if is_transformed(data) {
            return None;
        }
        let continues = continued_line(data);
        let map = data.as_object()?;
        let reordered = matches!(
            map.get("selection")
                .and_then(|rank| rank.get("status"))
                .and_then(Value::as_str),
            Some("complete" | "partial")
        );
        let ranges = map.get("sourceLineRanges").and_then(ranges_of)?;
        // The line a page continues is the first it shows.
        if continues.is_some_and(|line| ranges.first().map(|range| range.0) != Some(line)) {
            return None;
        }
        let bytes = data.pointer("/pagination/unit").and_then(Value::as_str) == Some("bytes");
        let matched = (!bytes && continues.is_none()).then(|| {
            let mut lines: Vec<u64> = map
                .get("matchedLines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .collect();
            lines.sort_unstable();
            lines
        });
        Some(Self {
            ranges,
            matched,
            reordered,
            continues: continues.is_some(),
            crlf: map.get(CRLF) == Some(&Value::Bool(true)),
        })
    }

    fn layout(&self) -> Layout<'_> {
        Layout {
            reordered: self.reordered,
            continues: self.continues,
            blanks: self.matched.as_deref(),
            crlf: self.crlf,
        }
    }
}

/// A view that already carries its source gutter (the compact view, which
/// skips the lines it drops; the symbols outline, whose declarations state
/// their span `N-M`): every returned line states its number, in source
/// order (only an `N-M` span may start on the previous line: an outline's
/// nested declaration starts on its parent's line).
/// A byte page stays verbatim.
fn gutter_numbered(data: &Value) -> bool {
    if data.pointer("/pagination/unit").and_then(Value::as_str) == Some("bytes") {
        return false;
    }
    let Some(content) = data.get("content").and_then(Value::as_str) else {
        return false;
    };
    let mut last = 0u64;
    let mut numbered = false;
    for record in content.split_inclusive('\n') {
        if record.trim_end_matches(['\n', '\r']) == GAP.trim_end() {
            continue;
        }
        let Some(line) = record
            .split_once(SEPARATOR)
            .and_then(|(number, _)| gutter_line(number))
            .filter(|(line, span)| *line > last || (*span && *line == last && last > 0))
            .map(|(line, _)| line)
        else {
            return false;
        };
        last = line;
        numbered = true;
    }
    numbered
}

/// The first source line a gutter states, and whether it is a span:
/// `N`, or `N-M` (`M >= N`).
fn gutter_line(number: &str) -> Option<(u64, bool)> {
    match number.split_once('-') {
        Some((start, end)) => {
            let (start, end) = (start.parse::<u64>().ok()?, end.parse::<u64>().ok()?);
            (end >= start).then_some((start, true))
        }
        None => number.parse().ok().map(|line| (line, false)),
    }
}

/// Number every source-line read in a public `{results}` envelope:
/// localFetch and ghGetFileContent rows each carry one inline file.
pub fn number_read_rows(tool: ToolId, structured: &mut Value) {
    let rows = structured
        .get_mut("results")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten();
    if !tool.reads_source() {
        return;
    }
    for row in rows {
        if let Some(data) = row.get_mut("data") {
            number_read_row(data);
        }
    }
}

/// What [`number_read_row`] would do to a source read row, measured in UTF-16
/// code units without allocating the numbered `content` string.
pub(crate) struct ReadRowMeasure {
    /// UTF-16 code units of `content` after numbering (JSON string body),
    /// when `number_file_row` numbers it; `None` when `content` stays verbatim.
    pub numbered_text_units: Option<usize>,
    /// Whether `number_file_row` removes `sourceLineRanges`.
    pub drop_source_line_ranges: bool,
    /// Whether `number_read_row` removes `startLine`, `endLine`, `returnedLines`.
    pub drop_window_fields: bool,
}

fn u64_decimal_digits(mut n: u64) -> usize {
    let mut digits = 1usize;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

fn measure_numbered_lines(
    content: &str,
    ranges: &[(u64, u64)],
    layout: Layout<'_>,
) -> Option<usize> {
    use octocode_engine::json_size::string_body_units;
    let gap_units = gap_units();
    let mut units = 0usize;
    walk_rows(content, ranges, layout, |row| {
        units = units.saturating_add(match row {
            Row::Gap => gap_units,
            Row::Numbered(line, record) => row_units(line, record),
            Row::Unreturned(line, body) => {
                row_units(line, body).saturating_add(string_body_units(EMPTY_LINE))
            }
            Row::Bare(record) => string_body_units(record),
        });
    })?;
    Some(units)
}

/// Measure the exact effect of [`number_read_row`] on `data` without cloning
/// or formatting the numbered `content` string.
pub(crate) fn measure_read_row(data: &Value) -> ReadRowMeasure {
    if let Some(row) = FileRow::of(data)
        && let Some(units) = data
            .get("content")
            .and_then(Value::as_str)
            .and_then(|content| measure_numbered_lines(content, &row.ranges, row.layout()))
    {
        return ReadRowMeasure {
            numbered_text_units: Some(units),
            drop_source_line_ranges: true,
            drop_window_fields: true,
        };
    }
    ReadRowMeasure {
        numbered_text_units: None,
        drop_source_line_ranges: false,
        drop_window_fields: gutter_numbered(data),
    }
}

/// The key under which a reader hands publication what its row leads with:
/// the first page of a read that does not fit its page carries, beside its
/// lines, the file's outline (a whole read, as `view:"symbols"` gives it) or
/// every hit (a `matchString` read). Publication places it ahead of them,
/// behind one [`GAP`] line, so the published `content` reads: the lead's
/// rows, `--`, then the page's numbered lines. The key is never published.
pub const OUTLINE: &str = "outline";

/// Number one source-line read's row `data` in place, as
/// [`number_read_rows`] numbers each row of a source reader, and place the
/// outline it leads with ([`OUTLINE`]) ahead of its lines.
pub(crate) fn number_read_row(data: &mut Value) {
    let outline = data
        .as_object_mut()
        .and_then(|map| map.shift_remove(OUTLINE));
    let numbered = number_file_row(data) || gutter_numbered(data);
    if let Some(map) = data.as_object_mut() {
        map.shift_remove(CRLF);
    }
    if numbered && let Some(map) = data.as_object_mut() {
        // The gutter states the first, last and every returned
        // line, so the window fields repeat it.
        for key in ["startLine", "endLine", "returnedLines"] {
            map.remove(key);
        }
    }
    if let Some(Value::String(mut outline)) = outline
        && let Some(Value::String(content)) = data.get_mut("content")
    {
        if !outline.is_empty() && !outline.ends_with('\n') {
            outline.push('\n');
        }
        outline.push_str(GAP);
        outline.push_str(content);
        *content = outline;
    }
}

#[cfg(test)]
mod tests;
