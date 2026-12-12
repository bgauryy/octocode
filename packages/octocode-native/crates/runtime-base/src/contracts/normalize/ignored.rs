//! The fields a row cannot use, and what becomes of each. A field is dropped,
//! and said (`"<field> dropped: it needs <condition>"`), only where the row
//! answers the same with or without it:
//!
//! - it shapes, orders or paces an answer and cannot change which rows come
//!   back ([`narrows`]), on an operation that does not take it;
//! - its own operation takes it, and this row reads nothing it applies to
//!   ([`IGNORED`]: `bots` on a read with no discussion);
//! - it says again which item a row already names ([`RESTATED`]);
//! - it is the search tools' `fields` on a read of one item ([`IGNORED`]):
//!   it picks what is shown of a row, and the read shows more without it.
//!
//! Any other field narrows the answer (a filter, a scope, a path, a ref): it
//! stays, and validation refuses the call naming the operations that take it.
//! Dropped, the call would answer wider than it was asked to. Beside these,
//! an empty text or object for an optional field (a model filling every
//! slot) says what an absent field says.

use serde_json::{Map, Value};

use super::Note;
use super::misplaced::holds_another_field;
use crate::contracts::field_effects::narrows;
use crate::contracts::query_schema_value;
use crate::contracts::schema_facts::{alternatives, operations};
use crate::contracts::text_query::Caller;
use crate::contracts::validate::validate_batch;
use crate::id::ToolId;

/// One ignored field: its tool, its name, why the row takes no meaning from
/// it, and whether a row's form ignores it.
type Ignored = (
    ToolId,
    &'static str,
    &'static str,
    fn(&Map<String, Value>) -> bool,
);

/// A field its operation takes where the row reads nothing it applies to, so
/// the answer is the same without it: a read with no `matchString` has no
/// match to give context, an engine or a case; a list of paths shows no hit
/// text; a snippet is one source, walked by nothing.
pub(super) const IGNORED: &[Ignored] = &[
    (ToolId::LocalFetch, "contextLines", NEEDS_MATCH, lacks_match),
    (ToolId::LocalFetch, "regexEngine", NEEDS_MATCH, lacks_match),
    (ToolId::LocalFetch, "caseMode", NEEDS_MATCH, lacks_match),
    (
        ToolId::GhGetFileContent,
        "contextLines",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::GhGetFileContent,
        "regexEngine",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::GhGetFileContent,
        "caseMode",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::GhGetHistoryItem,
        "contextLines",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::GhGetHistoryItem,
        "regexEngine",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::GhGetHistoryItem,
        "caseMode",
        NEEDS_MATCH,
        lacks_match,
    ),
    (
        ToolId::LspSearch,
        "contextLines",
        NEEDS_CONTENT_VIEW,
        |row| row.get("view").and_then(Value::as_str) == Some("files"),
    ),
    (
        ToolId::StructureSearch,
        "includeProvenance",
        "content has no file bytes: it needs path",
        has_content,
    ),
    (
        ToolId::GhGetHistoryItem,
        "bots",
        "it needs a discussion section (comments, reviewComments, reviews)",
        without_discussion,
    ),
    // The document form takes both for its two operations; only
    // documentSymbols lists an outline.
    (
        ToolId::LspSearch,
        "locals",
        "it needs operation documentSymbols",
        is_diagnostic,
    ),
    (
        ToolId::LspSearch,
        "maxDepth",
        "it needs operation documentSymbols",
        is_diagnostic,
    ),
    // The search tools pick a row's shown members with `fields`; a read
    // picks parts of its item by its own fields.
    (ToolId::GhGetHistoryItem, "fields", PICKS_SECTIONS, |_| true),
    (ToolId::GhGetFileContent, "fields", PICKS_LINES, |_| true),
    // A match that lists paths or counts shows no hit text: no capture or
    // provenance to add.
    (
        ToolId::StructureSearch,
        "includeCaptures",
        NEEDS_CONTENT_VIEW,
        lists_no_hits,
    ),
    (
        ToolId::StructureSearch,
        "includeProvenance",
        NEEDS_CONTENT_VIEW,
        lists_no_hits,
    ),
    (
        ToolId::StructureSearch,
        "include",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "exclude",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "extensions",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "defaultExcludes",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "includeIgnored",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "includeHidden",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "testCode",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "parserGlobs",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "maxDepth",
        IS_SNIPPET,
        is_match_snippet,
    ),
    (
        ToolId::StructureSearch,
        "sort",
        IS_SNIPPET,
        is_match_snippet,
    ),
];

const IS_SNIPPET: &str = "content is one source, not a walk";

const NEEDS_CONTENT_VIEW: &str = "it needs view:content";
const NEEDS_MATCH: &str = "it needs matchString";
const PICKS_SECTIONS: &str = "a search takes it; sections picks parts of one item";
const PICKS_LINES: &str = "a search takes it; ranges or matchString picks lines of one file";

/// A structureSearch match row whose view lists paths or counts, no hits.
fn lists_no_hits(row: &Map<String, Value>) -> bool {
    row.get("operation").and_then(Value::as_str) == Some("match")
        && matches!(
            row.get("view").and_then(Value::as_str),
            Some("paths" | "countMatches")
        )
}

/// An lspSearch row that lists a file's diagnostics.
fn is_diagnostic(row: &Map<String, Value>) -> bool {
    row.get("operation").and_then(Value::as_str) == Some("diagnostic")
}

/// A `pullRequest` or `issue` row whose read loads no discussion section. An
/// issue's `matchString` with no section named searches its comments.
fn without_discussion(row: &Map<String, Value>) -> bool {
    let operation = row.get("operation").and_then(Value::as_str);
    if !matches!(operation, Some("pullRequest" | "issue")) {
        return false;
    }
    match row.get("sections") {
        Some(Value::Array(sections)) if !sections.is_empty() => !sections.iter().any(|section| {
            matches!(
                section.as_str(),
                Some("comments" | "reviewComments" | "reviews")
            )
        }),
        Some(Value::Array(_)) | None => {
            !(operation == Some("issue") && row.contains_key("matchString"))
        }
        // A value validation refuses names no section to judge by.
        Some(_) => false,
    }
}

/// A match over a `content` snippet (a syntax tree of one takes no scope of a
/// walk at all).
fn is_match_snippet(row: &Map<String, Value>) -> bool {
    has_content(row) && row.get("operation").and_then(Value::as_str) == Some("match")
}

/// A row that sends a `content` snippet.
fn has_content(row: &Map<String, Value>) -> bool {
    row.contains_key("content")
}

/// A row that names no `matchString`.
fn lacks_match(row: &Map<String, Value>) -> bool {
    !row.contains_key("matchString")
}

/// An operation that reads one item: its tool, its name, the fields that name
/// the item, and the fields of other operations that only say again which
/// item that is.
type Restated = (
    ToolId,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// The fields that choose among items, on a row that names its one item: the
/// item is read whole without them and the answer states what it is, so they
/// are dropped and said even where they would contradict it. A field that
/// picks what comes back of the item is not listed, and stays refused: a
/// version picks the verdict an advisory or a package page gets, `include`
/// picks files of a pull request.
pub(super) const RESTATED: &[Restated] = &[
    (
        ToolId::SecurityCheck,
        "advisory",
        &["id"],
        &["ecosystem", "packageName", "url"],
    ),
    (
        ToolId::SecurityCheck,
        "commit",
        &["ref"],
        &["ecosystem", "packageName", "version", "release", "url"],
    ),
    (
        ToolId::SecurityCheck,
        "package",
        &["ecosystem", "packageName"],
        &["owner", "repo", "url"],
    ),
    (
        ToolId::SecurityCheck,
        "url",
        &["url"],
        &["ecosystem", "packageName", "owner", "repo"],
    ),
    (
        ToolId::SecurityCheck,
        "repository",
        &["owner", "repo"],
        &["url"],
    ),
    (
        ToolId::GhGetHistoryItem,
        "pullRequest",
        &["number"],
        &["ref", "baseRef", "headRef"],
    ),
    (
        ToolId::GhGetHistoryItem,
        "compare",
        &["baseRef", "headRef"],
        &["ref"],
    ),
    (
        ToolId::GhGetHistoryItem,
        "workflowRun",
        &["runId"],
        &["ref", "headRef"],
    ),
    (
        ToolId::ArtifactSearch,
        "resolve",
        &["packageName"],
        &["keywords"],
    ),
    (
        ToolId::StructureSearch,
        "syntaxTree",
        &["path"],
        &WALK_SCOPE,
    ),
    (
        ToolId::StructureSearch,
        "syntaxTree",
        &["content"],
        &WALK_SCOPE,
    ),
];

/// What chooses the files of a walk, on a read of one.
const WALK_SCOPE: [&str; 6] = [
    "include",
    "exclude",
    "extensions",
    "defaultExcludes",
    "includeIgnored",
    "includeHidden",
];

/// Whether `field` only says again which item `row`, of `operation`, names
/// ([`RESTATED`]).
fn restates(id: ToolId, operation: &str, row: &Map<String, Value>, field: &str) -> bool {
    RESTATED.iter().any(|(tool, reads, named_by, restated)| {
        *tool == id
            && *reads == operation
            && restated.contains(&field)
            && named_by.iter().all(|name| row.contains_key(*name))
    })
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

/// Whether `value` is the default `field` declares (for `operation`, else in
/// every form that declares one): sent or left out, it says the same.
fn is_default(id: ToolId, operation: Option<&str>, field: &str, value: &Value) -> bool {
    query_schema_value(id, operation, field, "default") == Some(value)
}

/// Removes `field` from a row that takes no meaning from it, said of the row
/// unless it asked for nothing: its default, or a view switch sent off
/// (`bots:false` filters, so it is said). An object that holds another field
/// stays until that field is in its place ([`super::misplaced`]). Whether it
/// went.
fn drop_field(
    id: ToolId,
    (index, row): (usize, &mut Map<String, Value>),
    field: &str,
    why: &str,
    said: &mut Vec<Note>,
) -> bool {
    let Some(value) = row.get(field) else {
        return false;
    };
    if holds_another_field(id, field, value) {
        return false;
    }
    let operation = row
        .get("operation")
        .and_then(Value::as_str)
        .filter(|operation| operations(id).taking(field).contains(operation));
    let shapes = !narrows(id, field);
    let off = *value == Value::Bool(false) && shapes;
    // Another operation's default is a filter this one does not apply.
    let says_nothing = (operation.is_some() || shapes) && is_default(id, operation, field, value);
    if !off && !says_nothing {
        said.push((Some(index), format!("{field} dropped: {why}")));
    }
    row.shift_remove(field);
    true
}

/// Each row's ignored field ([`IGNORED`]) removed and said. Whether any went.
pub(super) fn drop_ignored(id: ToolId, request: &mut Value, said: &mut Vec<Note>) -> bool {
    let mut changed = false;
    for (index, row) in rows(request).into_iter().flatten().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        for (tool, field, why, ignored) in IGNORED.iter().copied() {
            if tool == id && ignored(fields) {
                changed |= drop_field(id, (index, fields), field, why, said);
            }
        }
    }
    changed
}

/// A row's fields only other operations of its tool take, removed and said
/// when they do not narrow the answer ([`narrows`]) or say again which item
/// the row names ([`RESTATED`]); the rest stay, for validation to refuse
/// naming the operations that take them, another operation's default too: this
/// one answers wider than that default. Runs after the row's values are read,
/// so the operation it compares is the one the row means. Whether a row
/// changed.
pub(super) fn drop_operation_only(id: ToolId, request: &mut Value, said: &mut Vec<Note>) -> bool {
    let operations = operations(id);
    let private = crate::contracts::state_fields(id);
    let mut changed = false;
    for (index, row) in rows(request).into_iter().flatten().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        changed |= read_listed_repository(id, (index, fields), said);
        // Only an operation spelled as a contract value: another spelling is
        // validation's to read or refuse, and must not lose fields first.
        let operation = match fields.get("operation") {
            Some(operation) => operation.as_str(),
            None => query_schema_value(id, None, "operation", "default").and_then(Value::as_str),
        }
        .filter(|operation| operations.all.contains(operation))
        .map(str::to_owned);
        let Some(operation) = operation else {
            continue;
        };
        let idle: Vec<(String, &[&str])> = fields
            .iter()
            .map(|(field, _)| (field, operations.taking(field)))
            .filter(|(field, ops)| {
                !ops.is_empty()
                    && !ops.contains(&operation.as_str())
                    && !private.contains(*field)
                    && (!narrows(id, field) || restates(id, &operation, fields, field))
            })
            .map(|(field, ops)| (field.clone(), ops))
            .collect();
        for (field, ops) in idle {
            let why = operation_need(ops, &operation);
            changed |= drop_field(id, (index, fields), &field, &why, said);
        }
    }
    changed
}

/// A ghSearchRepo listing that names one repository means that repository:
/// read as `get`, not as the owner's whole listing, unless it narrows that
/// listing by a field `get` does not take. Whether it was read so.
fn read_listed_repository(
    id: ToolId,
    (index, row): (usize, &mut Map<String, Value>),
    said: &mut Vec<Note>,
) -> bool {
    let operations = operations(id);
    let names_one = match row.get("repo") {
        Some(Value::String(_)) => true,
        Some(Value::Array(names)) => matches!(names.as_slice(), [Value::String(_)]),
        _ => false,
    };
    if id != ToolId::GhSearchRepo
        || row.get("operation").and_then(Value::as_str) != Some("list")
        || !names_one
        || row
            .keys()
            .any(|field| narrows(id, field) && !operations.taking(field).contains(&"get"))
    {
        return false;
    }
    row.insert("operation".to_owned(), Value::String("get".to_owned()));
    said.push((
        Some(index),
        "operation list read as get: repo names one repository".to_owned(),
    ));
    true
}

/// Each row's `extensions` item written with one leading dot (`.ts`), or in
/// a listing as the glob of every name with that suffix (`*.ts`), read as the
/// suffix (`ts`), said of its row; `d.ts` and other globs are left to
/// validation, which refuses them. Whether any was read so.
pub(super) fn read_extension_dots(id: ToolId, request: &mut Value, said: &mut Vec<Note>) -> bool {
    if !matches!(id, ToolId::StructureSearch | ToolId::GhSearchCode) {
        return false;
    }
    let mut changed = false;
    for (index, row) in rows(request).into_iter().flatten().enumerate() {
        let Some(items) = row.get_mut("extensions").and_then(Value::as_array_mut) else {
            continue;
        };
        for (at, item) in items.iter_mut().enumerate() {
            let Some(bare) = item
                .as_str()
                .and_then(|text| {
                    text.strip_prefix("*.")
                        .filter(|_| id == ToolId::StructureSearch)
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
            changed = true;
        }
    }
    changed
}

/// Validate a single row in a 1-row batch and return its validation error count.
fn single_row_issues(id: ToolId, row: &Value) -> Option<usize> {
    let batch = serde_json::json!({ "queries": [row] });
    validate_batch(id.as_str(), batch, Caller::Internal)
        .ok()
        .map(|(_, issues)| issues.rows.first().map_or(0, Vec::len))
}

/// The empty texts and objects of `row` that may go, each with whether it is
/// said: an empty text that would have narrowed the answer (`repo` of an
/// owner's search), for a script's variable may be empty; of a field with a
/// list of literals it picks none, as an absent one does. One that names what is read stays when nothing else does (an
/// empty `content` without a `path` is no search of the workspace), and is a
/// filler beside the field sent instead of it.
fn fillers(id: ToolId, row: &Map<String, Value>) -> Vec<(String, bool)> {
    let operations = operations(id);
    let operation = row.get("operation").and_then(Value::as_str);
    let taken = |field: &str| {
        operation.is_none_or(|operation| operations.taking(field).contains(&operation))
    };
    let empty = row.iter().filter(|(_, value)| is_empty(value));
    empty
        .filter_map(|(field, value)| {
            let mut instead = alternatives(id, field);
            instead.retain(|other| taken(other));
            let named = instead
                .iter()
                .any(|other| row.get(*other).is_some_and(|held| !is_empty(held)));
            let defaulted = query_schema_value(id, operation, field, "default").is_some();
            if taken(field) && !instead.is_empty() && !named && !defaulted {
                return None;
            }
            let free = query_schema_value(id, operation, field, "enum").is_none();
            let widens = free && value.is_string() && taken(field) && narrows(id, field);
            Some((field.clone(), widens && !named))
        })
        .collect()
}

/// Each row's empty text or object removed: it says what an absent field
/// says, and is said when that answers wider ([`fillers`]). A field the row's
/// form requires stays, so validation still names it.
pub(super) fn drop_empty_optionals(id: ToolId, request: &mut Value, said: &mut Vec<Note>) {
    for (index, row) in rows(request).into_iter().flatten().enumerate() {
        let empty = row
            .as_object()
            .map_or_else(Vec::new, |row| fillers(id, row));
        if empty.is_empty() {
            continue;
        }
        let Some(mut baseline) = single_row_issues(id, row) else {
            continue;
        };
        // Test removing each empty field individually against this single row:
        // keep a field removed ONLY when removing that field alone strictly
        // reduces the row's validation errors.
        for (field, widens) in empty {
            let removed = row
                .as_object_mut()
                .and_then(|fields| fields.shift_remove(&field));
            let Some(value) = removed else {
                continue;
            };
            match single_row_issues(id, row) {
                Some(after) if after < baseline => {
                    baseline = after;
                    if widens {
                        said.push((Some(index), format!("{field} dropped: it is empty")));
                    }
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
