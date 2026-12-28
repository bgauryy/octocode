//! Strict input with schema-derived leniency. A request is validated as
//! sent; the only other readings are the ones the contract's schema alone
//! implies and that give the value exactly one typed reading:
//!
//! - the rows without their envelope: a bare row, a bare list of rows, one
//!   row for `queries`;
//! - a value where a list of such values is declared: that one-item list;
//! - a list of one where a single value is declared: its item;
//! - a text holding JSON of the declared type: that JSON value;
//! - an enum literal in another letter case or separator style;
//! - a text outside an enum that names a flag beside it (`state:"merged"` and
//!   `isMerged`): that flag, and said;
//! - an integral float (`3.0`) where only an integer is declared: the integer;
//! - a `[lower, upper]` pair where an object of two ordered fields is
//!   declared (`x-order`): that object;
//! - one value where an object is declared and the value fills one field of
//!   it: that object (`"bytes"` for `sort`, a rule's pattern); one count of
//!   context lines: both sides;
//! - a range as GitHub's search writes it (`>500`, `10..50`): its two ends;
//! - a repository named in one value (`owner/name`): `owner` and `repo`
//!   ([`repository`]);
//! - a `matchString` item of a regex row that parses only with its unpaired
//!   brackets read as text (`def route(`): those brackets escaped;
//! - an empty text or object for an optional field: the field absent, and
//!   said when the text could have narrowed the answer;
//! - a field that cannot change which rows come back, where the row cannot
//!   use it (`sort` on a tree): dropped, and said. One that narrows the answer
//!   (a filter, a scope, a ref) is never dropped: the call is refused
//!   ([`ignored`]);
//! - a sort direction spelled out (`descending`): its literal (`desc`);
//! - a plain date at an end of a time range: that UTC day's first or last
//!   instant ([`dates`]);
//! - a command that names several paths (`rg x a b`): one row per path, and
//!   said; one that caps each file's hits (`-m 2`): the same without its cap,
//!   and said;
//! - a page size beside a cursor, or a cursor as the one row of `queries`:
//!   the cursor alone; an empty cursor beside the rows: the rows alone;
//! - a row without its `operation`, where one operation alone takes it: that
//!   operation ([`operation`]);
//! - a field one level from the one free place that declares it (`matchIn`
//!   beside `filters`): that place ([`misplaced`]);
//! - a field sent in its place and beside it: once, when both say the same or
//!   it cannot change which rows come back ([`misplaced`]).
//!
//! A call says, in one warning, each reading that changed what a value means
//! (a regex bracket read as text, a page size not applied) and each field
//! read in another place; the other readings, bare fields as one row among
//! them, change no value or meaning and are made silently. A row that still
//! fails is refused as read, for what is still wrong with it. None is applied
//! to a call that bills. No field is read under another name or inferred: an
//! undeclared field with no one place is refused, and the refusal names the
//! declared one.

use serde_json::{Map, Value};

use super::issue::ValidationIssue;
use super::validate::{Keeping, refused};
use crate::id::ToolId;

mod beside_cursor;
mod dates;
mod ignored;
mod integers;
mod misplaced;
mod notes;
mod operation;
mod repository;
pub use beside_cursor::{BesideCursor, drop_unopened_page_size, read_beside_cursor};

/// One lenient reading, said of the row it was made on (`None`: the
/// request): the field and how it was read ([`notes::per_call`] joins them).
type Note = (Option<usize>, String);

/// `input` as the contract takes it, with one warning naming the readings
/// that changed what a value means (a regex bracket read as text, a page size
/// not applied) and the fields read in another place; a reading that changes
/// no value or meaning (bare fields as
/// one row, a bare list or a `queries` object or text, JSON text, a one-item
/// list, an integral float, a letter case, an ordered pair, a cursor in its
/// row) is made silently. Otherwise unchanged,
/// so validation names what is wrong with what was sent.
pub fn normalized_input(tool_name: &str, input: Value) -> (Value, Vec<String>) {
    let (input, said, _quiet) = normalize(tool_name, input);
    (input, notes::per_call(said))
}

/// Every reading [`normalized_input`] makes, the silent ones included: what
/// tests of a reading's form check.
#[cfg(test)]
pub(crate) fn normalized_readings(tool_name: &str, input: Value) -> (Value, Vec<String>) {
    let (input, mut said, quiet) = normalize(tool_name, input);
    said.extend(quiet);
    (input, notes::per_call(said))
}

/// The request as read, the readings it states, and the ones it makes silently.
fn normalize(tool_name: &str, input: Value) -> (Value, Vec<Note>, Vec<Note>) {
    let _answers = Keeping::enter();
    let Some(id) = ToolId::from_name(tool_name) else {
        return (input, Vec::new(), Vec::new());
    };
    let (input, resumed) = cursor_alone(input);
    if let Some((note, said)) = resumed {
        let note = vec![(None, note)];
        return if said {
            (input, note, Vec::new())
        } else {
            (input, Vec::new(), note)
        };
    }
    let (mut said, mut quiet) = (Vec::new(), Vec::new());
    let mut input = input;
    // Nothing turns an invalid request into a billed one: a request that
    // bills in the shape it means runs only as sent.
    if bills(id) {
        let mut dropped = Vec::new();
        drop_row_brief(id, &mut input, &mut dropped);
        read_source_queries(&mut input);
        return (input, dropped, Vec::new());
    }
    let mut request = shaped(id, input, &mut quiet);
    if super::shared_scope::expand(id, &mut request).is_err() {
        // The envelope validator reports the conflict. A repair must never
        // move a shared field into a different row to make the request pass.
        return (request, said, quiet);
    }
    read_commands(id, &mut request, &mut said);
    drop_row_brief(id, &mut request, &mut said);
    repository::read_named(id, &mut request, &mut quiet);
    operation::read_implied(id, &mut request, &mut quiet);
    let read = read_rows_anywhere(tool_name, id, request);
    said.extend(read.said);
    quiet.extend(read.quiet);
    (read.request, said, quiet)
}

/// [`read_rows`], with a field sent beside the place that declares it read in
/// that place ([`misplaced`]).
fn read_rows_anywhere(tool_name: &str, id: ToolId, mut request: Value) -> Read {
    let read = read_rows(tool_name, id, request.clone());
    if !read.refused {
        return read;
    }
    let judge = misplaced::Judge {
        read: &|call| read_rows(tool_name, id, call.clone()).request,
        issues: &|read| refused(tool_name, read),
    };
    let Some(mut moved) = misplaced::read_misplaced(id, &mut request, &read.request, &judge) else {
        return read;
    };
    let mut read = read_rows(tool_name, id, request);
    if read.refused {
        drop_refused_notes(tool_name, &read.request, [&mut moved]);
    }
    moved.append(&mut read.said);
    read.said = moved;
    read
}

/// A shaped request with its rows' values read.
struct Read {
    request: Value,
    said: Vec<Note>,
    quiet: Vec<Note>,
    /// Validation refuses some of it as read: a field in another place may be
    /// why.
    refused: bool,
}

/// `request` with every reading made that leaves each field where it is. A
/// row's values are read before its fields are judged, so a field is dropped
/// or kept for what the row means (`sections:"comments"` holds a discussion),
/// and a field dropped can have hidden the next reading: a row still refused
/// is read again until nothing changes. Each such change drops a field or
/// reads one for good, so the passes end.
fn read_rows(tool_name: &str, id: ToolId, mut request: Value) -> Read {
    let (mut said, mut quiet) = (Vec::new(), Vec::new());
    let mut made = (Vec::new(), Vec::new());
    let mut refused = false;
    while request.get("queries").is_some_and(Value::is_array) {
        ignored::drop_empty_optionals(id, &mut request, &mut made.0);
        (request, refused) = read_values(tool_name, id, request, (&mut made.0, &mut made.1));
        let mut changed = ignored::read_extension_dots(id, &mut request, &mut said);
        changed |= ignored::drop_ignored(id, &mut request, &mut said);
        changed |= ignored::drop_operation_only(id, &mut request, &mut said);
        if !(refused && changed) {
            break;
        }
    }
    // A row is judged once the fields of another operation are gone: with
    // them it only seemed to fail, and its readings are said.
    if refused {
        refused = drop_refused_notes(tool_name, &request, [&mut made.0, &mut made.1]);
    }
    said.extend(made.0);
    quiet.extend(made.1);
    read_integral_floats(id, &mut request, &mut quiet);
    read_unpaired_brackets(&mut request, &mut said);
    Read {
        request,
        said,
        quiet,
        refused,
    }
}

/// `notes` without those of a row `request` is refused for, whose refusal is
/// its answer, and without the request's own when no row runs. Whether
/// anything is refused.
fn drop_refused_notes<const N: usize>(
    tool_name: &str,
    request: &Value,
    notes: [&mut Vec<Note>; N],
) -> bool {
    let Some(issues) = refused(tool_name, request) else {
        return false;
    };
    let fails = |row: usize| {
        let row = row.to_string();
        issues
            .iter()
            .any(|issue| matches!(issue.path.as_slice(), [_, index, ..] if *index == row))
    };
    let rows = request
        .get("queries")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let none_runs = (0..rows).all(fails);
    for notes in notes {
        notes.retain(|(row, _)| !row.map_or(none_runs, fails));
    }
    !issues.is_empty()
}

/// Each command no one row states as the rows that answer it
/// ([`read_commands`](super::text_query::read_commands)): one per path it
/// names, said with their places and that of the row sent after them, and
/// without its cap on each file's hits, said too. Made before any other
/// reading of a row, so every later note names a row by the place its answer
/// has.
fn read_commands(id: ToolId, request: &mut Value, said: &mut Vec<Note>) {
    let Some(limit) = super::schema_facts::batch_limit(id) else {
        return;
    };
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    let Some((read, commands)) = super::text_query::read_commands(id, rows, limit) else {
        return;
    };
    *rows = read;
    let count = rows.len();
    for command in commands {
        let (first, paths) = (command.first, command.paths);
        if command.uncapped {
            let note = "rgCommand -m dropped: every hit is returned, paged by size";
            said.extend((first..first + paths).map(|row| (Some(row), note.to_owned())));
        }
        if paths < 2 {
            continue;
        }
        let next = first + paths;
        let after = if next < count {
            format!("; the query sent after it is queries[{next}]")
        } else {
            String::new()
        };
        said.push((
            None,
            format!(
                "a command of {paths} paths as one query per path, queries[{first}] to queries[{}]{after}",
                next - 1
            ),
        ));
    }
}

/// The brief ([`BRIEF_FIELDS`](super::BRIEF_FIELDS)) sent in a row: it is
/// the call's, stated once beside `queries`, so a row's is dropped and said,
/// and the note names where it goes. Nothing is moved: a call holds one
/// brief. A tool that bills keeps a row's `mainGoal`, which its judge reads,
/// for validation to refuse, so a billed call never runs without the goal it
/// was sent with; its row's `reasoning`, read by nothing, is dropped.
fn drop_row_brief(id: ToolId, request: &mut Value, said: &mut Vec<Note>) {
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        let gone: Vec<&str> = super::BRIEF_FIELDS
            .into_iter()
            .filter(|field| !(bills(id) && *field == "mainGoal"))
            .filter(|field| fields.shift_remove(*field).is_some())
            .collect();
        let them = if gone.len() == 1 { "it" } else { "them" };
        if !gone.is_empty() {
            said.push((
                Some(index),
                format!(
                    "{} dropped: state {them} once per call, beside queries",
                    gone.join(", ")
                ),
            ));
        }
    }
}

/// Each regex row's `matchString` item or `nameRegex` that does not compile,
/// but does with its unpaired brackets read as text
/// ([`with_unpaired_as_text`](octocode_engine::search::text_pattern::with_unpaired_as_text)):
/// that reading, said of the item with the original input quoted. A literal
/// row has no regex to read.
fn read_unpaired_brackets(request: &mut Value, notes: &mut Vec<Note>) {
    use octocode_engine::search::text_pattern::{validate_text_pattern, with_unpaired_as_text};
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    let repair =
        |item: &mut Value, label: &str, pcre2: bool, notes: &mut Vec<Note>, index: usize| {
            let Some(text) = item.as_str() else {
                return;
            };
            if validate_text_pattern(text, false, pcre2).valid {
                return;
            }
            let Some(read) = with_unpaired_as_text(text)
                .filter(|read| validate_text_pattern(read, false, pcre2).valid)
            else {
                return;
            };
            notes.push((Some(index), format!("{label} `{text}` as `{read}`")));
            *item = Value::String(read);
        };
    for (index, row) in rows.iter_mut().enumerate() {
        if let Some(name_regex) = row.get_mut("nameRegex") {
            repair(name_regex, "nameRegex", false, notes, index);
        }
        let pcre2 = match row.get("regexEngine").and_then(Value::as_str) {
            Some("rust") => false,
            Some("pcre2") => true,
            _ => continue,
        };
        let Some(items) = row.get_mut("matchString").and_then(Value::as_array_mut) else {
            continue;
        };
        for (at, item) in items.iter_mut().enumerate() {
            repair(item, &format!("matchString[{at}]"), pcre2, notes, index);
        }
    }
}

/// Each row's integral floats where an integer is declared
/// ([`integers::read_integral_floats`]).
fn read_integral_floats(id: ToolId, request: &mut Value, notes: &mut Vec<Note>) {
    let Ok(tool) = super::tool_contract(id) else {
        return;
    };
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    for (index, row) in rows.iter_mut().enumerate() {
        integers::read_integral_floats(&tool["querySchema"], index, row, notes);
    }
}

/// Each source query of a billed request's rows (`source`, each
/// `resources` entry, each asset's `source`) read as its own tool reads the
/// same row ([`normalize`] of `{tool, queries:[query]}`), so one field is
/// one validation wherever its row is sent: a `ranges` a direct
/// ghGetFileContent call takes as a text holding its array is taken so as a
/// source too (D1, 2026-12-16). Only the readings a direct call makes
/// silently, each of a value the field already holds, are made: a reading
/// the tool would say (it may change what the value means) or one that adds
/// or drops a field leaves the query as sent, for validation to judge.
fn read_source_queries(request: &mut Value) {
    let Some(rows) = request.get_mut("queries").and_then(Value::as_array_mut) else {
        return;
    };
    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
        let mut sources: Vec<&mut Value> = Vec::new();
        for (field, value) in row.iter_mut() {
            match field.as_str() {
                "source" => sources.push(value),
                "resources" => sources.extend(
                    value
                        .as_object_mut()
                        .into_iter()
                        .flat_map(|entries| entries.values_mut()),
                ),
                "assets" => sources.extend(
                    value
                        .as_object_mut()
                        .into_iter()
                        .flat_map(|assets| assets.values_mut())
                        .filter_map(|asset| asset.get_mut("source")),
                ),
                _ => {}
            }
        }
        for source in sources {
            let Some(tool) = source
                .get("tool")
                .and_then(Value::as_str)
                .map(str::to_owned)
            else {
                continue;
            };
            let Some(query) = source.get_mut("query").filter(|query| query.is_object()) else {
                continue;
            };
            let Some(id) = ToolId::from_name(&tool).filter(|id| !bills(*id)) else {
                continue;
            };
            let sent = serde_json::json!({ "queries": [query.clone()] });
            let (read, said, _quiet) = normalize(id.as_str(), sent);
            let Some(read) = read["queries"].get(0).filter(|_| said.is_empty()) else {
                continue;
            };
            let same_fields = |a: &Value, b: &Value| {
                let fields = |value: &Value| {
                    value.as_object().map(|fields| {
                        fields
                            .keys()
                            .cloned()
                            .collect::<std::collections::BTreeSet<_>>()
                    })
                };
                fields(a) == fields(b)
            };
            if same_fields(read, query) {
                *query = read.clone();
            }
        }
    }
}

/// Whether running a request bills a classification provider: only a
/// clasify call does.
fn bills(id: ToolId) -> bool {
    id == ToolId::Clasify
}

/// An empty `cursor` (`null`, `""`) beside the rows, or beside a bare row's
/// fields, names no saved page: the rows are the request. With no row beside
/// it, it stays for validation to refuse.
fn drop_empty_cursor(id: ToolId, request: &mut Map<String, Value>, notes: &mut Vec<Note>) {
    let empty = request.get("cursor").is_some_and(|cursor| {
        cursor.is_null() || cursor.as_str().is_some_and(|token| token.trim().is_empty())
    });
    let holds_rows = request
        .keys()
        .any(|field| field == "queries" || super::query_declares(id, field));
    if empty && holds_rows {
        request.shift_remove("cursor");
        notes.push((None, "an empty cursor as none".to_owned()));
    }
}

/// The envelope a request means: a bare row or list of rows wrapped, one
/// row or a text holding the rows for `queries` read as the list. Anything
/// else leaves the shape to validation: a row field beside `queries` is
/// refused, and the refusal says it goes in the rows.
fn shaped(id: ToolId, input: Value, notes: &mut Vec<Note>) -> Value {
    let mut request = match input {
        Value::Array(rows) if !rows.is_empty() && rows.iter().all(Value::is_object) => {
            let mut request = Map::new();
            request.insert("queries".to_owned(), Value::Array(rows));
            notes.push((None, "bare list as {\"queries\":[…]}".to_owned()));
            request
        }
        Value::Object(request) => request,
        other => return other,
    };
    drop_empty_cursor(id, &mut request, notes);
    // An empty `queries` beside row fields holds no row: the bare fields are
    // its one reading (2026-11-24: workflow W3's first call, 3 of 3 runs).
    if request
        .get("queries")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
        && request
            .keys()
            .any(|field| field != "queries" && super::query_declares(id, field))
    {
        request.remove("queries");
    }
    if let Some(queries) = request.get_mut("queries") {
        let rows = match queries {
            Value::Object(_) => Some(Value::Array(vec![queries.take()])),
            Value::String(text) => serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_array),
            _ => None,
        };
        if let Some(rows) = rows {
            *queries = rows;
            notes.push((None, "queries as an array of rows".to_owned()));
        }
    } else if request.contains_key("cursor") {
        // A cursor call is the cursor alone (a page size sent beside it is
        // dropped once the cursor opens); a query field beside it is read against
        // the cursor's saved query ([`read_beside_cursor`]).
        return Value::Object(request);
    } else {
        // A field neither the rows nor the envelope declare travels with the
        // row, so its refusal names it in queries[0] beside that row's own
        // repair; an object with no row field stays as sent.
        let declared_envelope = envelope_fields(id);
        let (envelope, row): (Map<_, _>, Map<_, _>) =
            request.into_iter().partition(|(field, _)| {
                !super::query_declares(id, field)
                    && declared_envelope.iter().any(|known| known == field)
            });
        if !row.keys().any(|field| super::query_declares(id, field)) {
            let mut unchanged = row;
            unchanged.extend(envelope);
            return Value::Object(unchanged);
        }
        request = envelope;
        request.insert("queries".to_owned(), Value::Array(vec![Value::Object(row)]));
        // Silent like the other envelope readings. Saying it did not make
        // callers batch: on 2026-12-02 agents sent bare fields again in 166 of
        // the 176 calls they made after this warning, across two benchmark
        // rounds, and it cost every one of those replies about 80 characters.
        notes.push((None, "bare fields as {\"queries\":[{…}]}".to_owned()));
    }
    Value::Object(request)
}

/// The request's own fields, `queries` aside.
fn envelope_fields(id: ToolId) -> Vec<String> {
    super::tool_contract(id)
        .map(|tool| {
            let input = &tool["inputSchema"];
            super::schema_facts::property_names(input, &input["$defs"])
                .into_iter()
                .filter(|field| *field != "queries")
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The value readings of a shaped request: each issue validation reports
/// that the schema gives one reading ([`read_value`]) is read so, once. A
/// reading can show the next (a discriminator in another letter case hides
/// what its form says of the other fields), so the request as read is
/// validated again and read on until a round reads nothing: every
/// independent reading of a row is made before the row is judged. A row
/// that still fails is judged as read, so its refusal names what is still
/// wrong with it (a selector in another case would otherwise hide the field
/// at fault behind the form it failed to select), and states no note
/// ([`drop_refused_notes`]). The whole request stays as sent when its
/// envelope still fails. Beside it, whether validation still refuses some of
/// it.
fn read_values(
    tool_name: &str,
    id: ToolId,
    input: Value,
    (said, quiet): (&mut Vec<Note>, &mut Vec<Note>),
) -> (Value, bool) {
    let Some(mut issues) = refused(tool_name, &input) else {
        return (input, false);
    };
    let Ok(tool) = super::tool_contract(id) else {
        return (input, false);
    };
    const MAX_READ_VALUE_ROUNDS: usize = 16;
    let query = &tool["querySchema"];
    let mut read = input.clone();
    // Each note with whether it is said (a reading that may change what
    // the caller meant) or made silently.
    let mut made: Vec<(Note, bool)> = Vec::new();
    for _ in 0..MAX_READ_VALUE_ROUNDS {
        let before = made.len();
        for issue in issues.iter() {
            if let Some((note, stated)) = read_value((id, query), &mut read, issue) {
                made.push(((row_of(&issue.path), note), stated));
            }
        }
        if made.is_empty() {
            return (input, !issues.is_empty());
        }
        let Some(after) = refused(tool_name, &read) else {
            return (input, false);
        };
        issues = after;
        if made.len() == before {
            break;
        }
    }
    if !issues.envelope.is_empty() {
        return (input, true);
    }
    let refused = issues.rows.iter().any(|row| !row.is_empty());
    for (note, stated) in made {
        if stated {
            said.push(note);
        } else {
            quiet.push(note);
        }
    }
    (read, refused)
}

/// The row a path lies in (`queries.<n>.…`).
fn row_of(path: &[String]) -> Option<usize> {
    match path {
        [queries, index, _, ..] if queries == "queries" => index.parse().ok(),
        _ => None,
    }
}

/// `path` below its row, or below the request.
fn below_row(path: &[String]) -> &[String] {
    match row_of(path) {
        Some(_) => &path[2..],
        None => path,
    }
}

/// The one reading the schema gives the value `issue` refuses, applied to
/// `input`, and its warning: a value for a list of them or a text holding
/// the declared JSON ([`lenient_value`](super::validate::lenient_value)), a
/// list of one for the value it holds ([`one_item`](super::validate::one_item)),
/// an enum literal in another case or separator style, or a plain date for
/// the day it names ([`dates::whole_day`]). A member an
/// object requires is never filled from the object's default: that default
/// says what omitting the whole object means, and the member can decide
/// what the others mean (`sort:{"order":"desc"}` lacks the key it ranks by).
fn read_value(
    (id, query): (ToolId, &Value),
    input: &mut Value,
    issue: &ValidationIssue,
) -> Option<(String, bool)> {
    let label = || notes::label(below_row(&issue.path));
    // A command that is no text is refused before a schema reads it.
    if issue.rule_id == "input.text-query" {
        let slot = input.pointer_mut(&crate::json_pointer::of(&issue.path))?;
        let [command @ Value::String(_)] = slot.as_array()?.as_slice() else {
            return None;
        };
        *slot = command.clone();
        return Some((format!("{} as its one item", label()), false));
    }
    let (schema, received) = (issue.schema.as_ref()?, issue.received.as_ref()?);
    if issue.rule_id == "schema.pattern" {
        let meant = dates::whole_day(issue.path.last()?, schema, received)?;
        let slot = input.pointer_mut(&crate::json_pointer::of(&issue.path))?;
        if *slot != *received {
            return None;
        }
        let note = format!("{} as {}", label(), meant.as_str()?);
        *slot = meant;
        return Some((note, true));
    }
    if let Some(note) = flat_pair(query, input, issue) {
        return Some((note, false));
    }
    if let Some(note) = named_flag((id, query), input, issue) {
        return Some((note, true));
    }
    let one_item = || super::validate::one_item(query, schema, received);
    let defs = &query["$defs"];
    let typed = |schema| super::validate::lenient_value(schema, defs, received);
    // The issue holds one form of a field that takes several (`sort`).
    let any_form = || {
        super::validate::schemas_at(query, defs, below_row(&issue.path))
            .into_iter()
            .find_map(typed)
    };
    let meant = match issue.rule_id.as_str() {
        "schema.type" => typed(schema).or_else(one_item).or_else(any_form)?,
        "schema.enum" => super::validate::literal_reading(schema, received).or_else(one_item)?,
        "schema.const" | "schema.union" => one_item()?,
        _ => return None,
    };
    let slot = input.pointer_mut(&crate::json_pointer::of(&issue.path))?;
    if *slot != *received {
        return None;
    }
    let label = label();
    let note = match words_as_one_keyword(&issue.path, received, &meant) {
        Some(words) => (notes::one_keyword(&label, &meant, &words), true),
        None => (notes::reading(&label, received, &meant), false),
    };
    *slot = meant;
    Some(note)
}

/// A text outside an enum that names a flag beside it (`state: "merged"` and
/// `isMerged`): that flag, where the row's operation takes it and the row does
/// not set it, and its note.
fn named_flag(
    (id, query): (ToolId, &Value),
    input: &mut Value,
    issue: &ValidationIssue,
) -> Option<String> {
    let text = (issue.rule_id == "schema.enum")
        .then_some(issue.received.as_ref()?)?
        .as_str()?;
    let (field, holder) = issue.path.split_last()?;
    let row = input.get("queries")?.get(row_of(holder)?)?;
    let defs = &query["$defs"];
    let holders = super::validate::schemas_at(query, defs, below_row(holder));
    let flag = super::validate::flag_named(&holders, defs, text)?.to_owned();
    let place = [below_row(holder), std::slice::from_ref(&flag)].concat();
    if !super::validate::takes(id, row, &place)
        || row.pointer(&crate::json_pointer::of(&place)).is_some()
    {
        return None;
    }
    let object = input
        .pointer_mut(&crate::json_pointer::of(holder))?
        .as_object_mut()?;
    object.shift_remove(field);
    object.insert(flag, Value::Bool(true));
    Some(format!(
        "{} {text:?} as {}:true",
        notes::label(below_row(&issue.path)),
        notes::label(&place)
    ))
}

/// A list of ranges sent as one range's two numbers (`[130, 137]`), each
/// refused alone: the list holding that one range
/// ([`ordered_pair`](super::validate::ordered_pair)), and its note. Numbers
/// that do not ascend are no range, and stay refused.
fn flat_pair(query: &Value, input: &mut Value, issue: &ValidationIssue) -> Option<String> {
    let (item, list) = issue.path.split_last()?;
    item.parse::<usize>().ok()?;
    let schema = crate::contracts::resolve_ref(issue.schema.as_ref()?, &query["$defs"]);
    let slot = input.pointer_mut(&crate::json_pointer::of(list))?;
    let [lower, upper] = slot.as_array()?.as_slice() else {
        return None;
    };
    if lower.as_u64()? > upper.as_u64()? {
        return None;
    }
    let meant = Value::Array(vec![super::validate::ordered_pair(schema, slot)?]);
    let note = notes::reading(&notes::label(below_row(list)), slot, &meant);
    *slot = meant;
    Some(note)
}

/// The words of a `keywords` text holding whitespace that is read as the
/// one-item list holding it: one keyword, while the caller may have meant
/// each word as its own, which searches differently.
fn words_as_one_keyword(path: &[String], received: &Value, meant: &Value) -> Option<Vec<String>> {
    let text = received.as_str()?;
    let words = text
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    (path.last().is_some_and(|field| field == "keywords")
        && words.len() > 1
        && meant.as_array().is_some_and(|items| items.len() == 1))
    .then_some(words)
}

/// The page size a request sets; a cursor carries the one its walk was cut at.
const PAGE_SIZE: &str = "responseChars";

/// A cursor call sent as a row: the row's cursor lifted to the request. A
/// page size beside a cursor is read once the cursor opens, against the walk
/// it was issued for (`beside_cursor::drop_lone_page_size`). A query field
/// beside a cursor is read against the query the cursor restores
/// ([`read_beside_cursor`]); validation refuses any other.
fn cursor_alone(input: Value) -> (Value, Option<(String, bool)>) {
    let request = match input {
        Value::Object(request) => request,
        other => return (other, None),
    };
    // A cursor sent in the one row of `queries` is the cursor call: a cursor
    // is a whole request, never a query field. The row's other fields stand
    // beside it, read against the query the cursor restores
    // ([`read_beside_cursor`]).
    if let Some(lifted) = row_cursor(&request) {
        let note = "queries[0].cursor as {\"cursor\":\"…\"} alone".to_owned();
        return (Value::Object(lifted), Some((note, false)));
    }
    (Value::Object(request), None)
}

/// A request whose only field is `queries` holding one row with a text
/// `cursor`, as the cursor request: the cursor and the row's other fields
/// beside it.
fn row_cursor(request: &Map<String, Value>) -> Option<Map<String, Value>> {
    let [row] = request.get("queries")?.as_array()?.as_slice() else {
        return None;
    };
    let row = row.as_object()?;
    (request.len() == 1 && row.get("cursor").is_some_and(Value::is_string)).then(|| row.clone())
}

/// Longest text a note quotes whole; a longer one keeps its two ends.
const NOTE_TEXT_CHARS: usize = 40;
/// Items of a list a note shows before one `…` stands for the rest.
const NOTE_ITEMS: usize = 3;

/// `value` as a note quotes it: JSON in its own shape, a long text kept by
/// its two ends (`"first…last"`) and a long list by its first items, so a
/// note on any value still shows the form to send.
pub(super) fn sketch(value: &Value) -> String {
    match value {
        Value::String(text) if text.chars().count() > NOTE_TEXT_CHARS => {
            let chars: Vec<char> = text.chars().collect();
            let half = NOTE_TEXT_CHARS / 2;
            let ends: String = chars[..half]
                .iter()
                .chain(&['…'])
                .chain(&chars[chars.len() - half..])
                .collect();
            Value::String(ends).to_string()
        }
        Value::Array(items) => {
            let mut shown: Vec<String> = items.iter().take(NOTE_ITEMS).map(sketch).collect();
            if items.len() > NOTE_ITEMS {
                shown.push("…".to_owned());
            }
            format!("[{}]", shown.join(","))
        }
        Value::Object(fields) => {
            let shown: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("{}:{}", Value::String(name.clone()), sketch(value)))
                .collect();
            format!("{{{}}}", shown.join(","))
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
