use super::execute_structure;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::test_support::{
    AfterRoot, Fixture, sensitive_fixture, simple_policy, skipped_count, skipped_names,
    skipped_reasons,
};
use octocode_runtime_base::{
    execution::cancel::CancellationCheck, policy::path::PathPolicy, security::ContentSecurity,
};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

mod budget;
mod costs;
mod files;
mod fill;
mod filter_freshness;
mod first_page_memo;
mod guidance_by_row_type;
mod ignore;
mod inputs;
mod kept_counts;
mod limit;
mod lines;
mod listing;
mod missing;
mod page_cuts;
mod pages;
mod probes;
mod read_leads;
mod roles;
mod scans;
mod skip_groups;
mod skips;
mod summaries;
mod test_code;
mod time_windows;
mod tree;
mod views;
mod walk_windows;
mod window_store;
mod worktrees;

thread_local! {
    /// A test's walk window in place of the core one, so window cuts are
    /// exercised on small fixtures ([`with_window`]).
    pub(super) static WINDOW: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Runs `body` with walk windows of `window` entries.
fn with_window<T>(window: usize, body: impl FnOnce() -> T) -> T {
    WINDOW.set(Some(window));
    let out = body();
    WINDOW.set(None);
    out
}

/// Tests speak JSON rows, or a continuation's complete input (its one row);
/// the runtime owns the typed parse.
fn execute_row(
    query: Value,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancellation: &dyn CancellationCheck,
) -> Result<Value, ToolError> {
    let row = query
        .get("queries")
        .map_or(query.clone(), |rows| rows[0].clone());
    let row = octocode_runtime_base::test_support::opened(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &row,
    );
    let query: octocode_tools_shared::structure_rows::ListingRow =
        serde_json::from_value(row).expect("typed structureSearch row");
    execute_structure(&query, paths, security, cancellation, None)
}

fn run_budget(root: &std::path::Path, query: Value, budget: usize) -> Result<Value, ToolError> {
    let (paths, security) = simple_policy(root);
    let row = octocode_runtime_base::test_support::opened(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &query,
    );
    let query: octocode_tools_shared::structure_rows::ListingRow =
        serde_json::from_value(row).expect("typed row");
    execute_structure(&query, &paths, &security, &NeverCancel, Some(budget))
}

fn related<'a>(out: &'a Value, tool: &str) -> &'a Value {
    out["related"]
        .as_array()
        .and_then(|calls| calls.iter().find(|call| call["tool"] == tool))
        .unwrap_or(&Value::Null)
}

/// The calls `out` offers that start new work (kind `related`), wherever it
/// holds them. A continuation (kind `continue`) lists on in the same answer
/// and is no guidance.
fn related_calls(out: &Value) -> Vec<octocode_runtime_base::test_support::checks::Lead> {
    octocode_runtime_base::test_support::checks::leads(out)
        .into_iter()
        .filter(|lead| lead.kind == "related")
        .collect()
}

/// Guidance by row type: a listing that returns entries states no hint and
/// offers no related call; what it skipped is counted in `skippedPaths`.
fn assert_listing_guides_nothing(out: &Value) {
    assert!(!listed(out).is_empty(), "a listing with entries: {out}");
    assert!(out.get("hints").is_none(), "a listing hints: {out}");
    assert!(
        related_calls(out).is_empty(),
        "a listing offers a related call: {out}"
    );
}

/// Guidance by row type: an empty listing states at most one hint and offers
/// at most one related call. Returns the call's query, when it offers one.
fn one_recovery(out: &Value) -> Option<Value> {
    assert_eq!(out["status"], "empty", "{out}");
    let hints = out["hints"].as_array().map_or(0, Vec::len);
    let mut calls = related_calls(out);
    assert!(
        hints <= 1,
        "an empty listing states one hint at most: {out}"
    );
    assert!(
        calls.len() <= 1,
        "an empty listing offers one related call at most: {out}"
    );
    calls.pop().map(|call| call.query["queries"][0].clone())
}

/// The one call of an empty listing whose walk skipped paths: the same
/// listing with the causes it skipped by lifted. Its one sentence is the
/// shared disclosure of exactly the causes the call lifts.
fn skipped_recovery(out: &Value) -> Value {
    use octocode_tools_shared::empty_walk::Cause;
    let call = one_recovery(out).unwrap_or_else(|| panic!("a call: {out}"));
    let causes = [Cause::Ignored, Cause::Hidden, Cause::DefaultExcluded]
        .into_iter()
        .filter(|cause| {
            let (field, value) = cause.flag(octocode_runtime_base::id::ToolId::StructureSearch);
            call[field] == value
        })
        .collect::<Vec<_>>();
    let said = octocode_tools_shared::leads::skipped::unsearched(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &causes,
    )
    .unwrap_or_else(|| panic!("the call lifts a cause: {out}"));
    assert!(said.text.contains("skippedPaths"), "{}", said.text);
    assert_eq!(out["hints"], json!([said.text]), "{out}");
    assert!(out.get("warnings").is_none(), "{out}");
    assert!(out["skippedPaths"]["entries"].is_array(), "{out}");
    call
}

/// `query` with `flags` set: the listing a caller runs to lift skip causes.
fn lifting(mut query: Value, flags: Value) -> Value {
    for (field, value) in flags.as_object().expect("flags") {
        query[field.as_str()] = value.clone();
    }
    query
}

/// The `files` query of the workspace root, as a listing continuation moves it.
fn files_query() -> octocode_contract_types::StructureSearchQueryFiles {
    serde_json::from_value(json_fixture(r#"{"operation": "files", "path": "."}"#))
        .expect("a files query over the root")
}

fn paths(out: &Value) -> Vec<String> {
    listed(out)
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_owned())
        .collect()
}

/// A files row naming no `sort` ranked by path: the whole scope walked. The
/// contract default (`traversal`) stops at the limit, which the tests of
/// ranked listing windows do not exercise: they name this sort.
fn ranked(mut query: Value) -> Value {
    if let Some(row) = query.as_object_mut()
        && row.get("operation").and_then(Value::as_str) == Some("files")
        && !row.contains_key("sort")
    {
        row.insert("sort".into(), json!({"by": "path", "order": "asc"}));
    }
    query
}

fn run(root: &std::path::Path, query: Value) -> Result<Value, ToolError> {
    let (paths, security) = simple_policy(root);
    execute_row(query, &paths, &security, &NeverCancel)
}

/// Runs `start` and every page lead its pages offer (`checks::walk`: each
/// call once, each listed entry once, every page and lead within the
/// contract). Returns the raw pages in walk order.
fn walk_pages(root: &std::path::Path, start: Value) -> Vec<Value> {
    walk_pages_budget(root, start, None)
}

fn walk_pages_budget(root: &std::path::Path, start: Value, budget: Option<usize>) -> Vec<Value> {
    let mut pages = Vec::new();
    octocode_runtime_base::test_support::checks::walker::walk(
        "structureSearch",
        json!({"queries": [start]}),
        |call| {
            let input = octocode_runtime_base::test_support::opened_input(
                octocode_runtime_base::id::ToolId::StructureSearch,
                call,
            );
            let row = &input["queries"][0];
            let out = budget
                .map_or_else(
                    || run(root, row.clone()),
                    |budget| run_budget(root, row.clone(), budget),
                )
                .unwrap_or_else(|error| panic!("{row}: {error:?}"));
            let page = octocode_runtime_base::test_support::checks::Page {
                output: octocode_runtime_base::test_support::published(
                    octocode_runtime_base::id::ToolId::StructureSearch,
                    &out,
                ),
                rows: listed(&out)
                    .iter()
                    .map(|entry| entry["path"].as_str().expect("path").to_owned())
                    .collect(),
            };
            pages.push(out);
            page
        },
    );
    pages
}

/// `files` rows expanded, one object per entry: `path` (`data.path` +
/// group `dir` + name, `.` naming the directory itself; bare entries are
/// `path`'s own), `type` for directories and symlinks, and the entry's
/// `size`, `totalLines` and `modified` (as `modifiedMs`) fields.
fn listed(out: &Value) -> Vec<Value> {
    let root = out["path"].as_str().expect("path").to_owned();
    // Group dirs are workspace-relative; fixtures list the workspace
    // root itself (`.`) or a direct child of it (named like `root`).
    let join = |dir: &str| {
        if dir.is_empty() || dir == "." {
            root.clone()
        } else if dir == root || dir.starts_with(&format!("{root}/")) {
            dir.to_owned()
        } else {
            format!("{root}/{dir}")
        }
    };
    // The time every entry shares, stated once by the row.
    let shared = out["modifiedAt"]
        .as_str()
        .and_then(octocode_runtime_base::civil_date::rfc3339_millis);
    let rows: Vec<Value> = out["files"]
        .as_array()
        .unwrap_or_else(|| panic!("files groups: {out}"))
        .iter()
        .flat_map(|group| match group.as_str() {
            // A flat entry is its own row path (workspace-relative); under
            // the workspace root this helper spells paths `./name`, as it
            // does for the root's group.
            Some(entry) => vec![listed_entry(if root == "." { "." } else { "" }, entry)],
            None => {
                let dir = join(group["dir"].as_str().expect("dir"));
                group["files"]
                    .as_array()
                    .expect("group entries")
                    .iter()
                    .map(|entry| listed_entry(&dir, entry.as_str().expect("entry text")))
                    .collect()
            }
        })
        .collect();
    rows.into_iter()
        .map(|mut row| {
            if let Some(time) = shared
                && row.get("modifiedMs").is_none()
            {
                row["modifiedMs"] = json!(time);
            }
            row
        })
        .collect()
}

fn listed_entry(dir: &str, entry: &str) -> Value {
    let (name, fields) = match entry.strip_suffix(')').and_then(|e| e.rsplit_once(" (")) {
        Some((name, fields)) => (name, fields.split(", ").collect::<Vec<_>>()),
        None => (entry, Vec::new()),
    };
    let mut row = json!({});
    let name = match name.strip_suffix('/') {
        Some(name) => {
            row["type"] = json!("directory");
            name
        }
        None => name,
    };
    row["path"] = json!(match (dir, name) {
        (dir, ".") => dir.to_owned(),
        ("", name) => name.to_owned(),
        (dir, name) => format!("{dir}/{name}"),
    });
    // A directory's one integer is the count of the entries it holds (a
    // folder at the depth limit).
    if row["type"] == "directory"
        && let Some(entries) = fields.first().and_then(|first| first.parse::<u64>().ok())
    {
        row["entries"] = json!(entries);
    }
    // Positional fields: the bytes, then the line count, each an integer;
    // the time is the one ISO instant. A paths view's one sort value stands
    // alone, and the request's `sort.by` names it: it is read as both.
    // A bare integer is the size; a line count says `lines`, so a details
    // entry of an empty file (`(0)`) states its size alone.
    if let [only] = fields.as_slice()
        && row["type"] != "directory"
        && let Ok(value) = only.parse::<u64>()
    {
        row["size"] = json!(value);
        return row;
    }
    if let [only] = fields.as_slice()
        && row["type"] != "directory"
        && let Ok(value) = only
            .strip_suffix(" lines")
            .or_else(|| only.strip_suffix(" line"))
            .unwrap_or(only)
            .parse::<u64>()
    {
        row["size"] = json!(value);
        row["totalLines"] = json!(value);
        return row;
    }
    for field in fields {
        // A line count says it is one: `3137 lines`, `1 line`.
        if let Some(count) = field
            .strip_suffix(" lines")
            .or_else(|| field.strip_suffix(" line"))
            .and_then(|count| count.parse::<u64>().ok())
        {
            row["totalLines"] = json!(count);
            continue;
        }
        if field == "symlink" {
            row["type"] = json!("symlink");
        } else if matches!(field, "binary" | "unreadable") {
            row["totalLines"] = json!(field);
        } else if let Some(modified) = octocode_runtime_base::civil_date::rfc3339_millis(field)
            .filter(|_| field.ends_with('Z'))
        {
            row["modifiedMs"] = json!(modified);
        } else if row["type"] == "directory" {
            // The entry count read above.
        } else if row.get("size").is_none() {
            row["size"] = json!(field.parse::<i64>().expect("size"));
        } else {
            row["totalLines"] = json!(field.parse::<u64>().expect("totalLines"));
        }
    }
    row
}
