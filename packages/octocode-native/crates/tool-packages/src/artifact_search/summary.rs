//! The `summary` view of a registry row: what the next call needs. A resolve
//! row keeps the name and version the registry read when they are not the ones
//! the request named, where its source lives and how the release ref was tied
//! to the version; a search row keeps the name, the version, the registry's
//! description and its downloads. Everything else the registry said is the `details` view
//! (`view:"details"`), named in the tool description.
use crate::artifact::query::artifact_search_query;
use octocode_contract_types::ArtifactSearchQuery;
use serde_json::Value;

/// Row fields only `details` states, on a resolve and a search row alike.
/// The advisories a registry lists (PyPI, NuGet) are `securityCheck`'s
/// question: the summary leads there, and `details` lists them.
pub(super) const DETAIL_FIELDS: [&str; 11] = [
    "advisories",
    "license",
    "homepage",
    "dependencies",
    "optionalDependencies",
    "peerDependencies",
    "engines",
    "requiresPython",
    "rustVersion",
    "downloadsMonthly",
    "recentDownloads",
];

/// The details a search row keeps: each hit's downloads as its registry
/// counts them with the page (npm monthly, crates.io over 90 days).
const SEARCH_CHOICES: [&str; 2] = ["downloadsMonthly", "recentDownloads"];

/// Row fields a search row leaves to the resolve of its package, which
/// states the repository with the release ref that pins it.
pub(super) const RESOLVE_FIELDS: [&str; 7] = [
    "repository",
    "owner",
    "repo",
    "repositoryDirectory",
    "packagePath",
    "modulePath",
    "publishedAt",
];

/// `row` as the summary states it for `query`.
pub(super) fn row(row: &mut Value, query: &ArtifactSearchQuery) {
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    let search = artifact_search_query::package_name(query).is_none();
    for detail in DETAIL_FIELDS {
        // What a reader chooses among search hits by, which the registry
        // states with the page, stays on a search row.
        if !(search && SEARCH_CHOICES.contains(&detail)) {
            fields.shift_remove(detail);
        }
    }
    // The registry page follows from the ecosystem and the name; a registry
    // the request named is where the row was read.
    if artifact_search_query::registry_url(query).is_none() {
        fields.shift_remove("registryUrl");
    }
    match artifact_search_query::package_name(query) {
        // The resolved release is the question: what it is for is a detail.
        // A name or version the request named is restated; a range or tag it
        // resolved, or a spelling the registry normalized, is the answer.
        Some(_) => {
            fields.shift_remove("description");
            drop_echoes(fields, query);
        }
        None => {
            for resolved in RESOLVE_FIELDS {
                fields.shift_remove(resolved);
            }
        }
    }
}

/// Drops the name and version of a resolve row that the request named:
/// both views leave them out, as the caller has them.
pub(super) fn drop_echoes(
    fields: &mut serde_json::Map<String, Value>,
    query: &ArtifactSearchQuery,
) {
    let Some(name) = artifact_search_query::package_name(query) else {
        return;
    };
    if fields.get("packageName").and_then(Value::as_str) == Some(name) {
        fields.shift_remove("packageName");
    }
    let asked = artifact_search_query::version(query);
    if asked.is_some() && fields.get("version").and_then(Value::as_str) == asked {
        fields.shift_remove("version");
    }
}

/// Each search summary row as one line, as ghSearchRepo and securityCheck
/// spell theirs: `"<name>@<version>[ <field>=<value>...][: <description>]"`
/// (`<name>` alone when the registry states no version). A reader splits the
/// name and version at the last `@` past the first character, so a scoped
/// npm name keeps its own; a name holding an `@` there with no version, or
/// a row holding a value no single token spells, stays the object.
pub(super) fn as_lines(rows: &mut Value) {
    for row in rows.as_array_mut().into_iter().flatten() {
        if let Some(line) = search_line(row) {
            *row = Value::String(line);
        }
    }
}

fn search_line(row: &Value) -> Option<String> {
    let fields = row.as_object()?;
    let name = fields.get("packageName")?.as_str()?;
    let id = match fields.get("version") {
        None if !name.chars().skip(1).any(|letter| letter == '@') => name.to_owned(),
        Some(Value::String(version)) if !version.is_empty() && !version.contains('@') => {
            format!("{name}@{version}")
        }
        _ => return None,
    };
    octocode_runtime_base::response::token_line::token_line(
        &id,
        fields,
        &["packageName", "version"],
        "description",
    )
}
