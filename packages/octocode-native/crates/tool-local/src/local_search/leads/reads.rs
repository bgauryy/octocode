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
    query: &LocalSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    root: &std::path::Path,
) {
    let context = local_search_query::context(query);
    let files = row.files.iter().filter_map(|file| {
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
        (!lines.is_empty()).then(|| (file.path.clone(), lines))
    });
    let reads = octocode_tools_shared::leads::window_reads::window_reads(files);
    if reads.is_empty() {
        return;
    }
    if context.before > 0 || context.after > 0 {
        row.warnings.push(
            "Long lines show only part of the hit and no context lines. Read the surrounding source."
                .to_owned(),
        );
    }
    let calls = row.next.get_or_insert_with(|| json!({}));
    // Narrow a directory search to the files with hits beyond the first
    // read page. A search already scoped to one file keeps just its read.
    // Avoid replaying a regex over a source too large to judge whole.
    let page = octocode_runtime_base::response::page_windows::page_chars(None, 0);
    let limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source_bytes();
    let mut around = None;
    for (index, file) in row
        .files
        .iter()
        .filter(|file| {
            file.matches
                .iter()
                .flatten()
                .any(|hit| hit.window_start.is_some() && hit.byte_offset as usize >= page)
        })
        .enumerate()
    {
        if !paths.validate_read(&file.path).is_ok_and(|p| {
            p.canonical != root && p.canonical.metadata().is_ok_and(|meta| meta.len() <= limit)
        }) {
            continue;
        }
        let changes = around.get_or_insert_with(|| {
            local_search_query::around_hits(
                query,
                2 * octocode_tools_shared::source_view::extraction::MATCH_MARGIN,
            )
        });
        changes["path"] = json!(file.path);
        if let Ok(call) = restart_lead(query, changes.clone()) {
            calls[octocode_runtime_base::id::numbered("around", index)] = call;
        }
    }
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
