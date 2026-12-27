//! The requested view of the extracted text: content, compact, or a symbols
//! outline, with the typed fallback when one stands in for another.
use super::super::outline::render_symbols_view;
use super::super::types::*;
use super::{View, compact};
use octocode_contract_types::{LocalFetchQuery, ReadView};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_syntax::minify::apply::Comments;

/// Why no view of the selected text stands in for the one requested.
pub(super) enum Refused {
    /// The selected text is minified ([`minified`]).
    Minified(Minified),
}

/// Selected text this long or longer is judged by its lines ([`minified`]).
const MINIFIED_BYTES: usize = 8 * 1024;

/// An average line this long is minified or generated text: no formatter
/// writes lines this long, so an outline of it lists minifier names and a
/// compact layout has no whitespace left to drop.
pub(super) const MINIFIED_LINE_BYTES: usize = 1_000;

/// An average line this long is minified or generated text too when its
/// spaces and tabs are at most [`MINIFIED_TIGHT_BLANK_PERCENT`] of its bytes
/// other than newlines: a license banner's short lines pull a bundle's
/// average under [`MINIFIED_LINE_BYTES`] (`lodash.min.js` averages 523 B).
/// Over the 18,649 benchmark files of 8 KiB or more, this branch adds 32
/// files, every one minified or generated: doc search indexes,
/// `lodash.min.js`, `lodash.core.min.js` (3.4% blanks), `lodash.fp.min.js`,
/// compiled bundles and generated data (`PublicSuffixPatterns.java`).
pub(super) const MINIFIED_TIGHT_LINE_BYTES: usize = 200;

/// Spaces and tabs, as a percentage of the bytes other than newlines, at
/// most in tight minified text ([`MINIFIED_TIGHT_LINE_BYTES`]). Over the
/// same corpus the files it adds hold at most 3.6% (`variables_11.js`, a doc
/// search index), and the nearest hand-written file 5.3%.
pub(super) const MINIFIED_TIGHT_BLANK_PERCENT: usize = 4;

/// Minified text's lines and the bytes per line they average.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Minified {
    pub(super) lines: usize,
    pub(super) average: usize,
}

/// Source bytes per word at most in minified code: a minifier leaves an
/// identifier, keyword or number every few bytes, while a long comment or
/// string literal is one word, and deep nesting (`((((`) none.
const MINIFIED_BYTES_PER_WORD: usize = 20;

/// Whether `text`, read at `path`, is minified code: a grammar parses its
/// format (only then would an outline or a compact layout parse it), it is
/// at least [`MINIFIED_BYTES`] long, its lines are dense with words
/// ([`MINIFIED_BYTES_PER_WORD`]), and they average [`MINIFIED_LINE_BYTES`]
/// or more, or [`MINIFIED_TIGHT_LINE_BYTES`] or more with spaces and tabs at
/// most [`MINIFIED_TIGHT_BLANK_PERCENT`] of the bytes other than newlines.
/// One long line among many short ones is not, nor is a long comment, a
/// string literal, a deeply nested line or long hand-written lines.
pub(super) fn minified(text: &str, path: &str) -> Option<Minified> {
    if text.len() < MINIFIED_BYTES {
        return None;
    }
    let lines = super::super::extraction::line_count(text).max(1);
    let average = text.len() / lines;
    if average < MINIFIED_TIGHT_LINE_BYTES {
        return None;
    }
    let extension = octocode_engine::text::extension_of(path, true, "");
    if !octocode_syntax::minify::apply::has_grammar(&extension) {
        return None;
    }
    // Runs of word bytes, as a lexer cuts identifiers and numbers, and the
    // spaces, tabs and newlines between them.
    let (mut words, mut in_word, mut blanks, mut newlines) = (0usize, false, 0usize, 0usize);
    for &byte in text.as_bytes() {
        let word = byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80;
        words += usize::from(word && !in_word);
        in_word = word;
        blanks += usize::from(matches!(byte, b' ' | b'\t'));
        newlines += usize::from(byte == b'\n');
    }
    let tight = || {
        blanks.saturating_mul(100)
            <= (text.len() - newlines).saturating_mul(MINIFIED_TIGHT_BLANK_PERCENT)
    };
    (words.saturating_mul(MINIFIED_BYTES_PER_WORD) >= text.len()
        && (average >= MINIFIED_LINE_BYTES || tight()))
    .then_some(Minified { lines, average })
}

/// Why a compact block read is served exact: minifying would change a match
/// the read selected.
const EXACT_MATCHES: &str = "exact-matches";
/// Why a compact block read is served exact: the text is minified already.
const ALREADY_MINIFIED: &str = "already-minified";

/// The held-out source study (MINIFY-TUNING.md) favored exact tiny reads.
/// Require the whole selection to pay for its additional response marker.
pub(super) const AUTO_MIN_LINES: usize = 5;
pub(super) const AUTO_MIN_SAVINGS: usize = r#","minified":true"#.len();

fn enough_lines(text: &str, lines: Option<&[usize]>) -> bool {
    text.lines()
        .enumerate()
        .filter(|(index, line)| {
            !line.trim().is_empty()
                && lines.and_then(|rows| rows.get(*index))
                    != Some(&super::super::extraction::OMISSION_LINE)
        })
        .nth(AUTO_MIN_LINES - 1)
        .is_some()
}

/// Apply the requested `view` to the extracted text. A match read searched
/// the exact source: it is minified only while every match stays as the
/// source has it ([`keeps_matches`]), else served exact. An outline the
/// file cannot give falls back to the compact view when compaction reads
/// the file's grammar, else to the content view. A source too large
/// to parse is neither outlined nor compacted; that fallback names the view
/// served and the reason (`viewFallback`). A compact read minifying cannot
/// shrink (too large to lex, no smaller, already minified) is served exact:
/// its row states no `minified`, which is all it needs to say. Minified
/// text gets no outline and is not parsed for one (`Err`): matchString
/// selects from it.
pub(super) fn select_view(
    q: &LocalFetchQuery,
    ext: &mut super::super::extraction::Extraction,
    full_source: &str,
    window: Option<usize>,
    cancel: &impl CancellationCheck,
) -> Result<View, Refused> {
    let requested = local_fetch_query::view(q);
    let automatic = local_fetch_query::automatic(q);
    let selected = std::mem::take(&mut ext.text);
    // A compact block read served exact says so: the declaration it asked
    // for is whole, but not minified.
    let exact_block = |reason: &str| {
        (!automatic && requested == ReadView::Compact && local_fetch_query::block(q)).then(|| {
            ViewFallback {
                requested,
                applied: ReadView::Content,
                reason: reason.to_owned(),
            }
        })
    };
    let matching = local_fetch_query::has_matches(q);
    // Every transformed view keeps the citation gutter (`N\t`): the standard
    // view numbers each kept line with its source line, the outline uses the
    // same separator in every language.
    let view = |text, mode| View {
        text,
        mode,
        fallback: None,
        note: None,
    };
    if automatic && !enough_lines(&selected, ext.source_lines.as_deref()) {
        return Ok(view(selected, None));
    }
    // A long line's byte windows refer to the exact line. A match read
    // requests text even when an outline would otherwise be the default.
    if matching && (requested != ReadView::Compact || !ext.match_windows.is_empty()) {
        return Ok(View {
            fallback: exact_block(EXACT_MATCHES),
            ..view(selected, None)
        });
    }
    let compact_view = |selected: String, outline_reason: Option<&str>| {
        let exact = |text, reasons: &[&str]| View {
            fallback: (!automatic
                && (requested == ReadView::Symbols || local_fetch_query::block(q)))
            .then(|| ViewFallback {
                requested,
                applied: ReadView::Content,
                reason: outline_reason
                    .into_iter()
                    .chain(reasons.iter().copied())
                    .collect::<Vec<_>>()
                    .join("; "),
            }),
            ..view(text, None)
        };
        let lines = ext.source_lines.as_deref();
        let rendered = match compact::rendered(
            full_source,
            &selected,
            local_fetch_query::path(q),
            lines,
            matching,
            // Auto drops spare layout only; compact also drops comments.
            if automatic {
                Comments::Keep
            } else {
                Comments::Drop
            },
            cancel,
        ) {
            Ok(rendered) => rendered,
            Err(reason) => return exact(selected, &[reason]),
        };
        if automatic
            && rendered
                .text
                .trim_start_matches(octocode_runtime_base::response::numbered::GAP)
                .is_empty()
        {
            return view(selected, None);
        }
        let auto = automatic.then(|| (window, local_fetch_query::line_limit(q)));
        if !compact::smaller(&selected, lines, &rendered.text, auto) {
            return exact(selected, &[compact::NOT_SMALLER]);
        }
        if matching
            && ((automatic && !rendered.contains_hits(&ext.matched_lines))
                || !keeps_matches(q, lines, &selected, &rendered, ext.count))
        {
            return exact(selected, &[EXACT_MATCHES]);
        }
        View {
            fallback: outline_reason.map(|reason| ViewFallback {
                requested,
                applied: ReadView::Compact,
                reason: reason.to_owned(),
            }),
            ..view(rendered.text, Some(ReadView::Compact))
        }
    };
    if requested != ReadView::Content
        && let Some(minified) = minified(&selected, local_fetch_query::path(q))
    {
        // Minified text has no spare whitespace or layout to drop: a compact
        // read is its exact text; an outline would list minifier names, so
        // `symbols` is refused toward matchString.
        if requested == ReadView::Compact {
            return Ok(View {
                fallback: exact_block(ALREADY_MINIFIED),
                ..view(selected, None)
            });
        }
        return Err(Refused::Minified(minified));
    }
    Ok(match requested {
        ReadView::Content => view(selected, None),
        ReadView::Compact => compact_view(selected, None),
        ReadView::Symbols => {
            match render_symbols_view(&selected, local_fetch_query::path(q)) {
                super::super::outline::SymbolsView {
                    outline: Ok(outline),
                    warning,
                } => {
                    View {
                        // An outline from a recovered parse says where it is
                        // blind, once: on the outline's first page.
                        note: warning,
                        ..view(outline, Some(ReadView::Symbols))
                    }
                }
                // `viewFallback` is the typed notice of the applied view.
                super::super::outline::SymbolsView {
                    outline: Err(reason),
                    ..
                } => {
                    // A source whose parse is estimated past the memory
                    // budget was not parsed for its outline, and compacting
                    // it would lex it: its content view is served.
                    if compact::too_large(&selected) {
                        return Ok(View {
                            fallback: Some(ViewFallback {
                                requested: ReadView::Symbols,
                                applied: ReadView::Content,
                                reason: compact::TOO_LARGE.to_owned(),
                            }),
                            ..view(selected, None)
                        });
                    }
                    compact_view(selected, Some(reason.as_str()))
                }
            }
        }
    })
}

#[cfg(test)]
mod minified_tests;

/// Every selected line must match the same texts in order. A removed
/// comment, changed spacing or newly created hit can invalidate the view.
fn keeps_matches(
    q: &LocalFetchQuery,
    source_lines: Option<&[usize]>,
    selected: &str,
    rendered: &compact::Rendered,
    count: Option<usize>,
) -> bool {
    let numbers = source_lines.map_or_else(
        || (1..=selected.split_inclusive('\n').count()).collect(),
        <[usize]>::to_vec,
    );
    let mut exact = String::with_capacity(selected.len());
    for (line, _) in selected
        .split_inclusive('\n')
        .zip(&numbers)
        .filter(|(_, number)| **number != super::super::extraction::OMISSION_LINE)
    {
        exact.push_str(line.trim_end_matches('\n'));
        exact.push('\n');
    }
    super::super::extraction::spans::same_matches(q, &exact, &rendered.lines_of(&numbers), count)
}
