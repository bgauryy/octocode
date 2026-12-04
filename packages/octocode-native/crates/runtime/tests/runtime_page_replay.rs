mod answer_bodies;
mod github;
mod reexecution;
mod saved_pages;
mod snapshots;
mod windows;

/// Matching lines one search result holds whole (a match renders in under
/// [`LINE_HIT_CHARS`]): its later pages replay that saved result, and none
/// runs the search's own walk again.
fn lines(word: &str) -> String {
    (0..line_count())
        .map(|index| format!("needle {word} {index}\n"))
        .collect()
}

/// Rendered characters a match of [`lines`] takes at most.
const LINE_HIT_CHARS: usize = 64;

/// The lines [`lines`] writes.
fn line_count() -> usize {
    crate::support::hits_in_one_window(LINE_HIT_CHARS)
}

/// As many calls as [`lines`] writes lines, each `needle("<word> <n>");`:
/// one astSearch result holds them whole and is cut into display pages, so
/// its later pages replay that saved result. (A localSearch walk reads each
/// page live from its source and saves no display page.)
fn calls(word: &str) -> String {
    (0..line_count())
        .map(|index| format!("needle(\"{word} {index}\");\n"))
        .collect()
}

/// The astSearch query matching every call a [`calls`] file at `path` holds.
fn display_query(path: &std::path::Path) -> serde_json::Value {
    serde_json::json!({"operation":"match","path":path,"rule":{"pattern":"needle($A)"}})
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
