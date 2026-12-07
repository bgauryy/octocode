//! What a search asks for, what it finds, and its limits.

use std::path::PathBuf;

/// The most matches one search returns. The search stops there.
pub const MAX_MATCHES: usize = 5000;
/// The most characters kept of one matching line.
pub const MAX_MATCH_CHARS: usize = 300;
/// The most files [`files`](crate::files) lists.
pub const MAX_WALKED_FILES: usize = 200_000;

/// What to search for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// Match upper and lower case exactly. Otherwise ripgrep's "smart case": case is
    /// ignored unless the text has an upper-case letter.
    pub match_case: bool,
    /// Match whole words only.
    pub whole_word: bool,
    /// The text is a regular expression (Rust's `regex` dialect), not literal text.
    pub regex: bool,
    /// Optional glob exclusions (e.g. `**/node_modules/**`, `**/.venv/**`) blocked during the walk.
    pub exclude_globs: Vec<String>,
}

/// One line that matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Relative to the searched folder.
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// The line without its leading and trailing blanks, at most [`MAX_MATCH_CHARS`]
    /// characters. A line whose first match lies further in starts shortly before the match,
    /// with an ellipsis.
    pub text: String,
    /// Where the first match is in `text`, as a byte range (empty for an empty match).
    pub hit: Option<(usize, usize)>,
}

/// How a search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub matches: usize,
    /// There were more than [`MAX_MATCHES`]; the rest was not read.
    pub more: bool,
    /// The search was stopped because it was no longer wanted.
    pub cancelled: bool,
}

/// File-visit and worker-shutdown measurements for one search run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchMetrics {
    /// Regular files opened before cancellation was signalled.
    pub visited_before_cancel: usize,
    /// Regular files opened after cancellation was signalled.
    pub visited_after_cancel: usize,
    /// Time from search stop/completion until all walk worker threads exited.
    pub worker_stop_time: std::time::Duration,
    /// Active search worker threads remaining in the process when the call returned.
    pub remaining_workers: usize,
}
