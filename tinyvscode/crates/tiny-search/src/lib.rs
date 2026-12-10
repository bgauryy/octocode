//! Text search across a folder, and listing its files, with ripgrep's engine linked in.
//!
//! The crates are ripgrep's own: `ignore` walks the folder on several threads with ripgrep's
//! default rules (`.gitignore` inside a repository, `.ignore`, `.rgignore`, the global git
//! excludes; hidden files are searched, `.git` never), and `scan` with a
//! `grep-regex` matcher reads each regular file in `64 KiB` SIMD chunks. Binary files are skipped at
//! their first NUL byte, as ripgrep does; symbolic links are not followed, so a link loop
//! cannot trap the walk; FIFOs, sockets and devices are never opened.
//!
//! Nothing runs outside the process, so nothing the searched folder configures can run.
//! A search blocks its caller, which is a worker thread: the walk runs on threads of its
//! own, and matches reach the caller in batches while it goes on. A search that is no
//! longer wanted returns at once and its walk stops at its next read.
//!
//! Modules:
//! - `query`: [`Query`], [`Match`], [`Summary`] and the limits;
//! - `walk`: the folder walk with ripgrep's rules;
//! - `matcher`, `shape`: the matcher, and the shown text of a matching line;
//! - `folder`: [`search`] of a folder, in batches, cancellable;
//! - `text`: [`search_text`] of text in memory;
//! - `files`: [`files`], the file list for "go to file"; [`kept_in`] and [`kept_names`], the entries
//!   of a folder that no ignore rule hides.
#![forbid(unsafe_code)]

mod files;
mod folder;
mod matcher;
mod query;
mod scan;
mod shape;
mod text;
mod walk;

#[cfg(test)]
mod test_support;

pub use files::{files, files_filtered, visit_files};
pub use folder::{active_workers, search, search_cancellable, search_overlaid, take_peak_workers};
pub use query::{
    MAX_MATCH_CHARS, MAX_MATCHES, MAX_WALKED_FILES, Match, Query, SearchMetrics, Summary,
};
pub use text::{find_spans, replace_all_text, search_text, search_text_bounded};
pub use walk::{kept_in, kept_names};
