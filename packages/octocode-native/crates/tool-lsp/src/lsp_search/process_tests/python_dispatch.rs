//! Python dispatch: pyright answers a method for its own declaration alone,
//! so a call through the abstract method it overrides is the base's. It can
//! reach the override: `callers` and `references` list it `through` the
//! base. A call typed as a concrete base calls the base's own method: it is
//! named, not listed.

use super::*;

const FILES: [(&str, &str); 3] = [
    (
        "pyproject.toml",
        "[project]\nname = \"demo\"\nversion = \"0\"\n",
    ),
    (
        "shapes.py",
        "from abc import ABC, abstractmethod\n\nclass Shape(ABC):\n    @abstractmethod\n    def area(self): ...\n\nclass Circle(Shape):\n    def area(self): return 3\n\nclass Ring(Circle):\n    def area(self): return 4\n",
    ),
    (
        "use.py",
        "from shapes import Circle, Ring, Shape\n\ndef through(shape: Shape): return shape.area()\ndef own(circle: Circle): return circle.area()\ndef ring(ring: Ring): return ring.area()\n",
    ),
];

/// A pyright-like server: a call is its receiver's annotated class's own.
const ANSWERS: &str = r#"
  const shapes = file('shapes.py'), use = file('use.py');
  const text = (uri) => fs.readFileSync(uri.slice(7), 'utf8').split('\n');
  const members = { shape: 4, circle: 7, ring: 10 };
  const calls = text(use).flatMap((line, row) => {
    const hit = /return (\w+)\.area/.exec(line);
    return hit ? [{ row, character: hit.index + 8 + hit[1].length, member: members[hit[1]] }] : [];
  });
  const line = p.textDocument && text(p.textDocument.uri)[p.position.line];
  const member = (row) => ({ name: 'area', kind: 6, uri: shapes, range: at(row, 4, 20), selectionRange: at(row, 8, 4) });
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true, documentSymbolProvider: true } };
    case 'textDocument/definition': {
      const word = /^\w+/.exec(line.slice(p.position.character));
      const type = word && text(shapes).findIndex((line) => line.startsWith('class ' + word[0]));
      if (word && type >= 0) return [{ uri: shapes, range: at(type, 6, word[0].length) }];
      const call = p.textDocument.uri === use && calls.find((call) => call.row === p.position.line && call.character === p.position.character);
      return [{ uri: shapes, range: at(call ? call.member : p.position.line, 8, 4) }];
    }
    case 'textDocument/references':
      return calls.filter((call) => call.member === p.position.line).map((call) => ({ uri: use, range: at(call.row, call.character, 4) }));
    case 'textDocument/documentSymbol':
      return [];
    case 'textDocument/prepareCallHierarchy':
      return [member(p.position.line)];
    case 'callHierarchy/incomingCalls':
      return calls.filter((call) => call.member === p.item.selectionRange.start.line).map((call) => {
        const line = text(use)[call.row];
        const name = /^def (\w+)/.exec(line)[1];
        return { from: { name, kind: 12, uri: use, range: at(call.row, 0, line.length), selectionRange: at(call.row, 4, name.length) }, fromRanges: [at(call.row, call.character, 4)] };
      });
    default:
      return null;
  }
"#;

fn asked(operation: &str, line: u64) -> serde_json::Value {
    let (_dir, root, _opened, execution) =
        repository_fixture(&FILES, ANSWERS, (&[".py"], "python"));
    let mut query = serde_json::json!({
        "operation": operation, "path": root.join("shapes.py").to_string_lossy(),
        "symbolName": "area", "line": line, "workspaceRoot": root.to_string_lossy()
    });
    if operation == "references" {
        query["includeDeclaration"] = serde_json::json!(false);
    }
    run_once(&root, &execution, query)
}

#[test]
fn a_call_through_the_abstract_base_is_listed_through_it() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let row = asked(operation, 8);
        let mut sites = listed_sites(&row);
        sites.sort_by_key(|(_, line, _)| *line);
        let [(_, 3, Some(through)), (_, 4, None)] = sites.as_slice() else {
            panic!("{operation}: {row}");
        };
        assert_eq!(through["line"], 5, "{operation}: {row}");
    }
}

#[test]
fn a_call_of_a_concrete_base_is_named_not_listed() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let row = asked(operation, 11);
        let mut listed = listed_sites(&row)
            .into_iter()
            .map(|(_, line, through)| (line, through.is_some()))
            .collect::<Vec<_>>();
        listed.sort_unstable();
        // `Shape.area` is reached through `Circle`, which `Ring` extends.
        assert_eq!(listed, [(3, true), (5, false)], "{operation}: {row}");
        assert!(
            row["warnings"].to_string().contains("use.py:4"),
            "{operation}: {row}"
        );
    }
}
