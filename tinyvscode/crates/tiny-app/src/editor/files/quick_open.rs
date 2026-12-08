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
/// then a contiguous match anywhere, then (when `allow_scattered` is true) a scattered one.
fn word_score(word: &str, candidate: &str, allow_scattered: bool) -> Option<usize> {
    let name_start = candidate.rfind('/').map_or(0, |slash| slash + 1);
    if let Some(at) = find_ignoring_case(&candidate[name_start..], word) {
        return Some(at * 4 + candidate.len() / 8);
    }
    if let Some(at) = find_ignoring_case(candidate, word) {
        return Some(1_000 + at + candidate.len() / 8);
    }
    if !allow_scattered {
        return None;
    }
    if candidate.is_ascii() && word.is_ascii() {
        let mut hay = candidate.as_bytes().iter();
        let mut gaps = 0usize;
        for &wanted in word.as_bytes() {
            loop {
                match hay.next() {
                    Some(&b) if b.to_ascii_lowercase() == wanted => break,
                    Some(_) => gaps += 1,
                    None => return None,
                }
            }
        }
        return Some(SCATTERED + gaps);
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
    ranked_matches(query, candidates, limit)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

pub(crate) fn ranked_matches<'a>(
    query: &str,
    candidates: impl Iterator<Item = &'a str>,
    limit: usize,
) -> Vec<(usize, &'a str)> {
    // Lower-cased and split once, not once per candidate.
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return candidates.enumerate().take(limit).collect();
    }
    // Loose matches (letters scattered through the path) are noise next to real ones: once
    // any candidate matches every word contiguously (`< SCATTERED`), stop scanning scattered
    // subsequences on subsequent candidates and drop any earlier scattered placeholders.
    let mut saw_contiguous = false;
    let mut scored: Vec<(usize, &str, usize)> = Vec::new();
    for (index, candidate) in candidates.enumerate() {
        let allow_scattered = !saw_contiguous;
        let Some(total) = words.iter().try_fold(0usize, |acc, word| {
            Some(acc + word_score(word, candidate, allow_scattered)?)
        }) else {
            continue;
        };
        if total < SCATTERED && !saw_contiguous {
            saw_contiguous = true;
            scored.retain(|(s, _, _)| *s < SCATTERED);
        }
        if !saw_contiguous || total < SCATTERED {
            scored.push((total, candidate, index));
        }
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored.truncate(limit);
    scored
        .into_iter()
        .map(|(_, candidate, index)| (index, candidate))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_names_keep_distinct_selection_targets() {
        let rows = ranked_matches(
            "run",
            ["unrelated", "run method", "run method"].into_iter(),
            3,
        );
        assert_eq!(rows, [(1, "run method"), (2, "run method")]);
    }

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

    #[test]
    fn scales_across_175k_paths_and_preserves_multiword_parity() {
        let mut paths: Vec<String> = (0..175_000)
            .map(|i| {
                format!(
                    "repos/repo-{}/packages/pkg-{}/src/module_{}.ts",
                    i % 50,
                    i % 200,
                    i
                )
            })
            .collect();
        // Put a scattered multi-word candidate early, and real contiguous matches near the tail.
        paths[3] = "a/b/c/w_o_r_k_s_p_a_c_e/s_p_e_c.rs".to_owned();
        paths[174_500] = "tinyvscode/crates/tiny-app/src/app/workspace/spec.rs".to_owned();
        paths[174_900] = "tinyvscode/crates/tiny-app/src/workspace_spec.rs".to_owned();

        let ranked = best_matches("workspace spec", paths.iter().map(String::as_str), 20);
        assert_eq!(
            ranked,
            vec![
                "tinyvscode/crates/tiny-app/src/workspace_spec.rs",
                "tinyvscode/crates/tiny-app/src/app/workspace/spec.rs",
            ]
        );
    }
}
