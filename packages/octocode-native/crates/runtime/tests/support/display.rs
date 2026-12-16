//! One response the store keeps as display pages, whatever each tool's own
//! paging: a localFetch of a file whose one line is shorter than a byte page
//! (`MIN_BYTE_PAGE`, tools-shared `source_view::pagination`) reads that line whole, and a `responseChars` below it
//! cuts the one row into parts (`rowPart.text: "/data/content"`) that are
//! saved, so every later page replays the saved response and none reads the
//! source again. (Searches, listings and reads walk their own pages now:
//! each later page of theirs reads the source.)

use serde_json::{Value, json};
use std::path::Path;

/// The tool whose read the fixture is.
pub const TOOL: &str = "localFetch";

/// Tokens [`line`] holds.
pub const TOKENS: usize = 200;

/// Token `n` of [`line`], with multi-byte text so every cut between parts is
/// checked on a character boundary.
pub fn token(n: usize) -> String {
    format!("needle ünï {n:03}")
}

/// The fixture file: one line of [`TOKENS`] tokens (3,400 bytes), shorter
/// than a byte page. Each test that reads it asserts its later pages
/// replay, which holds only while the line is one byte page.
pub fn line() -> String {
    (0..TOKENS).map(token).collect::<Vec<_>>().join(" ") + "\n"
}

/// The read of the whole fixture file at `path`.
pub fn query(path: &Path) -> Value {
    json!({ "path": path })
}

/// Row `index`'s content as `pages` deliver it: each part's text appended
/// in order (`rowPart.text` continues it).
pub fn joined_content(pages: &[Value], index: u64) -> String {
    pages
        .iter()
        .flat_map(|page| page["results"].as_array().into_iter().flatten())
        .filter(|row| row["index"] == index)
        .filter_map(|row| row["data"]["content"].as_str())
        .collect()
}

/// The token numbers `text` holds, in order.
pub fn tokens_in(text: &str) -> Vec<usize> {
    text.split("needle ünï ")
        .skip(1)
        .filter_map(|rest| rest.get(..3)?.parse().ok())
        .collect()
}

/// Every token number of [`line`], in order.
pub fn every_token() -> Vec<usize> {
    (0..TOKENS).collect()
}
