//! A missing listing root that names an entry under its nearest existing
//! directory: an entry copied from a listing without the `path` it was named
//! from. The error says where that entry is and leads there.
use super::listing::{Listing, execute_listing};
use octocode_contract_types::{ErrorCode, StructureSearchQuery};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::{Continuation, ToolError, query_row};
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Value, json};

/// `error`, a missing `q.path()`, with the entries that path names under its
/// nearest existing directory, found by the request's own walk rules: one
/// leads to itself (the same call at the joined path; a tree of a file reads
/// it instead), several to the one listing of them all. Found nowhere, or
/// any other error, `error` stays as it is (its tree of that directory).
pub(super) fn found_elsewhere<Q: Listing>(
    q: &Q,
    error: ToolError,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &dyn CancellationCheck,
) -> ToolError {
    if error.code != ErrorCode::NotFound {
        return error;
    }
    let Some((parent, rest)) = split(q.path(), paths) else {
        return error;
    };
    let Some(search) = search(q, &parent, &rest) else {
        return error;
    };
    let Ok(listing) = execute_listing(
        &search,
        paths,
        security,
        cancel,
        None,
        super::WALK_BUDGET,
        None,
    ) else {
        return error;
    };
    let found = entries(&listing);
    let more = listing["pagination"]["hasMore"] == true
        || listing.get("clipped").is_some()
        || listing.get("partialReasons").is_some();
    let mut error = error;
    match found.as_slice() {
        [] => return error,
        [(joined, directory)] if !more => {
            error.message = format!("{} It is at `{joined}`.", sentence(&error.message));
            error.calls = Some(Box::new(
                json!({ "joined": joined_lead(q, joined, *directory) }),
            ));
        }
        _ => {
            error.message = format!(
                "{} Entries ending in it lie under `{parent}`: the related call lists them.",
                sentence(&error.message)
            );
            let every =
                StructureSearchQuery::Files(octocode_contract_types::StructureSearchQueryFiles {
                    limit: None,
                    ..search
                });
            error.calls = Some(Box::new(
                json!({ "joined": Continuation::related_query(every).build() }),
            ));
        }
    }
    error
}

/// `message` ending as a sentence.
fn sentence(message: &str) -> String {
    if message.ends_with('.') {
        message.to_owned()
    } else {
        format!("{message}.")
    }
}

/// `requested`'s nearest existing directory, spelled as a listing path, and
/// the rest of `requested` below it.
fn split(requested: &str, paths: &PathPolicy) -> Option<(String, String)> {
    let asked = paths.expand_and_resolve(std::path::Path::new(requested));
    let mut at = asked.as_path();
    while let Some(up) = at.parent() {
        if let Ok(valid) = paths.validate(up)
            && valid.canonical.is_dir()
        {
            let rest = octocode_engine::text::slash_path(asked.strip_prefix(up).ok()?);
            let parent = paths
                .workspace_relative(&valid.canonical)
                .unwrap_or_else(|| valid.canonical.to_string_lossy().into_owned());
            return (!rest.is_empty()).then_some((parent, rest));
        }
        at = up;
    }
    None
}

/// The `files` listing of the entries under `parent` whose path ends in
/// `rest`, walked by `q`'s own rules (hidden, ignored, default excludes):
/// two at most, enough to tell one from several.
fn search<Q: Listing>(
    q: &Q,
    parent: &str,
    rest: &str,
) -> Option<octocode_contract_types::StructureSearchQueryFiles> {
    let asked = octocode_runtime_base::response::result::query_value(q);
    let mut row = json!({
        "operation": "files",
        "path": parent,
        "include": [octocode_engine::search::glob::name(rest)],
        "limit": 2,
    });
    for field in ["includeHidden", "includeIgnored", "defaultExcludes"] {
        if let Some(value) = asked.get(field).filter(|value| !value.is_null()) {
            row[field] = value.clone();
        }
    }
    serde_json::from_value(row).ok()
}

/// The entries a listing named (its `{dir, files}` groups, `dir` a row
/// path), each as a path a local tool takes, and whether it is a directory.
fn entries(listing: &Value) -> Vec<(String, bool)> {
    let prefix = listing["path"].as_str().unwrap_or(".");
    let entry = |dir: &str, text: &str| {
        let name = octocode_runtime_base::response::groups::entry_name(text);
        let directory = name.ends_with('/');
        let name = name.trim_end_matches('/');
        let path = match dir {
            "" | "." => name.to_owned(),
            dir => format!("{dir}/{name}"),
        };
        (path, directory)
    };
    listing["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|item| match item {
            // A flat listing names each entry by its row path.
            Value::String(text) => vec![entry("", text)],
            group => {
                let dir = group["dir"].as_str().unwrap_or(prefix);
                group["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|text| entry(dir, text))
                    .collect()
            }
        })
        .collect()
}

/// `q` as a fresh call at `joined`; a tree of a file reads the file.
fn joined_lead<Q: Listing>(q: &Q, joined: &str, directory: bool) -> Value {
    let row = query_row(
        q,
        &octocode_runtime_base::contracts::state_fields(ToolId::StructureSearch)
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    if !directory
        && row["operation"] == "tree"
        && let Some(read) = octocode_tools_shared::source_view::local_fetch_query::open_lead(joined)
    {
        return Continuation::related_query(read).build();
    }
    let mut row = row;
    row["path"] = json!(joined);
    Continuation::related(ToolId::StructureSearch, row).build()
}
