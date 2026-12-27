//! The declaration around each location row, and `Self` sites folded per
//! type block.
//!
//! Each row names the declaration it sits in (`enclosing`: an index in its
//! file's `declarations`, `{symbolName, kind, line, endLine}`, each listed
//! once per file group, before the matches), so reading that declaration or
//! walking one level further needs no outline call. A row on a declaration's
//! own name (a declaration, an implementation, an impl's type) names that
//! declaration as `declaration` and its container as `enclosing`. The rows of one type's `Self` (role `self`)
//! inside one impl or type block are one row: the block's place, with every
//! `Self` site in `sites`.
//!
//! A row is priced as the page publishes it: without its path, which its
//! file group states once (relative to the workspace, as the response shows
//! it), with its `enclosing` index, and the group's header and each
//! declaration it lists the first time a row needs them.
use super::*;
use crate::lsp_search::roles::SELF_ROLE;
use futures_util::StreamExt;
use octocode_runtime_base::policy::path::PathPolicy;
use std::collections::BTreeMap;

/// Where a row keeps its enclosing declaration until its file group lists
/// it ([`index_files`]); never published.
const ENCLOSING: &str = "_enclosing";

/// Where a row on a declaration's own name keeps that declaration, as
/// [`ENCLOSING`] does.
const DECLARATION: &str = "_declaration";

/// Each internal key and the public index field it becomes.
const INDEXED: [(&str, &str); 2] = [(ENCLOSING, "enclosing"), (DECLARATION, "declaration")];

/// Declarations that hold a type's `Self`: the block a `self` row folds into.
const TYPE_BLOCKS: [&str; 6] = ["impl", "interface", "trait", "struct", "enum", "class"];

/// One declaration of a file, one-based lines.
#[derive(Clone)]
struct Declared {
    name: String,
    kind: String,
    /// Its name line and the zero-based UTF-16 column the name starts at.
    line: u64,
    character: u64,
    end: u64,
    /// Its whole extent, zero-based `(line, character)` from and to.
    from: (u64, u64),
    to: (u64, u64),
}

impl Declared {
    fn public(&self) -> Value {
        json!({
            "symbolName": self.name,
            "kind": self.kind,
            "line": self.line,
            "endLine": self.end,
        })
    }

    /// Whether the declaration holds the zero-based `(line, character)`.
    fn holds(&self, at: (u64, u64)) -> bool {
        self.from <= at && at <= self.to
    }
}

/// One file's source and its declarations as its parse outlines them.
struct Outlined {
    source: Option<std::sync::Arc<crate::lsp_search::source::Source>>,
    declared: Vec<Declared>,
}

impl Outlined {
    /// The identifier starting at zero-based `line` and UTF-16 `character`.
    fn word_at(&self, line: u64, character: u64) -> &str {
        let Some(source) = &self.source else {
            return "";
        };
        let line = usize::try_from(line).unwrap_or(usize::MAX);
        let text = source.lines(line, line.saturating_add(1));
        let mut units = 0u64;
        let start = text
            .char_indices()
            .find(|(_, c)| {
                let here = units >= character;
                units += c.len_utf16() as u64;
                here
            })
            .map_or(text.len(), |(at, _)| at);
        let rest = text.get(start..).unwrap_or_default();
        let end = rest
            .char_indices()
            .find(|(_, c)| !octocode_engine::text::is_ident_char(*c))
            .map_or(rest.len(), |(at, _)| at);
        rest.get(..end).unwrap_or_default()
    }
}

/// The source and declarations of each file `entries` name, by URI: each
/// source read once through the request's cache, then the files parsed side
/// by side on blocking workers (the call's share of the cores at a time).
/// A file without a parse or a readable source has none.
async fn outlines_of(
    entries: &[Value],
    sources: &mut SourceCache<'_>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> BTreeMap<String, Outlined> {
    let mut seen = std::collections::HashSet::new();
    let files = entries
        .iter()
        .filter_map(|entry| entry.get("uri").and_then(Value::as_str))
        .filter(|uri| seen.insert(*uri))
        .map(|uri| (uri, uri_to_path(uri)))
        .collect::<Vec<_>>();
    sources
        .read_all(files.iter().map(|(_, path)| path.as_str()))
        .await;
    let mut read = Vec::with_capacity(files.len());
    for (uri, path) in files {
        let source = sources.get(&path).await;
        read.push((uri.to_owned(), path, source));
    }
    let width = octocode_engine::cpu::host().share();
    futures_util::stream::iter(read.into_iter().map(|(uri, path, source)| async move {
        let declared = match &source {
            Some(source) => declarations_of(&path, std::sync::Arc::clone(source), cancel).await,
            None => Vec::new(),
        };
        (uri, Outlined { source, declared })
    }))
    .buffered(width)
    .collect()
    .await
}

/// The declarations of `source` (of `path`) as its parse outlines them; the
/// parse stops with the call (`cancel`).
async fn declarations_of(
    path: &str,
    source: std::sync::Arc<crate::lsp_search::source::Source>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Vec<Declared> {
    let path = path.to_owned();
    let parsed = crate::lsp_search::blocking_cancellable(cancel, move |_| {
        let document = octocode_tools_shared::declarations::file_document(&source.content, &path)?;
        let line = |zero: u32| u64::from(zero) + 1;
        Some(
            document
                .declarations
                .iter()
                .filter(|declaration| !declaration.name.is_empty())
                .map(|declaration| Declared {
                    name: declaration.name.clone(),
                    kind: crate::lsp_search::render::wire_kind(&declaration.kind).to_owned(),
                    line: line(declaration.selection_range.start.line),
                    character: u64::from(declaration.selection_range.start.character),
                    end: line(declaration.range.end.line),
                    from: (
                        u64::from(declaration.range.start.line),
                        u64::from(declaration.range.start.character),
                    ),
                    to: (
                        u64::from(declaration.range.end.line),
                        u64::from(declaration.range.end.character),
                    ),
                })
                .collect::<Vec<_>>(),
        )
    })
    .await;
    parsed.ok().flatten().flatten().unwrap_or_default()
}

/// The innermost of `declared` holding the zero-based `(line, character)`
/// `at` that `keep` admits: of the declarations around it, the one that
/// starts last (on a minified line, the one at the hit's own offset).
fn innermost(
    declared: &[Declared],
    at: (u64, u64),
    keep: impl Fn(&Declared) -> bool,
) -> Option<&Declared> {
    declared
        .iter()
        .filter(|declaration| declaration.holds(at) && keep(declaration))
        .max_by_key(|declaration| declaration.from)
}

fn start_of(row: &Value) -> (u64, u64) {
    let at = |pointer| row.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
    (at("/range/start/line"), at("/range/start/character"))
}

/// Name each row's enclosing declaration and fold the `self` rows of one
/// type block into one row (see the module docs). `entries` are sorted by
/// file and place; the fold keeps that order.
pub(super) async fn annotate(
    entries: Vec<Value>,
    sources: &mut SourceCache<'_>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Vec<Value> {
    let by_file = outlines_of(&entries, sources, cancel).await;
    let mut out: Vec<Value> = Vec::with_capacity(entries.len());
    // The block the last folded row stands for: its file and name line.
    let mut folding: Option<(String, u64)> = None;
    for mut entry in entries {
        let Some(uri) = entry.get("uri").and_then(Value::as_str).map(str::to_owned) else {
            folding = None;
            out.push(entry);
            continue;
        };
        let Some(outlined) = by_file.get(&uri) else {
            folding = None;
            out.push(entry);
            continue;
        };
        let declared = &outlined.declared;
        let (zero_line, character) = start_of(&entry);
        let line = zero_line + 1;
        if entry.get("role").and_then(Value::as_str) == Some(SELF_ROLE)
            && let Some(block) = innermost(declared, (zero_line, character), |declaration| {
                TYPE_BLOCKS.contains(&declaration.kind.as_str())
            })
        {
            let site = json!({ "line": line, "column": character + 1 });
            if folding.as_ref() == Some(&(uri.clone(), block.line))
                && let Some(Value::Array(sites)) =
                    out.last_mut().and_then(|last| last.get_mut("sites"))
            {
                sites.push(site);
                continue;
            }
            folding = Some((uri.clone(), block.line));
            out.push(json!({
                "uri": uri,
                "range": {
                    "start": { "line": block.line - 1, "character": block.character },
                    "end": { "line": block.end, "character": 0 },
                },
                "role": SELF_ROLE,
                "symbolName": block.name,
                "kind": block.kind,
                "sites": [site],
            }));
            continue;
        }
        folding = None;
        // A declaration's own row (an impl's type name too) names its
        // container: the one whose name the row spells on its name line is
        // itself.
        let word = outlined.word_at(zero_line, character);
        let own = |declaration: &Declared| declaration.line == line && declaration.name == word;
        if let Some(around) = innermost(declared, (zero_line, character), |declaration| {
            !own(declaration)
        }) {
            entry[ENCLOSING] = around.public();
        }
        if let Some(named) = innermost(declared, (zero_line, character), own) {
            entry[DECLARATION] = named.public();
        }
        out.push(entry);
    }
    out
}

/// Whether `row` is a folded `self` block (see the module docs).
pub(super) fn is_folded(row: &Value) -> bool {
    row.get("role").and_then(Value::as_str) == Some(SELF_ROLE) && row.get("sites").is_some()
}

/// What a folded block's line text reads as where rows sharing a line are
/// told apart: no row's text, so the block shares no line.
pub(super) const FOLDED: &str = "\u{0}self";

/// Merge the hits on one line into one row (`entries` sorted by place):
/// rows of one file, line and text that say the same of their site (role,
/// source, `through`, declarations) are one row whose `sites` lists every
/// hit's line and column. A declaration or a folded `self` block stays
/// its own row.
pub(super) fn merge_lines(entries: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Some(last) = out.last_mut()
            && same_line(last, &entry)
        {
            if last.get("sites").is_none() {
                last["sites"] = json!([site_of(last)]);
            }
            if let Some(sites) = last.get_mut("sites").and_then(Value::as_array_mut) {
                sites.push(site_of(&entry));
            }
            continue;
        }
        out.push(entry);
    }
    out
}

/// A hit's one-based line and column.
fn site_of(entry: &Value) -> Value {
    let (line, character) = start_of(entry);
    json!({ "line": line + 1, "column": character + 1 })
}

/// Whether `entry` is another hit of `last`'s line that says the same of it.
fn same_line(last: &Value, entry: &Value) -> bool {
    let one_line = |row: &Value| {
        row.pointer("/range/start/line").is_some()
            && row.pointer("/range/start/line") == row.pointer("/range/end/line")
    };
    let mergeable = |row: &Value| {
        one_line(row)
            && !is_folded(row)
            && row.get("role").and_then(Value::as_str) != Some("declaration")
            && row.get(DECLARATION).is_none()
    };
    mergeable(last)
        && mergeable(entry)
        && last.get("uri") == entry.get("uri")
        && last.pointer("/range/start/line") == entry.pointer("/range/start/line")
        && [
            "value",
            "role",
            "source",
            "importRole",
            "through",
            ENCLOSING,
        ]
        .iter()
        .all(|key| last.get(key) == entry.get(key))
}

/// A public row that lists its `sites` (a folded `self` block, the hits of
/// one line): the sites carry the columns.
pub(super) fn finish_folded(row: &mut Value) {
    if row.get("sites").is_some()
        && let Some(fields) = row.as_object_mut()
    {
        fields.shift_remove("column");
    }
}

/// UTF-16 units `value` takes as JSON, and the comma after it.
fn units(value: &Value) -> usize {
    octocode_engine::json_size::utf16_units(value).unwrap_or(0) + 1
}

/// Characters each of `entries` costs its page as the page publishes it
/// (see the module docs); each is already shown as served (its context
/// window, a byte window of an oversized one).
pub(super) fn published_sizes(entries: &[Value], policy: &PathPolicy) -> Vec<usize> {
    let mut file: Option<&str> = None;
    let mut listed: Vec<&Value> = Vec::new();
    entries
        .iter()
        .map(|entry| {
            let mut size = 0;
            let uri = entry.get("uri").and_then(Value::as_str);
            if uri != file {
                file = uri;
                listed.clear();
                let path = uri.map(uri_to_path).unwrap_or_default();
                let shown = policy.workspace_relative(&path).unwrap_or(path);
                size += units(&json!({ "path": shown, "declarations": [], "matches": [] }));
            }
            let mut public = public_location(entry.clone());
            if let Some(fields) = public.as_object_mut() {
                fields.shift_remove("path");
                let hit_line = fields.get("line").and_then(Value::as_u64);
                for (internal, field) in INDEXED {
                    let Some(named) = fields.shift_remove(internal) else {
                        continue;
                    };
                    let declared_line = named.get("line").and_then(Value::as_u64);
                    let index = match listed.iter().position(|known| **known == named) {
                        Some(index) => index,
                        None => {
                            let shown_decl =
                                octocode_runtime_base::response::symbol_outline::outline_lines(
                                    std::slice::from_ref(&named),
                                )
                                .into_iter()
                                .next()
                                .map(Value::String);
                            size += units(shown_decl.as_ref().unwrap_or(&named));
                            listed.push(entry.get(internal).unwrap_or(&Value::Null));
                            listed.len() - 1
                        }
                    };
                    if !(field == "declaration" && hit_line.is_some() && declared_line == hit_line)
                    {
                        fields.insert(field.into(), json!(index));
                    }
                }
            }
            let shown = octocode_runtime_base::response::symbol_outline::hit_text(&public)
                .map(Value::String)
                .unwrap_or(public);
            size + units(&shown)
        })
        .collect()
}

/// List each file group's enclosing declarations once, before its matches,
/// and point each match at its own by index.
pub(super) fn index_files(files: &mut [Value]) {
    for file in files {
        let Some(group) = file.as_object_mut() else {
            continue;
        };
        let mut declarations: Vec<Value> = Vec::new();
        if let Some(Value::Array(matches)) = group.get_mut("matches") {
            for row in matches.iter_mut() {
                let Some(fields) = row.as_object_mut() else {
                    continue;
                };
                for (internal, field) in INDEXED {
                    let Some(named) = fields.shift_remove(internal) else {
                        continue;
                    };
                    let index = declarations
                        .iter()
                        .position(|known| *known == named)
                        .unwrap_or_else(|| {
                            declarations.push(named);
                            declarations.len() - 1
                        });
                    fields.insert(field.into(), json!(index));
                }
            }
        }
        if declarations.is_empty() {
            continue;
        }
        let matches = group.shift_remove("matches");
        group.insert("declarations".into(), Value::Array(declarations));
        if let Some(matches) = matches {
            group.insert("matches".into(), matches);
        }
    }
}

/// Drop the declarations of rows served without a file group.
pub(super) fn strip(rows: &mut [Value]) {
    for row in rows {
        if let Some(fields) = row.as_object_mut() {
            for (internal, _) in INDEXED {
                fields.shift_remove(internal);
            }
        }
    }
}

/// State on each row of `rows` (`path`, one-based `line`, `symbolName`) that
/// names no `endLine` the end line of the declaration its file declares by
/// that name on that line: a server that names a symbol by its name alone
/// leaves the read of it to a guess otherwise. The outline parses stop with
/// the call (`cancel`).
pub(in crate::lsp_search) async fn state_end_lines(
    rows: &mut [Value],
    sources: &mut SourceCache<'_>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) {
    let mut seen = std::collections::HashSet::new();
    let files = rows
        .iter()
        .filter(|row| row.get("endLine").is_none())
        .filter_map(|row| {
            let path = row.get("path").and_then(Value::as_str)?;
            let _line = row.get("line").and_then(Value::as_u64)?;
            let _name = row.get("symbolName").and_then(Value::as_str)?;
            Some(path.to_owned())
        })
        .filter(|path| seen.insert(path.clone()))
        .collect::<Vec<_>>();
    if files.is_empty() {
        return;
    }
    sources.read_all(files.iter().map(String::as_str)).await;
    let mut read = Vec::with_capacity(files.len());
    for path in files {
        let source = sources.get(&path).await;
        read.push((path, source));
    }
    let width = octocode_engine::cpu::host().share();
    let by_file: BTreeMap<String, Outlined> =
        futures_util::stream::iter(read.into_iter().map(|(path, source)| async move {
            let declared = match &source {
                Some(source) => declarations_of(&path, std::sync::Arc::clone(source), cancel).await,
                None => Vec::new(),
            };
            (path, Outlined { source, declared })
        }))
        .buffered(width)
        .collect()
        .await;
    for row in rows.iter_mut() {
        if row.get("endLine").is_some() {
            continue;
        }
        let (Some(path), Some(line), Some(name)) = (
            row.get("path").and_then(Value::as_str),
            row.get("line").and_then(Value::as_u64),
            row.get("symbolName").and_then(Value::as_str),
        ) else {
            continue;
        };
        let declared = by_file.get(path).and_then(|outlined| {
            outlined
                .declared
                .iter()
                .find(|declaration| declaration.line == line && declaration.name == name)
        });
        if let Some(declared) = declared
            && declared.end != line
        {
            row["endLine"] = json!(declared.end);
        }
    }
}
