//! What a search computes per matched line: the output mode and the per-line work.

use crate::types::{SearchOutput, TextSearchOptions};

/// Internal projection of the mutually exclusive search output views.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    FilesOnly,
    FilesWithoutMatch,
    CountMatches,
    CountLines,
    Normal,
}

#[derive(Clone, Copy)]
pub(super) struct MatchWork {
    pub(super) materialize_line: bool,
    pub(super) deferred_line: bool,
    pub(super) enumerate_submatches: bool,
    /// Each searched term counts the lines a matched block holds it on
    /// (count-lines), not the submatches it makes.
    pub(super) terms_by_line: bool,
    pub(super) collect_spans: bool,
    /// Show a matched line too long for a row as windows around its hits.
    pub(super) row_window: Option<crate::types::RowWindow>,
}

pub(super) fn match_work(mode: Mode, only_matching: bool) -> MatchWork {
    MatchWork {
        materialize_line: mode == Mode::Normal,
        deferred_line: false,
        enumerate_submatches: mode != Mode::CountLines,
        terms_by_line: mode == Mode::CountLines,
        collect_spans: mode == Mode::Normal && only_matching,
        row_window: None,
    }
}

/// One matcher per searched term, built like the search's own: only a
/// search of two or more terms counts them for each file it keeps (empty
/// otherwise): a count view's per-term counts, and for any other view which
/// terms the files that matched hold.
pub(super) fn term_matchers<M>(
    opts: &TextSearchOptions,
    mode: Mode,
    build: impl Fn(&str) -> crate::error::Result<M>,
) -> crate::error::Result<Vec<M>> {
    match opts.terms.as_deref() {
        Some(terms) if terms.len() > 1 && mode != Mode::FilesWithoutMatch => {
            terms.iter().map(|term| build(term)).collect()
        }
        _ => Ok(Vec::new()),
    }
}

/// Minimum term count at which a combined [`regex::bytes::RegexSet`] pre-gate
/// screens matched lines before running individual term matchers.
const TERM_SET_MIN_TERMS: usize = 4;

/// Single-pass DFA pre-gate for multi-term `localSearch` term counting on the
/// linear Rust-regex path. Conservative superset: every index returned by
/// `RegexSet::matches` is still verified by its exact [`grep_regex::RegexMatcher`].
pub(super) fn build_term_set(
    opts: &TextSearchOptions,
    mode: Mode,
) -> Option<regex::bytes::RegexSet> {
    use crate::types::{CaseRule, PatternSyntax};
    if opts.syntax == PatternSyntax::Pcre2 || mode == Mode::FilesWithoutMatch {
        return None;
    }
    let terms = opts.terms.as_deref()?;
    if terms.len() < TERM_SET_MIN_TERMS {
        return None;
    }
    let multiline = opts.multiline.unwrap_or(false);
    let patterns = terms
        .iter()
        .map(|term| super::rust_spelling(opts, term))
        .collect::<Vec<_>>();
    regex::bytes::RegexSetBuilder::new(patterns)
        .case_insensitive(opts.case != CaseRule::Sensitive)
        .multi_line(true)
        .dot_matches_new_line(multiline && opts.multiline_dotall.unwrap_or(false))
        .crlf(!multiline)
        .build()
        .ok()
}

pub(super) fn resolve_mode(opts: &TextSearchOptions) -> Mode {
    match opts.output {
        SearchOutput::Lines | SearchOutput::Spans(_) => Mode::Normal,
        SearchOutput::FilesWithMatch => Mode::FilesOnly,
        SearchOutput::FilesWithoutMatch => Mode::FilesWithoutMatch,
        SearchOutput::CountLines => Mode::CountLines,
        SearchOutput::CountMatches => Mode::CountMatches,
    }
}

/// Whether the search reports submatch spans (`-o`).
pub(super) fn only_matching(opts: &TextSearchOptions) -> bool {
    matches!(opts.output, SearchOutput::Spans(_))
}
