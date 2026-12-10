//! Searching and replacing text held in memory, such as an editor tab with unsaved edits.

use std::path::Path;

use anyhow::{Result, bail};
use grep_matcher::Matcher as _;

use crate::matcher::matcher;
use crate::query::{MAX_MATCHES, Match, Query};
use crate::scan::scan_slice;

/// Searches text held in memory, such as an editor tab with unsaved edits, with the same
/// matcher and line shaping as [`search`](crate::search); `path` is what each [`Match`]
/// names. Stops at [`MAX_MATCHES`] matches. A bad regular expression is an error.
pub fn search_text(path: &Path, text: &str, query: &Query) -> Result<Vec<Match>> {
    search_text_bounded(path, text, query).map(|(found, _)| found)
}

/// Searches text held in memory and reports `(matches_up_to_MAX_MATCHES, truncated_beyond_cap)`
/// so callers never claim completeness when matches exceed [`MAX_MATCHES`].
pub fn search_text_bounded(path: &Path, text: &str, query: &Query) -> Result<(Vec<Match>, bool)> {
    if query.text.is_empty() || !crate::walk::path_matches(path, &query.exclude_globs)? {
        return Ok((Vec::new(), false));
    }
    let matcher = matcher(query)?;
    let mut found = Vec::new();
    scan_slice(&matcher, path, text.as_bytes(), &mut found)?;
    let more = found.len() > MAX_MATCHES;
    found.truncate(MAX_MATCHES);
    Ok((found, more))
}

/// Returns up to [`MAX_MATCHES`] non-empty `(byte_start, byte_end)` match spans inside `text`
/// using the exact same smart-case, whole-word, and regex rules as [`search_text`].
pub fn find_spans(text: &str, query: &Query) -> Result<Vec<(usize, usize)>> {
    if query.text.is_empty() {
        return Ok(Vec::new());
    }
    let rx = matcher(query)?;
    let mut spans = Vec::new();
    let mut line_offset = 0usize;
    let mut invalid = false;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        rx.find_iter(line.as_bytes(), |m| {
            if m.start() < m.end() {
                if !line.is_char_boundary(m.start()) || !line.is_char_boundary(m.end()) {
                    invalid = true;
                    return false;
                }
                spans.push((line_offset + m.start(), line_offset + m.end()));
            }
            spans.len() < MAX_MATCHES
        })?;
        if invalid {
            bail!("The regular expression matches inside a UTF-8 character");
        }
        if spans.len() >= MAX_MATCHES {
            break;
        }
        line_offset += raw_line.len();
    }
    Ok(spans)
}

/// Replaces all non-empty matches of `query` in `text` with `replacement`, returning
/// `(new_text, replaced_count)`.
pub fn replace_all_text(
    text: &str,
    query: &Query,
    replacement: &str,
    max_bytes: usize,
) -> Result<(String, usize)> {
    if query.text.is_empty() {
        return Ok((text.to_owned(), 0));
    }
    let rx = matcher(query)?;
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut offset = 0usize;
    let mut count = 0usize;
    let mut invalid = false;
    let mut too_large = false;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        rx.find_iter(line.as_bytes(), |matched| {
            if matched.start() < matched.end() {
                let start = offset + matched.start();
                let end = offset + matched.end();
                if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                    invalid = true;
                    return false;
                }
                let wanted = out
                    .len()
                    .saturating_add(start - cursor)
                    .saturating_add(replacement.len());
                if wanted > max_bytes {
                    too_large = true;
                    return false;
                }
                out.push_str(&text[cursor..start]);
                out.push_str(replacement);
                cursor = offset + matched.end();
                count += 1;
            }
            true
        })?;
        if invalid {
            bail!("The regular expression matches inside a UTF-8 character");
        }
        if too_large {
            bail!("Replacement exceeds the {max_bytes}-byte text limit");
        }
        offset += raw_line.len();
    }
    if out.len().saturating_add(text.len() - cursor) > max_bytes {
        bail!("Replacement exceeds the {max_bytes}-byte text limit");
    }
    out.push_str(&text[cursor..]);
    Ok((out, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{found, query};

    #[test]
    fn text_in_memory_is_searched_like_a_file() {
        let path = Path::new("unsaved.rs");
        let text = "fn alpha() {}\n  let Needle = 1;\nneedles\n";
        let found = search_text(path, text, &query("needle")).unwrap();
        let lines: Vec<_> = found
            .iter()
            .map(|m| (m.line, m.text.as_str(), m.hit))
            .collect();
        assert_eq!(
            lines,
            [
                (2, "let Needle = 1;", Some((4, 10))),
                (3, "needles", Some((0, 6)))
            ]
        );
        assert!(found.iter().all(|m| m.path == path));
        let words = Query {
            whole_word: true,
            ..query("needle")
        };
        assert_eq!(search_text(path, text, &words).unwrap().len(), 1);
        let many = "hit\n".repeat(MAX_MATCHES + 10);
        assert_eq!(
            search_text(path, &many, &query("hit")).unwrap().len(),
            MAX_MATCHES
        );
        let broken = Query {
            regex: true,
            ..query("(")
        };
        assert!(search_text(path, text, &broken).is_err());
        assert!(
            search_text(path, text, &Query::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn search_text_matches_folder_search_rules() {
        let dir = tempfile::TempDir::new().unwrap();
        let content = "fn alpha() {}\n  let Needle = 1; \nsecond needle line\n";
        std::fs::write(dir.path().join("sample.rs"), content).unwrap();
        let q = query("needle");
        let on_disk = found(dir.path(), &q);
        let in_memory = search_text(Path::new("sample.rs"), content, &q).unwrap();
        assert_eq!(in_memory, on_disk);
        assert!(
            search_text(Path::new("sample.rs"), content, &Query::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn find_spans_and_replace_all_text_respect_word_and_case_flags() {
        let src = "let foo = foo_bar + Foo;\n";
        let whole = Query {
            whole_word: true,
            ..query("foo")
        };
        let (replaced, count) = replace_all_text(src, &whole, "baz", usize::MAX).unwrap();
        assert_eq!(count, 2);
        assert_eq!(replaced, "let baz = foo_bar + baz;\n");
    }

    #[test]
    fn exact_5000_vs_5001_boundary_sets_more_accurately() {
        let path = Path::new("dense.txt");
        let q = query("hit");
        let at_cap = "hit\n".repeat(MAX_MATCHES);
        let (found_exact, more_exact) = search_text_bounded(path, &at_cap, &q).unwrap();
        assert_eq!(found_exact.len(), MAX_MATCHES);
        assert!(!more_exact, "exact MAX_MATCHES hits must report more=false");

        let over_cap = "hit\n".repeat(MAX_MATCHES + 1);
        let (found_over, more_over) = search_text_bounded(path, &over_cap, &q).unwrap();
        assert_eq!(found_over.len(), MAX_MATCHES);
        assert!(more_over, "MAX_MATCHES + 1 hits must report more=true");
    }
}

#[cfg(test)]
mod replacement_regression {
    #[test]
    fn replace_all_is_not_limited_by_search_result_pagination() {
        let count = crate::query::MAX_MATCHES + 1;
        let input = "needle\n".repeat(count);
        let query = crate::test_support::query("needle");
        let (output, changed) =
            super::replace_all_text(&input, &query, "fixed", usize::MAX).unwrap();
        assert_eq!(changed, count);
        assert!(!output.contains("needle"));
    }
}

#[cfg(test)]
mod replacement_bounds {
    use super::*;
    #[test]
    fn replacement_preserves_unicode_crlf_and_literal_dollars() {
        let query = crate::test_support::query("α");
        assert_eq!(
            replace_all_text("α α\r\nα", &query, "$1β", usize::MAX).unwrap(),
            ("$1β $1β\r\n$1β".into(), 3)
        );
    }
    #[test]
    fn oversized_output_is_refused_before_it_is_allocated() {
        let query = crate::test_support::query("a");
        assert!(replace_all_text("aaa", &query, &"x".repeat(1024), 1024).is_err());
        assert!(replace_all_text("unchanged", &query, "x", 1).is_err());
    }
    #[test]
    fn byte_regex_cannot_split_utf8_characters() {
        let query = Query {
            text: r"(?-u:.)".into(),
            regex: true,
            ..Query::default()
        };
        assert!(replace_all_text("α", &query, "x", usize::MAX).is_err());
        assert!(find_spans("α", &query).is_err());
    }
}
