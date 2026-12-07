//! Fixtures shared by the tests of the search and the file list.

use std::path::Path;

use crate::folder::search;
use crate::query::{Match, Query};

/// A folder with matches in plain, hidden, binary and `.git` files.
pub(crate) fn folder() -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join("src/a.rs"),
        "fn alpha() {}\n  let Needle = 1; \n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("src/deep/b b.txt"),
        "needle in a path with a space\nneedles\n",
    )
    .unwrap();
    std::fs::write(dir.path().join(".hidden"), "a hidden needle\n").unwrap();
    std::fs::write(dir.path().join(".git/config"), "needle = not searched\n").unwrap();
    std::fs::write(
        dir.path().join("image.bin"),
        [0u8, b'n', b'e', b'e', b'd', b'l', b'e'],
    )
    .unwrap();
    dir
}

pub(crate) fn query(text: &str) -> Query {
    Query {
        text: text.to_owned(),
        ..Query::default()
    }
}

/// Every match of a search that is neither cut off nor cancelled.
pub(crate) fn found(root: &Path, query: &Query) -> Vec<Match> {
    let mut found = Vec::new();
    let summary = search(root, query, &|| false, &mut |batch| found.extend(batch)).unwrap();
    assert_eq!(summary.matches, found.len());
    assert!(!summary.more && !summary.cancelled);
    found
}

/// `path:line:text`, the hit in brackets, sorted.
pub(crate) fn run(root: &Path, query: &Query) -> Vec<String> {
    let mut lines: Vec<String> = found(root, query)
        .iter()
        .map(|m| {
            let text = match m.hit {
                Some((at, end)) => {
                    format!("{}[{}]{}", &m.text[..at], &m.text[at..end], &m.text[end..])
                }
                None => m.text.clone(),
            };
            format!("{}:{}:{text}", m.path.display(), m.line)
        })
        .collect();
    lines.sort();
    lines
}
