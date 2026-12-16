//! Serialized sizes of one file entry and its rows, and the per-file
//! paging an entry reports.
use crate::local_search::local_search_query::View;

use super::super::types::Paging;
use super::Layout;
use super::costs::{Listed, PageCosts, RowName};
use octocode_engine::json_size::string_body_units;

/// Per-file paging, reported only while more rows remain. It counts the
/// file's hit rows (`matches`, in the layout's row unit): the shown ones from `start`, of every row
/// the file has, so the rows on later pages are counted, not listed: the
/// page cursor reaches them.
pub(crate) fn file_pagination(
    layout: &Layout,
    total: u32,
    (start, end): (usize, usize),
) -> Option<Paging> {
    if layout.list {
        return None;
    }
    let total = total as usize;
    let (start, end) = (start.min(total), end.min(total));
    let shown = (start, end - start, total);
    (end < total).then(|| Paging::of(layout.row_unit, shown, true, false))
}

/// Serialized chars of one file entry around its rows and path, with its
/// comma. Each row is priced with its comma ([`row_chars`]), one more than
/// its list holds: the entry is charged one char less for it.
pub(super) const FILE_ENTRY_CHARS: usize = "{\"path\":\"\",\"matches\":[]},".len() - 1;

/// A whole hit line as a `minify` row shows it: without its indentation. A
/// row of several lines (context) or of blanks alone stays as it is.
pub(crate) fn minified(value: &str) -> &str {
    let trimmed = value.trim_start_matches([' ', '\t']);
    if value.contains('\n') || trimmed.is_empty() {
        value
    } else {
        trimmed
    }
}

/// Serialized chars of one match row as a page shows it, with its separator:
/// the line-first hit string the response stage writes it as
/// ([`octocode_runtime_base::response::symbol_outline::hit_text`]), its
/// enclosing names aside ([`super::costs::Listed`]). The value is priced in
/// place, never copied.
pub(crate) fn row_chars(
    matched: &octocode_engine::types::TextSearchMatch,
    span_columns: bool,
) -> usize {
    if let Some(price) = matched.deferred.filter(|price| *price > 0) {
        return price as usize;
    }
    row_chars_with_value(matched, &matched.value, span_columns)
}

/// Direct serialized-char pricing of `matched` showing `value` (with its
/// trailing separator) as the hit string the row of
/// [`project_shape`](super::super::rows::project_shape) is published as,
/// without constructing a `SearchMatch` or invoking `serde::Serialize`.
pub(crate) fn row_chars_with_value(
    matched: &octocode_engine::types::TextSearchMatch,
    value: &str,
    span_columns: bool,
) -> usize {
    let column_chars = if span_columns || matched.window_start.is_some() {
        ", col ".len() + digits(octocode_runtime_base::num::one_based_column(matched.column))
    } else {
        0
    };
    let end_line_chars = matched
        .last_line
        .filter(|&last| last > matched.line)
        .map_or(0, |last| ", to ".len() + digits(last));
    let tags = column_chars + end_line_chars;
    let group = if tags > 0 {
        super::super::enclosing::TAG_GROUP_CHARS
    } else {
        0
    };
    "\"\",".len()
        + octocode_runtime_base::response::numbered::row_units(u64::from(matched.line), value)
        + tags
        + group
}

/// Whether `matched`'s hit string states a tag of its own (`col`, `to`), so
/// its enclosing names join a tag group it opens already.
pub(super) fn row_tagged(
    matched: &octocode_engine::types::TextSearchMatch,
    span_columns: bool,
) -> bool {
    span_columns
        || matched.window_start.is_some()
        || matched.last_line.is_some_and(|last| last > matched.line)
}

/// Serialized chars of one listed file (`files` and count views): its path,
/// with the count `view` shows, priced in place. Equal to the length of the
/// [`SearchFile`](super::super::types::SearchFile) the view renders, which is never built here.
pub(super) fn listed_file_chars(
    file: &octocode_engine::types::TextSearchFile,
    view: View,
) -> usize {
    let count = match view {
        View::CountMatches => ",\"matchCount\":".len(),
        View::CountLines => ",\"matchedLineCount\":".len(),
        _ => return "{\"path\":\"\"}".len() + string_body_units(&file.path),
    };
    // `,"termCounts":[a,b,…]` when the view counts two or more terms.
    let terms = if file.term_counts.is_empty() {
        0
    } else {
        ",\"termCounts\":[]".len()
            + file.term_counts.len().saturating_sub(1)
            + file
                .term_counts
                .iter()
                .map(|count| digits(*count))
                .sum::<usize>()
    };
    "{\"path\":\"\"}".len()
        + string_body_units(&file.path)
        + count
        + digits(file.match_count)
        + terms
}

/// Serialized chars of one listed file as its page publishes it, named
/// `shown` (its path, or its name inside a folder group): the entry string
/// a files or count view's row becomes
/// ([`summary_entry`](octocode_runtime_base::response::groups::summary_entry)),
/// or its object when a sort time keeps it one (`sorted_at_chars`, its
/// `,"modifiedAt":"…"`).
pub(super) fn published_listed_chars(
    file: &octocode_engine::types::TextSearchFile,
    view: View,
    shown: &str,
    sorted_at_chars: usize,
) -> usize {
    if sorted_at_chars > 0 {
        return listed_file_chars(file, view) - string_body_units(&file.path)
            + string_body_units(shown)
            + sorted_at_chars;
    }
    let counted = matches!(view, View::CountMatches | View::CountLines);
    let terms: Vec<u64> = if counted {
        file.term_counts
            .iter()
            .map(|count| u64::from(*count))
            .collect()
    } else {
        Vec::new()
    };
    let entry = octocode_runtime_base::response::groups::summary_entry(
        shown,
        counted.then_some(u64::from(file.match_count)),
        &terms,
    );
    "\"\"".len() + string_body_units(&entry)
}

/// Serialized chars of `n` in decimal.
pub(super) fn digits(n: impl Into<u64>) -> usize {
    n.into().checked_ilog10().map_or(1, |log| log as usize + 1)
}

/// Chars a streamed file entry's `pagination` takes at most: every count at
/// the file's row total, the longer row unit (`matches`), and the flag.
pub(in crate::local_search) fn pagination_chars_of(total: usize) -> usize {
    let widest = Paging::of("matches", (total, total, total), true, false);
    ",\"pagination\":".len() + octocode_engine::json_size::utf16_units(&widest).unwrap_or(0)
}

/// Whether every file entry, with all its rows and their names, fits
/// `budget` chars. With `unpriced_free`, a name not priced yet costs
/// nothing: a lower bound of the exact fit. Pricing stops at the first row
/// past the budget, so a result far over it costs only what fits.
pub(super) fn fits_whole(
    files: &[octocode_engine::types::TextSearchFile],
    budget: usize,
    costs: &PageCosts,
    unpriced_free: bool,
) -> bool {
    let mut used = 0usize;
    files.iter().enumerate().all(|(index, file)| {
        used = used.saturating_add(costs.file(file));
        // The declarations this file's entry lists so far.
        let mut listed = Listed::default();
        used <= budget
            && (0..file.matches.len()).all(|at| {
                // A row that joins the one before it states no name.
                if at > 0 && costs.joins(file, at) {
                    used = used.saturating_add(
                        costs
                            .row_at(file, at)
                            .saturating_sub(super::costs::JOINED_ROW_SAVES),
                    );
                    return used <= budget;
                }
                let name = match costs.name(index, file, at) {
                    RowName::Reserved if unpriced_free => RowName::None,
                    name => name,
                };
                used = used.saturating_add(costs.row_at(file, at) + listed.charge(name));
                used <= budget
            })
    })
}
