use super::super::RowPaths;
use octocode_engine::graph::{GraphFactDeclaration, GraphParseAssessment};
use octocode_runtime_base::response::symbol_outline::{
    BASES, DECLARATION_INDEX, PARENT_INDEX, declaration_rows,
};
use serde_json::{Value, json};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

/// What the `path` field an outline adds to a row holds beside the path's text.
pub(super) const PATH_FIELD_BYTES: usize =
    octocode_engine::json_size::OBJECT_ENTRY_BYTES + "path".len();
pub(super) use octocode_engine::json_size::heap_bytes;

/// Characters each top-level row (a span of `declarations`) adds to its
/// page, as the page delivers it: its rendered row with its members, without
/// the `path` a directory page states once per file ([`group_by_file`]), plus
/// that file's `{path, symbols}` wrapper (its path as the response prints
/// it, [`RowPaths`]) the first time the file appears. `directory` holds the
/// row paths of a directory outline; a file outline names no file per row.
pub(super) fn row_sizes(
    declarations: &[Value],
    spans: &[std::ops::Range<usize>],
    directory: Option<RowPaths<'_>>,
) -> Vec<usize> {
    let mut last_path: Option<&str> = None;
    spans
        .iter()
        .map(|span| {
            let rows = &declarations[span.clone()];
            let rendered = if directory.is_some() {
                let unpathed = rows
                    .iter()
                    .map(|row| {
                        let mut row = row.clone();
                        if let Some(fields) = row.as_object_mut() {
                            fields.remove("path");
                        }
                        row
                    })
                    .collect::<Vec<_>>();
                declaration_rows(&unpathed)
            } else {
                declaration_rows(rows)
            };
            // A top-level row as the hoist stage publishes it: without the
            // values it omits, as one line-first string per declaration
            // (Q5), each a string of the array and a separator. Pricing
            // only: the page serves the rows as objects, which the stage
            // turns into strings after the output gate.
            let at = if directory.is_some() {
                FILE_ROWS
            } else {
                PAGE_ROWS
            };
            let stated = rendered
                .into_iter()
                .map(|mut row| {
                    octocode_runtime_base::response::hoist::apply_at(
                        octocode_runtime_base::id::ToolId::StructureSearch,
                        at,
                        &mut row,
                    );
                    row
                })
                .collect::<Vec<_>>();
            let mut chars = octocode_runtime_base::response::symbol_outline::outline_lines(&stated)
                .into_iter()
                .map(|line| {
                    octocode_engine::json_size::utf16_units(&Value::String(line)).unwrap_or(0) + 1
                })
                .sum::<usize>();
            if let Some(row_paths) = directory {
                let path = declarations[span.start]["path"].as_str();
                if path != last_path {
                    chars += path.map_or(0, |path| row_paths.chars(path)) + FILE_WRAPPER_CHARS;
                    last_path = path;
                }
            }
            chars
        })
        .collect()
}

/// Where a page's outline rows sit: under each file of a directory page, or
/// on the page itself.
const FILE_ROWS: &str = "/data/files/*/symbols/*";
const PAGE_ROWS: &str = "/data/symbols/*";

/// The `{"path":,"symbols":[]},` around one file's rows on a directory page.
const FILE_WRAPPER_CHARS: usize = 24;

/// Consecutive rows of one file become `{path, declarations}` with outline
/// rows; rows arrive in path order, so each file appears once per page.
pub(super) fn group_by_file(rows: &[Value], row_paths: RowPaths<'_>) -> Vec<Value> {
    let mut files: Vec<(Value, Vec<Value>)> = Vec::new();
    for row in rows {
        let mut row = row.clone();
        let path = row
            .as_object_mut()
            .and_then(|fields| fields.remove("path"))
            .unwrap_or(Value::Null);
        match files.last_mut() {
            Some((seen, list)) if *seen == path => list.push(row),
            _ => files.push((path, vec![row])),
        }
    }
    files
        .into_iter()
        .map(|(path, rows)| json!({"path":path.as_str().map(|path| row_paths.delivered(path)),"symbols":declaration_rows(&rows)}))
        .collect()
}

/// The source lines of `spans` (1-based, inclusive), joined.
pub(super) fn error_text(source: &str, spans: &[[u32; 2]]) -> String {
    let lines = source.lines().collect::<Vec<_>>();
    spans
        .iter()
        .filter_map(|[start, end]| {
            let start = (*start as usize).max(1) - 1;
            let end = (*end as usize).min(lines.len());
            lines.get(start..end)
        })
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

/// A declaration's shown name: a Rust trait impl reads `Trait for Type` (as
/// rust-analyzer and the source spell it), so the type's impl blocks are
/// told apart; every other declaration keeps its name.
fn display_name<'a>(d: &'a GraphFactDeclaration, bases: &Bases<'_>) -> std::borrow::Cow<'a, str> {
    match implemented(d, bases) {
        Some(implemented) => format!("{implemented} for {}", d.name).into(),
        None => d.name.as_str().into(),
    }
}

/// The trait a Rust `impl` declaration implements.
fn implemented<'a>(d: &GraphFactDeclaration, bases: &Bases<'a>) -> Option<&'a str> {
    let (_, to) = (d.kind == "impl")
        .then(|| bases.get(d.id.as_str()))
        .flatten()?
        .iter()
        .find(|(relation, _)| *relation == "implements")?;
    Some(to)
}

/// The types each declaration's header names, by declaration id, as
/// `(relation, type)` in source order ([`BASES`] holds the relations).
pub(super) type Bases<'a> = HashMap<&'a str, Vec<(&'a str, &'a str)>, foldhash::fast::FixedState>;

/// [`Bases`] from the extractor's syntactic `(from, relation, to)` edges.
pub(super) fn base_types<'a>(
    edges: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Bases<'a> {
    let mut bases = Bases::default();
    for (from, relation, to) in edges.filter(|(_, relation, _)| BASES.contains(relation)) {
        bases.entry(from).or_default().push((relation, to));
    }
    bases
}

/// Projects engine declaration facts (one file) onto compact response rows.
///
/// `line` (1-based) anchors the declaration NAME, so a row feeds lspSearch as
/// `symbolName`+`line`; `character` (1-based) appears only when another
/// declaration of the same kind shares that name and line, so the column is
/// the only difference. `endLine` (1-based) ends the declaration and is omitted when
/// equal to `line`; `startLine` appears only when the declaration starts
/// before its name line (decorators, attributes); `docStartLine` is the first
/// line of the comment block directly above, when present. `parent` names the
/// containing declaration and stays meaningful when a `symbolKinds` or `name`
/// filter drops the parent row; `parentLine` is added only when another
/// declaration in the file has the same name. Private row identities distinguish
/// parents sharing both name and line. `exported` appears only when the engine tags the declaration exported (a member is exported only when its owning type is), with
/// `exportedAs` listing public names that differ from `name`. `modifiers`
/// and the [`BASES`] lists appear when the header writes any (an `impl`'s
/// trait is in its name already). Rows are
/// returned in input order, one per engine declaration.
///
/// Per-declaration provenance (`occurrenceId`, `sourceRange`,
/// `selectionByteRange`, and a clean `parseAssessment`) is added only when
/// `provenance` asks for it.
pub(super) fn compact_declarations(
    raw: &[&GraphFactDeclaration],
    bases: &Bases<'_>,
    provenance: bool,
) -> Vec<Value> {
    let names: Vec<std::borrow::Cow<'_, str>> =
        raw.iter().map(|d| display_name(d, bases)).collect();
    let anchors: Vec<(&str, u32, u32)> = raw
        .iter()
        .zip(&names)
        .map(|(d, name)| {
            let start = &d.selection_range.start;
            (name.as_ref(), start.line + 1, start.character)
        })
        .collect();
    let mut per_name = HashMap::<&str, usize, foldhash::fast::FixedState>::default();
    let mut per_anchor = HashMap::<(&str, u32), usize, foldhash::fast::FixedState>::default();
    let mut per_name_line =
        HashMap::<(&str, u32, &str), usize, foldhash::fast::FixedState>::default();
    for (d, (name, line, _)) in raw.iter().zip(&anchors) {
        *per_name.entry(name).or_default() += 1;
        *per_anchor.entry((name, *line)).or_default() += 1;
        *per_name_line
            .entry((name, *line, d.kind.as_str()))
            .or_default() += 1;
    }
    let by_engine_id: HashMap<&str, usize, foldhash::fast::FixedState> = raw
        .iter()
        .enumerate()
        .map(|(index, d)| (d.id.as_str(), index))
        .collect();
    let parent_of = |d: &GraphFactDeclaration| {
        d.parent
            .as_deref()
            .and_then(|id| by_engine_id.get(id))
            .copied()
    };
    // Names and lines cannot distinguish a class from its same-line constructor,
    // or two same-named impl blocks. Keep the exact parent only where necessary.
    let ambiguous_parents: std::collections::HashSet<usize, foldhash::fast::FixedState> = raw
        .iter()
        .filter_map(|d| parent_of(d))
        .filter(|&index| {
            let (name, line, _) = anchors[index];
            per_anchor.get(&(name, line)).copied().unwrap_or(0) > 1
        })
        .collect();
    raw.iter()
        .zip(&anchors)
        .enumerate()
        .map(|(index, (d, &(name, line, character)))| {
            let kind = d.kind.as_str();
            let mut row = json!({"name":name,"kind":kind,"line":line});
            if ambiguous_parents.contains(&index) {
                row[DECLARATION_INDEX] = json!(index);
            }
            if provenance {
                row["occurrenceId"] = json!(d.id);
                if let Some(span) = d.source_range {
                    row["sourceRange"] = json!(span);
                }
                if let Some(span) = d.selection_byte_range {
                    row["selectionByteRange"] = json!(span);
                }
            }
            // A clean parse qualifies nothing; any other status stays.
            if provenance || !matches!(d.parse_assessment, GraphParseAssessment::Parsed { .. }) {
                row["parseAssessment"] = json!(d.parse_assessment);
            }
            if let Some(identity) = &d.test_identity {
                row["testIdentity"] = json!(identity);
            }
            if implemented(d, bases).is_some() {
                row["typeName"] = json!(d.name);
            } else if let Some(named) = bases.get(d.id.as_str()) {
                for relation in BASES {
                    let types = named
                        .iter()
                        .filter(|(stated, _)| *stated == relation)
                        .map(|(_, to)| *to)
                        .collect::<Vec<_>>();
                    if !types.is_empty() {
                        row[relation] = json!(types);
                    }
                }
            }
            if !d.modifiers.is_empty() {
                row["modifiers"] = d
                    .modifiers
                    .iter()
                    .map(|modifier| modifier.as_str())
                    .collect();
            }
            if per_name_line.get(&(name, line, kind)).copied().unwrap_or(0) > 1 {
                // 1-based, like every column.
                row["character"] = json!(character + 1);
            }
            let starts = octocode_tools_shared::declarations::StartLines::of(d);
            if let Some(start) = starts.start_line {
                row["startLine"] = json!(start);
            }
            if let Some(doc) = starts.doc_start_line {
                row["docStartLine"] = json!(doc);
            }
            let end = d.range.end.line + 1;
            if end != line {
                row["endLine"] = json!(end);
            }
            // Parents precede children in engine preorder; an unknown parent
            // (never expected) is dropped rather than leaking an engine id.
            let parent_index = parent_of(d);
            if d.exported {
                row["exported"] = json!(true);
                // Public names when exported under another name (`export { foo
                // as bar }`, `export default function foo`).
                if !d.exported_as.is_empty() {
                    row["exportedAs"] = json!(d.exported_as);
                }
            }
            if let Some(index) = parent_index
                && let Some(&(parent, parent_line, _)) = anchors.get(index)
            {
                row["parent"] = json!(parent);
                if per_name.get(parent).copied().unwrap_or(0) > 1 {
                    row["parentLine"] = json!(parent_line);
                }
                if ambiguous_parents.contains(&index) {
                    row[PARENT_INDEX] = json!(index);
                }
            }
            row
        })
        .collect()
}
