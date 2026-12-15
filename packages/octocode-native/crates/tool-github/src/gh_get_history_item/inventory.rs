//! Changed-file inventory: compact rows, directory summaries, the review
//! pick, and the pull-request file page.
use super::axis::Axis;
use super::filter::*;
use super::patch::page::{shape_patch_page, shape_patch_page_reserving};
use super::text::needle;
use super::util::{str_at, string};
use super::window::{WindowState, auto_page, patch_room};
use super::{DEFAULT_PAGE_SIZE, HistoryItemRequest};
use crate::gh_get_history_item::gh_get_history_item_query;
use octocode_github::MAX_PER_PAGE;
use octocode_runtime_base::response::result::remove_nulls;
use serde_json::{Map, Value, json};

mod missing_patch;
mod review;
mod shaped;

use missing_patch::inventory_patch_flag;
pub(super) use missing_patch::{
    WITHHELD, has_patch_text, missing_patch_reason, patch_gap, source_readable_without_patch,
};
pub(super) use review::review_selection;
pub(super) use shaped::ShapedFiles;

/// Largest patch-free inventory page allowed by private `pageSize` state:
/// the contract's bound, else none.
pub(super) fn max_inventory_page() -> usize {
    octocode_runtime_base::contracts::query_schema_max(
        octocode_runtime_base::id::ToolId::GhGetHistoryItem,
        Some("pullRequest"),
        "pageSize",
    )
    .unwrap_or(usize::MAX)
}

/// Rendered chars budgeted per compact inventory row when sizing the default
/// inventory page to the automatic response page.
pub(super) const INVENTORY_ROW_CHARS: usize = 60;

/// Changed files per page. A patch-free inventory defaults to as many compact
/// rows as fit one automatic response page (100–1000); a page carrying
/// patches defaults to one provider batch.
pub(super) fn file_page_size(query: &HistoryItemRequest, patches: bool) -> usize {
    match (gh_get_history_item_query::page_size(query), patches) {
        // A literal search returns every hit file of the PR on one page:
        // hits are bounded by matches (and the patch window), not by files.
        (None, true) if gh_get_history_item_query::match_strings(query).is_some() => {
            super::window::MAX_FILE_BATCHES * MAX_PER_PAGE
        }
        // Patches pack into one char window whatever the page size, so a
        // patch read lists a whole provider batch: one continuation stream
        // walks every patch of a PR of up to that many files.
        (None, true) => MAX_PER_PAGE,
        (Some(_), true) => gh_get_history_item_query::collection_page_size(query),
        (Some(size), false) => size.clamp(1, max_inventory_page()),
        (None, false) => budget_inventory_page(query),
    }
}

/// The fresh patch-free inventory page, before a cursor saves `pageSize`: as many
/// compact rows as fit this row's share of the response page (100–1000).
fn budget_inventory_page(query: &HistoryItemRequest) -> usize {
    (auto_page(query.auto_page_chars) / INVENTORY_ROW_CHARS)
        .clamp(MAX_PER_PAGE, max_inventory_page())
        .max(DEFAULT_PAGE_SIZE)
}

/// The file page size a file-page continuation must carry: the budget-sized
/// inventory page before `pageSize` has been saved. That size follows the
/// row's share of the response budget (batch size, `responseChars`), so a
/// continuation that left it out would re-cut the file list on another grid
/// and skip or repeat files. Every other file page size is already saved or
/// a fixed batch, which the continuation reproduces as is.
pub(super) fn pinned_file_page_size(query: &HistoryItemRequest, patches: bool) -> Option<usize> {
    (gh_get_history_item_query::page_size(query).is_none() && !patches)
        .then(|| budget_inventory_page(query))
}

/// GitHub file status as one inventory letter (git's diff letters; T is
/// GitHub's `changed`, U its `unchanged`).
pub(super) fn status_code(status: &str) -> &str {
    match status {
        "added" => "A",
        "removed" => "D",
        "modified" => "M",
        "renamed" => "R",
        "copied" => "C",
        "changed" => "T",
        "unchanged" => "U",
        other => other,
    }
}

/// A file row's status letter and change counts: `M +3 -1`. A file GitHub
/// sent with neither patch nor counts (`omitted`) shows its letter only:
/// its 0/0 is not evidence.
pub(super) fn change_counts(file: &Value) -> String {
    let status = status_code(str_at(file, "/status").unwrap_or(""));
    if is_omitted(file) || str_at(file, "/patchUnavailable") == Some(missing_patch::UNVERIFIED) {
        return status.to_owned();
    }
    match (
        file.get("additions").and_then(Value::as_u64),
        file.get("deletions").and_then(Value::as_u64),
    ) {
        (Some(added), Some(deleted)) => format!("{status} +{added} -{deleted}"),
        (Some(added), None) => format!("{status} +{added}"),
        (None, Some(deleted)) => format!("{status} -{deleted}"),
        _ => status.to_owned(),
    }
}

/// A file GitHub sent with neither patch nor line counts: a shaped row
/// flagged `patchUnavailable: "omitted"`, or such a REST provider entry
/// (GraphQL file nodes never carry a patch).
fn is_omitted(file: &Value) -> bool {
    str_at(file, "/patchUnavailable") == Some("omitted")
        || (!has_patch_text(file)
            && file.get("sha").and_then(Value::as_str).is_some()
            && missing_patch_reason(file) == Some("omitted"))
}

/// Decide on the full path and its basename so grouping cannot change
/// whether a file needs a structured row. A path can otherwise look like a
/// rename, a hunk header or a missing-patch marker.
fn ambiguous_path(path: &str) -> bool {
    let reserved = |name: &str| {
        let Some((first, rest)) = name.split_once(' ') else {
            return false;
        };
        matches!(first, "!binary" | "!omitted" | "!tooLarge" | "!withheld")
            || (first.parse::<usize>().is_ok()
                && (rest.starts_with("hunk ") || rest.starts_with("hunks ")))
    };
    path.contains("<-")
        || path.contains(['\r', '\n'])
        || reserved(path)
        || path
            .rsplit_once('/')
            .is_some_and(|(_, name)| reserved(name))
}

/// Inventory, hunks and summaries use the same spelling of names and
/// change facts. Only an unrepresentable row needs named fields.
fn render_row(
    file: &Value,
    name: &str,
    previous: Option<&str>,
    reason: Option<&str>,
    hunk_count: Option<usize>,
    headers: Option<&Value>,
) -> Value {
    let mut change = if reason == Some(missing_patch::UNVERIFIED) {
        status_code(str_at(file, "/status").unwrap_or("")).to_owned()
    } else {
        change_counts(file)
    };
    if ambiguous_path(str_at(file, "/filename").unwrap_or(name))
        || previous.is_some_and(ambiguous_path)
    {
        let mut row = json!({"path":name, "change":change});
        if let Some(old) = previous {
            row["previousPath"] = json!(old);
        }
        if let Some(reason) = reason {
            row["patchUnavailable"] = json!(reason);
        }
        if let Some(count) = hunk_count {
            row["hunkCount"] = json!(count);
        }
        if let Some(headers) = headers {
            row[HUNKS] = headers.clone();
        }
        return row;
    }
    if let Some(count) = hunk_count {
        let unit = if count == 1 { "hunk" } else { "hunks" };
        change.push_str(&format!(" {count} {unit}"));
    }
    if let Some(reason) = reason {
        change.push_str(" !");
        change.push_str(reason);
    }
    change.push(' ');
    change.push_str(name);
    if let Some(old) = previous {
        change.push_str(" <- ");
        change.push_str(old);
    }
    for header in headers.and_then(Value::as_array).into_iter().flatten() {
        change.push('\n');
        change.push_str(header.as_str().unwrap_or_default());
    }
    Value::String(change)
}

fn inventory_row(file: &Value, name: &str) -> Value {
    render_row(
        file,
        name,
        str_at(file, "/previousFilename"),
        str_at(file, "/patchUnavailable"),
        None,
        file.get(HUNKS),
    )
}

/// Compact a patch-free page of provider files, for a pull request, a
/// commit, a comparison and a PR commit alike: files of one directory may share
/// a `{"dir/": [rows]}` group (see [`group_by_directory`]); every other file
/// is a full-path row. A file GitHub sent without a patch says why
/// (`A +0 -0 !binary logo.png`), so its zero counts never read as an empty
/// change.
pub(super) fn compact_inventory(files: &[Value]) -> Vec<Value> {
    let rows = files.iter().map(metadata_row).collect::<Vec<_>>();
    group_by_directory(&rows, inventory_row)
}

/// The key of a metadata row's hunk headers ([`hunk_inventory`]).
const HUNKS: &str = "hunks";

/// [`compact_inventory`] for a `hunks` read: each row's later lines are its
/// patch's hunk headers (`@@ -a,b +c,d @@ context`), in patch order, so a
/// reader picks the patch to read without reading every patch. A file GitHub
/// sent without a patch keeps its one line and says why.
pub(super) fn hunk_inventory(files: &[Value]) -> (Vec<Value>, bool) {
    let mut partial = false;
    let rows = files
        .iter()
        .map(|file| {
            let mut row = metadata_row(file);
            if let Some(reason) = patch_gap(file) {
                row["patchUnavailable"] = json!(reason);
            }
            partial |= str_at(&row, "/patchUnavailable").is_some_and(|r| r != WITHHELD);
            let headers = str_at(file, "/patch")
                .into_iter()
                .flat_map(str::lines)
                .filter(|line| line.starts_with("@@"))
                .collect::<Vec<_>>();
            if !headers.is_empty() {
                row[HUNKS] = json!(headers);
            }
            row
        })
        .collect::<Vec<_>>();
    (group_by_directory(&rows, inventory_row), partial)
}

/// The inventory of a patch-free file page `query` reads: with each file's
/// hunk headers when it asked for `hunks` ([`hunk_inventory`]).
pub(super) fn file_inventory(
    out: &mut Value,
    files: &[Value],
    query: &HistoryItemRequest,
) -> Vec<Value> {
    if query
        .sections()
        .has(crate::gh_get_history_item::sections::Section::Hunks)
    {
        let (rows, partial) = hunk_inventory(files);
        if partial {
            octocode_runtime_base::response::paging::mark_partial(
                out,
                octocode_runtime_base::response::paging::PartialReason::PatchUnavailable,
                &[],
            );
        }
        rows
    } else {
        compact_inventory(files)
    }
}

/// A provider file's metadata row (no patch), flagged when GitHub sent no
/// patch ([`inventory_patch_flag`]).
pub(super) fn metadata_row(file: &Value) -> Value {
    let mut row = file_metadata(file);
    inventory_patch_flag(&mut row, file);
    remove_nulls(&mut row);
    row
}

/// One patch-page summary row of a provider file: the inventory row with
/// the patch's hunk count after the change counts
/// (`M +3 -1 2 hunks name[ <- old/path]`), or why GitHub sent no patch
/// (`M +3 -1 !tooLarge name`).
fn summary_row(file: &Value, name: &str) -> Value {
    let count = str_at(file, "/patch")
        .map(|patch| patch.lines().filter(|line| line.starts_with("@@")).count());
    let reason = if count.is_none() && file.get("sha").is_some() {
        missing_patch_reason(file)
    } else {
        patch_gap(file)
    };
    render_row(
        file,
        name,
        str_at(file, "/previous_filename"),
        reason,
        count,
        None,
    )
}

/// Grouping replaces N occurrences of the escaped directory prefix with
/// one plus the JSON object, quotes, colon and array delimiters. The slash
/// takes one byte and the two quotes of the measured string are excluded.
fn group_fits(dir: &str, count: usize) -> bool {
    const WRAPPER: usize = r#"{"":[]}"#.len();
    let prefix = octocode_engine::json_size::bytes_or(dir, 0).saturating_sub(1);
    prefix.saturating_mul(count.saturating_sub(1)) > WRAPPER
}

/// Keep first-directory and member order, even if the full paths are
/// shorter than wrapping the same rows in a directory object.
fn group_by_directory(files: &[Value], render: fn(&Value, &str) -> Value) -> Vec<Value> {
    // Keep borrowed members in provider order. Removing the bucket when
    // its first member is visited avoids rescanning all files per group.
    let mut groups = std::collections::HashMap::<&str, Vec<&Value>>::new();
    for file in files {
        if let Some((dir, _)) = str_at(file, "/filename").and_then(|name| name.rsplit_once('/'))
            && !dir.is_empty()
        {
            groups.entry(dir).or_default().push(file);
        }
    }
    let mut out = Vec::new();
    for file in files {
        let path = str_at(file, "/filename").unwrap_or("");
        if let Some((dir, _)) = path.rsplit_once('/')
            && !dir.is_empty()
        {
            let Some(members) = groups.remove(dir) else {
                continue;
            };
            if members.len() > 1 {
                if !group_fits(dir, members.len()) {
                    out.extend(
                        members.into_iter().map(|member| {
                            render(member, str_at(member, "/filename").unwrap_or(""))
                        }),
                    );
                    continue;
                }
                let rows = members
                    .into_iter()
                    .map(|member| {
                        let name = str_at(member, "/filename").unwrap_or("");
                        render(member, name.get(dir.len() + 1..).unwrap_or(name))
                    })
                    .collect();
                let mut group = Map::new();
                group.insert(format!("{dir}/"), Value::Array(rows));
                out.push(Value::Object(group));
                continue;
            }
        }
        out.push(render(file, path));
    }
    out
}

/// Shape a pull request's changed-file page into `row`: compact inventory
/// rows without patches, one object per file with them.
pub(super) fn shape_pr_files(
    row: &mut Value,
    pagination: &mut Map<String, Value>,
    files: Vec<Value>,
    state: WindowState,
    query: &HistoryItemRequest,
    patches: bool,
    scope: Option<&FileScope>,
) -> ShapedFiles {
    let needle = needle(query);
    let FilteredPage {
        files: slice,
        page,
        kept,
        unsearched,
        dropped,
        in_scope,
        ..
    } = FileFilter {
        needle: needle.as_deref(),
        scope,
    }
    .page(files, state, query, patches);
    // A withheld credential file is listed but is no lead: the path policy
    // refuses a read of it, and it leaves the row whole.
    let leads_unsearched = unsearched
        .iter()
        .filter(|(reason, ..)| *reason != WITHHELD)
        .map(|(_, path, removed)| (path.clone(), *removed))
        .collect::<Vec<_>>();
    let unsearched = unsearched
        .into_iter()
        .map(|(reason, path, _)| format!("!{reason} {path}"))
        .collect::<Vec<_>>();
    let match_dropped = (needle.is_some()
        && !gh_get_history_item_query::later_page(query)
        && dropped > 0
        && kept > 0)
        .then_some((dropped, in_scope));
    let review = review_selection(&slice, patch_room(query));
    if !patches {
        let rows = file_inventory(row, &slice, query);
        if !rows.is_empty() {
            row["files"] = Value::Array(rows);
        }
        pagination.insert(Axis::Files.key().into(), page);
        return ShapedFiles {
            review,
            recovery: if query.sections().has(super::sections::Section::Hunks) {
                slice
            } else {
                Vec::new()
            },
            unsearched,
            leads_unsearched,
            match_dropped,
            clipped: Vec::new(),
        };
    }
    // A patch read that does not fit one response lists its page's files
    // first (status, change counts, hunks), then the patches in file order.
    // Avoid scanning every hunk to build a discarded summary on a
    // complete response. Drop the tentative window before repacking it.
    let mut patches = shape_patch_page(&slice, query);
    let summary = (patches.cursor.is_some()
        && gh_get_history_item_query::char_offset(query).is_none())
    .then(|| group_by_directory(&slice, summary_row))
    .filter(|rows| !rows.is_empty());
    if let Some(summary) = &summary
        && let Some(reserve) = octocode_engine::json_size::utf16_units(summary)
        && reserve > 0
    {
        drop(patches);
        patches = shape_patch_page_reserving(&slice, query, reserve);
    }
    let patches = patches.compact();
    let mut shaped = patches.rows;
    // Beside the summary, a file row states its patch only: the summary row
    // for its path already holds its change (status letter and counts).
    if patches.cursor.is_some() && summary.is_some() {
        for file in &mut shaped {
            if let Some(file) = file.as_object_mut() {
                file.remove("change");
            }
        }
    }
    // Retain a provider file only when this window first reports a gap.
    // A file starting on a later window still needs its own source reads.
    let gaps: std::collections::HashSet<_> = shaped
        .iter()
        .filter(|file| file.get("patchUnavailable").is_some())
        .filter_map(|file| str_at(file, "/path"))
        .collect();
    let recovery = slice
        .into_iter()
        .filter(|file| str_at(file, "/filename").is_some_and(|path| gaps.contains(path)))
        .collect();
    if let Some(summary) = summary
        && patches.cursor.is_some()
    {
        row["fileSummary"] = Value::Array(summary);
    }
    if !shaped.is_empty() {
        row["files"] = Value::Array(shaped);
    }
    // One continuation covers the page's patch stream: the same file page
    // at the stream cursor, the window over the page's patch stream. The
    // window is stated whenever it is not the whole stream, so a file row
    // never repeats it.
    let windowed = patches.cursor.is_some()
        || gh_get_history_item_query::char_offset(query).is_some_and(|offset| offset > 0);
    if windowed {
        pagination.insert(Axis::Patches.key().into(), patches.stream.to_value());
    }
    pagination.insert(Axis::Files.key().into(), page);
    ShapedFiles {
        review,
        recovery,
        unsearched,
        leads_unsearched,
        match_dropped,
        clipped: patches.clipped,
    }
}

/// One patch-row header: `path` (renamed from `filename`), then the file's
/// status letter and line counts as one `change` value, spelled as its
/// inventory row spells them (`M +3 -1`; [`change_counts`]), and
/// `previousPath` for a rename. `path` names the file on every page of its
/// patch; the rest is evidence the page that starts the patch carries once,
/// so a later page of it (`patchPagination.offset` past 0) has `path` alone.
/// An `omitted` file's 0/0 is not evidence: its letter only.
pub(super) fn compact_file_header(row: &mut Value) {
    let continued = row
        .get("patchPagination")
        .and_then(|span| span.get("offset"))
        .and_then(Value::as_u64)
        .is_some_and(|offset| offset > 0);
    let change = (!continued && str_at(row, "/status").is_some_and(|status| !status.is_empty()))
        .then(|| change_counts(row));
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    let mut rest = std::mem::take(fields);
    fields.insert(
        "path".into(),
        rest.shift_remove("filename").unwrap_or_default(),
    );
    if let Some(change) = change {
        fields.insert("change".into(), Value::String(change));
    }
    for (key, value) in rest {
        match key.as_str() {
            "status" | "additions" | "deletions" => {}
            "previousFilename" if continued => {}
            "previousFilename" => {
                fields.insert("previousPath".into(), value);
            }
            _ => {
                fields.insert(key, value);
            }
        }
    }
}

pub(super) fn file_metadata(file: &Value) -> Value {
    json!({"filename":str_at(file,"/filename").unwrap_or(""),"status":string(file.get("status")),"additions":file.get("additions").and_then(Value::as_u64),"deletions":file.get("deletions").and_then(Value::as_u64),"previousFilename":file.get("previous_filename")})
}

#[cfg(test)]
mod grouping_tests {
    use super::*;

    #[test]
    fn interleaved_files_keep_the_first_directory_position_and_member_order() {
        let files = [
            "foo/深/a.rs",
            "other.rs",
            "bar/x.rs",
            "fn/z.rs",
            "bar/y.rs",
            "foo/深/b.rs",
        ]
        .map(|path| json!({"filename":path}));
        let grouped = group_by_directory(&files, |_, name| Value::String(name.to_owned()));
        assert_eq!(
            Value::Array(grouped),
            json!([
                {"foo/深/":["a.rs","b.rs"]},"other.rs","bar/x.rs","bar/y.rs","fn/z.rs"
            ])
        );
    }

    #[test]
    fn ambiguous_inventory_names_round_trip_in_all_views() {
        for (name, old) in [
            ("a <- b", "c"),
            ("a", "b <- c"),
            ("a\n@@ -1 +1 @@", "c"),
            ("a", "b\rc"),
            ("!binary x", "c"),
        ] {
            let file = json!({"filename": name, "previous_filename": old, "status":"renamed",
                "additions":1,"deletions":1,"patch":"@@ -2 +2 @@\n-old\n+new"});
            let files = std::slice::from_ref(&file);
            let rows = compact_inventory(files);
            let (hunks, _) = hunk_inventory(files);
            let summary = group_by_directory(files, summary_row);
            for view in [&rows, &hunks, &summary] {
                assert_eq!(view[0]["path"], name, "{view:?}");
                assert_eq!(view[0]["previousPath"], old);
                assert_eq!(view[0]["change"], "R +1 -1");
            }
            assert_eq!(hunks[0]["hunks"], json!(["@@ -2 +2 @@"]));
            assert_eq!(summary[0]["hunkCount"], 1);
        }
        let files = [
            json!({"filename":"long-directory/a <- b", "previous_filename":"old/c",
                "sha":"1", "status":"renamed", "additions":1, "deletions":0}),
            json!({"filename":"long-directory/normal", "status":"modified","additions":1,"deletions":0}),
        ];
        for view in [
            compact_inventory(&files),
            hunk_inventory(&files).0,
            group_by_directory(&files, summary_row),
        ] {
            let rows = &view[0]["long-directory/"];
            assert_eq!(rows[0]["path"], "a <- b");
            assert_eq!(rows[0]["previousPath"], "old/c");
            assert_eq!(rows[0]["patchUnavailable"], "tooLarge");
            assert_eq!(rows[1], "M +1 -0 normal");
        }
    }

    #[test]
    fn directory_layout_uses_the_smaller_escaped_json() {
        for dir in ["a", "src", "middle", "a\"b\"c", "深深深", "long-directory"] {
            let files = ["x","y"].map(|name| json!({"filename":format!("{dir}/{name}"), "status":"modified", "additions":1,"deletions":0}));
            let flat = json!([format!("M +1 -0 {dir}/x"), format!("M +1 -0 {dir}/y")]);
            let grouped = json!([{(format!("{dir}/")): ["M +1 -0 x", "M +1 -0 y"]}]);
            let actual = Value::Array(compact_inventory(&files));
            let bytes = |v: &Value| v.to_string().len();
            assert_eq!(
                bytes(&actual),
                bytes(&flat).min(bytes(&grouped)),
                "{actual}"
            );
            assert!(actual == grouped || actual == flat);
        }
    }
}
