//! Pure presentation helpers for `lspSearch`.
//!
//! Document-symbol flattening, LSP symbol-kind naming, generic result
//! pagination, and URI/path coercion. All functions are pure over
//! `serde_json::Value`; no request state, path policy, or client lives here.

use octocode_engine::symbol_kind;
use serde_json::{Value, json};

use octocode_contract_types::LspSearchQuery;
use octocode_runtime_base::response::page_windows::{Paging, select};

/// The name typescript-language-server gives a node it cannot name (an
/// object spread): no name and no true kind, so no outline row.
const NAMELESS: &str = "<unknown>";

/// Internal to a flattened document symbol: how deep it lies, 1 for a
/// top-level declaration (named holders counted; never a public field).
pub(super) const OUTLINE_DEPTH: &str = "_depth";

/// One flattened document symbol: `name`, `kind`, one-based `line` (the
/// name line, a usable `line`) and `endLine` (the full extent), the
/// one-based name `character`, `parent`/`parentLine` for a nested
/// symbol (a member, or a function's local), and its [`OUTLINE_DEPTH`].
/// Every named symbol is listed, in preorder; a nameless node's children
/// are listed under the enclosing symbol.
pub(super) fn flatten_document_symbol(
    value: &Value,
    output: &mut Vec<Value>,
    parent: Option<(&str, u64, u64)>,
) {
    let Some(symbol) = value.as_object() else {
        return;
    };
    let kind = symbol_kind_name(symbol.get("kind"));
    let range = symbol
        .get("range")
        .or_else(|| symbol.get("location")?.get("range"));
    let name = symbol
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| *name != NAMELESS);
    let children = symbol
        .get("children")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut line = None;
    if let (Some(name), Some(range)) = (name, range) {
        let anchor = symbol.get("selectionRange").unwrap_or(range);
        let start = anchor
            .pointer("/start/line")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            + 1;
        let mut compact = json!({
            "name": name,
            "kind": kind,
            "line": start,
            // 1-based, like every public column.
            "character": anchor.pointer("/start/character").and_then(Value::as_u64).unwrap_or(0) + 1,
            "endLine": super::locations::last_line(range).unwrap_or(start),
        });
        if let Some((parent, parent_line, _)) = parent {
            compact["parent"] = json!(parent);
            compact["parentLine"] = json!(parent_line);
        }
        compact[OUTLINE_DEPTH] = json!(parent.map_or(1, |(_, _, depth)| depth + 1));
        output.push(compact);
        line = Some(start);
    }
    let parent = match (name, line) {
        (Some(name), Some(line)) => Some((name, line, parent.map_or(1, |(_, _, depth)| depth + 1))),
        _ => parent,
    };
    for child in children {
        flatten_document_symbol(child, output, parent);
    }
}

/// Outline rows (`response::symbol_outline`) for a page of flattened
/// document symbols: `endLine` only when it differs, and the column only
/// when another listed symbol starts on the same line.
pub(super) fn document_symbol_rows(page: &[Value], all: &[Value]) -> Vec<Value> {
    let mut lines = std::collections::HashMap::<u64, usize, foldhash::fast::FixedState>::default();
    for symbol in all {
        *lines
            .entry(symbol["line"].as_u64().unwrap_or(0))
            .or_default() += 1;
    }
    let objects = page
        .iter()
        .map(|symbol| {
            let line = symbol["line"].as_u64().unwrap_or(0);
            let mut row = json!({"name": symbol["name"], "kind": symbol["kind"], "line": line});
            if symbol["endLine"].as_u64().is_some_and(|end| end != line) {
                row["endLine"] = symbol["endLine"].clone();
            }
            if lines.get(&line).is_some_and(|count| *count > 1) {
                row["character"] = symbol["character"].clone();
            }
            for key in ["parent", "parentLine"] {
                if let Some(value) = symbol.get(key) {
                    row[key] = value.clone();
                }
            }
            row
        })
        .collect::<Vec<_>>();
    octocode_runtime_base::response::symbol_outline::declaration_rows(&objects)
}

/// A declaration's name as its outline row states it beside its kind: a
/// server label that already leads with the kind word (rust-analyzer labels
/// an impl block `impl Greeter`) states that word once, as the syntax tools'
/// outline does (`impl Greeter`, kind `impl`, name `Greeter`).
pub(super) fn outline_name<'a>(name: &'a str, kind: &str) -> &'a str {
    name.strip_prefix(kind)
        .and_then(|rest| rest.strip_prefix(' '))
        .filter(|rest| !rest.trim().is_empty())
        .unwrap_or(name)
}

/// The forms a finished row is served in: a references files view grouped
/// by directory where shorter (TC4, [`group_file_summaries`]) and workspace
/// symbols filed under their files. Outline strings (Q5) are not formed here.
pub(super) fn served_forms(row: &mut Value) {
    group_file_summaries(row);
    file_workspace_symbols(row);
}

/// Workspace symbols filed under the file that declares them, as every
/// other location row is (`files[].matches`): each file's path once, its
/// rows without it. Files keep the order of their first (best-ranked) row
/// and rows their rank within a file. A row without a path keeps the flat
/// list as it was.
fn file_workspace_symbols(row: &mut Value) {
    if row.get("operation").and_then(Value::as_str) != Some("workspaceSymbol") {
        return;
    }
    let Some(Value::Array(matches)) = row.get("matches") else {
        return;
    };
    if !matches
        .iter()
        .all(|found| found.get("path").and_then(Value::as_str).is_some())
    {
        return;
    }
    let Some(Value::Array(matches)) = row
        .as_object_mut()
        .and_then(|row| row.shift_remove("matches"))
    else {
        return;
    };
    let mut files: Vec<(String, Vec<Value>)> = Vec::new();
    for mut found in matches {
        let Some(Value::String(path)) = found
            .as_object_mut()
            .and_then(|found| found.shift_remove("path"))
        else {
            continue;
        };
        match files.iter_mut().find(|(file, _)| *file == path) {
            Some((_, rows)) => rows.push(found),
            None => files.push((path, vec![found])),
        }
    }
    row["files"] = Value::Array(
        files
            .into_iter()
            .map(|(path, rows)| json!({"path": path, "matches": rows}))
            .collect(),
    );
}

/// A files view's per-file summaries (`path` and `matchedLines`, no
/// `matches`) as `{dir, files}` groups where that is shorter.
fn group_file_summaries(row: &mut Value) {
    let Some(files) = row.get("files").and_then(Value::as_array) else {
        return;
    };
    let summaries = files.iter().all(|file| {
        file.get("matchedLines").is_some()
            && file.get("matches").is_none()
            && file.get("path").and_then(Value::as_str).is_some()
    });
    if !summaries {
        return;
    }
    if let Some(groups) = octocode_runtime_base::response::groups::group_rows(
        files,
        octocode_runtime_base::response::groups::Order::Merged,
    ) {
        row["files"] = Value::Array(groups);
    }
}

/// The name a query anchors on in a server's label, and the label when it
/// says more: jdtls labels a method with its signature (`useIt(Port) : String`).
/// Any other label is its own name.
pub(super) fn label_name(label: &str) -> (&str, Option<&str>) {
    match label.split_once('(') {
        Some((name, _))
            if !name.is_empty()
                && name != "operator"
                && name.chars().all(octocode_engine::text::is_ident_char) =>
        {
            (name, Some(label))
        }
        _ => (label, None),
    }
}

/// typescript-language-server reports a `type X = …` alias as a variable
/// and tsgo as a class (LSP has no alias kind). Name each such symbol `type`
/// when its declaring line says so, and an import binding listed as a
/// variable `import`; nested symbols are walked too.
/// [`name_type_aliases`] for a TypeScript-family document: the rung that
/// answered (server or editor) does not change how its outline names aliases.
pub(super) fn name_type_aliases_in(
    symbols: &mut Value,
    language_id: Option<&str>,
    content: Option<&str>,
) {
    if octocode_lsp::family::is_typescript_family(language_id)
        && let Some(content) = content
    {
        name_type_aliases(symbols, content);
    }
}

pub(super) fn name_type_aliases(symbols: &mut Value, content: &str) {
    let lines: Vec<&str> = content.lines().collect();
    let imports = import_lines(&lines);
    fn walk(symbols: &mut Value, lines: &[&str], imports: &[bool]) {
        let Some(items) = symbols.as_array_mut() else {
            return;
        };
        for symbol in items {
            let kind = symbol["kind"].as_u64();
            let at = symbol
                .pointer("/selectionRange/start/line")
                .or_else(|| symbol.pointer("/range/start/line"))
                .and_then(Value::as_u64)
                .and_then(|line| usize::try_from(line).ok());
            let line = at.and_then(|at| lines.get(at));
            let named = [symbol_kind::VARIABLE, symbol_kind::CLASS]
                .iter()
                .any(|named| kind == Some(u64::from(*named)));
            if named
                && let Some(name) = symbol["name"].as_str()
                && let Some(line) = line
                && declares_type_alias(line, name)
            {
                symbol["kind"] = json!("type");
            } else if kind == Some(u64::from(symbol_kind::VARIABLE))
                && at.is_some_and(|at| imports.get(at) == Some(&true))
            {
                symbol["kind"] = json!("import");
            }
            if let Some(children) = symbol.get_mut("children") {
                walk(children, lines, imports);
            }
        }
    }
    walk(symbols, &lines, &imports);
}

/// Which of `lines` lie in an import statement: from a line opening one
/// (`import …`, not a dynamic `import(`) through the line naming its module.
fn import_lines(lines: &[&str]) -> Vec<bool> {
    let mut inside = false;
    lines
        .iter()
        .map(|line| {
            let trimmed = line.trim_start();
            if !inside
                && trimmed
                    .strip_prefix("import")
                    .is_some_and(|rest| rest.starts_with([' ', '{', '\t']))
            {
                inside = true;
            }
            let here = inside;
            if inside && (trimmed.contains('\'') || trimmed.contains('"') || trimmed.contains('`'))
            {
                inside = false;
            }
            here
        })
        .collect()
}

/// `[export] [declare] type <name>` at the start of a line.
fn declares_type_alias(line: &str, name: &str) -> bool {
    let mut rest = line.trim_start();
    for keyword in ["export ", "declare "] {
        if let Some(after) = rest.strip_prefix(keyword) {
            rest = after.trim_start();
        }
    }
    rest.strip_prefix("type ")
        .map(str::trim_start)
        .and_then(|after| after.strip_prefix(name))
        .is_some_and(|after| {
            after
                .chars()
                .next()
                .is_none_or(|c| !octocode_engine::text::is_ident_char(c))
        })
}

/// The name a node's `kind` carries in a public row: a server's numeric
/// `SymbolKind` by its LSP name, a data member (`field`) as `property`; a
/// syntax rung's kind by [`wire_kind`]. Every rung names a declaration as
/// localSearch and structureSearch do (structureSearch `symbolKinds` takes the name).
pub(super) fn symbol_kind_name(kind: Option<&Value>) -> String {
    if let Some(kind) = kind.and_then(Value::as_str) {
        return wire_kind(kind).to_owned();
    }
    match kind.and_then(Value::as_u64) {
        Some(code) if code == u64::from(symbol_kind::FIELD) => "property",
        code => code.and_then(symbol_kind::name).unwrap_or("unknown"),
    }
    .to_owned()
}

/// [`symbol_kind_name`] of a declaration in `path`, where a server names a
/// kind its language spells otherwise: rust-analyzer reports a trait as
/// `interface`, a type alias as `typeParameter` and an impl block as
/// `object`, which the syntax tools name `trait`, `type` and `impl`.
pub(super) fn kind_in(kind: String, path: &str) -> String {
    if !path.ends_with(".rs") {
        return kind;
    }
    match kind.as_str() {
        "interface" => "trait".to_owned(),
        "typeParameter" => "type".to_owned(),
        "object" => "impl".to_owned(),
        _ => kind,
    }
}

/// The one table from a syntax declaration kind to the vocabulary every
/// rung speaks, the syntax tools' own (`DECLARATION_KINDS`): a union is a
/// `struct`, every other kind keeps its name.
pub(super) fn wire_kind(kind: &str) -> &str {
    match kind {
        "union" => "struct",
        other => other,
    }
}

/// `name` with its indefinite article: `an enum`, `an interface`, `a struct`.
pub(super) fn with_article(name: &str) -> String {
    let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {name}")
}

/// Evidence rows cut by the character budget, pinned to one result digest.
pub(super) struct Pages<'a> {
    pub(super) paging: Paging,
    pub(super) sizes: &'a [usize],
    pub(super) snapshot: &'a str,
}

impl<'a> Pages<'a> {
    /// Fit complete rows within the character budget, at most the query's
    /// `limit` rows.
    pub(super) fn of(
        query: &LspSearchQuery,
        budget: usize,
        sizes: &'a [usize],
        snapshot: &'a str,
    ) -> Self {
        Self {
            paging: Paging::of(super::lsp_search_query::limit(query), budget),
            sizes,
            snapshot,
        }
    }
}

/// The page a continuation asks for next, and the snapshot that pins it. The
/// cursor rides `next.nextPage` (see
/// [`super::failure::offer_next_page`]).
pub(super) struct NextPage {
    pub(super) page: usize,
    pub(super) snapshot: String,
}

/// The item range of one page over the `pages.sizes` items, with its
/// pagination facts and the cursor of the next page. A page past the end is
/// empty, terminal and flagged `outOfRange`, never clamped to the last page,
/// which would repeat rows the caller has.
///
/// The cut is a pure function of the result set and the request's own
/// fields (the budget is pinned per tool, whatever the batch around the
/// call), so the next page is the same page number under the same digest.
pub(super) fn page_window(
    page: u32,
    pages: &Pages<'_>,
) -> (std::ops::Range<usize>, Value, Option<NextPage>) {
    let page = page.max(1) as usize;
    let cut = select(pages.paging, pages.sizes, page);
    let next = cut.more.then(|| NextPage {
        page: page + 1,
        snapshot: pages.snapshot.to_owned(),
    });
    (cut.range, cut.facts.to_value(), next)
}

/// Characters each row costs a page when it prints as its own JSON.
pub(super) fn plain_sizes(items: &[Value]) -> Vec<usize> {
    items
        .iter()
        .map(|item| {
            let shown =
                octocode_runtime_base::response::symbol_outline::hit_text(item).map(Value::String);
            octocode_engine::json_size::utf16_units(shown.as_ref().unwrap_or(item)).unwrap_or(0) + 1
        })
        .collect()
}

/// An LSP result's items: an array's elements, one item, or none for `null`.
pub(super) fn items(value: &Value) -> &[Value] {
    match value {
        Value::Array(values) => values,
        Value::Null => &[],
        other => std::slice::from_ref(other),
    }
}

/// [`items`] of an owned result, moved out instead of cloned.
pub(super) fn into_items(value: Value) -> Vec<Value> {
    match value {
        Value::Array(values) => values,
        Value::Null => vec![],
        other => vec![other],
    }
}

pub(super) fn decode_uri_path(uri: &str) -> Result<String, String> {
    if uri.starts_with("file:") {
        octocode_lsp::uri::uri_to_path(uri).map_err(|error| error.to_string())
    } else {
        Ok(uri.to_owned())
    }
}

pub(super) fn uri_to_path(uri: &str) -> String {
    decode_uri_path(uri).unwrap_or_else(|_| uri.to_owned())
}
