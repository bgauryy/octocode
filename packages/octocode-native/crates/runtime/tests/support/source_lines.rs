//! A read's numbered records back to its source lines. A read window leaves
//! its empty lines out of `content` (a number the window skips is an empty
//! line), and `--` separates two windows: what lies between two windows is
//! no part of the read.
use std::ops::RangeInclusive;

/// The source lines numbered `records` (`N:<text>`, `N-<text>`, `--` between
/// windows, read by the shared reader)
/// show, in walk order, as `(number, text)`: each number a window skips
/// between two of its records is an empty line. `span`, when given, is the
/// first and last line of the one window the records read (a whole file:
/// `1..=totalLines`), so an empty line before its first record or after its
/// last is filled too. The records of one walk run on across its pages as
/// one window.
pub fn window_lines<'a>(
    records: impl IntoIterator<Item = &'a str>,
    span: Option<RangeInclusive<usize>>,
) -> Vec<(usize, String)> {
    let empty = |numbers: std::ops::Range<usize>| numbers.map(|number| (number, String::new()));
    let mut lines = Vec::new();
    let mut last = span.as_ref().map(|span| span.start().saturating_sub(1));
    for record in records {
        if record == "--" {
            last = None;
            continue;
        }
        let row = octocode_runtime_base::response::numbered::numbered_row(record.trim_start())
            .unwrap_or_else(|| panic!("unnumbered record {record:?}"));
        let (number, text) = (
            usize::try_from(row.line).unwrap_or_else(|_| panic!("unnumbered record {record:?}")),
            row.text,
        );
        if let Some(last) = last {
            lines.extend(empty(last.saturating_add(1)..number));
        }
        lines.push((number, text.to_owned()));
        last = Some(number);
    }
    if let (Some(span), Some(last)) = (span, last) {
        lines.extend(empty(last.saturating_add(1)..span.end().saturating_add(1)));
    }
    lines
}
