//! The text of the spans a page of span rows names. An lspSearch `callers`
//! or `callees` row and a structureSearch `symbols` row state a span and a
//! name (`A-B:function name (at L:C)`), a structureSearch `match` row a
//! node and the declarations around it: judged as written, a unit is a name,
//! and a question about what the code does is a guess. Each such row is
//! given the lines it spans, read from the file through the authorized
//! localFetch reader (its path policy, redaction and sanitization, as a
//! direct read): a caller or symbol its own span, a match the innermost
//! declaration holding it (its own lines outside any). The row becomes a
//! search row of hits ([`crate::row_units::span_entry`]), so each
//! unit is judged on that window and its read opens it.
//!
//! A file whose lines cannot be read keeps its rows as they were, and the
//! page says which file's units were judged on names only and why: never a
//! silent fallback.
use super::page::read_page;
use super::{SourceReader, collect_pages};
use crate::judgment::ClassificationError;
use crate::row_units::{flat_rows, row_span, span_entry};
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::page_windows::reader_context;
use octocode_runtime_base::response::paging::push_warnings;
use serde_json::{Map, Value, json};

/// How a page's rows state their spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spans {
    /// Each `matches` entry is a span (`A-B:label`): lspSearch callers and
    /// callees.
    Matches,
    /// Each `symbols` entry is a declaration's span: structureSearch symbols.
    Symbols,
    /// Each `matches` entry is a node inside the row's `declarations`:
    /// structureSearch match.
    Enclosed,
}

impl Spans {
    /// How `tool`'s page for `query` states spans; `None` when its rows
    /// already carry their text (or no lines at all).
    pub(crate) fn of(tool: ToolId, query: &Value) -> Option<Self> {
        match (tool, query["operation"].as_str()) {
            (ToolId::LspSearch, Some("callers" | "callees")) => Some(Self::Matches),
            (ToolId::StructureSearch, Some("symbols")) => Some(Self::Symbols),
            (ToolId::StructureSearch, Some("match")) => Some(Self::Enclosed),
            _ => None,
        }
    }

    /// The field whose entries are the row's spans.
    fn field(self) -> &'static str {
        match self {
            Self::Symbols => "symbols",
            Self::Matches | Self::Enclosed => "matches",
        }
    }
}

/// The file rows of `data` that list span entries of `spans`, by
/// collection and index.
fn span_rows(data: &Value, spans: Spans) -> Vec<(String, usize, String)> {
    let mut rows = Vec::new();
    for (collection, list) in data.as_object().into_iter().flatten() {
        for (at, row) in list.as_array().into_iter().flatten().enumerate() {
            let Some(path) = row["path"].as_str() else {
                continue;
            };
            let listed = row[spans.field()]
                .as_array()
                .filter(|entries| !entries.is_empty())
                .is_some_and(|entries| entries.iter().all(|entry| row_span(entry).is_some()));
            // A withheld file is never read: its units are withheld too.
            if listed
                && !octocode_runtime_base::policy::discovery::is_sensitive_repository_file(path)
            {
                rows.push((collection.clone(), at, path.to_owned()));
            }
        }
    }
    rows
}

/// The innermost of `declarations` (objects or outline rows, members
/// nested or not) holding `line`.
fn innermost(declarations: &Value, line: u64) -> Option<(u64, u64)> {
    flat_rows(declarations.as_array()?)
        .iter()
        .filter_map(row_span)
        .filter(|(first, last, _)| *first <= line && line <= *last)
        .min_by_key(|(first, last, _)| last - first)
        .map(|(first, last, _)| (first, last))
}

/// `row` (a file row of `spans`) as a search row whose hits carry the lines
/// of `text`, the file's text. `None` when the file does not hold a span
/// (it changed since the page was listed): the row stays as it was.
pub(crate) fn shaped(row: &Value, spans: Spans, text: &str) -> Option<Value> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut shaped = row.as_object()?.clone();
    let entries = flat_rows(row[spans.field()].as_array()?);
    let mut matches = Vec::with_capacity(entries.len());
    let mut labels = Vec::new();
    for entry in &entries {
        let (first, last, label) = row_span(entry)?;
        let window = match spans {
            Spans::Enclosed => innermost(&row["declarations"], first).unwrap_or((first, last)),
            Spans::Matches | Spans::Symbols => {
                labels.push(json!({"line": first, "endLine": last, "name": label.trim_start()}));
                (first, last)
            }
        };
        let mut hit = span_entry(&lines, (first, last), window)?;
        // A hit that declares one of the row's declarations still says so.
        if let Some(declared) = entry.get("declaration") {
            hit["declaration"] = declared.clone();
        }
        matches.push(hit);
    }
    shaped.shift_remove(spans.field());
    shaped.insert("matches".into(), Value::Array(matches));
    // A span row names what it spans: the hit's enclosing declaration says
    // it. A match row keeps the declarations it states.
    if !labels.is_empty() && !shaped.contains_key("declarations") {
        shaped.insert("declarations".into(), Value::Array(labels));
    }
    Some(Value::Object(shaped))
}

/// Give each span row of `data` (a page of `tool` for `query`) the lines it
/// spans. Every file is read once, whole, through localFetch; the reads
/// share the capture's character limit, past which a file's rows stay as
/// they were, said on the page.
pub(super) fn attach(
    tool: ToolId,
    query: &Value,
    data: &mut Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
) {
    let Some(spans) = Spans::of(tool, query) else {
        return;
    };
    let rows = span_rows(data, spans);
    if rows.is_empty() {
        return;
    }
    let name = tool.as_str();
    if !dispatcher
        .availability()
        .is_available(ToolId::LocalFetch.as_str())
    {
        push_warnings(
            data,
            [format!(
                "localFetch is not available in this runtime: each {name} row is judged on its name and span only, not the lines it spans."
            )],
        );
        return;
    }
    let limit = dispatcher.text_capture_limit();
    let mut used = 0_usize;
    let mut files: Map<String, Value> = Map::new();
    let mut unread = Vec::new();
    for (collection, at, path) in rows {
        let text = match files.get(&path) {
            Some(text) => text.as_str().map(str::to_owned),
            None => {
                let read = file_text(&path, dispatcher, context, limit.saturating_sub(used));
                let text = match read {
                    Ok(text) => {
                        used = used.saturating_add(text.chars().count());
                        Some(text)
                    }
                    Err(error) => {
                        unread.push(format!("{path} ({})", error.message.trim_end_matches('.')));
                        None
                    }
                };
                files.insert(
                    path.clone(),
                    text.clone().map_or(Value::Null, Value::String),
                );
                text
            }
        };
        let Some(text) = text else {
            continue;
        };
        let row = &mut data[collection.as_str()][at];
        match shaped(row, spans, &text) {
            Some(shaped) => *row = shaped,
            None => unread.push(format!("{path} (it no longer holds the listed lines)")),
        }
    }
    if !unread.is_empty() {
        push_warnings(
            data,
            [format!(
                "The lines of these files could not be read, so their {name} rows are judged on name and span only: {}.",
                unread.join("; ")
            )],
        );
    }
}

/// The whole text of the local file `path`, through localFetch, up to
/// `max_chars` characters.
fn file_text(
    path: &str,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    max_chars: usize,
) -> Result<String, ClassificationError> {
    let reader = reader_context(context, max_chars);
    collect_pages(
        json!({"path": path, "view": "content"}),
        |row| read_page(ToolId::LocalFetch, row, dispatcher, &reader),
        max_chars,
        false,
    )
    .map(|(text, _)| text)
}
