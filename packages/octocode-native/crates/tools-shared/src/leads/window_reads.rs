//! The reads of the lines a row shows only a window of: a localSearch hit on
//! a line too long for a row, a structureSearch match whose node holds one.
//! Each such row's lines are one range of a localFetch read; the ranges of
//! one file share its query, overlapping or touching ones joined, and the
//! queries are batched as the read takes them: `next.readWindow`,
//! `next.readWindow2`, …, each required, since the row holds only part of
//! its text.
use octocode_runtime_base::contracts::batch_limit;
use octocode_runtime_base::id::{MAX_INPUT_ARRAY_ITEMS, ToolId, numbered};
use octocode_runtime_base::response::result::Continuation;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The channel the reads are named by, numbered from the second.
pub const CHANNEL: &str = "readWindow";

/// The `next` calls that read `files`: each a path as the reply names it,
/// with the `(startLine, endLine)` spans (1-based, inclusive) of its rows
/// shown as windows. Each call is `(channel, call)`; none when no span is
/// given.
pub fn window_reads(
    files: impl IntoIterator<Item = (String, BTreeSet<(u32, u32)>)>,
) -> Vec<(String, Value)> {
    let queries = files
        .into_iter()
        .flat_map(|(path, spans)| {
            let ranges = joined(spans)
                .into_iter()
                .map(|(start, end)| json!({"startLine": start, "endLine": end}))
                .collect::<Vec<_>>();
            ranges
                .chunks(MAX_INPUT_ARRAY_ITEMS)
                // The lines as written: a server that minifies by default
                // serves a read that names no view compact.
                .map(|ranges| json!({"path": path, "view": "content", "ranges": ranges}))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    if queries.is_empty() {
        return Vec::new();
    }
    let tool = ToolId::LocalFetch;
    let limit = batch_limit(tool).unwrap_or(queries.len()).max(1);
    queries
        .chunks(limit)
        .enumerate()
        .map(|(index, batch)| {
            let call = Continuation::related_input(tool, json!({"queries": batch}))
                .required()
                .build();
            (numbered(CHANNEL, index), call)
        })
        .collect()
}

/// `spans` in order with each overlapping or touching pair joined: one
/// range reads each line once.
fn joined(spans: BTreeSet<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (start, end) in spans {
        match out.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => out.push((start, end.max(start))),
        }
    }
    out
}

#[cfg(test)]
mod tests;
