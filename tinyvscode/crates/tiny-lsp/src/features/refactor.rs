//! Typed LSP refactoring & outline payloads: `references`, `rename` (`WorkspaceEdit` across
//! both `changes` and `documentChanges`), `codeAction`, and `documentSymbol`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

use super::completion::TextEdit;
use super::position::{Range, char_index_of, position, range};
use super::{provided, uint};
use crate::client::{Location, path_of};

/// Semantic jump target beyond `textDocument/definition`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavTarget {
    TypeDefinition,
    Implementation,
    Declaration,
}

impl NavTarget {
    pub const fn method(self) -> &'static str {
        match self {
            Self::TypeDefinition => "textDocument/typeDefinition",
            Self::Implementation => "textDocument/implementation",
            Self::Declaration => "textDocument/declaration",
        }
    }

    pub const fn badge(self) -> &'static str {
        match self {
            Self::TypeDefinition => "type",
            Self::Implementation => "impl",
            Self::Declaration => "decl",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::TypeDefinition => "Type Definitions",
            Self::Implementation => "Implementations",
            Self::Declaration => "Declarations",
        }
    }

    pub const fn command_label(self) -> &'static str {
        match self {
            Self::TypeDefinition => "Go to Type Definition",
            Self::Implementation => "Go to Implementation",
            Self::Declaration => "Go to Declaration",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent LSP initialize server capability flags"
)]
pub struct RefactorCapabilities {
    pub references: bool,
    pub rename: bool,
    pub code_action: bool,
    pub document_symbol: bool,
    /// `textDocument/formatting`.
    pub formatting: bool,
    /// `textDocument/rangeFormatting`.
    pub range_formatting: bool,
    /// `textDocument/typeDefinition`.
    pub type_definition: bool,
    /// `textDocument/implementation`.
    pub implementation: bool,
    /// `textDocument/declaration`.
    pub declaration: bool,
}

impl RefactorCapabilities {
    pub const fn supports_nav(self, target: NavTarget) -> bool {
        match target {
            NavTarget::TypeDefinition => self.type_definition,
            NavTarget::Implementation => self.implementation,
            NavTarget::Declaration => self.declaration,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceEdit {
    pub changes: Vec<(PathBuf, Vec<TextEdit>)>,
    /// True if `documentChanges` contained unsupported file creation/rename/delete ops.
    pub has_unsupported_resource_ops: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeActionItem {
    pub title: String,
    pub kind: Option<String>,
    pub is_preferred: bool,
    pub edit: WorkspaceEdit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSymbolItem {
    pub name: String,
    pub kind: &'static str,
    pub line: u32,
}

pub(crate) fn refactor_capabilities_of(capabilities: &Value) -> RefactorCapabilities {
    RefactorCapabilities {
        references: provided(capabilities.get("referencesProvider")),
        rename: provided(capabilities.get("renameProvider")),
        code_action: provided(capabilities.get("codeActionProvider")),
        document_symbol: provided(capabilities.get("documentSymbolProvider")),
        formatting: provided(capabilities.get("documentFormattingProvider")),
        range_formatting: provided(capabilities.get("documentRangeFormattingProvider")),
        type_definition: provided(capabilities.get("typeDefinitionProvider")),
        implementation: provided(capabilities.get("implementationProvider")),
        declaration: provided(capabilities.get("declarationProvider")),
    }
}

/// The edits of a formatting answer (`TextEdit[]` or `null`).
pub(crate) fn text_edits_of(result: &Value) -> Vec<TextEdit> {
    result
        .as_array()
        .map(|edits| {
            edits
                .iter()
                .filter_map(super::completion::text_edit)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn locations_of(result: &Value) -> Vec<Location> {
    let items: &[Value] = match result {
        Value::Array(list) => list,
        Value::Null => return Vec::new(),
        single => std::slice::from_ref(single),
    };
    items
        .iter()
        .filter_map(|loc| {
            let target = loc.get("uri").or_else(|| loc.get("targetUri"))?.as_str()?;
            let r = loc
                .get("range")
                .or_else(|| loc.get("targetSelectionRange"))
                .or_else(|| loc.get("targetRange"))?;
            let start = position(r.get("start")?)?;
            Some(Location {
                path: path_of(target)?,
                line: start.line.saturating_add(1),
                column: start.character.saturating_add(1),
            })
        })
        .collect()
}

pub(crate) fn workspace_edit_of(value: &Value) -> Option<WorkspaceEdit> {
    if value.is_null() {
        return None;
    }
    let obj = value.as_object()?;
    let mut by_path: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
    let mut has_unsupported_resource_ops = false;

    if let Some(changes) = obj.get("changes").and_then(Value::as_object) {
        for (uri_str, edits_val) in changes {
            let path = path_of(uri_str)?;
            let parsed = parse_edit_array(edits_val)?;
            if !parsed.is_empty() {
                by_path.entry(path).or_default().extend(parsed);
            }
        }
    }
    if let Some(doc_changes) = obj.get("documentChanges").and_then(Value::as_array) {
        for entry in doc_changes {
            if entry.get("kind").is_some() {
                has_unsupported_resource_ops = true;
                continue;
            }
            let uri_str = entry
                .get("textDocument")
                .and_then(|td| td.get("uri"))
                .and_then(Value::as_str)?;
            let path = path_of(uri_str)?;
            let parsed = parse_edit_array(entry.get("edits")?)?;
            if !parsed.is_empty() {
                by_path.entry(path).or_default().extend(parsed);
            }
        }
    }
    Some(WorkspaceEdit {
        changes: by_path.into_iter().collect(),
        has_unsupported_resource_ops,
    })
}

fn parse_edit_array(value: &Value) -> Option<Vec<TextEdit>> {
    let arr = value.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let edit_val = item.get("edit").unwrap_or(item);
        let r: Range = range(edit_val.get("range")?)?;
        let new_text = edit_val.get("newText")?.as_str()?.to_owned();
        out.push(TextEdit { range: r, new_text });
    }
    Some(out)
}

/// Applies non-overlapping LSP `TextEdit`s to `source` in reverse document order.
pub fn apply_text_edits(source: &str, edits: &[TextEdit]) -> String {
    let mut indexed: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            let start_char = char_index_of(source, e.range.start);
            let end_char = char_index_of(source, e.range.end).max(start_char);
            let start_byte = char_to_byte(source, start_char);
            let end_byte = char_to_byte(source, end_char);
            (start_byte, end_byte, e.new_text.as_str())
        })
        .collect();
    indexed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut out = source.to_owned();
    let mut last_start = usize::MAX;
    for (start, end, replacement) in indexed {
        if end <= last_start && end <= out.len() {
            out.replace_range(start..end, replacement);
            last_start = start;
        }
    }
    out
}

fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(b, _)| b)
}

pub(crate) fn code_actions_of(value: &Value) -> Vec<CodeActionItem> {
    let Some(arr) = value.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let title = item.get("title")?.as_str()?.to_owned();
            let edit = workspace_edit_of(item.get("edit")?)?;
            if edit.changes.is_empty() || edit.has_unsupported_resource_ops {
                return None;
            }
            Some(CodeActionItem {
                title,
                kind: item.get("kind").and_then(Value::as_str).map(str::to_owned),
                is_preferred: item
                    .get("isPreferred")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                edit,
            })
        })
        .collect()
}

pub(crate) fn document_symbols_of(value: &Value) -> Vec<DocumentSymbolItem> {
    let Some(arr) = value.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_symbols(arr, &mut out);
    out.sort_by_key(|s| s.line);
    out
}

fn collect_symbols(items: &[Value], out: &mut Vec<DocumentSymbolItem>) {
    for item in items {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let kind_num = item.get("kind").and_then(uint).unwrap_or(13);
        let range_val = item
            .get("selectionRange")
            .or_else(|| item.get("range"))
            .or_else(|| item.get("location").and_then(|l| l.get("range")));
        if let Some(r) = range_val
            && let Some(start) = r.get("start").and_then(position)
        {
            out.push(DocumentSymbolItem {
                name: name.to_owned(),
                kind: symbol_kind_badge(kind_num),
                line: start.line.saturating_add(1),
            });
        }
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            collect_symbols(children, out);
        }
    }
}

const fn symbol_kind_badge(kind: u32) -> &'static str {
    match kind {
        2 | 3 => "mod",
        5 => "class",
        6 => "method",
        10 => "enum",
        11 => "iface",
        12 => "fn",
        14 => "const",
        23 => "struct",
        26 => "type",
        _ => "sym",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::client::uri;

    #[test]
    fn workspace_edit_parses_document_changes_and_applies_reverse_edits() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("lib.rs");
        let file_uri = uri(&file);
        let payload = json!({
            "documentChanges": [{
                "textDocument": { "uri": file_uri, "version": 1 },
                "edits": [
                    { "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 6 } }, "newText": "renamed" },
                    { "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 7 } }, "newText": "renamed" }
                ]
            }]
        });
        let edit = workspace_edit_of(&payload).unwrap();
        assert!(!edit.has_unsupported_resource_ops);
        assert_eq!(edit.changes.len(), 1);
        let updated = apply_text_edits("fn foo() {\n    foo();\n}\n", &edit.changes[0].1);
        assert_eq!(updated, "fn renamed() {\n    renamed();\n}\n");
    }

    #[test]
    fn document_symbols_flattens_hierarchical_and_symbol_information_shapes() {
        let payload = json!([
            {
                "name": "Widget",
                "kind": 23,
                "selectionRange": { "start": { "line": 4, "character": 7 }, "end": { "line": 4, "character": 13 } },
                "children": [{
                    "name": "render",
                    "kind": 6,
                    "selectionRange": { "start": { "line": 9, "character": 8 }, "end": { "line": 9, "character": 14 } }
                }]
            }
        ]);
        let syms = document_symbols_of(&payload);
        assert_eq!(
            syms,
            vec![
                DocumentSymbolItem {
                    name: "Widget".into(),
                    kind: "struct",
                    line: 5,
                },
                DocumentSymbolItem {
                    name: "render".into(),
                    kind: "method",
                    line: 10,
                },
            ]
        );
    }
}
