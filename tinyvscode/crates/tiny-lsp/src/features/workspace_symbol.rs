//! Workspace-wide symbol search (`workspace/symbol`).

use std::path::PathBuf;

use serde_json::Value;

use super::position::position;
use super::uint;
use crate::client::path_of;

/// A symbol returned by `workspace/symbol`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSymbolInfo {
    pub name: String,
    pub kind: &'static str,
    pub container_name: Option<String>,
    pub path: PathBuf,
    /// 1-based line number.
    pub line: u32,
    /// 1-based UTF-16 column.
    pub column: u32,
}

/// Parses a `workspace/symbol` result (`null`, `SymbolInformation[]`, or LSP 3.17
/// `WorkspaceSymbol[]` where `location.range` may be omitted).
pub(crate) fn workspace_symbols_of(value: &Value) -> Vec<WorkspaceSymbolInfo> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items.iter().filter_map(parse_symbol).collect()
}

fn parse_symbol(item: &Value) -> Option<WorkspaceSymbolInfo> {
    let name = item.get("name")?.as_str()?.to_owned();
    let kind = item
        .get("kind")
        .and_then(uint)
        .map_or("sym", workspace_symbol_kind);
    let container_name = item
        .get("containerName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let location = item.get("location")?;
    let path = path_of(location.get("uri")?.as_str()?)?;
    let (line, column) = match location.get("range") {
        None | Some(Value::Null) => (1, 1),
        Some(range_val) => {
            let start = position(range_val.get("start")?)?;
            (
                start.line.saturating_add(1),
                start.character.saturating_add(1),
            )
        }
    };
    Some(WorkspaceSymbolInfo {
        name,
        kind,
        container_name,
        path,
        line,
        column,
    })
}

/// Maps LSP `SymbolKind` (`1..=26`) to compact kind labels.
const fn workspace_symbol_kind(kind: u32) -> &'static str {
    match kind {
        1 => "file",
        2 => "mod",
        3 => "namespace",
        4 => "pkg",
        5 => "class",
        6 => "method",
        7 => "prop",
        8 => "field",
        9 => "ctor",
        10 => "enum",
        11 => "interface",
        12 => "fn",
        13 => "var",
        14 => "const",
        15 => "str",
        16 => "num",
        17 => "bool",
        18 => "arr",
        19 => "obj",
        20 => "key",
        21 => "null",
        22 => "variant",
        23 => "struct",
        24 => "event",
        25 => "op",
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
    fn parses_symbol_information_workspace_symbol_and_null() {
        assert!(workspace_symbols_of(&Value::Null).is_empty());
        assert!(workspace_symbols_of(&json!([])).is_empty());

        let dir = tempfile::TempDir::new().unwrap();
        let alpha = dir.path().join("alpha.rs");
        let beta = dir.path().join("beta.rs");
        let payload = json!([
            {
                "name": "Alpha",
                "kind": 23,
                "containerName": "my_mod",
                "location": {
                    "uri": uri(&alpha),
                    "range": {
                        "start": { "line": 4, "character": 7 },
                        "end": { "line": 4, "character": 12 }
                    }
                }
            },
            {
                "name": "alpha_helper",
                "kind": 12,
                "containerName": "",
                "location": { "uri": uri(&beta) }
            },
            {
                "name": "alpha_null_range",
                "kind": 14,
                "location": { "uri": uri(&beta), "range": null }
            },
            {
                "name": "ignored_non_file",
                "kind": 12,
                "location": { "uri": "https://example.com/a.rs" }
            },
            {
                "name": "ignored_huge_line",
                "kind": 12,
                "location": {
                    "uri": uri(&beta),
                    "range": { "start": { "line": u64::from(u32::MAX) + 1, "character": 0 } }
                }
            }
        ]);

        assert_eq!(
            workspace_symbols_of(&payload),
            vec![
                WorkspaceSymbolInfo {
                    name: "Alpha".into(),
                    kind: "struct",
                    container_name: Some("my_mod".into()),
                    path: alpha,
                    line: 5,
                    column: 8,
                },
                WorkspaceSymbolInfo {
                    name: "alpha_helper".into(),
                    kind: "fn",
                    container_name: None,
                    path: beta.clone(),
                    line: 1,
                    column: 1,
                },
                WorkspaceSymbolInfo {
                    name: "alpha_null_range".into(),
                    kind: "const",
                    container_name: None,
                    path: beta,
                    line: 1,
                    column: 1,
                },
            ]
        );
    }

    #[test]
    fn maps_all_lsp_symbol_kinds_1_through_26() {
        let expected = [
            "file",
            "mod",
            "namespace",
            "pkg",
            "class",
            "method",
            "prop",
            "field",
            "ctor",
            "enum",
            "interface",
            "fn",
            "var",
            "const",
            "str",
            "num",
            "bool",
            "arr",
            "obj",
            "key",
            "null",
            "variant",
            "struct",
            "event",
            "op",
            "type",
        ];
        for (idx, label) in expected.into_iter().enumerate() {
            let kind = u32::try_from(idx + 1).unwrap();
            assert_eq!(workspace_symbol_kind(kind), label, "kind {kind}");
        }
        assert_eq!(workspace_symbol_kind(0), "sym");
        assert_eq!(workspace_symbol_kind(27), "sym");
    }
}
