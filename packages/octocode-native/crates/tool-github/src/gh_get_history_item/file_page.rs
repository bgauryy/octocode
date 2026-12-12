//! The changed-file page a commit and a comparison share: its rows, patch
//! windows, unsearched files, scope warnings and leads.
//! `operation: "commit"` and `operation: "compare"`: commit metadata or a
//! ref comparison, each with one page of changed files.
use super::HistoryItemRequest;
use super::axis::Axis;
use super::filter::{FileScope, FilteredPage};
use super::patch_hop::DiffCursors;
use super::pr_menu::{ChangeSides, change_reads, without_match_string};
use super::util::str_at;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_shared::ensure_calls;
use octocode_contract_types::GhGetHistoryItemQuery;
use octocode_runtime_base::response::pages::SpanFacts;
use octocode_runtime_base::response::paging::push_warnings;
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::response::result::wire_query;
use serde_json::{Value, json};

/// What a commit's or comparison's file page leaves for its continuations
/// and leads.
pub(super) struct FilePage {
    pub(super) cursors: DiffCursors,
    /// The whole-source reads, at both sides of the diff, of the page's
    /// files GitHub sent without a patch.
    pub(super) side_reads: Vec<Lead>,
    /// `withoutMatchString`: the same read without the literal, when a
    /// `matchString` hit none of the listed files it could search.
    pub(super) without_match: Option<Lead>,
}

/// The two commits a commit's or comparison's numbered diff reads at: the
/// commit (or comparison head) for ` `/`+` lines, its first parent (or the
/// merge base) for `-` lines.
#[derive(Clone, Copy)]
pub(super) struct DiffSides<'a> {
    pub(super) new: Option<&'a str>,
    pub(super) old: Option<&'a str>,
}

/// One page of changed files on `out` (`files`, `sectionPagination.files`, and the
/// page's warnings), for a commit and a comparison alike. Without the
/// patches section the page lists paths and line stats (no patches) so the
/// agent can pick files before paying for diffs. A `matchString` that hit
/// none of the listed files it could search is an empty answer, never a bare
/// `files: []`: the row says so, and `same_read` (the read that paged here)
/// without the literal is its recovery.
pub(super) fn shape_file_page(
    out: &mut Value,
    filtered: FilteredPage,
    query: &HistoryItemRequest,
    sides: DiffSides<'_>,
    same_read: impl FnOnce() -> Value,
) -> FilePage {
    let FilteredPage {
        files,
        mut page,
        kept,
        unsearched,
        dropped,
        in_scope,
        loaded,
    } = filtered;
    let patches = query.include_diff();
    // A file page's first patch window reads the source of each file it
    // shows without a patch at both sides of the diff (the filter keeps more
    // files than one window packs); the filter's facts are stated once, on
    // the first page.
    let first_window =
        gh_get_history_item_query::char_offset(query).is_none_or(|offset| offset == 0);
    let side_files = (patches && first_window).then(|| files.clone());
    let (rows, patch_window) = file_rows(files, query);
    let side_reads = side_files.map_or_else(Vec::new, |files| {
        let shown = |file: &Value| {
            let name = file.get("filename").and_then(Value::as_str);
            rows.as_array()
                .into_iter()
                .flatten()
                .any(|row| row.get("path").and_then(Value::as_str) == name)
        };
        change_reads(
            gh_get_history_item_query::owner(query),
            gh_get_history_item_query::repo(query),
            &files,
            &ChangeSides {
                new_ref: sides.new,
                old_ref: sides.old,
            },
            shown,
        )
    });
    // Files it could not search may hold the literal: no empty answer then.
    let match_removed_all =
        super::text::needle(query).is_some() && in_scope > 0 && unsearched.is_empty() && kept == 0;
    let cursors =
        DiffCursors::of_file_page(&mut page, patch_window.and_then(SpanFacts::next_offset));
    out["files"] = rows;
    if let Some(window) = patch_window {
        out["sectionPagination"][Axis::Patches.key()] = window.to_value();
    }
    super::window::lift_page_limits(out, &mut page);
    out["sectionPagination"][Axis::Files.key()] = page;
    let mut without_match = None;
    if first_page(query) {
        if let Some(filters) = scope_filters(
            !gh_get_history_item_query::include_patterns(query).is_empty(),
            !gh_get_history_item_query::file_status(query).is_empty(),
        ) && in_scope > 0
            && in_scope < loaded
        {
            push_warnings(
                out,
                [super::filter::scope_kept_warning(filters, in_scope, loaded)],
            );
        }
        if match_removed_all && gh_get_history_item_query::match_strings(query).is_some() {
            push_warnings(out, [super::filter::match_removed_all_warning(in_scope)]);
            out["status"] = json!("empty");
            // A literal alone resolved the sections to patches: without it,
            // the read lists the files.
            let mut same = same_read();
            if !gh_get_history_item_query::has_sections(query) {
                same["sections"] = json!(["files"]);
            }
            without_match = Some(("withoutMatchString".to_owned(), without_match_string(same)));
        } else if dropped > 0 {
            push_warnings(
                out,
                [super::filter::match_dropped_warning(
                    dropped,
                    in_scope,
                    "changed files",
                    "patch line",
                )],
            );
        }
        mark_unsearched(out, query, &unsearched, (sides.new, sides.old));
    }
    FilePage {
        cursors,
        side_reads,
        without_match,
    }
}

/// The rows of a filtered file page and their complete patch-stream facts:
/// without patches the pull-request inventory
/// (`M +3 -1 path`, grouped by directory); with patches, one row per file,
/// each narrowed to its `matchString` hits.
fn file_rows(files: Vec<Value>, query: &HistoryItemRequest) -> (Value, Option<SpanFacts>) {
    if !query.include_diff() {
        return (
            Value::Array(super::inventory::file_inventory(&files, query)),
            None,
        );
    }
    let page = super::patch::page::shape_patch_page(files, query).compact();
    let rows = Value::Array(page.rows);
    (rows, Some(page.stream))
}

/// The literal a read filters changed files by: its `matchString`, searched
/// in each file's patch whether the page shows patches or lists the files,
/// as on a pull request. A file with no hit is dropped and counted; one with
/// no patch to search is listed as unsearched.
pub(super) fn patch_needle(
    query: &HistoryItemRequest,
) -> Option<std::sync::Arc<super::matcher::Matcher>> {
    super::text::needle(query)
}

/// List the files a `matchString` could not search (`!reason path`, as on
/// a pull request), mark the row partial, and lead to the literal search of
/// every one's source: at `old` for a removed file, else at `new`.
fn mark_unsearched(
    out: &mut Value,
    query: &HistoryItemRequest,
    unsearched: &[(&'static str, String, bool)],
    (new, old): (Option<&str>, Option<&str>),
) {
    if unsearched.is_empty() {
        return;
    }
    out["unsearchedFiles"] = json!(
        unsearched
            .iter()
            .map(|(reason, path, _)| format!("!{reason} {path}"))
            .collect::<Vec<_>>()
    );
    // A withheld credential file is listed but is no lead and leaves the row
    // whole: the path policy refuses a read of it.
    let reads = unsearched
        .iter()
        .filter(|(reason, ..)| *reason != super::inventory::WITHHELD)
        .map(|(_, path, removed)| {
            let sha = if *removed { old } else { new };
            (path.clone(), sha.map(str::to_owned))
        })
        .collect::<Vec<_>>();
    if reads.is_empty() {
        return;
    }
    super::pr_finish::attach_unsearched_reads(out, query, &reads);
}

/// The read of one commit at its default sections.
pub(super) fn read_commit_lead(query: &HistoryItemRequest, sha: &str) -> Option<Value> {
    let read = wire_query::<GhGetHistoryItemQuery>(
        json!({"operation":"commit","owner":gh_get_history_item_query::owner(query),"repo":gh_get_history_item_query::repo(query),"ref":sha}),
    )?;
    Some(Continuation::related_query(read).build())
}

/// Put `leads` ahead of the row's other leads, in order (pages keep their
/// places: the response caps leads only).
pub(super) fn lead_first(out: &mut Value, leads: Vec<(impl Into<String>, Value)>) {
    if leads.is_empty() {
        return;
    }
    ensure_calls(out);
    if let Some(next) = out["calls"].as_object_mut() {
        for (name, lead) in leads.into_iter().rev() {
            next.shift_insert(0, name.into(), lead);
        }
    }
}

/// A named lead: its `next` key and the call.
pub(super) type Lead = (String, Value);

/// Whether the read is the comparison's first page (no later `page`, no
/// patch window past the start): where its static notices are stated.
pub(super) fn first_page(query: &HistoryItemRequest) -> bool {
    gh_get_history_item_query::page(query).unwrap_or(1) <= 1
        && gh_get_history_item_query::char_offset(query).is_none_or(|offset| offset == 0)
}

/// The filters a file scope holds, as the warnings name them; `None` when it
/// holds none.
fn scope_filters(include: bool, status: bool) -> Option<&'static str> {
    match (include, status) {
        (true, false) => Some("include"),
        (true, true) => Some("include and fileStatus"),
        (false, true) => Some("fileStatus"),
        (false, false) => None,
    }
}

/// A scope that matched none of the listed changed files, named by the
/// filters it holds: `include matched 0 of N changed files`, with up to
/// [`NEAREST_DIRS`] changed directories, closest to the scope first: most
/// leading segments shared, then the longest run of its segments held; a
/// `fileStatus` scope alone names the statuses the files hold instead.
/// `complete` says whether `files` is the whole list (else N is a floor).
pub(super) fn empty_scope_warning(
    files: &[Value],
    scope: Option<&FileScope>,
    query: &HistoryItemRequest,
    complete: bool,
) -> Option<String> {
    let scope = scope?;
    if files.is_empty() || files.iter().any(|file| scope.matches(file)) {
        return None;
    }
    let count = if complete {
        files.len().to_string()
    } else {
        format!("at least {}", files.len())
    };
    let Some(filters @ ("include" | "include and fileStatus")) =
        scope_filters(scope.paths.is_some(), !scope.status.is_empty())
    else {
        let mut statuses: Vec<&str> = Vec::new();
        for status in files
            .iter()
            .map(|file| str_at(file, "/status").unwrap_or(""))
        {
            if !statuses.contains(&status) {
                statuses.push(status);
            }
        }
        return Some(format!(
            "fileStatus matched 0 of {count} changed files; their statuses: {}.",
            statuses.join(", ")
        ));
    };
    let target = gh_get_history_item_query::include_patterns(query)
        .into_iter()
        .find_map(literal_prefix)
        .unwrap_or_default();
    let mut dirs: Vec<&str> = Vec::new();
    for file in files {
        let name = str_at(file, "/filename").unwrap_or("");
        let dir = name.rsplit_once('/').map_or("", |(dir, _)| dir);
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let shared = |dir: &str| {
        dir.split('/')
            .zip(target.split('/'))
            .take_while(|(a, b)| a == b && !a.is_empty())
            .count()
    };
    // The longest run of the scope's segments a directory holds anywhere:
    // a scope written without the repository's leading directories
    // (`click/core.py` for `src/click/core.py`) still finds `src/click/`.
    let wanted = target
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let held = |dir: &str| {
        let segments = dir.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>();
        (0..segments.len())
            .flat_map(|at| (0..wanted.len()).map(move |from| (at, from)))
            .map(|(at, from)| {
                segments[at..]
                    .iter()
                    .zip(&wanted[from..])
                    .take_while(|(a, b)| a == b)
                    .count()
            })
            .max()
            .unwrap_or(0)
    };
    // Most leading segments shared with the scope first, then the longest
    // run of its segments held deeper; GitHub's order among equals.
    let mut ranked = dirs.into_iter().enumerate().collect::<Vec<_>>();
    ranked.sort_by_key(|(index, dir)| {
        (
            std::cmp::Reverse(shared(dir)),
            std::cmp::Reverse(held(dir)),
            *index,
        )
    });
    let nearest = ranked
        .into_iter()
        .take(NEAREST_DIRS)
        .map(|(_, dir)| {
            if dir.is_empty() {
                "(root)".to_owned()
            } else {
                format!("{dir}/")
            }
        })
        .collect::<Vec<_>>();
    Some(format!(
        "{filters} matched 0 of {count} changed files; changed directories: {}.",
        nearest.join(", ")
    ))
}

/// The literal path prefix of an `include` pattern: the pattern itself
/// without glob characters, else the directory before its first glob
/// (`packages/react/**` → `packages/react/`); `None` for a bare glob and for
/// a pattern without a `/`, which names an entry at any depth.
pub(super) fn literal_prefix(pattern: &str) -> Option<String> {
    let anchored = pattern.strip_prefix('/');
    let pattern = anchored.unwrap_or(pattern);
    if anchored.is_none() && !pattern.trim_end_matches('/').contains('/') {
        return None;
    }
    let glob = pattern.find(octocode_engine::search::glob::GLOB_META);
    let prefix = match glob {
        None => pattern,
        Some(at) => pattern
            .get(..at)
            .unwrap_or_default()
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir),
    };
    let prefix = prefix.trim_start_matches("./");
    if prefix.is_empty() {
        return None;
    }
    Some(if glob.is_some() {
        format!("{prefix}/")
    } else {
        prefix.to_owned()
    })
}

/// Changed directories an empty-scope warning names at most.
const NEAREST_DIRS: usize = 5;

#[cfg(test)]
mod tests;
