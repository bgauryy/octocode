//! A query agents write as one text field (core's `textQuery`: localSearch's
//! `rgCommand`). Native checks and runs the structured query the text reads
//! as, so admission decodes each such row in place ([`read_row`]), and every
//! call native publishes for the tool is written back as text
//! ([`write_calls`]): agents see one form, in and out.

use super::rg_command::RgCommandError;
use super::{ValidationIssue, rg_command};
use crate::id::ToolId;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::sync::OnceLock;

/// Who sent the rows being checked, which decides the forms they may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Caller {
    /// A caller's request: a text-query tool's row is its text, and no row
    /// holds private progress.
    Agent,
    /// A row native built (a related call, a probe): either form, no
    /// private progress.
    Internal,
    /// A request an issued cursor restored: its rows hold their progress.
    Saved,
}

/// Why a call cannot be written as its tool's text: a query with no text
/// form, or a tool with no writer for its declared text field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextQueryError(String);

impl std::fmt::Display for TextQueryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for TextQueryError {}

impl From<RgCommandError> for TextQueryError {
    fn from(error: RgCommandError) -> Self {
        Self(error.to_string())
    }
}

/// The one text field `tool` takes its query in, as core declares it.
pub fn field(tool: ToolId) -> Option<&'static str> {
    static FIELDS: [OnceLock<Option<&'static str>>; ToolId::ALL.len()] =
        [const { OnceLock::new() }; ToolId::ALL.len()];
    *FIELDS[tool.index()]
        .get_or_init(|| super::tool_contract(tool).ok()?.get("textQuery")?.as_str())
}

/// The fields `tool`'s written rows hold beside its text, as core declares
/// them (`textQueryBeside`: localSearch's `minify`, which rg has no flag
/// for): each is a field of its query too, passed through as written.
pub fn beside(tool: ToolId) -> &'static [String] {
    static BESIDE: [OnceLock<Vec<String>>; ToolId::ALL.len()] =
        [const { OnceLock::new() }; ToolId::ALL.len()];
    BESIDE[tool.index()].get_or_init(|| {
        super::tool_contract(tool)
            .ok()
            .and_then(|contract| contract.get("textQueryBeside")?.as_array())
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

/// Every field a caller may write in a row of `tool`, a tool that takes its
/// query as one text: the text and what stands beside it.
pub fn authored(tool: ToolId) -> Option<Vec<String>> {
    let text = field(tool)?.to_owned();
    Some(
        std::iter::once(text)
            .chain(beside(tool).iter().cloned())
            .collect(),
    )
}

type Decode = fn(&str) -> Result<Map<String, Value>, RgCommandError>;
type Encode = fn(&Map<String, Value>) -> Result<String, RgCommandError>;

/// The reader and writer of a declared text field.
fn codec(field: &str) -> Option<(Decode, Encode)> {
    (field == rg_command::FIELD).then_some((rg_command::decode, rg_command::encode))
}

/// How a sentence names `field` set to `value` in a row of `tool`: the flag
/// the command writes for a walk switch of a tool taken as one command,
/// else `field:value`, the field as the tool's rows spell it.
pub fn stated(tool: ToolId, field: &str, value: &Value) -> String {
    if self::field(tool) == Some(rg_command::FIELD)
        && *value == Value::Bool(true)
        && let Some((_, word)) = rg_command::WALK_SWITCHES
            .iter()
            .find(|(name, _)| *name == field)
    {
        return (*word).to_owned();
    }
    format!("{field}:{value}")
}

/// `query` (a row of `tool`) as the query it states: a row written as the
/// tool's text read as its fields, the row's other fields kept; any other
/// row, and text that does not read, as it is. For a reader of a row the
/// runtime admitted as text (a clasify source, a finished call), which needs
/// the fields the text states.
pub fn read_query(tool: ToolId, query: &Value) -> Cow<'_, Value> {
    let read = || {
        let field = field(tool)?;
        let (decode, _) = codec(field)?;
        let object = query.as_object()?;
        let mut read = decode(object.get(field)?.as_str()?).ok()?;
        for (name, value) in object.iter().filter(|(name, _)| *name != field) {
            read.insert(name.clone(), value.clone());
        }
        Some(Value::Object(read))
    };
    read().map_or(Cow::Borrowed(query), Cow::Owned)
}

/// `input` (a request of `tool`) with each row read by [`read_query`].
pub fn read_input(tool: ToolId, input: &mut Value) {
    let rows = input.get_mut("queries").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        if let Cow::Owned(read) = read_query(tool, row) {
            *row = read;
        }
    }
}

/// What [`read_row`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// The row is the structured query (or its tool takes no text).
    Structured,
    /// The row was its text field, now the query it reads as.
    Decoded(&'static str),
}

/// `row` of `tool` as the query native checks: a row holding the tool's
/// text field is replaced by the query the text reads as. A saved row keeps
/// the private progress its cursor restored beside the text. A structured
/// row from an agent is refused with the text that states it.
pub(crate) fn read_row(
    tool: ToolId,
    row: &mut Value,
    caller: Caller,
    path: &[String],
) -> Result<Read, Box<ValidationIssue>> {
    let Some(field) = field(tool) else {
        return Ok(Read::Structured);
    };
    let Some(object) = row.as_object_mut() else {
        return Ok(Read::Structured);
    };
    let refuse = |path: Vec<String>, message: String| Box::new(issue(path, message));
    let at = |segment: &str| {
        let mut at = path.to_vec();
        at.push(segment.to_owned());
        at
    };
    let request = request_fields(tool);
    let Some(text) = object.get(field) else {
        // A row of request fields alone (a cursor sent in a row) is
        // answered by the rule for request fields, which says where each
        // goes. An empty row sends no command: refused as one, never by the
        // fields the command reads as.
        if caller != Caller::Agent
            || (!object.is_empty() && object.keys().all(|name| request.contains(name)))
        {
            return Ok(Read::Structured);
        }
        let (kept, query): (Map<String, Value>, Map<String, Value>) = object
            .iter()
            .filter(|(name, _)| !request.contains(*name))
            .map(|(name, value)| (name.clone(), value.clone()))
            .partition(|(name, _)| beside(tool).contains(name));
        let written = repaired(tool, field, query)
            .map(|text| {
                let mut row = Map::from_iter([(field.to_owned(), Value::String(text))]);
                row.extend(kept);
                format!(": send {}", Value::Object(row))
            })
            .unwrap_or_default();
        return Err(refuse(
            path.to_vec(),
            format!(
                "{} takes its whole query as one command, {field}{written}.",
                tool.as_str()
            ),
        ));
    };
    let Some(text) = text.as_str() else {
        return Err(refuse(
            at(field),
            format!("{field} is one command as text, such as \"rg -w NAME src\"."),
        ));
    };
    // Beside the text a row holds only what is no part of the query: a
    // saved row's progress, and a request field, which the rule for
    // request fields refuses saying where it goes.
    let progress = super::state_fields(tool);
    for name in object.keys().filter(|name| *name != field) {
        if (caller == Caller::Saved && progress.contains(name))
            || request.contains(name)
            || beside(tool).contains(name)
        {
            continue;
        }
        if super::query_declares(tool, name) {
            return Err(refuse(
                at(name),
                format!("{field} is the whole query: {}", in_command(name)),
            ));
        }
        // Any other field is unknown, worded as every tool words one.
        return Err(Box::new(ValidationIssue {
            rule_id: "schema.unknown-field".into(),
            path: at(name),
            message: format!("Unknown field: {name}"),
            schema: Some(serde_json::json!({"knownFields": authored(tool)})),
            received: None,
        }));
    }
    let (decode, _) = codec(field).ok_or_else(|| {
        refuse(
            at(field),
            format!(
                "No reader for {field}: the contract declares a text field native cannot read."
            ),
        )
    })?;
    let mut query = decode(text).map_err(|error| refuse(at(field), error.to_string()))?;
    for (name, value) in object.iter().filter(|(name, _)| *name != field) {
        query.insert(name.clone(), value.clone());
    }
    *row = Value::Object(query);
    Ok(Read::Decoded(field))
}

/// A row whose text one row does not state ([`rg_command::readings`]): the
/// first row that answers it, the paths it named, one row each, and whether
/// its cap on each file's hits was left out.
pub(crate) struct ReadCommand {
    pub(crate) first: usize,
    pub(crate) paths: usize,
    pub(crate) uncapped: bool,
}

/// `rows` of `tool` with each text one row does not state as the rows that
/// answer it ([`rg_command::readings`]), the rest of the row beside each, and
/// the rows read so. `None` when every row stands as sent, and when the call
/// would hold more than `limit` rows: it stays as sent, and its refusal
/// states the limit.
pub(crate) fn read_commands(
    tool: ToolId,
    rows: &[Value],
    limit: usize,
) -> Option<(Vec<Value>, Vec<ReadCommand>)> {
    let field = field(tool).filter(|field| *field == rg_command::FIELD)?;
    let (mut read, mut commands) = (Vec::with_capacity(rows.len()), Vec::new());
    for row in rows {
        let readings = row
            .get(field)
            .and_then(Value::as_str)
            .and_then(rg_command::readings);
        let Some(mut readings) = readings else {
            read.push(row.clone());
            continue;
        };
        // One refusal answers a command no path can run.
        if readings
            .commands
            .first()
            .is_some_and(|command| rg_command::runs_nowhere(command))
        {
            readings.commands.drain(1..);
        }
        commands.push(ReadCommand {
            first: read.len(),
            paths: readings.commands.len(),
            uncapped: readings.uncapped,
        });
        read.extend(readings.commands.into_iter().map(|command| {
            let mut one = row.clone();
            one[field] = Value::String(command);
            one
        }));
    }
    (!commands.is_empty() && read.len() <= limit).then_some((read, commands))
}

/// `query` (a structured row an agent wrote) with each field named by a
/// word other tools use (`pattern`) under the field of `tool` it means
/// ([`FOREIGN_WORDS`](super::validate::FOREIGN_WORDS)), and one text sent
/// where that field takes a list read as the list: the search the caller
/// asked, as the text states it.
fn meant(tool: ToolId, query: Map<String, Value>) -> Map<String, Value> {
    query
        .into_iter()
        .map(|(name, value)| {
            let name = if super::query_declares(tool, &name) {
                name
            } else {
                super::validate::FOREIGN_WORDS
                    .iter()
                    .find(|(word, _)| *word == name)
                    .and_then(|(_, fields)| {
                        fields
                            .iter()
                            .find(|field| super::query_declares(tool, field))
                    })
                    .map_or(name, |field| (*field).to_owned())
            };
            let value = match value {
                Value::String(text)
                    if super::schema_facts::query_schema_value(tool, None, &name, "type")
                        == Some(&Value::String("array".into())) =>
                {
                    Value::Array(vec![Value::String(text)])
                }
                value => value,
            };
            (name, value)
        })
        .collect()
}

/// The text a rejected row of `tool` means, for the example beside its
/// refusal: a command another program would run rewritten as the tool's
/// ([`rg_command::mended`]), or a structured row written as its text. `None`
/// when the row's own text reads (and no path sits beside it), or nothing
/// near it does.
pub(crate) fn meant_text(tool: ToolId, row: &Map<String, Value>) -> Option<Value> {
    let field = field(tool)?;
    let text = match row.get(field) {
        Some(text) => {
            let text = text.as_str()?;
            let (decode, _) = codec(field)?;
            if let Ok(read) = decode(text) {
                return with_path(field, read, row).map(Value::String);
            }
            (field == rg_command::FIELD).then(|| rg_command::mended(text))??
        }
        None => {
            let request = request_fields(tool);
            let query = row
                .iter()
                .filter(|(name, _)| {
                    !request.contains(*name)
                        && !beside(tool).contains(*name)
                        && !crate::contracts::BRIEF_FIELDS.contains(&name.as_str())
                })
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            repaired(tool, field, query)?
        }
    };
    Some(Value::String(text))
}

/// The command `read` (a row's own text, read) with the row's `path` beside
/// it written in the command, where the command names none: a path sent
/// beside the command is the positional one (`rg PATTERN PATH`). `None`
/// when the row holds no such path or the command has its own.
fn with_path(
    field: &str,
    mut read: Map<String, Value>,
    row: &Map<String, Value>,
) -> Option<String> {
    let path = row.get("path")?.as_str()?;
    if read
        .get("path")
        .and_then(Value::as_str)
        .is_some_and(|own| own != ".")
    {
        return None;
    }
    read.insert("path".to_owned(), Value::String(path.to_owned()));
    let mut text = encoded(field, &read)?;
    if path == "." {
        text.push_str(" .");
    }
    Some(text)
}

/// `query` (a structured row an agent wrote) as the text that states it, for
/// a refusal's repair: [`meant`], with a visible placeholder for the pattern
/// no command goes without ([`rg_command::PATTERN`]) when the row names none.
fn repaired(tool: ToolId, field: &str, query: Map<String, Value>) -> Option<String> {
    let mut query = meant(tool, query);
    if field == rg_command::FIELD && !query.contains_key("matchString") {
        query.insert(
            "matchString".to_owned(),
            Value::Array(vec![Value::String(rg_command::PATTERN.to_owned())]),
        );
    }
    // The caller states a case rule or none: ripgrep's own default stands
    // for none, so the command carries no `-i` the caller never asked for.
    if field == rg_command::FIELD && !query.contains_key("caseMode") {
        query.insert("caseMode".to_owned(), Value::String("sensitive".to_owned()));
    }
    let kept_path = query
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| *path == ".")
        .map(str::to_owned);
    let mut text = encoded(field, &query)?;
    // `encode` leaves out the default path; the caller wrote it, so the
    // example keeps it (`rg foo .`).
    if let Some(path) = kept_path {
        text.push(' ');
        text.push_str(&path);
    }
    Some(text)
}

/// The fields of `tool`'s request beside `queries`.
fn request_fields(tool: ToolId) -> Vec<String> {
    super::tool_contract(tool)
        .map(|contract| {
            let input = &contract["inputSchema"];
            super::schema_facts::property_names(input, &input["$defs"])
                .into_iter()
                .filter(|name| *name != "queries")
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The issues of a decoded row of `tool`, said of the text it was written
/// as: each names the field the text read as, at the text's path, with no
/// schema of a field the caller never wrote. An issue of a field sent beside
/// the text (a request field, or one the text has no flag for: `minify`) is
/// the caller's own, and stays as it is.
pub(crate) fn as_written(
    tool: ToolId,
    field: &str,
    row_path: &[String],
    issues: &mut [ValidationIssue],
) {
    let request = request_fields(tool);
    for issue in issues.iter_mut().filter(|issue| {
        issue
            .path
            .get(row_path.len())
            .is_none_or(|name| !request.contains(name) && !beside(tool).contains(name))
    }) {
        let read_as = issue
            .path
            .get(row_path.len()..)
            .filter(|rest| !rest.is_empty())
            .map(|rest| rest.join("."));
        let mut at = row_path.to_vec();
        at.push(field.to_owned());
        issue.path = at;
        if let Some(read_as) = read_as
            && !issue.message.contains(&read_as)
        {
            issue.message = format!(
                "{field} reads as {read_as}, which {}",
                lowered(&issue.message)
            );
        }
        issue.schema = None;
        issue.received = None;
    }
}

fn lowered(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// `query` as its tool's text, when the tool takes one and the query is
/// structured; `None` when there is nothing to write.
fn encoded(field: &str, query: &Map<String, Value>) -> Option<String> {
    let (_, encode) = codec(field)?;
    encode(query).ok()
}

/// A published call's input as agents write it: each row of a text-query
/// target (`rows`: a fresh request, never a saved one with progress) and
/// every nested tool query (a clasify `source: {tool, query}`) as its text.
/// A query that is text already stays; one with no text form is an error,
/// since a call agents cannot send must not be published.
pub fn write_calls(target: ToolId, input: &mut Value, rows: bool) -> Result<(), TextQueryError> {
    let Some(queries) = input.get_mut("queries").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for row in queries {
        if rows {
            write_query(target, row)?;
        }
        write_nested(row)?;
    }
    Ok(())
}

fn write_query(tool: ToolId, query: &mut Value) -> Result<(), TextQueryError> {
    let Some(field) = field(tool) else {
        return Ok(());
    };
    let Some(object) = query.as_object() else {
        return Ok(());
    };
    if object.contains_key(field) {
        return Ok(());
    }
    let (_, encode) =
        codec(field).ok_or_else(|| TextQueryError(format!("No writer for {field}.")))?;
    // A field the row holds beside its text stays beside it.
    let (kept, stated): (Map<String, Value>, Map<String, Value>) = object
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .partition(|(name, _)| beside(tool).contains(name));
    let mut row = Map::from_iter([(field.to_owned(), Value::String(encode(&stated)?))]);
    row.extend(kept);
    *query = Value::Object(row);
    Ok(())
}

/// Every object below `value` that names a tool and its query (the
/// contract's `x-toolQuery` pair), its query written as the tool's text.
fn write_nested(value: &mut Value) -> Result<(), TextQueryError> {
    match value {
        Value::Object(object) => {
            let keys: Vec<&str> = object.keys().map(String::as_str).collect();
            if let Some((tool_field, query_field)) = super::validate::tool_query_pair(&keys)
                && let Some(tool) = object[tool_field].as_str().and_then(ToolId::from_name)
                && let Some(query) = object.get_mut(query_field)
            {
                write_query(tool, query)?;
            }
            for child in object.values_mut() {
                write_nested(child)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                write_nested(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// How a field sent beside the command goes in it: `path` is the command's
/// positional search path (`rg PATTERN PATH`), every other field a flag.
fn in_command(name: &str) -> String {
    if name == "path" {
        "write path in the command, after the pattern: rg PATTERN PATH.".to_owned()
    } else {
        format!("write {name} as a flag in it.")
    }
}

fn issue(path: Vec<String>, message: String) -> ValidationIssue {
    ValidationIssue {
        rule_id: "input.text-query".into(),
        path,
        message,
        schema: None,
        received: None,
    }
}

#[cfg(test)]
mod tests;
