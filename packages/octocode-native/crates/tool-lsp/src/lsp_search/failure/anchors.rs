//! Path and anchor recovery: directory anchors, nearby names, order hints
//! and the recovery `next` call.
use super::*;
use octocode_contract_types::{
    CaseMode, ContextLines, LocalFetchQuery, LocalFetchQueryContentMatchString,
};
use octocode_tools_shared::source_view::local_fetch_query::{outline_lead, read_lead};

/// A read of the windows around `symbol` in `path`, matching with `case_mode`.
fn symbol_read(path: &str, symbol: &str, case_mode: CaseMode) -> Option<LocalFetchQuery> {
    Some(
        LocalFetchQueryContentMatchString {
            block: None,
            case_mode,
            context_lines: Some(ContextLines {
                after: 3,
                before: 3,
            }),
            limit: None,
            match_string: vec![symbol.try_into().ok()?].into(),
            path: path.try_into().ok()?,
            ranges: Vec::new(),
            read_progress: None,
            regex_engine: None,
            snapshot: None,
            view: None,
        }
        .into(),
    )
}

/// A request whose path did not validate, as a row where its lead says
/// what to do (a directory anchor, a missing path), else the failure.
pub(in super::super) fn path_failure(
    query: &LspSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    failure: LspFailure,
) -> Result<Value, LspFailure> {
    if let Some(row) = directory_anchor(query, paths) {
        return Ok(row);
    }
    if failure.code != ErrorCode::NotFound {
        return Err(failure);
    }
    let mut row = json!({
        "status": "error",
        "errorCode": failure.code,
        "error": failure.message,
        "lsp": { "serverAvailable": false },
    });
    let requested = lsp_search_query::path(query)
        .map(uri_to_path)
        .unwrap_or_default();
    if let Some(next) =
        octocode_runtime_base::response::result::missing_path_lead(paths, &requested)
    {
        octocode_runtime_base::response::result::attach_calls(&mut row, next);
    }
    Ok(row)
}

/// The `notAFile` row of a request whose file anchor names a directory,
/// leading into it: a whole-word search for the named symbol, else the
/// directory's file listing. `None` when the path is no authorized directory.
pub(in super::super) fn directory_anchor(
    query: &LspSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
) -> Option<Value> {
    let decoded = super::super::render::decode_uri_path(lsp_search_query::path(query)?).ok()?;
    let directory = paths
        .validate(&decoded)
        .ok()
        .filter(|valid| valid.canonical.is_dir())?
        .canonical;
    let name = paths
        .workspace_relative(&directory)
        .unwrap_or_else(|| directory.to_string_lossy().into_owned());
    let mut row = json!({
        "status": "error",
        "errorCode": ErrorCode::NotAFile,
        "error": format!("{name} is a directory, not a file."),
        "lsp": { "serverAvailable": false },
    });
    match lsp_search_query::symbol_name(query).filter(|symbol| !symbol.trim().is_empty()) {
        Some(symbol) => {
            if let Some(lead) = text_search_lead(symbol, &name, &[], None) {
                octocode_runtime_base::response::result::attach_related(&mut row, lead.build());
            }
        }
        None => {
            octocode_runtime_base::response::result::attach_related(
                &mut row,
                octocode_runtime_base::response::result::Continuation::related(
                    ToolId::StructureSearch,
                    json!({"operation": "files", "path": name}),
                )
                .build(),
            );
        }
    }
    Some(row)
}

/// `next.read` recovery: the symbol's match windows when a name anchored
/// the request (not the whole file), otherwise the file's default view.
pub(in super::super) fn attach_recovery_next(value: &mut Value, query: &LspSearchQuery) {
    let path = lsp_search_query::path(query)
        .map(uri_to_path)
        .unwrap_or_default();
    let symbol = lsp_search_query::symbol_name(query)
        .or_else(|| lsp_search_query::symbol_fuzzy(query))
        .filter(|name| !name.trim().is_empty());
    // A directory (a workspaceSymbol scope) is searched, not fetched.
    if let Some(symbol) = symbol.filter(|_| std::path::Path::new(&path).is_dir()) {
        if let Some(lead) = symbol_search_lead(query, symbol, &path) {
            octocode_runtime_base::response::result::attach_related(value, lead.build());
        }
        return;
    }
    let read = match symbol {
        Some(symbol) => symbol_read(&path, symbol, CaseMode::Sensitive),
        None if lsp_search_query::operation(query) == "documentSymbols" => outline_lead(&path),
        None => read_lead(&path),
    };
    if let Some(read) = read {
        octocode_runtime_base::response::result::attach_related(
            value,
            octocode_runtime_base::response::result::Continuation::related_query(read).build(),
        );
    }
}

/// The recovery of an anchor that resolves to nothing.
pub(crate) const ANCHOR_HINT: &str = "Symbol anchor not found. Check the exact spelling and declaration line before retrying. Do not guess another identity.";

pub(in super::super) fn anchor_recovery(
    value: &mut Value,
    query: &LspSearchQuery,
    source: Option<&str>,
) {
    // The row's `related` calls locate the name; a guessed identity would
    // answer for a different symbol. The hint names the miss as an anchor:
    // a missing path shares this row's `notFound`.
    octocode_runtime_base::response::result::add_hints(value, [ANCHOR_HINT]);
    let Some(name) = lsp_search_query::symbol_name(query) else {
        return;
    };
    let other_case = source.is_some_and(|text| keep_reads_that_find(value, query, name, text));
    // A named symbol is anchored, so the request has a path.
    if let Some(path) = lsp_search_query::path(query).map(uri_to_path) {
        for lead in file_searches(name, &path, other_case) {
            octocode_runtime_base::response::result::attach_related(value, lead);
        }
    }
    let Some(search) = lsp_search_query::path(query)
        .and_then(|path| lsp_search_query::workspace_symbol_lead(name, path, Some(query)))
    else {
        return;
    };
    octocode_runtime_base::response::result::attach_related(
        value,
        octocode_runtime_base::response::result::Continuation::related_query(search).build(),
    );
}

/// The two calls that find an anchor's line in `path`: a whole-word
/// localSearch of the spelling and a structureSearch of the file's declarations
/// named `name`.
pub(in super::super) fn line_finders(name: &str, path: &str) -> Vec<Value> {
    file_searches(name, path, false)
}

/// A confirmed case mismatch makes the normal file searches miss too.
/// Match the read's case rule, without guessing a different symbol identity.
fn file_searches(name: &str, path: &str, other_case: bool) -> Vec<Value> {
    let text = leads::text_search_query(name, path).map(|mut search| {
        if other_case {
            search.case_mode = CaseMode::Insensitive;
        }
        octocode_runtime_base::response::result::Continuation::related_query(search).build()
    });
    let mut filter = json!({"terms": [name]});
    if other_case {
        filter["caseMode"] = json!("insensitive");
    }
    let declarations = octocode_runtime_base::response::result::Continuation::related(
        ToolId::StructureSearch,
        json!({"operation": "symbols", "path": path, "symbolFilter": filter}),
    )
    .build();
    text.into_iter().chain([declarations]).collect()
}

/// The anchor's `localFetch` read stays only when it finds `name`
/// (case-sensitive, as the read asks). When the file holds `name` only in
/// another case, the error names the file's own spelling on the nearest
/// such line to the anchor. Return whether to ignore case in the file searches.
fn keep_reads_that_find(
    value: &mut Value,
    query: &LspSearchQuery,
    name: &str,
    source: &str,
) -> bool {
    if name.is_empty() || source.contains(name) {
        return false;
    }
    let mut read_dropped = false;
    if let Some(related) = value.get_mut("related").and_then(Value::as_array_mut) {
        related.retain(|call| {
            let reads_name = call["tool"] == ToolId::LocalFetch.as_str()
                && call["input"]["queries"][0]["matchString"]
                    .as_array()
                    .is_some_and(|terms| terms.len() == 1 && terms[0] == name);
            read_dropped |= reads_name;
            !reads_name
        });
    }
    let anchor = lsp_search_query::anchor_line(query).unwrap_or(1);
    let Some((spelling, line)) = source
        .lines()
        .zip(1u32..)
        .filter_map(|(text, number)| Some((spelled_in_another_case(text, name)?, number)))
        .min_by_key(|(_, number)| number.abs_diff(anchor))
    else {
        return false;
    };
    if let Some(error) = value["error"].as_str() {
        value["error"] = json!(format!(
            "{error}; the nearest spelling in the file is '{spelling}', at line {line}"
        ));
    }
    let path = lsp_search_query::path(query)
        .map(uri_to_path)
        .unwrap_or_default();
    if read_dropped && let Some(read) = symbol_read(&path, name, CaseMode::Insensitive) {
        octocode_runtime_base::response::result::attach_related(
            value,
            octocode_runtime_base::response::result::Continuation::related_query(read).build(),
        );
    }
    true
}

/// The first run of `line` that spells `name` when case is ignored, as the
/// line spells it: the name to ask for.
fn spelled_in_another_case<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    if name.is_ascii() && line.is_ascii() {
        let first = *name.as_bytes().first()?;
        return memchr::memchr2_iter(
            first.to_ascii_lowercase(),
            first.to_ascii_uppercase(),
            line.as_bytes(),
        )
        .filter_map(|start| line.get(start..start + name.len()))
        .find(|run| run.eq_ignore_ascii_case(name));
    }
    let folded = name.to_lowercase();
    let length = name.chars().count();
    line.char_indices().find_map(|(start, _)| {
        let rest = line.get(start..)?;
        let run = match rest.char_indices().nth(length) {
            Some((end, _)) => rest.get(..end)?,
            None => rest,
        };
        (run.to_lowercase() == folded).then_some(run)
    })
}
