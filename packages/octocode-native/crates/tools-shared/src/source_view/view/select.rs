//! The requested view of the extracted text: content, compact, or a symbols
//! outline, with the typed fallback when one stands in for another.
use super::super::outline::render_symbols_view;
use super::super::types::*;
use super::{View, compact};
use octocode_contract_types::{LocalFetchQuery, ReadView};
use octocode_runtime_base::execution::cancel::CancellationCheck;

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
    octocode_syntax::signatures::languages::find_entry(&extension)?;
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

/// Apply the requested `view` to the extracted text. A match read searched
/// the exact source: it is minified only while every match stays as the
/// source has it ([`minified_matches`]), else served exact. An outline the
/// file cannot give falls back to the compact view when compaction reads
/// the file's grammar, else to the content view: a whitespace-only compact
/// is near-raw text, not a smaller view of the code, and a source too large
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
    cancel: &impl CancellationCheck,
) -> Result<View, Refused> {
    let requested = local_fetch_query::view(q);
    let selected = std::mem::take(&mut ext.text);
    // A compact block read served exact says so: the declaration it asked
    // for is whole, but not minified.
    let exact_block = |reason: &str| {
        (requested == ReadView::Compact && local_fetch_query::block(q)).then(|| ViewFallback {
            requested,
            applied: ReadView::Content,
            reason: reason.to_owned(),
        })
    };
    // Their preparation scanned the whole source (see `prepare_source`).
    if local_fetch_query::has_matches(q) {
        let served = (requested == ReadView::Compact)
            .then(|| minified_matches(q, ext, &selected, full_source, cancel))
            .flatten();
        return Ok(View {
            mode: served.is_some().then_some(ReadView::Compact),
            fallback: served
                .is_none()
                .then(|| exact_block(EXACT_MATCHES))
                .flatten(),
            text: served.unwrap_or(selected),
            note: None,
        });
    }
    // Every transformed view keeps the citation gutter (`N\t`): the standard
    // view numbers each kept line with its source line, the outline uses the
    // same separator in every language.
    let view = |text, mode| View {
        text,
        mode,
        fallback: None,
        note: None,
    };
    // The compact view, with a typed notice when it stands in for an outline
    // or the content view stands in for it. A compact view no smaller than
    // the content view of the same lines is not one: the content view is
    // served, and the notice says why.
    let compact_view = |selected: String, requested: ReadView, outline_reason: Option<&str>| {
        let Some((text, unreduced)) = compact::render(
            full_source,
            &selected,
            local_fetch_query::path(q),
            ext.source_lines.as_deref(),
            cancel,
        ) else {
            // Too large to lex: the content view is served, and says why.
            let reason = outline_reason
                .into_iter()
                .chain([compact::TOO_LARGE])
                .collect::<Vec<_>>()
                .join("; ");
            return View {
                fallback: (requested != ReadView::Compact || local_fetch_query::block(q))
                    .then_some(ViewFallback {
                        requested,
                        applied: ReadView::Content,
                        reason,
                    }),
                ..view(selected, None)
            };
        };
        // Like with like: what the content view serves for the same
        // selection (every page of it), gutters included. A compact view
        // no smaller is not served. What a smaller one saved is no evidence
        // and no coverage, so no warning states it: the view served is
        // `viewFallback`'s to say.
        let content = compact::content_bytes(&selected, ext.source_lines.as_deref());
        let smaller = text.len() < content;
        let reasons: Vec<&str> = outline_reason
            .into_iter()
            .chain(unreduced.map(compact::Unreduced::reason))
            // A format that stays as it is has said why its content is
            // served: it is no smaller by design.
            .chain(
                (!smaller && unreduced != Some(compact::Unreduced::AsIs))
                    .then_some(compact::NOT_SMALLER),
            )
            .collect();
        let reason = (!reasons.is_empty()).then(|| reasons.join("; "));
        let (text, mode, applied) = if smaller {
            (text, Some(ReadView::Compact), ReadView::Compact)
        } else {
            (selected, None, ReadView::Content)
        };
        View {
            // A fallback names an outline served as text; a compact read
            // served exact says so by stating no `minified`.
            fallback: reason
                .filter(|_| {
                    applied != requested
                        && (requested != ReadView::Compact || local_fetch_query::block(q))
                })
                .map(|reason| ViewFallback {
                    requested,
                    applied,
                    reason,
                }),
            ..view(text, mode)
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
        ReadView::Compact => compact_view(selected, ReadView::Compact, None),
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
                    let content = selected.clone();
                    let compact = compact_view(selected, ReadView::Symbols, Some(reason.as_str()));
                    match compact.fallback {
                        // Compaction that reads no grammar, or removes
                        // nothing, is near-raw text and no smaller view of
                        // the code: the content view is served as what it
                        // is, and the fallback says why.
                        Some(fallback) if fallback.reason != reason.as_str() => View {
                            fallback: Some(ViewFallback {
                                applied: ReadView::Content,
                                ..fallback
                            }),
                            ..view(content, None)
                        },
                        fallback => View {
                            fallback,
                            ..compact
                        },
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod minified_tests;

/// The minified view of a match read's selection, when it keeps every match
/// as the source has it: on each selected line the read's patterns select
/// the same texts, in order, in the exact and the minified line. A match in
/// a comment, one whose spaces minifying drops and one minifying would
/// create all fail that, and the read is served exact (`None`), as is a
/// selection minifying cannot shrink, text already minified, a source too
/// large to lex and a match in a line too long for any page (its byte
/// windows address the exact line).
fn minified_matches(
    q: &LocalFetchQuery,
    ext: &super::super::extraction::Extraction,
    selected: &str,
    full_source: &str,
    cancel: &impl CancellationCheck,
) -> Option<String> {
    let path = local_fetch_query::path(q);
    if !ext.match_windows.is_empty() || minified(selected, path).is_some() {
        return None;
    }
    let source_lines = ext.source_lines.as_deref();
    let rendered = compact::rendered(full_source, selected, path, source_lines, cancel)?;
    if rendered.text.len() >= compact::content_bytes(selected, source_lines) {
        return None;
    }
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
    super::super::extraction::spans::same_matches(q, &exact, &rendered.lines_of(&numbers))
        .then_some(rendered.text)
}
