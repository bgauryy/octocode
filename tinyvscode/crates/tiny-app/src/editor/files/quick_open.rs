//! Quick-open matching: ranking paths against what was typed.

/// The score from which a word matched only as scattered letters.
const SCATTERED: usize = 10_000;

/// Where `needle` (already lower-case) first occurs in `haystack` without regard to case.
/// ASCII is compared in place; text with other letters is lower-cased first.
fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if !haystack.is_ascii() || !needle.is_ascii() {
        return haystack.to_lowercase().find(needle);
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Ranks one word (already lower-case) against a candidate path: lower is better, `None` is
/// no match. The word must appear in order; a contiguous match in the file name ranks first,
/// then a contiguous match anywhere, then a scattered one.
fn word_score(word: &str, candidate: &str) -> Option<usize> {
    let name_start = candidate.rfind('/').map_or(0, |slash| slash + 1);
    if let Some(at) = find_ignoring_case(&candidate[name_start..], word) {
        return Some(at * 4 + candidate.len() / 8);
    }
    if let Some(at) = find_ignoring_case(candidate, word) {
        return Some(1_000 + at + candidate.len() / 8);
    }
    let mut chars = candidate.chars().flat_map(char::to_lowercase);
    let mut gaps = 0;
    for wanted in word.chars() {
        loop {
            match chars.next() {
                Some(c) if c == wanted => break,
                Some(_) => gaps += 1,
                None => return None,
            }
        }
    }
    Some(SCATTERED + gaps)
}

/// Splits what was typed into "go to file" into the file part and a line number: `app.rs:120`
/// asks for line 120 of the file matching `app.rs`.
pub fn split_line(typed: &str) -> (&str, Option<u32>) {
    match typed.rsplit_once(':') {
        Some((file, line)) if !file.is_empty() => match line.trim().parse() {
            Ok(line) => (file, Some(line)),
            Err(_) => (typed, None),
        },
        _ => (typed, None),
    }
}

/// Parses a leading `:line` or `:line:column` Quick Open jump (`Ctrl+G` or `:42:8`).
pub fn parse_goto_line(typed: &str) -> Option<(u32, Option<u32>)> {
    let rest = typed.trim().strip_prefix(':')?;
    if rest.is_empty() {
        return Some((1, None));
    }
    match rest.split_once(':') {
        Some((line_s, col_s)) => {
            let line = line_s.trim().parse::<u32>().ok()?.max(1);
            let col = if col_s.trim().is_empty() {
                None
            } else {
                Some(col_s.trim().parse::<u32>().ok()?.max(1))
            };
            Some((line, col))
        }
        None => Some((rest.trim().parse::<u32>().ok()?.max(1), None)),
    }
}

/// The best `limit` matches for `query`, best first. A query of several words matches a
/// candidate when every word does, in any order. An empty query keeps the given order.
pub fn best_matches<'a>(
    query: &str,
    candidates: impl Iterator<Item = &'a str>,
    limit: usize,
) -> Vec<&'a str> {
    if query.trim().is_empty() {
        return candidates.take(limit).collect();
    }
    // Lower-cased and split once, not once per candidate.
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let score = |candidate: &str| {
        words
            .iter()
            .try_fold(0, |total, word| Some(total + word_score(word, candidate)?))
    };
    let mut scored: Vec<(usize, &str)> = candidates
        .filter_map(|candidate| Some((score(candidate)?, candidate)))
        .collect();
    // Loose matches (letters scattered through the path) are noise next to real ones: they
    // are shown only when nothing matches every word as written.
    if scored.iter().any(|(score, _)| *score < SCATTERED) {
        scored.retain(|(score, _)| *score < SCATTERED);
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored.truncate(limit);
    scored.into_iter().map(|(_, candidate)| candidate).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_matches_rank_before_path_and_scattered_matches() {
        let files = [
            "src/app.rs",
            "src/application/mod.rs",
            "docs/snapshot.md",
            "a/p/p.txt",
        ];
        let ranked = best_matches("app", files.iter().copied(), 10);
        assert_eq!(ranked[0], "src/app.rs");
        assert_eq!(ranked[1], "src/application/mod.rs");
        assert_eq!(
            ranked.len(),
            2,
            "scattered matches give way to real ones: {ranked:?}"
        );
        // With nothing matching as written, scattered letters are better than nothing.
        let loose = best_matches("apt", files.iter().copied(), 10);
        assert!(loose.contains(&"a/p/p.txt") && !loose.contains(&"src/app.rs"));
        let matches =
            |query: &str, path: &str| !best_matches(query, [path].into_iter(), 1).is_empty();
        assert!(!matches("zzz", "src/app.rs"));
        // Case is ignored, also outside ASCII; several words must all match, in any order.
        assert!(matches("APP", "src/app.rs"));
        assert!(matches("überblick", "docs/Überblick.md"));
        assert_eq!(
            best_matches("mod application", files.iter().copied(), 10),
            ["src/application/mod.rs"]
        );
        assert!(!matches("mod zzz", "src/application/mod.rs"));
        assert_eq!(split_line("app.rs:120"), ("app.rs", Some(120)));
        assert_eq!(split_line("app.rs"), ("app.rs", None));
        assert_eq!(split_line("C:name"), ("C:name", None));
        assert_eq!(split_line(":12"), (":12", None));
        assert_eq!(best_matches("", files.iter().copied(), 2), files[..2]);
        assert_eq!(parse_goto_line(":42"), Some((42, None)));
        assert_eq!(parse_goto_line(":42:9"), Some((42, Some(9))));
        assert_eq!(parse_goto_line(":"), Some((1, None)));
        assert_eq!(parse_goto_line(":abc"), None);
        assert_eq!(parse_goto_line("app.rs:12"), None);
    }
}
