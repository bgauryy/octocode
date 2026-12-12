//! Full-line reads for match windows and the binaries a walk skipped.
use super::*;
use std::collections::BTreeSet;

/// Read only lines clipped to match windows: each windowed hit's line is
/// one range of the shared window reads
/// ([`octocode_tools_shared::leads::window_reads`]), which join the
/// windows of one line and share a query per file. A windowed row holds none
/// of the `context` lines asked around its hit: its range holds them, and the
/// row says so.
pub(in crate::local_search) fn add_window_reads(
    row: &mut LocalSearchResult,
    context: octocode_engine::types::SearchContext,
) {
    let files = row
        .files
        .iter()
        .map(|file| {
            let lines = file
                .matches
                .iter()
                .flatten()
                .filter(|hit| hit.window_start.is_some())
                .map(|hit| {
                    let first = hit.line.saturating_sub(context.before).max(1);
                    (first, hit.line.saturating_add(context.after))
                })
                .collect::<BTreeSet<_>>();
            (file.path.clone(), lines)
        })
        .filter(|(_, lines)| !lines.is_empty())
        .collect::<Vec<_>>();
    let reads = octocode_tools_shared::leads::window_reads::window_reads(files);
    if reads.is_empty() {
        return;
    }
    if context.before > 0 || context.after > 0 {
        row.warnings.push(
            "A hit on a long line shows part of that line and none of its context lines: the localFetch call here reads both."
                .to_owned(),
        );
    }
    let calls = row.next.get_or_insert_with(|| json!({}));
    for (channel, call) in reads {
        calls[channel] = call;
    }
}

impl Found<'_> {
    /// Files skipped as binary from their leading bytes, on the first page
    /// of a directory walk: outside a text search, not a coverage gap.
    pub(in crate::local_search) fn leading_binaries(&self) -> Option<u32> {
        if !self.first_page() || self.root.is_file() {
            return None;
        }
        let total: u32 = self
            .scanned
            .skipped_binary_extensions
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|group| group.count)
            .sum();
        (total > 0).then_some(total)
    }
}
