use super::*;
use crate::test_support::ls_query;
use crate::test_support::policy_for;
use crate::test_support::search_in;
use octocode_contract_types::LocalSearchQuery;

use octocode_runtime_base::{
    execution::cancel::NeverCancel, policy::path::PathPolicy, security::ContentSecurity,
};
use std::fs;

/// Replace `path`'s bytes with `content` of the same length and restore
/// its nanosecond modification time, so size and time cannot reveal the
/// edit.
fn rewrite_keeping_stamp(path: &std::path::Path, content: &str) {
    let before = fs::metadata(path).expect("fixture metadata");
    assert_eq!(before.len(), content.len() as u64, "same-size rewrite");
    let modified = before.modified().expect("mtime");
    fs::write(path, content).expect("rewrite");
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(modified))
        .expect("restore mtime");
    let after = fs::metadata(path).expect("fixture metadata");
    assert_eq!(
        (after.len(), after.modified().expect("mtime")),
        (before.len(), modified)
    );
}

/// Each `field:"value"` that `text` (a message, warning or hint) tells the
/// caller to send, checked against `tool`'s contract: a field its query
/// declares, with a value the query takes. `text` names one at least.
fn assert_names_declared_query_fields(tool: octocode_runtime_base::id::ToolId, text: &str) {
    let named = text
        .match_indices(":\"")
        .filter_map(|(at, _)| {
            let start = text[..at]
                .char_indices()
                .rev()
                .take_while(|(_, c)| c.is_ascii_alphanumeric())
                .last()
                .map_or(at, |(start, _)| start);
            let rest = &text[at + 2..];
            let value = &rest[..rest.find('"')?];
            (start < at).then_some((&text[start..at], value))
        })
        .collect::<Vec<_>>();
    assert!(!named.is_empty(), "names no field to send: {text}");
    for (field, value) in named {
        assert!(
            octocode_runtime_base::contracts::query_declares(tool, field),
            "{field} is no {} query field: {text}",
            tool.as_str()
        );
        let mut query = serde_json::json!({"path": ".", "matchString": ["x"]});
        query[field] = serde_json::json!(value);
        if let Err(error) = octocode_runtime_base::contracts::validate_query(tool.as_str(), query) {
            panic!(
                "{field}:{value:?} is no {} query value ({error:?}): {text}",
                tool.as_str()
            );
        }
    }
}

/// `text` names the engine by the command's `-P` flag: localSearch takes one
/// command, so a `field:"value"` it named would be refused.
fn assert_names_the_command_flag(text: &str) {
    assert!(text.contains("-P"), "names no flag: {text}");
    assert!(!text.contains("regexEngine"), "names a field: {text}");
}

/// Every regex engine a message names is sent as the field and value
/// localFetch queries declare for it.
#[test]
fn every_engine_a_message_names_is_a_declared_query_value() {
    use octocode_engine::types::PatternSyntax;
    for syntax in [
        PatternSyntax::Literal,
        PatternSyntax::Regex,
        PatternSyntax::Pcre2,
    ] {
        assert_names_declared_query_fields(
            octocode_runtime_base::id::ToolId::LocalFetch,
            syntax.as_query(),
        );
    }
}

/// Settle the fixture writes so far (on this thread's settle clock): a scan is
/// stored for its later pages only when nothing its walk searched was
/// written within it (see `manifest`).
fn settle() {
    octocode_engine::stamp::settle_written_so_far();
}

/// A continuation of `request` cut from the stored scan it took before
/// Every page's query of `request`'s walk under `window`, page 1 first:
/// each later one the `next.nextPage` of the page before.
fn page_queries(
    request: &LocalSearchQuery,
    policy: &PathPolicy,
    security: &ContentSecurity,
    window: Option<usize>,
) -> Vec<LocalSearchQuery> {
    let mut queries = vec![request.clone()];
    loop {
        let last = queries.last().expect("page 1");
        let page = search_in(last, policy, security, window).expect("a page of the walk");
        match crate::test_support::next_page(&page) {
            Some(next) => queries.push(next),
            None => return queries,
        }
    }
}

/// `between` ran. The stored walk's proof held when the page took the scan,
/// so `between` changes the tree in the window no stamp closes: after the
/// proof, before the page reads or shows a file. What the page checks then
/// (each read and shown file's read policy and stored digest) is all that
/// stands between the change and the page.
fn stored_page_after(
    request: &LocalSearchQuery,
    policy: &PathPolicy,
    security: &ContentSecurity,
    response_window: Option<usize>,
    between: impl FnOnce(),
) -> Result<LocalSearchResult, octocode_runtime_base::response::result::ToolError> {
    let scan = super::executor::scan_query(request, policy, &NeverCancel, (response_window, None))
        .expect("scan");
    assert!(scan.digests.is_some(), "the page took the stored scan");
    between();
    let alternates = super::probes::Alternates::new(request, &scan);
    super::executor::page_of(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        request,
        (policy, security),
        &NeverCancel,
        scan,
        &alternates,
    )
}

/// The smallest response window, in steps of 25 chars, whose page 1 of
/// `request` passes `page_one`: pages are cut by size alone, so a test that
/// needs a page to end at a given row finds the window that ends it there.
fn window_where(
    request: &LocalSearchQuery,
    (policy, security): (&PathPolicy, &ContentSecurity),
    page_one: impl Fn(&serde_json::Value) -> bool,
) -> usize {
    (1..=2_000)
        .map(|step| step * 25)
        .find(|window| {
            let page = search_in(request, policy, security, Some(*window)).expect("page 1");
            page_one(&page.to_row().expect("row"))
        })
        .unwrap_or_else(|| panic!("no window up to 50 000 chars ends page 1 as asked"))
}

fn values(result: &LocalSearchResult) -> String {
    serde_json::to_string(&result.files).expect("files serialize")
}

fn search_fixture(files: &[(&str, &str)], request: LocalSearchQuery) -> serde_json::Value {
    search_fixture_at(
        files,
        request,
        octocode_runtime_base::security::SourceLimits::REAL,
    )
}

/// A published match row's value as its reader takes it: its own `value`,
/// else `term`, the request's one `matchString` term (a span equal to it
/// leaves its value out, as the output reference states).
fn read_value(row: &serde_json::Value, term: &str) -> String {
    row["value"].as_str().unwrap_or(term).to_owned()
}

/// [`search_fixture`] under a scanner that judges sources at `limits`.
fn search_fixture_at(
    files: &[(&str, &str)],
    request: LocalSearchQuery,
    limits: octocode_runtime_base::security::SourceLimits,
) -> serde_json::Value {
    let root = tempfile::tempdir().expect("fixture directory");
    for (name, body) in files {
        let path = root.path().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("fixture dir");
        }
        fs::write(path, body).expect("fixture");
    }
    let (policy, _) = policy_for(root.path());
    let security = ContentSecurity::with_limits(limits);
    let request = ls_query(
        serde_json::json!({"path": root.path().to_string_lossy().into_owned()}),
        Some(&request),
    );
    let result = search_in(&request, &policy, &security, None).expect("search");
    result.to_row().expect("serialize")
}

/// The declaration hit row `index` of `file` sits in: its `enclosing` index
/// into the file's `declarations`.
fn owner_of(file: &serde_json::Value, index: usize) -> Option<serde_json::Value> {
    let owner = file["matches"][index].get("enclosing")?.as_u64()?;
    file["declarations"]
        .get(usize::try_from(owner).ok()?)
        .cloned()
}

/// Search `root` with `fields` (path set to `root`), default security and
/// no cancellation.
fn search_root(root: &std::path::Path, fields: serde_json::Value) -> LocalSearchResult {
    let (policy, security) = policy_for(root);
    let mut fields = fields;
    fields["path"] = root.to_string_lossy().into_owned().into();
    let request = ls_query(fields, None);
    search_in(&request, &policy, &security, None).expect("search")
}

/// Run a structureSearch row (a lead's query) and return its JSON text.
fn list_structure(
    query: serde_json::Value,
    policy: &PathPolicy,
    security: &ContentSecurity,
) -> String {
    let query: octocode_tools_shared::structure_rows::ListingRow =
        serde_json::from_value(query).expect("structureSearch query");
    crate::structure_search::execute_structure(&query, policy, security, &NeverCancel, None)
        .expect("listing runs")
        .to_string()
}

/// Runs `start` (a localSearch query row) in the workspace `root`, and every
/// page lead its pages offer, under `checks::walk`: each call once, each row
/// once, every page and its leads within the contract. Rows are `path:line`
/// (`path` on list views). Returns the walk and each page's result, in walk
/// order.
fn walk_search(
    root: &std::path::Path,
    start: serde_json::Value,
    window: Option<usize>,
) -> (
    octocode_runtime_base::test_support::checks::Walk,
    Vec<serde_json::Value>,
) {
    let (policy, security) = policy_for(root);
    let mut bodies = Vec::new();
    let walk = octocode_runtime_base::test_support::checks::walker::walk(
        "localSearch",
        serde_json::json!({"queries": [start]}),
        |call| {
            let input = octocode_runtime_base::test_support::opened_input(
                octocode_runtime_base::id::ToolId::LocalSearch,
                call,
            );
            let row = &input["queries"][0];
            let query: LocalSearchQuery =
                serde_json::from_value(row.clone()).expect("localSearch row");
            let result = search_in(&query, &policy, &security, window)
                .unwrap_or_else(|error| panic!("{row}: {error:?}"));
            let body = result.to_row().expect("result");
            let page = octocode_runtime_base::test_support::checks::Page {
                output: octocode_runtime_base::test_support::published(
                    octocode_runtime_base::id::ToolId::LocalSearch,
                    &body,
                ),
                rows: row_ids(&body),
            };
            bodies.push(body);
            page
        },
    );
    (walk, bodies)
}

/// Each shown row of a page as `path:line`, or `path` for a file without
/// rows.
fn row_ids(body: &serde_json::Value) -> Vec<String> {
    let mut ids = Vec::new();
    let body = crate::test_support::hit_objects(body);
    for file in crate::test_support::flat_files(&body["files"]) {
        let path = file["path"].as_str().expect("path");
        match file["matches"].as_array() {
            Some(rows) => ids.extend(
                rows.iter()
                    .map(|row| format!("{path}:{}:{}", row["line"], row["column"])),
            ),
            None => ids.push(path.to_owned()),
        }
    }
    ids
}

/// The calls `row` offers that start new work (kind `related`), wherever it
/// holds them. A continuation (kind `continue`) reads on in the same answer
/// and is no guidance.
fn related_calls(
    row: &serde_json::Value,
) -> Vec<octocode_runtime_base::test_support::checks::Lead> {
    octocode_runtime_base::test_support::checks::leads(row)
        .into_iter()
        .filter(|lead| lead.kind == "related")
        .collect()
}

/// Guidance by row type: a row that returns evidence states no hint and
/// offers no related call; what to read next is written from its rows. A
/// walk's page that does not hold its totals offers one: the count of the
/// whole scope.
fn assert_evidence_row_guides_nothing(row: &serde_json::Value) {
    assert!(row.get("hints").is_none(), "an evidence row hints: {row}");
    assert!(
        related_calls(row).iter().all(|lead| {
            lead.query["queries"][0]["view"] == "countMatches" && row.get("matchCount").is_none()
        }),
        "an evidence row offers a related call: {row}"
    );
}

/// Guidance by row type: an empty row states at most one hint and offers at
/// most one related call, and never a call without the hint that explains
/// it. Returns the call's first query, when the row offers one.
fn one_recovery(row: &serde_json::Value) -> Option<serde_json::Value> {
    let hints = row["hints"].as_array().map_or(0, Vec::len);
    let mut calls = related_calls(row);
    assert!(hints <= 1, "an empty row states one hint at most: {row}");
    assert!(
        calls.len() <= hints,
        "an empty row offers one related call at most, with its hint: {row}"
    );
    calls.pop().map(|call| call.query["queries"][0].clone())
}

pub(super) mod agent_words;
mod binaries;
mod build_identity;
mod changed;
mod churned_pages;
mod empty_pages;
mod fill;
mod guidance_by_row_type;
mod hidden_chars;
mod large_sources;
mod long_line_rows;
mod match_list;
mod one_line_windows;
mod output_fields;
mod pages;
mod recovery;
mod regex_reading;
mod row_facts;
mod scope;
mod secrets;
mod seek;
mod sort_times;
#[cfg(unix)]
mod special_files;
mod stored;
mod streamed;
mod test_code;
mod windows;

/// A generated Rust file of `functions` functions with five `let ` lines
/// each: an engine-like hot file whose hits all sit inside declarations.
fn let_heavy_rust(prefix: &str, functions: usize) -> String {
    (0..functions)
        .map(|n| {
            format!(
                "pub fn {prefix}_{n:03}(input: &Request) -> Result<Response, Error> {{\n    let header = input.header();\n    let body = parse_body(&header)?;\n    let validated = validate(body)?;\n    let mapped = map_fields(&validated);\n    let response = Response::new(mapped);\n    Ok(response)\n}}\n\n"
            )
        })
        .collect()
}
