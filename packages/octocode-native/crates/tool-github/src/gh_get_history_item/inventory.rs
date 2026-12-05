//! Changed-file inventory: compact rows, directory summaries, the review
//! pick, and the pull-request file page.
use super::axis::Axis;
use super::filter::*;
use super::patch::page::{shape_patch_page, shape_patch_page_reserving};
use super::text::needle;
use super::util::{str_at, string, usize_at};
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
    WITHHELD, has_patch_text, missing_patch_reason, source_readable_without_patch,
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
    if is_omitted(file) {
        return status.to_owned();
    }
    format!(
        "{status} +{} -{}",
        usize_at(file, "/additions"),
        usize_at(file, "/deletions")
    )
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

/// One compact inventory row: `M +3 -1 [!reason ]name[ <- full/old/path]`.
pub(super) fn inventory_row(file: &Value, name: &str) -> String {
    let mut row = change_counts(file);
    if let Some(reason) = str_at(file, "/patchUnavailable") {
        row.push_str(" !");
        row.push_str(reason);
    }
    row.push(' ');
    row.push_str(name);
    if let Some(previous) = str_at(file, "/previousFilename") {
        row.push_str(" <- ");
        row.push_str(previous);
    }
    row
}

/// Compact a patch-free page of provider files, for a pull request, a
/// commit, a comparison and a PR commit alike: files of one directory share
/// a `{"dir/": [rows]}` group (see [`group_by_directory`]); every other file
/// is a full-path row. A file GitHub sent without a patch says why
/// (`A +0 -0 !binary logo.png`), so its zero counts never read as an empty
/// change.
pub(super) fn compact_inventory(files: &[Value]) -> Vec<Value> {
    let rows = files.iter().map(metadata_row).collect::<Vec<_>>();
    group_by_directory(&rows, inventory_row)
}

/// The private key of a metadata row's hunk headers ([`hunk_inventory`]).
const HUNKS: &str = "hunks";

/// [`compact_inventory`] for a `hunks` read: each row's later lines are its
/// patch's hunk headers (`@@ -a,b +c,d @@ context`), in patch order, so a
/// reader picks the patch to read without reading every patch. A file GitHub
/// sent without a patch keeps its one line and says why.
pub(super) fn hunk_inventory(files: &[Value]) -> Vec<Value> {
    let rows = files
        .iter()
        .map(|file| {
            let mut row = metadata_row(file);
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
    group_by_directory(&rows, |row, name| {
        let mut text = inventory_row(row, name);
        for header in row[HUNKS].as_array().into_iter().flatten() {
            text.push('\n');
            text.push_str(header.as_str().unwrap_or_default());
        }
        text
    })
}

/// The inventory of a patch-free file page `query` reads: with each file's
/// hunk headers when it asked for `hunks` ([`hunk_inventory`]).
pub(super) fn file_inventory(files: &[Value], query: &HistoryItemRequest) -> Vec<Value> {
    if query
        .sections()
        .has(crate::gh_get_history_item::sections::Section::Hunks)
    {
        hunk_inventory(files)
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
pub(super) fn summary_row(file: &Value, name: &str) -> String {
    let mut row = change_counts(file);
    match str_at(file, "/patch") {
        Some(patch) => {
            let hunks = patch.lines().filter(|line| line.starts_with("@@")).count();
            let unit = if hunks == 1 { "hunk" } else { "hunks" };
            row.push_str(&format!(" {hunks} {unit}"));
        }
        None => {
            if file.get("sha").is_some()
                && let Some(reason) = missing_patch_reason(file)
            {
                row.push_str(" !");
                row.push_str(reason);
            }
        }
    }
    row.push(' ');
    row.push_str(name);
    if let Some(previous) = str_at(file, "/previous_filename") {
        row.push_str(" <- ");
        row.push_str(previous);
    }
    row
}

/// Group a page's rows by directory: a directory with two or more files
/// becomes one `{"dir/": [rows]}` group, where it first appears, whose rows
/// name files relative to it and keep provider order; every other file is a
/// full-path row, in provider order.
pub(super) fn group_by_directory(
    files: &[Value],
    render: fn(&Value, &str) -> String,
) -> Vec<Value> {
    let dir_of = |file: &Value| {
        str_at(file, "/filename")
            .unwrap_or("")
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir)
            .to_owned()
    };
    let dirs: Vec<String> = files.iter().map(dir_of).collect();
    let mut grouped = std::collections::HashMap::<&str, usize>::new();
    for dir in dirs.iter().filter(|dir| !dir.is_empty()) {
        *grouped.entry(dir.as_str()).or_default() += 1;
    }
    let mut emitted = std::collections::HashSet::<&str>::new();
    let mut out = Vec::new();
    for (file, dir) in files.iter().zip(&dirs) {
        let path = str_at(file, "/filename").unwrap_or("");
        if grouped.get(dir.as_str()).is_none_or(|count| *count < 2) {
            out.push(json!(render(file, path)));
        } else if emitted.insert(dir.as_str()) {
            let rows = files
                .iter()
                .zip(&dirs)
                .filter(|(_, other)| *other == dir)
                .map(|(member, _)| {
                    let name = str_at(member, "/filename").unwrap_or("");
                    json!(render(member, name.get(dir.len() + 1..).unwrap_or(name)))
                })
                .collect::<Vec<_>>();
            let mut group = Map::new();
            group.insert(format!("{dir}/"), Value::Array(rows));
            out.push(Value::Object(group));
        }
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
        let rows = file_inventory(&slice, query);
        if !rows.is_empty() {
            row["files"] = Value::Array(rows);
        }
        pagination.insert(Axis::Files.key().into(), page);
        return ShapedFiles {
            review,
            shown: None,
            unsearched,
            leads_unsearched,
            match_dropped,
            clipped: Vec::new(),
        };
    }
    // A patch read that does not fit one response lists its page's files
    // first (status, change counts, hunks), then the patches in file order.
    let summary = gh_get_history_item_query::char_offset(query)
        .is_none()
        .then(|| group_by_directory(&slice, summary_row));
    // The summary rides the first window of a page whose patches do not
    // all fit it: its chars come out of that window, so the row (summary
    // plus patches) still fits one response page and never splits into a
    // part without patch rows. A page whose patches fit shows them alone.
    let summary_chars = summary
        .as_ref()
        .filter(|summary| !summary.is_empty())
        .map_or(0, |value| {
            octocode_engine::json_size::utf16_units(value).unwrap_or(0)
        });
    let patches = if summary_chars == 0 {
        shape_patch_page(slice, query)
    } else {
        let whole = shape_patch_page(slice.clone(), query);
        if whole.cursor.is_none() {
            whole
        } else {
            shape_patch_page_reserving(slice, query, summary_chars)
        }
    };
    let patches = patches.compact();
    let mut shaped = patches.rows;
    // Beside the summary, a file row states its patch only: the summary row
    // for its path already holds its change (status letter and counts).
    if patches.cursor.is_some() && summary.as_ref().is_some_and(|summary| !summary.is_empty()) {
        for file in &mut shaped {
            if let Some(file) = file.as_object_mut() {
                file.remove("change");
            }
        }
    }
    let shown = shaped
        .iter()
        .filter_map(|file| str_at(file, "/path").map(str::to_owned))
        .collect();
    if let Some(summary) = summary
        && patches.cursor.is_some()
        && !summary.is_empty()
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
        shown: Some(shown),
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
    let rest = std::mem::take(fields);
    fields.insert(
        "path".into(),
        rest.get("filename").cloned().unwrap_or_default(),
    );
    if let Some(change) = change {
        fields.insert("change".into(), Value::String(change));
    }
    for (key, value) in rest {
        match key.as_str() {
            "filename" | "status" | "additions" | "deletions" => {}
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
    json!({"filename":str_at(file,"/filename").unwrap_or(""),"status":string(file.get("status")),"additions":usize_at(file,"/additions"),"deletions":usize_at(file,"/deletions"),"previousFilename":file.get("previous_filename")})
}
