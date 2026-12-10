//! Row values read as absent: an empty text or object sent for an optional
//! field (a model filling every slot), and the fields a row's form takes no
//! meaning from (`unique` outside `view:"matchOnly"`, `sort` on a tree, a
//! field of another operation): each dropped and said as
//! `"<field> dropped: it needs <condition>"`.

use serde_json::{Map, Value};

use super::Note;
use crate::contracts::validate::validate_batch;

/// One ignored field: its tool, its name, why the row takes no meaning from
/// it, and whether a row's form ignores it.
type Ignored = (
    &'static str,
    &'static str,
    &'static str,
    fn(&Map<String, Value>) -> bool,
);

/// A field a row's form gives no meaning, and when: `unique` ranks the
/// matches of `view:"matchOnly"` alone; a tree has no order to sort; a read
/// with no `matchString` has no match to give context, an engine or a case.
const IGNORED: &[Ignored] = &[
    ("localSearch", "unique", "it needs view:matchOnly", |row| {
        row.get("view").and_then(Value::as_str) != Some("matchOnly")
    }),
    (
        "localSearch",
        "contextLines",
        "it needs view:content",
        |row| {
            row.get("view").and_then(Value::as_str) != Some("content") && row.contains_key("view")
        },
    ),
    ("structureSearch", "sort", "a tree has no sort", |row| {
        row.get("operation").and_then(Value::as_str) == Some("tree")
    }),
    ("localFetch", "contextLines", NEEDS_MATCH, lacks_match),
    ("localFetch", "regexEngine", NEEDS_MATCH, lacks_match),
    ("localFetch", "caseMode", NEEDS_MATCH, lacks_match),
    ("ghGetFileContent", "contextLines", NEEDS_MATCH, lacks_match),
    ("ghGetFileContent", "regexEngine", NEEDS_MATCH, lacks_match),
    ("ghGetFileContent", "caseMode", NEEDS_MATCH, lacks_match),
    ("ghGetHistoryItem", "contextLines", NEEDS_MATCH, lacks_match),
    ("ghGetHistoryItem", "regexEngine", NEEDS_MATCH, lacks_match),
    ("ghGetHistoryItem", "caseMode", NEEDS_MATCH, lacks_match),
    ("ghGetHistoryItem", "include", NEEDS_FILES, include_idle),
    ("ghGetHistoryItem", "fileStatus", NEEDS_FILES, without_files),
    (
        "ghGetHistoryItem",
        "bots",
        NEEDS_DISCUSSION,
        without_discussion,
    ),
    (
        "lspSearch",
        "contextLines",
        "it needs view:content",
        |row| row.get("view").and_then(Value::as_str) == Some("files"),
    ),
    // The document form takes `locals` and `maxDepth` for both its
    // operations; only documentSymbols lists an outline.
    (
        "lspSearch",
        "locals",
        "it needs operation documentSymbols",
        |row| row.get("operation").and_then(Value::as_str) == Some("diagnostic"),
    ),
    (
        "lspSearch",
        "maxDepth",
        "it needs operation documentSymbols",
        |row| row.get("operation").and_then(Value::as_str) == Some("diagnostic"),
    ),
    (
        "astSearch",
        "includeProvenance",
        "content has no file bytes: it needs path",
        has_content,
    ),
    ("astSearch", "exclude", IS_SNIPPET, has_content),
    ("astSearch", "include", IS_SNIPPET, has_content),
    ("astSearch", "defaultExcludes", IS_SNIPPET, has_content),
    ("astSearch", "includeIgnored", IS_SNIPPET, has_content),
    ("astSearch", "includeHidden", IS_SNIPPET, has_content),
    ("astSearch", "testCode", IS_SNIPPET, has_content),
    ("astSearch", "parserGlobs", IS_SNIPPET, has_content),
    ("astSearch", "maxDepth", IS_SNIPPET, has_content),
    ("astSearch", "sort", IS_SNIPPET, has_content),
    ("ghSearchCode", "ref", "it needs repo", |row| {
        !row.contains_key("repo")
    }),
];

const IS_SNIPPET: &str = "content is one source, not a walk";

/// A row that sends a `content` snippet.
fn has_content(row: &Map<String, Value>) -> bool {
    row.contains_key("content")
}

const NEEDS_MATCH: &str = "it needs matchString";
const NEEDS_FILES: &str = "it needs a section with changed files (files, patches, commitFiles)";
const NEEDS_DISCUSSION: &str = "it needs a discussion section (comments, reviewComments, reviews)";

/// A row that names no `matchString`.
fn lacks_match(row: &Map<String, Value>) -> bool {
    !row.contains_key("matchString")
}

/// A `pullRequest` or `issue` row whose read loads no discussion section
/// (`comments`, `reviewComments`, `reviews`).
fn without_discussion(row: &Map<String, Value>) -> bool {
    let Some(operation) = row.get("operation").and_then(Value::as_str) else {
        return false;
    };
    if !matches!(operation, "pullRequest" | "issue") {
        return false;
    }
    match row.get("sections").and_then(Value::as_array) {
        Some(sections) if !sections.is_empty() => !sections.iter().any(|section| {
            matches!(
                section.as_str(),
                Some("comments" | "reviewComments" | "reviews")
            )
        }),
        _ => !(operation == "issue" && row.contains_key("matchString")),
    }
}

/// A row whose `include` scopes nothing: its sections list no changed
/// files and, on a comparison, no commits (a comparison's `include` keeps
/// the commits that change a matching path).
fn include_idle(row: &Map<String, Value>) -> bool {
    let scopes_commits = row.get("operation").and_then(Value::as_str) == Some("compare")
        && row
            .get("sections")
            .and_then(Value::as_array)
            .is_some_and(|sections| sections.iter().any(|s| s.as_str() == Some("commits")));
    without_files(row) && !scopes_commits
}

/// A row that asks for sections, none of which lists changed files.
fn without_files(row: &Map<String, Value>) -> bool {
    row.get("sections")
        .and_then(Value::as_array)
        .is_some_and(|sections| {
            !sections.is_empty()
                && sections.iter().all(|section| {
                    matches!(
                        section.as_str(),
                        Some("body" | "comments" | "reviewComments" | "reviews" | "commits")
                    )
                })
        })
}

/// Fields only some operations of a tool take: the field, and the operations
/// whose form has it. Another operation reads it as absent and says so. Private
/// progress (cursors, offsets) is not listed: only an issued cursor carries it.
type OperationOnly = (&'static str, &'static str, &'static [&'static str]);
pub(super) const OPERATION_ONLY: &[OperationOnly] = &[
    (
        "graphQuery",
        "limit",
        &[
            "find",
            "candidates",
            "symbols",
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "cycles",
            "hubs",
            "map",
            "cochange",
            "diagnostics",
            "witnesses",
            "unresolved",
            "stale",
            "issues",
            "impact",
            "drift",
        ],
    ),
    (
        "graphQuery",
        "kind",
        &[
            "find",
            "candidates",
            "node",
            "symbols",
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "hubs",
            "impact",
        ],
    ),
    (
        "graphQuery",
        "target",
        &[
            "find",
            "candidates",
            "node",
            "symbols",
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "map",
            "cochange",
            "diagnostics",
            "witnesses",
            "unresolved",
            "impact",
        ],
    ),
    (
        "graphQuery",
        "edges",
        &[
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "cycles",
            "hubs",
            "witnesses",
            "unresolved",
        ],
    ),
    (
        "graphQuery",
        "confidence",
        &[
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "cycles",
            "hubs",
            "witnesses",
            "impact",
        ],
    ),
    (
        "graphQuery",
        "direction",
        &[
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "hubs",
        ],
    ),
    (
        "graphQuery",
        "depth",
        &["deps", "dependents", "callers", "callees", "walk", "impact"],
    ),
    (
        "graphQuery",
        "list",
        &[
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "cycles",
            "issues",
            "impact",
            "drift",
        ],
    ),
    ("graphQuery", "to", &["path", "witnesses"]),
    ("graphQuery", "cycle", &["cycles"]),
    ("graphQuery", "rankBy", &["hubs"]),
    ("graphQuery", "symbolName", &["witnesses", "unresolved"]),
    ("graphQuery", "detectors", &["issues"]),
    ("graphQuery", "entries", &["issues"]),
    ("graphQuery", "baseline", &["issues", "drift"]),
    ("graphQuery", "minScore", &["issues"]),
    ("graphQuery", "minTier", &["issues"]),
    ("graphQuery", "changed", &["impact"]),
    ("graphQuery", "since", &["impact"]),
    ("lspSearch", "locals", &["documentSymbols", "diagnostic"]),
    ("lspSearch", "maxDepth", &["documentSymbols", "diagnostic"]),
    ("ghSearchRepo", "repo", &["search", "get"]),
    ("ghSearchRepo", "keywords", &["search"]),
    ("ghSearchRepo", "matchIn", &["search"]),
    ("ghSearchRepo", "filters", &["search", "list"]),
    ("ghSearchRepo", "sort", &["search", "list"]),
    ("ghSearchRepo", "limit", &["search", "list"]),
    ("ghStructure", "ref", &["tree", "refs"]),
    ("ghStructure", "path", &["tree"]),
    ("ghStructure", "maxDepth", &["tree"]),
    ("ghStructure", "include", &["tree"]),
    ("ghStructure", "exclude", &["tree"]),
    ("ghStructure", "testCode", &["tree"]),
    ("ghStructure", "materialize", &["tree"]),
    ("ghStructure", "sort", &["tree"]),
    ("ghStructure", "limit", &["tree", "refs"]),
    ("ghStructure", "refKinds", &["refs"]),
    ("ghSearchHistory", "sort", &["pullRequest", "issue"]),
    ("ghSearchHistory", "path", &["commit", "diff"]),
    ("ghSearchHistory", "ref", &["commit", "diff"]),
    ("ghGetHistoryItem", "number", &["pullRequest", "issue"]),
    ("ghGetHistoryItem", "bots", &["pullRequest", "issue"]),
    (
        "ghGetHistoryItem",
        "include",
        &["pullRequest", "commit", "compare"],
    ),
    (
        "ghGetHistoryItem",
        "fileStatus",
        &["pullRequest", "commit", "compare"],
    ),
    ("ghGetHistoryItem", "ref", &["commit"]),
    ("ghGetHistoryItem", "baseRef", &["compare"]),
    ("ghGetHistoryItem", "headRef", &["compare"]),
    ("artifactSearch", "packageName", &["resolve"]),
    ("artifactSearch", "version", &["resolve"]),
    ("artifactSearch", "keywords", &["search"]),
    ("artifactSearch", "limit", &["search"]),
    ("securityCheck", "ecosystem", &["package"]),
    ("securityCheck", "packageName", &["package"]),
    ("securityCheck", "version", &["package"]),
    ("securityCheck", "release", &["package"]),
    ("securityCheck", "url", &["url"]),
    ("securityCheck", "id", &["advisory"]),
    (
        "securityCheck",
        "owner",
        &["advisory", "commit", "repository"],
    ),
    (
        "securityCheck",
        "repo",
        &["advisory", "commit", "repository"],
    ),
    ("securityCheck", "ref", &["commit"]),
    ("astSearch", "exclude", &["match", "symbols"]),
    ("astSearch", "defaultExcludes", &["match", "symbols"]),
    ("astSearch", "includeIgnored", &["match", "symbols"]),
    ("astSearch", "includeHidden", &["match", "symbols"]),
    ("astSearch", "testCode", &["match", "symbols"]),
    ("astSearch", "include", &["match", "symbols"]),
    ("astSearch", "parserGlobs", &["match", "symbols"]),
    ("astSearch", "limit", &["match", "symbols"]),
    ("astSearch", "scope", &["match"]),
    ("astSearch", "maxDepth", &["match", "symbols"]),
    ("astSearch", "sort", &["match"]),
    ("astSearch", "view", &["match"]),
    ("astSearch", "includeCaptures", &["match"]),
    ("astSearch", "line", &["syntaxTree"]),
    ("astSearch", "namedOnly", &["syntaxTree"]),
    ("astSearch", "symbolFilter", &["symbols"]),
    ("astSearch", "symbolKinds", &["symbols"]),
    (
        "lspSearch",
        "symbolName",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
            "callers",
            "callees",
            "supertypes",
            "subtypes",
            "hover",
            "workspaceSymbol",
        ],
    ),
    (
        "lspSearch",
        "line",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
            "callers",
            "callees",
            "supertypes",
            "subtypes",
            "hover",
        ],
    ),
    (
        "lspSearch",
        "occurrence",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
            "callers",
            "callees",
            "supertypes",
            "subtypes",
            "hover",
        ],
    ),
    (
        "lspSearch",
        "view",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
        ],
    ),
    (
        "lspSearch",
        "contextLines",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
        ],
    ),
    ("lspSearch", "includeDeclaration", &["references"]),
    ("lspSearch", "testCode", &["references", "callers"]),
    (
        "lspSearch",
        "depth",
        &["callers", "callees", "supertypes", "subtypes"],
    ),
];

/// Keys of a row's `filters` object only some operations take: the tool, the
/// key, and the operations whose form has it. Another operation reads it as
/// absent and says so, as it does a field of its own row.
pub(super) const FILTER_ONLY: &[OperationOnly] = &[
    (
        "ghSearchHistory",
        "state",
        &[
            "pullRequest",
            "issue",
            "codeScanningAlert",
            "dependabotAlert",
        ],
    ),
    (
        "ghSearchHistory",
        "severity",
        &["codeScanningAlert", "dependabotAlert"],
    ),
    ("ghSearchHistory", "event", &["workflowRun"]),
    ("ghSearchHistory", "status", &["workflowRun"]),
    ("ghSearchHistory", "headCommitSha", &["workflowRun"]),
    (
        "ghSearchHistory",
        "createdAt",
        &["pullRequest", "issue", "workflowRun"],
    ),
    ("ghSearchHistory", "updatedAt", &["pullRequest", "issue"]),
    ("ghSearchHistory", "closedAt", &["pullRequest", "issue"]),
    ("ghSearchHistory", "assignee", &["pullRequest", "issue"]),
    ("ghSearchHistory", "commenter", &["pullRequest", "issue"]),
    ("ghSearchHistory", "mentions", &["pullRequest", "issue"]),
    ("ghSearchHistory", "labels", &["pullRequest", "issue"]),
    (
        "ghSearchHistory",
        "commentsCount",
        &["pullRequest", "issue"],
    ),
    (
        "ghSearchHistory",
        "reactionCount",
        &["pullRequest", "issue"],
    ),
    ("ghSearchHistory", "linked", &["pullRequest", "issue"]),
    ("ghSearchHistory", "matchIn", &["pullRequest", "issue"]),
    ("ghSearchHistory", "reviewedBy", &["pullRequest"]),
    ("ghSearchHistory", "mergedAt", &["pullRequest"]),
    ("ghSearchHistory", "isMerged", &["pullRequest"]),
    (
        "ghSearchHistory",
        "headRef",
        &["pullRequest", "workflowRun"],
    ),
    ("ghSearchHistory", "baseRef", &["pullRequest"]),
    ("ghSearchHistory", "committer", &["commit"]),
    ("ghSearchHistory", "committedAt", &["commit"]),
];

/// The operations of each tool that has operation-only fields.
pub(super) const OPERATIONS: &[(&str, &[&str])] = &[
    (
        "graphQuery",
        &[
            "stats",
            "find",
            "candidates",
            "node",
            "symbols",
            "deps",
            "dependents",
            "callers",
            "callees",
            "walk",
            "path",
            "cycles",
            "hubs",
            "map",
            "cochange",
            "diagnostics",
            "witnesses",
            "unresolved",
            "stale",
            "issues",
            "impact",
            "drift",
        ],
    ),
    ("ghSearchRepo", &["search", "list", "get"]),
    ("ghStructure", &["tree", "refs", "languages"]),
    (
        "ghSearchHistory",
        &[
            "pullRequest",
            "issue",
            "commit",
            "workflowRun",
            "dependabotAlert",
            "codeScanningAlert",
            "diff",
        ],
    ),
    (
        "ghGetHistoryItem",
        &["pullRequest", "issue", "commit", "compare", "workflowRun"],
    ),
    ("artifactSearch", &["resolve", "search"]),
    (
        "securityCheck",
        &["package", "url", "advisory", "commit", "repository"],
    ),
    ("astSearch", &["match", "syntaxTree", "symbols"]),
    (
        "lspSearch",
        &[
            "definition",
            "typeDefinition",
            "implementation",
            "references",
            "callers",
            "callees",
            "supertypes",
            "subtypes",
            "hover",
            "documentSymbols",
            "diagnostic",
            "workspaceSymbol",
        ],
    ),
];

fn operation_known(tool: &str, operation: &str) -> bool {
    OPERATIONS
        .iter()
        .any(|(name, ops)| *name == tool && ops.contains(&operation))
}

/// The operation a row without one means, where its form defaults it.
fn default_operation(tool: &str) -> Option<&'static str> {
    match tool {
        "lspSearch" => Some("definition"),
        "ghStructure" => Some("tree"),
        _ => None,
    }
}

/// The condition an operation-only field needs, said as the operations that
/// take it (or, past a few, the one the row names).
fn operation_need(ops: &[&str], operation: &str) -> String {
    if ops.len() <= 4 {
        format!("it needs operation {}", ops.join(" or "))
    } else {
        format!("operation {operation} does not take it")
    }
}

/// Whether `value` is an empty text or an empty object.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// The rows of `request`'s `queries`, when it holds a list.
fn rows(request: &mut Value) -> Option<&mut Vec<Value>> {
    request.get_mut("queries")?.as_array_mut()
}

/// Whether an ignored field holds its no-op schema default, so stripping it
/// leaves the caller's meaning unchanged without needing a drop warning.
fn is_noop_default(tool: &str, field: &str, value: Option<&Value>) -> bool {
    match (tool, field, value) {
        ("astSearch", "includeProvenance", Some(Value::Bool(false))) => true,
        ("astSearch", "sort", Some(Value::Object(sort))) => {
            sort.len() <= 2
                && sort.keys().all(|k| matches!(k.as_str(), "by" | "order"))
                && sort.get("by").is_none_or(|v| v == "path")
                && sort.get("order").is_none_or(|v| v == "asc")
        }
        _ => false,
    }
}

/// Each row's ignored field ([`IGNORED`]) removed, said of its row unless it
/// holds its no-op default.
pub(super) fn drop_ignored(tool_name: &str, request: &mut Value, said: &mut Vec<Note>) {
    let Some(rows) = rows(request) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        for (tool, field, why, ignored) in IGNORED.iter().copied() {
            if tool == tool_name && fields.contains_key(field) && ignored(fields) {
                let removed = fields.shift_remove(field);
                if !is_noop_default(tool, field, removed.as_ref()) {
                    said.push((Some(index), format!("{field} dropped: {why}")));
                }
            }
        }
    }
}

/// A row's fields of another operation, removed and said. Runs after the
/// row's values are read, so the operation it compares is the one the row means.
pub(super) fn drop_operation_only(tool_name: &str, request: &mut Value, said: &mut Vec<Note>) {
    let Some(rows) = rows(request) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        // Only an operation spelled as a contract value: another spelling is
        // validation's to read or refuse, and must not lose fields first.
        let operation = match fields.get("operation") {
            Some(Value::String(operation)) => Some(operation.as_str()),
            Some(_) => None,
            None => default_operation(tool_name),
        }
        .filter(|operation| operation_known(tool_name, operation))
        .map(str::to_owned);
        let Some(mut operation) = operation else {
            continue;
        };
        // A ghSearchRepo listing that names one repository means that
        // repository: read as `get`, not as the owner's whole listing.
        if tool_name == "ghSearchRepo"
            && operation == "list"
            && fields.get("repo").is_some_and(Value::is_string)
        {
            operation = "get".to_owned();
            fields.insert("operation".to_owned(), Value::String(operation.clone()));
            said.push((
                Some(index),
                "operation list read as get: repo names one repository".to_owned(),
            ));
        }
        for (tool, field, ops) in OPERATION_ONLY {
            if *tool == tool_name
                && fields.contains_key(*field)
                && !ops.contains(&operation.as_str())
            {
                fields.shift_remove(*field);
                said.push((
                    Some(index),
                    format!("{field} dropped: {}", operation_need(ops, &operation)),
                ));
            }
        }
        let Some(Value::Object(filters)) = fields.get_mut("filters") else {
            continue;
        };
        for (tool, key, ops) in FILTER_ONLY {
            if *tool == tool_name
                && filters.contains_key(*key)
                && !ops.contains(&operation.as_str())
            {
                filters.shift_remove(*key);
                said.push((
                    Some(index),
                    format!("filters.{key} dropped: {}", operation_need(ops, &operation)),
                ));
            }
        }
    }
}

/// Each row's `extensions` item written with one leading dot (`.ts`), or in
/// a listing as the glob of every name with that suffix (`*.ts`), read as the
/// suffix (`ts`), said of its row; `d.ts` and other globs are left to
/// validation, which refuses them.
pub(super) fn read_extension_dots(tool_name: &str, request: &mut Value, said: &mut Vec<Note>) {
    if !matches!(tool_name, "structureSearch" | "ghSearchCode") {
        return;
    }
    let Some(rows) = rows(request) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(items) = row.get_mut("extensions").and_then(Value::as_array_mut) else {
            continue;
        };
        for (at, item) in items.iter_mut().enumerate() {
            let Some(bare) = item
                .as_str()
                .and_then(|text| {
                    text.strip_prefix("*.")
                        .filter(|_| tool_name == "structureSearch")
                        .or_else(|| text.strip_prefix('.'))
                })
                .filter(|bare| {
                    !bare.is_empty() && !bare.contains(['.', '*', '?', '[', ']', '{', '}', '/'])
                })
            else {
                continue;
            };
            said.push((Some(index), format!("extensions[{at}] as `{bare}`")));
            *item = Value::String(bare.to_owned());
        }
    }
}

/// Validate a single row in a 1-row batch and return its validation error count.
fn single_row_issues(tool_name: &str, row: &Value) -> Option<usize> {
    let batch = serde_json::json!({ "queries": [row] });
    validate_batch(tool_name, batch, false)
        .ok()
        .map(|(_, issues)| issues.rows.first().map_or(0, Vec::len))
}

/// Each row's empty text or object removed, silently: it says what an absent
/// field says. A field the row's form requires stays, so validation still
/// names it.
pub(super) fn drop_empty_optionals(tool_name: &str, request: &mut Value) {
    let Some(rows) = rows(request) else {
        return;
    };
    for row in rows.iter_mut() {
        let empty: Vec<String> = {
            let Some(fields) = row.as_object() else {
                continue;
            };
            fields
                .iter()
                .filter(|(_, value)| is_empty(value))
                .map(|(field, _)| field.clone())
                .collect()
        };
        if empty.is_empty() {
            continue;
        }
        let Some(mut baseline) = single_row_issues(tool_name, row) else {
            continue;
        };
        // Test removing each empty field individually against this single row:
        // keep a field removed ONLY when removing that field alone strictly
        // reduces the row's validation errors.
        for field in empty {
            let removed = row
                .as_object_mut()
                .and_then(|fields| fields.shift_remove(&field));
            let Some(value) = removed else {
                continue;
            };
            match single_row_issues(tool_name, row) {
                Some(after) if after < baseline => {
                    baseline = after;
                }
                _ => {
                    if let Some(fields) = row.as_object_mut() {
                        fields.insert(field, value);
                    }
                }
            }
        }
    }
}
