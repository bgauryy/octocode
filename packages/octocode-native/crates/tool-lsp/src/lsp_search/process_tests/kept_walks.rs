//! A walk's later pages are cut from the answer its first page computed:
//! they ask the server nothing, an edit to a file whose rows were all
//! served changes nothing, and an edit to a file of a row not yet served
//! makes the walk stale.

use super::*;

/// `run` is declared in `a.go` and called on 100 lines each of `b.go` and
/// `c.go`.
fn files() -> Vec<(&'static str, String)> {
    let calls = format!(
        "package demo\n\nfunc user() {{\n{}}}\n",
        "\trun()\n".repeat(100)
    );
    vec![
        ("go.mod", "module example.com/demo\n\ngo 1.21\n".to_owned()),
        ("a.go", "package demo\n\nfunc run() {}\n".to_owned()),
        ("b.go", calls.clone()),
        ("c.go", calls),
    ]
}

/// Every request the server reads is logged in `requests.txt`.
const ANSWERS: &str = r#"
  fs.appendFileSync(__dirname + '/requests.txt', msg.method + '\n');
  const calls = (name) => Array.from({ length: 100 }, (_, i) => ({ uri: file(name), range: at(i + 3, 1, 3) }));
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, hoverProvider: true, documentSymbolProvider: true } };
    case 'textDocument/references':
      return [{ uri: file('a.go'), range: at(2, 5, 3) }, ...calls('b.go'), ...calls('c.go')];
    case 'textDocument/definition':
      return [{ uri: file('a.go'), range: at(2, 5, 3) }];
    case 'textDocument/hover':
      return { contents: { kind: 'markdown', value: 'func run()' }, range: at(2, 5, 3) };
    case 'textDocument/documentSymbol':
      return [{ name: 'run', kind: 12, range: at(2, 0, 14), selectionRange: at(2, 5, 3) }];
    default:
      return null;
  }
"#;

#[test]
fn later_pages_are_cut_from_the_kept_answer_without_asking_the_server() {
    if !require_node() {
        return;
    }
    let files = files();
    let borrowed = files
        .iter()
        .map(|(name, text)| (*name, text.as_str()))
        .collect::<Vec<_>>();
    let (_dir, root, opened, execution) = repository_fixture(&borrowed, ANSWERS, (&[".go"], "go"));
    let requests = || {
        std::fs::read_to_string(opened.with_file_name("requests.txt"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let next_of = |row: &serde_json::Value| {
        row.pointer("/next/nextPage/input/queries/0")
            .cloned()
            .unwrap_or_else(|| panic!("a next page: {row}"))
    };
    let first = run_once(
        &root,
        &execution,
        serde_json::json!({
            "operation": "references", "path": root.join("a.go").to_string_lossy(),
            "symbolName": "run", "line": 3, "limit": 50,
            "workspaceRoot": root.to_string_lossy()
        }),
    );
    let asked = requests();
    assert!(asked > 0, "page 1 asks the server");
    // A served file changed: the rows left are unchanged.
    std::fs::write(
        root.join("a.go"),
        "package demo\n\nfunc run() {}\n\n// edited\n",
    )
    .expect("edit");
    let second = run_once(&root, &execution, next_of(&first));
    assert_eq!(
        requests(),
        asked,
        "page 2 asks the server nothing: {second}"
    );
    assert!(second.get("errorCode").is_none(), "{second}");
    assert_eq!(second["pagination"]["offset"], 50, "{second}");
    let lines = |row: &serde_json::Value| {
        octocode_runtime_base::test_support::checks::location_rows(row)
            .iter()
            .map(|site| {
                (
                    site["path"].as_str().expect("path").to_owned(),
                    site["line"].as_u64().expect("line"),
                )
            })
            .collect::<Vec<_>>()
    };
    let (one, two) = (lines(&first), lines(&second));
    assert_eq!((one.len(), two.len()), (50, 50));
    assert!(one.iter().all(|site| !two.contains(site)), "no row twice");
    // A file of a row not yet served changed: the walk is stale.
    std::fs::write(
        root.join("c.go"),
        format!(
            "package demo\n\n// edited\nfunc user() {{\n{}}}\n",
            "\trun()\n".repeat(100)
        ),
    )
    .expect("edit");
    let third = run_once(&root, &execution, next_of(&second));
    assert_eq!(
        requests(),
        asked,
        "a stale page asks nothing either: {third}"
    );
    assert_eq!(third["errorCode"], "staleSnapshot", "{third}");
}

/// A hover and an outline state the file they are about once, on the row:
/// the hover names no path of its own.
#[test]
fn a_hover_and_an_outline_state_their_file() {
    if !require_node() {
        return;
    }
    let files = files();
    let borrowed = files
        .iter()
        .map(|(name, text)| (*name, text.as_str()))
        .collect::<Vec<_>>();
    let (_dir, root, _opened, execution) = repository_fixture(&borrowed, ANSWERS, (&[".go"], "go"));
    let file = root.join("a.go").to_string_lossy().into_owned();
    let hover = run_once(
        &root,
        &execution,
        serde_json::json!({"operation": "hover", "path": file, "symbolName": "run", "line": 3}),
    );
    assert_eq!(hover["path"], serde_json::json!(file), "{hover}");
    assert!(hover["hover"].get("path").is_none(), "{hover}");
    let outline = run_once(
        &root,
        &execution,
        serde_json::json!({"operation": "documentSymbols", "path": file}),
    );
    assert_eq!(outline["path"], serde_json::json!(file), "{outline}");
}
