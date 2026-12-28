//! A server that loads one build's packages (gopls): the uses in a file only
//! another build compiles are in no answer until the file is opened and
//! asked. `callers` and `references` list them, and name the files they
//! could not check.

use super::*;

/// `prealloc` (`pre.go`, line 3) is called in two files other builds
/// compile; `pre_tagged.go`, constrained too, calls a method of that name,
/// and `same.go`, in every build, has a function of its own.
const FILES: [(&str, &str); 7] = [
    ("go.mod", "module demo\n\ngo 1.22\n"),
    (
        "fileutil/pre.go",
        "package fileutil\n\nfunc prealloc(n int) int { return n }\n\nfunc here() int { return prealloc(1) }\n",
    ),
    (
        "fileutil/pre_windows.go",
        "package fileutil\n\nfunc windows() int { return prealloc(2) }\n",
    ),
    (
        "fileutil/pre_other.go",
        "//go:build !linux && !darwin\n\npackage fileutil\n\nfunc other() int { return prealloc(3) }\n\nvar hook = prealloc\n",
    ),
    (
        "fileutil/pre_tagged.go",
        "//go:build tagged\n\npackage fileutil\n\ntype pool struct{}\n\nfunc (p pool) prealloc(n int) int { return n }\n\nfunc tagged(p pool) int { return p.prealloc(4) }\n",
    ),
    (
        "other/same.go",
        "package other\n\nfunc prealloc(n int) int { return n }\n\nfunc same() int { return prealloc(5) }\n",
    ),
    (
        "other/same_windows.go",
        "package other\n\nfunc sameToo() int { return prealloc(6) }\n",
    ),
];

/// A gopls-like server computed from the fixture's text: its answers hold
/// `pre.go` alone, and a position of another file resolves once it is open.
const ANSWERS: &str = r#"
  const pre = file('fileutil/pre.go');
  const text = (uri) => fs.readFileSync(uri.slice(7), 'utf8').split('\n');
  const decl = { uri: pre, range: at(2, 5, 8) };
  const opened = () => fs.readFileSync(__dirname + '/opened.txt', 'utf8').split('\n');
  const func = (uri, row) => {
    const line = text(uri)[row];
    const name = /^func (?:\(.*?\) )?(\w+)/.exec(line);
    return name && { name: name[1], kind: 12, range: at(row, 0, line.length), selectionRange: at(row, line.indexOf(name[1]), name[1].length) };
  };
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true, documentSymbolProvider: true } };
    case 'textDocument/definition': {
      const uri = p.textDocument.uri;
      if (!opened().includes(uri) || __UNPLACED__.some((name) => uri.endsWith(name))) return [];
      const line = text(uri)[p.position.line];
      const own = /^func \(p pool\)/.test(line) || line.slice(0, p.position.character).endsWith('p.');
      return [own ? { uri, range: at(6, 14, 8) } : decl];
    }
    case 'textDocument/references':
      return [{ uri: pre, range: at(4, 25, 8) }];
    case 'textDocument/documentSymbol':
      return text(p.textDocument.uri).map((_, row) => func(p.textDocument.uri, row)).filter(Boolean);
    case 'textDocument/prepareCallHierarchy':
      return [{ uri: pre, ...func(pre, 2) }];
    case 'callHierarchy/incomingCalls':
      return p.item.name === 'prealloc' ? [{ from: { uri: pre, ...func(pre, 4) }, fromRanges: [at(4, 25, 8)] }] : [];
    default:
      return null;
  }
"#;

/// The fixture, with a server that does not place the names in `unplaced`.
fn fixture(
    unplaced: &[&str],
) -> (
    Fixture,
    PathBuf,
    PathBuf,
    crate::lsp_search::LspExecutionConfig,
) {
    let unplaced = serde_json::json!(unplaced).to_string();
    repository_fixture(
        &FILES,
        &ANSWERS.replace("__UNPLACED__", &unplaced),
        (&[".go"], "go"),
    )
}

fn query(root: &Path, operation: &str) -> serde_json::Value {
    let mut query = serde_json::json!({
        "operation": operation, "path": root.join("fileutil/pre.go").to_string_lossy(),
        "symbolName": "prealloc", "line": 3, "workspaceRoot": root.to_string_lossy()
    });
    if operation == "references" {
        query["includeDeclaration"] = serde_json::json!(false);
    }
    query
}

fn places(row: &serde_json::Value) -> Vec<String> {
    let mut places = listed_sites(row)
        .into_iter()
        .map(|(file, line, _)| format!("{file}:{line}"))
        .collect::<Vec<_>>();
    places.sort();
    places
}

/// Whether `row` is partial, names `file`, and leads to a text search of it.
fn names_unchecked(row: &serde_json::Value, file: &str) -> bool {
    row["isPartial"] == true
        && row["warnings"].to_string().contains(file)
        && row["related"].as_array().is_some_and(|leads| {
            leads.iter().any(|lead| {
                lead["tool"] == "localSearch" && lead["input"].to_string().contains(file)
            })
        })
}

#[test]
fn uses_in_files_of_another_build_are_listed() {
    if !require_node() {
        return;
    }
    for (operation, expected) in [
        (
            "callers",
            vec!["pre.go:5", "pre_other.go:5", "pre_windows.go:3"],
        ),
        (
            "references",
            vec![
                "pre.go:5",
                "pre_other.go:5",
                "pre_other.go:7",
                "pre_windows.go:3",
            ],
        ),
    ] {
        let (_dir, root, opened, execution) = fixture(&[]);
        let row = run_once(&root, &execution, query(&root, operation));
        assert_eq!(places(&row), expected, "{operation}: {row}");
        assert!(row.get("isPartial").is_none(), "{operation}: {row}");
        assert!(!row.to_string().contains("pre_tagged"), "{row}");
        // Another package cannot name what this one does not export.
        let opened = std::fs::read_to_string(opened).expect("opened");
        assert!(!opened.contains("/other/"), "{opened}");
    }
}

#[test]
fn a_file_of_another_build_the_server_does_not_place_is_named() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let (_dir, root, _opened, execution) = fixture(&["pre_windows.go"]);
        let row = run_once(&root, &execution, query(&root, operation));
        assert!(names_unchecked(&row, "fileutil/pre_windows.go"), "{row}");
        assert!(!names_unchecked(&row, "fileutil/pre_other.go"), "{row}");
        assert!(
            places(&row).contains(&"pre_other.go:5".to_owned()),
            "{operation}: {row}"
        );
    }
}

#[test]
fn files_of_another_build_the_call_has_no_time_for_are_named() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let (_dir, root, _opened, execution) = fixture(&[]);
        let row = run_spent(&root, &execution, query(&root, operation));
        for file in ["fileutil/pre_windows.go", "fileutil/pre_other.go"] {
            assert!(names_unchecked(&row, file), "{operation} {file}: {row}");
        }
        assert!(places(&row).contains(&"pre.go:5".to_owned()), "{row}");
    }
}
