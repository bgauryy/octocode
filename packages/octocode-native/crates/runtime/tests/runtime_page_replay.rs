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

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
