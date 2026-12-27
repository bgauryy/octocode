//! A fetched body as the read's row: the shared extraction, status, missed-match facts and leads.
use super::access;
use super::leads::{empty_match_leads, last_window_repair, rewrite_continuations};
use super::{GhGetFileContentFile, GhGetFileContentQuery, GhGetFileContentResult};
use octocode_contract_types::{ErrorCode, LocalFetchQuery};
use octocode_github::ProviderError;
use octocode_runtime_base::security::scan::ContentScan;
use octocode_tools_shared::source_view::local_query::local_query;
use octocode_tools_shared::source_view::{
    ReadStatus,
    view::{FetchedSource, read_source},
};
use serde_json::{Value, json};
use std::path::Path;

/// What the fetch side of a read hands its shaping: the response window
/// and the rename warning.
pub(super) struct Fetched {
    pub(super) window: Option<usize>,
    pub(super) renamed_warning: Option<String>,
    /// The path a symlink at the read path resolved to: the file whose
    /// bytes these are, so its name picks the scan rules.
    pub(super) symlink_target: Option<String>,
    /// Whether an entry of a literal `matchString` no line holds as text
    /// may read as the regex it holds.
    pub(super) fallback: octocode_tools_shared::source_view::RegexFallback,
}

/// One fetched body as the read's row: the shared extraction, a missed
/// match's facts, the status, and the read's pages and leads.
///
/// The row fits its `window` as the response publishes it: the shared read
/// is cut to the window less what this row publishes beside it (the
/// repository, the commit, the rewritten continuations), measured on the
/// row the read built, never estimated. A row over its window is cut again
/// from the kept view (no provider request) with that measured room, until
/// it fits or no smaller cut sheds a line. A row whose own adjustments
/// (a count its rows state, the missed entries as a list) freed room while
/// the read has more pages is cut once more with that room, so page 1 stays
/// full, and kept when it still fits.
pub(super) fn shape(
    query: &GhGetFileContentQuery,
    acquired: octocode_github::ContentResponse,
    fetched: Fetched,
    security: &impl ContentScan,
    cancel: &octocode_runtime_base::execution::ExecutionContext,
) -> Result<GhGetFileContentResult, ProviderError> {
    // Page fitting can render several times. Hash the acquired body once.
    let source = FetchedSource::single(&acquired.bytes);
    let local = local_query(query).map_err(access::decode_display)?;
    // What the row adds beside the shared read before any continuation is
    // rewritten: its repository and commit, measured.
    let mut beside = fetched.window.map_or(0, |_| {
        identity_chars(query, &acquired.resolved_ref, &fetched)
    });
    loop {
        let (result, shared, freed) = shape_beside(
            query,
            &local,
            (&acquired, &source),
            &fetched,
            beside,
            security,
            cancel,
        )?;
        let Some(window) = fetched.window else {
            return Ok(result);
        };
        let row = published(&result);
        let more = result
            .file
            .content
            .pagination
            .as_ref()
            .is_some_and(|page| page.has_more);
        if row <= window && freed > 0 && more {
            let (wider, ..) = shape_beside(
                query,
                &local,
                (&acquired, &source),
                &fetched,
                beside.saturating_sub(freed),
                security,
                cancel,
            )?;
            return Ok(if published(&wider) <= window {
                wider
            } else {
                result
            });
        }
        let around = row.saturating_sub(shared);
        if row <= window || around <= beside {
            return Ok(result);
        }
        beside = around;
    }
}

/// Response chars the row's own identity members (`owner`, `repo`,
/// `commitSha`, a `symlinkTarget`) take beside the shared read's members.
fn identity_chars(query: &GhGetFileContentQuery, sha: &str, fetched: &Fetched) -> usize {
    let mut members = json!({
        "owner": access::owner(query),
        "repo": access::repo(query),
        "commitSha": sha,
    });
    if let Some(target) = &fetched.symlink_target {
        members["symlinkTarget"] = json!(target);
    }
    // The members join the row's own behind one more comma; the braces are
    // the row's.
    octocode_engine::json_size::utf16_units(&members)
        .unwrap_or(0)
        .saturating_sub(1)
}

/// Response chars of `value` as the response publishes it
/// ([`octocode_runtime_base::response::read_share::published_chars`]).
fn published(value: &impl serde::Serialize) -> usize {
    serde_json::to_value(value).map_or(0, |row| {
        octocode_runtime_base::response::read_share::published_chars(&row).row
    })
}

/// [`shape`] with the shared read cut to the window less `beside`, the
/// published chars of the shared read's own row, and the chars this row's
/// own adjustments of it freed.
fn shape_beside(
    query: &GhGetFileContentQuery,
    local: &LocalFetchQuery,
    (acquired, source): (&octocode_github::ContentResponse, &FetchedSource<'_>),
    fetched: &Fetched,
    beside: usize,
    security: &impl ContentScan,
    cancel: &octocode_runtime_base::execution::ExecutionContext,
) -> Result<(GhGetFileContentResult, usize, usize), ProviderError> {
    let scan_name = fetched
        .symlink_target
        .as_deref()
        .unwrap_or(access::path(query));
    let facts = octocode_tools_shared::source_view::SourceFacts {
        window: fetched.window,
        beside,
        interior: false,
        byte_origin: None,
        file_lines: None,
        local_file: false,
    };
    let scan_path = Path::new(scan_name);
    let provider_path = scan_path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("."))
        .to_string_lossy();
    let mut content = read_source(
        source,
        local,
        (scan_path, &provider_path),
        &facts,
        security,
        cancel,
        &fetched.fallback,
    );
    let shared = fetched.window.map_or(0, |_| published(&content));
    let status = content.status;
    let may_shrink = content.returned_bytes == Some(0)
        || !content.unmatched.is_empty()
        || content.selected_match_count == Some(0);
    let match_not_found = settle_status(&mut content, query, &acquired.bytes)?;
    let missed = missed_entries(&mut content, local, match_not_found);
    // A second size pass only buys room when there is more to put on this page.
    let freed = if (may_shrink || content.status != status)
        && fetched.window.is_some()
        && content
            .pagination
            .as_ref()
            .is_some_and(|page| page.has_more)
    {
        let listed = missed.as_ref().map_or(0, |missed| {
            octocode_engine::json_size::utf16_units(&json!({ "matchNotFound": missed }))
                .unwrap_or(0)
                .saturating_sub(1)
        });
        shared.saturating_sub(published(&content) + listed)
    } else {
        0
    };
    if let Some(pointer) = super::lfs::parse(&acquired.bytes) {
        content.warnings.push(super::lfs::warning(
            &pointer,
            access::owner(query),
            access::repo(query),
            &acquired.resolved_ref,
            access::path(query),
        ));
    }
    if let Some(warning) = &fetched.renamed_warning {
        content.warnings.insert(0, warning.clone());
    }
    let next = read_leads(&mut content, query, local, match_not_found, acquired);
    let result = GhGetFileContentResult {
        owner: access::owner(query).to_owned(),
        repo: access::repo(query).to_owned(),
        file: GhGetFileContentFile {
            content,
            commit_sha: acquired.resolved_ref.clone(),
            symlink_target: fetched.symlink_target.clone(),
            match_not_found: missed,
            calls: next,
        },
    };
    Ok((result, shared, freed))
}

/// The read's status: a missed selection is an empty read that says why
/// ([`no_match`]), a read with text (or of a 0-byte file) a success,
/// anything else empty. Returns
/// whether the selection missed; an offset inside a code point fails.
fn settle_status(
    content: &mut octocode_tools_shared::source_view::LocalFetchResult,
    query: &GhGetFileContentQuery,
    bytes: &[u8],
) -> Result<bool, ProviderError> {
    if content.error_code == Some(ErrorCode::InvalidPagination) {
        return Err(ProviderError::new(
            octocode_github::ProviderErrorKind::Decode,
            "offset must be on a UTF-8 code point boundary",
        ));
    }
    let match_not_found = content.selected_match_count == Some(0);
    if match_not_found {
        no_match(content, query, bytes);
    }
    if content.returned_bytes == Some(0) {
        content.source_line_ranges.clear();
    }
    if content.error.is_none() {
        content.status = if match_not_found {
            // Same as localFetch: no selected line is an empty read, which
            // keeps the recovery hint visible under the hint policy.
            ReadStatus::Empty
        } else if content.content.as_ref().is_some_and(|s| !s.is_empty()) || bytes.is_empty() {
            // A 0-byte file read whole is its whole content, not a miss.
            ReadStatus::Success
        } else {
            ReadStatus::Empty
        };
    }
    // Shared local read errors omit their path; the remote file envelope
    // requires the repository-relative identity even when processing fails.
    if content.path.is_empty() {
        content.path = access::path(query).to_owned();
    }
    Ok(match_not_found)
}

/// The entries of a list `matchString` that matched nothing while others
/// matched, as `matchNotFound`: the list replaces the shared read's warning
/// that spelled them in prose (recomputed here, so only that warning goes),
/// and a source holding masked secret values keeps the one warning that
/// they were never searched. A read no entry matched (`total`) states that
/// by its status alone.
fn missed_entries(
    content: &mut octocode_tools_shared::source_view::LocalFetchResult,
    local: &LocalFetchQuery,
    total: bool,
) -> Option<Vec<String>> {
    let unmatched = std::mem::take(&mut content.unmatched);
    if total || unmatched.is_empty() {
        return None;
    }
    let masked = content.masked_spans.unwrap_or(0);
    if let Some(prose) =
        octocode_tools_shared::source_view::extraction::unmatched_warning(local, &unmatched, masked)
        && let Some(at) = content
            .warnings
            .iter()
            .position(|warning| *warning == prose)
    {
        content.warnings.remove(at);
        content
            .warnings
            .extend(masked_coverage(content.masked_spans));
    }
    Some(unmatched)
}

/// The read's leads: its own pages as GitHub reads at the read commit, a
/// missed match's search of the repository (unless the file itself can
/// still answer), and the last-window repair of ranges past the file end.
fn read_leads(
    content: &mut octocode_tools_shared::source_view::LocalFetchResult,
    query: &GhGetFileContentQuery,
    local: &LocalFetchQuery,
    match_not_found: bool,
    acquired: &octocode_github::ContentResponse,
) -> Option<Value> {
    let mut next = rewrite_continuations(content, query, &acquired.resolved_ref);
    // A miss this file can still answer (hits outside the ranges, the
    // declared name alone, or ignoring case) leads to that read, not back to
    // a repository search. The file's outline the shared miss offers answers
    // nothing by itself: it leads, and the repository's leads follow it.
    let outline = |call: &Value| call.pointer("/input/queries/0/view") == Some(&json!("symbols"));
    let shared_read = next.as_ref().and_then(|calls| calls.get("read"));
    let outlined = shared_read.is_some_and(outline);
    let answered_here = shared_read.is_some_and(|read| !outline(read))
        || next
            .as_ref()
            .is_some_and(|calls| calls.get("ignoreCase").is_some());
    let misses = if match_not_found && !answered_here {
        empty_match_leads(query, local, !outlined)
    } else {
        Vec::new()
    };
    // A miss the file cannot answer states its absence in `status`, and its
    // leads in `related[]` order: no hint restates
    // them. Only masked secret values bound the absence: a warning says
    // they were never searched.
    if match_not_found && !answered_here {
        content.hints.clear();
        content
            .warnings
            .extend(masked_coverage(content.masked_spans));
    }
    if !misses.is_empty()
        && let Some(calls) = next.get_or_insert_with(|| json!({})).as_object_mut()
    {
        for (name, lead) in misses {
            calls.insert(name.into(), lead);
        }
    }
    if content.error.is_some()
        && let Some(lead) = last_window_repair(
            query,
            local,
            &octocode_engine::text::decode(&acquired.bytes).text,
            &acquired.resolved_ref,
        )
        && let Some(calls) = next.get_or_insert_with(|| json!({})).as_object_mut()
    {
        calls.insert("repair".into(), lead);
    }
    next
}

/// What bounds a miss's absence claim: the `masked` secret values of the
/// file, which no search reads; `None` when it holds none.
pub(super) fn masked_coverage(masked: Option<usize>) -> Option<String> {
    masked.filter(|masked| *masked > 0).map(|masked| {
        format!(
            "No line of the searched text holds it; {}.",
            octocode_tools_shared::source_view::masked_unsearched(masked)
        )
    })
}

/// A selection with no hit in the file is an empty read that says why: the
/// shared read's facts (redaction, the lines a case-insensitive read, a read
/// without `ranges` or a read of a misremembered head's name would select)
/// and the file's size (`totalLines`: it exists), with no `content` and no
/// zero counters: the `empty` status states the absence.
fn no_match(
    content: &mut octocode_tools_shared::source_view::LocalFetchResult,
    query: &GhGetFileContentQuery,
    bytes: &[u8],
) {
    content.path = access::path(query).to_owned();
    // The `empty` status states the absence: no text, no zero count.
    content.content = None;
    content.selected_match_count = None;
    content.matched_lines.clear();
    content.match_ranges.clear();
    content.start_line = None;
    content.end_line = None;

    content.total_lines = Some(octocode_engine::text::decode(bytes).text.lines().count());
    content.returned_bytes = None;
    content.returned_lines = None;
    content.pagination = None;
    content.source_line_ranges.clear();
}
