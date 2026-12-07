//! Searching text held in memory, such as an editor tab with unsaved edits.

use std::path::Path;

use anyhow::Result;
use grep_searcher::SearcherBuilder;

use crate::matcher::{Lines, matcher};
use crate::query::{MAX_MATCHES, Match, Query};

/// Searches text held in memory, such as an editor tab with unsaved edits, with the same
/// matcher and line shaping as [`search`](crate::search); `path` is what each [`Match`]
/// names. Stops at [`MAX_MATCHES`] matches. A bad regular expression is an error.
pub fn search_text(path: &Path, text: &str, query: &Query) -> Result<Vec<Match>> {
    if query.text.is_empty() {
        return Ok(Vec::new());
    }
    let matcher = matcher(query)?;
    let mut lines = Lines {
        matcher: &matcher,
        path,
        found: Vec::new(),
    };
    SearcherBuilder::new()
        .line_number(true)
        .build()
        .search_slice(&matcher, text.as_bytes(), &mut lines)?;
    lines.found.truncate(MAX_MATCHES);
    Ok(lines.found)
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
}
