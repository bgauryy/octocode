//! A server that answers a method with the calls of its whole override
//! family (tsserver and tsgo: the interface member, its implementations and
//! what overrides them). `callers` and `references` of one concrete method
//! list the calls that reach it: its own, and those through an interface or
//! abstract member (marked `through`), never a sibling's.

use super::*;

const SHAPES: &str = "\
export interface Shape {
  area(): number;
}
export class Circle implements Shape {
  area() { return leaf(); }
}
export class Named extends Circle {
  area() {
    return super.area() + 1;
  }
}
export class Square implements Shape {
  area() { return 4; }
}
export function leaf() { return 3; }
export class Pen {
  draw(a: string): void;
  draw(a: number): void;
  draw(a: unknown): void {}
}
";

const USE: &str = "\
import { Circle, Named, Pen, Shape, Square } from './shapes';
export function ofCircle(circle: Circle) { return circle.area(); }
export function ofNamed(named: Named) { return named.area(); }
export function ofSquare(square: Square) { return square.area(); }
export function ofShape(shape: Shape) { return shape.area(); }
export function ofBoth(circle: Circle, square: Square) { return circle.area() + square.area(); }
export function write(pen: Pen) { pen.draw('a'); }
";

/// A tsserver-like answer computed from the fixture's text: a call's
/// definition is its receiver's own member, a method's references and
/// incoming calls are its whole family's.
const ANSWERS: &str = r#"
  const text = (uri) => fs.readFileSync(uri.slice(7), 'utf8').split('\n');
  const shapes = file('shapes.ts'), use = file('use.ts');
  const members = { Shape: 1, circle: 4, super: 4, named: 7, square: 12, shape: 1 };
  const place = (line) => ({ uri: shapes, range: at(line, text(shapes)[line].search(/area|draw|leaf/), 4) });
  const sites = (word) => [shapes, use].flatMap((uri) => text(uri).flatMap((line, row) =>
    [...line.matchAll(new RegExp('(\\w+)\\.' + word + '\\(', 'g'))].map((hit) => ({ uri, row, receiver: hit[1], character: hit.index + hit[1].length + 1 }))));
  const caller = (site) => {
    const row = text(site.uri)[site.row].includes('super.') ? site.row - 1 : site.row;
    const line = text(site.uri)[row];
    const name = /function (\w+)/.exec(line);
    const start = name ? name.index + 9 : line.indexOf('area');
    return { name: name ? name[1] : 'area', kind: name ? 12 : 6, uri: site.uri, range: at(row, 0, line.length), selectionRange: at(row, start, 4) };
  };
  const asked = p.textDocument && text(p.textDocument.uri)[p.position.line];
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true } };
    case 'textDocument/definition': {
      fs.appendFileSync(__dirname + '/definitions.txt', p.textDocument.uri.split('/').pop() + ':' + (p.position.line + 1) + '\n');
      const before = /(\w+)\.$/.exec(asked.slice(0, p.position.character));
      if (before && before[1] === 'pen') return [place(16)];
      if (before) return [place(members[before[1]])];
      const name = /^\w+/.exec(asked.slice(p.position.character))[0];
      const type = text(shapes).findIndex((line) => new RegExp('(class|interface) ' + name + '\\b').test(line));
      if (type >= 0) return [{ uri: shapes, range: at(type, text(shapes)[type].indexOf(name), name.length) }];
      return [{ uri: p.textDocument.uri, range: at(p.position.line, p.position.character, 4) }];
    }
    case 'textDocument/references': {
      const word = asked.slice(p.position.character, p.position.character + 4);
      return sites(word).map((site) => ({ uri: site.uri, range: at(site.row, site.character, 4) }));
    }
    case 'textDocument/prepareCallHierarchy': {
      const name = asked.slice(p.position.character, p.position.character + 4);
      return [{ name, kind: name === 'leaf' ? 12 : 6, uri: p.textDocument.uri, range: at(p.position.line, 0, asked.length), selectionRange: at(p.position.line, p.position.character, 4) }];
    }
    case 'callHierarchy/incomingCalls': {
      if (p.item.name === 'leaf') {
        const site = { uri: shapes, row: 4 };
        return [{ from: caller(site), fromRanges: [at(4, text(shapes)[4].indexOf('leaf'), 4)] }];
      }
      if (p.item.kind === 12) return [];
      const calls = new Map();
      for (const site of sites(p.item.name)) {
        const key = site.uri + site.row;
        if (!calls.has(key)) calls.set(key, { from: caller(site), fromRanges: [] });
        calls.get(key).fromRanges.push(at(site.row, site.character, 4));
      }
      return [...calls.values()];
    }
    default:
      return null;
  }
"#;

/// `operation` on the `symbol` named at `shapes.ts:line`, with `more`.
fn asked(operation: &str, symbol: &str, line: u64, more: &serde_json::Value) -> serde_json::Value {
    let (_dir, root, _opened, execution) = family();
    run_once(
        &root,
        &execution,
        query(&root, operation, symbol, line, more),
    )
}

fn family() -> (
    Fixture,
    PathBuf,
    PathBuf,
    crate::lsp_search::LspExecutionConfig,
) {
    repository_fixture(
        &[
            ("shapes.ts", SHAPES),
            ("use.ts", USE),
            ("package.json", "{}\n"),
        ],
        ANSWERS,
        (&[".ts"], "typescript"),
    )
}

fn query(
    root: &Path,
    operation: &str,
    symbol: &str,
    line: u64,
    more: &serde_json::Value,
) -> serde_json::Value {
    let mut query = serde_json::json!({
        "operation": operation, "path": root.join("shapes.ts").to_string_lossy(),
        "symbolName": symbol, "line": line, "workspaceRoot": root.to_string_lossy()
    });
    if operation == "references" {
        query["includeDeclaration"] = serde_json::json!(false);
    }
    for (key, value) in more.as_object().into_iter().flatten() {
        query[key] = value.clone();
    }
    query
}

/// The listed sites as `(file:line, dispatched)`, each kept as often as it
/// is listed.
fn reached(row: &serde_json::Value) -> Vec<(String, bool)> {
    let mut sites = listed_sites(row)
        .into_iter()
        .map(|(file, line, through)| (format!("{file}:{line}"), through.is_some()))
        .collect::<Vec<_>>();
    sites.sort();
    sites
}

fn warnings(row: &serde_json::Value) -> String {
    row["warnings"].to_string()
}

#[test]
fn a_siblings_call_is_not_listed_as_a_call_of_the_method() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let row = asked(operation, "area", 5, &serde_json::Value::Null);
        let expected = [
            ("shapes.ts:9", false),
            ("use.ts:2", false),
            ("use.ts:5", true),
            ("use.ts:6", false),
        ]
        .map(|(site, through)| (site.to_owned(), through));
        assert_eq!(reached(&row), expected, "{operation}: {row}");
        assert!(row.get("isPartial").is_none(), "{operation}: {row}");
        assert!(!row.to_string().contains("use.ts:4"), "{operation}: {row}");
    }
}

/// A call of the method this one overrides can run this one, though the
/// server defines it elsewhere: it is named, and leads to its own callers.
#[test]
fn calls_of_the_overridden_method_are_named_not_listed() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let row = asked(operation, "area", 8, &serde_json::Value::Null);
        let expected = [("use.ts:3", false), ("use.ts:5", true)]
            .map(|(site, through)| (site.to_owned(), through));
        assert_eq!(reached(&row), expected, "{operation}: {row}");
        assert!(row.get("isPartial").is_none(), "{operation}: {row}");
        let said = warnings(&row);
        for (site, named) in [
            ("use.ts:2", true),
            ("use.ts:6", true),
            // `super.area()` never runs the override it is written in, and
            // a sibling's call never runs this one.
            ("shapes.ts:9", false),
            ("use.ts:4", false),
        ] {
            assert_eq!(said.contains(site), named, "{operation} {site}: {said}");
        }
        let leads = row["related"].as_array().expect("related");
        assert!(
            leads.iter().any(|lead| {
                lead.pointer("/input/queries/0/line") == Some(&serde_json::json!(5))
                    && lead.pointer("/input/queries/0/operation")
                        == Some(&serde_json::json!(operation))
            }),
            "{operation}: the overridden method's own: {row}"
        );
    }
}

#[test]
fn a_call_of_an_overload_signature_calls_its_implementation() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let row = asked(operation, "draw", 19, &serde_json::Value::Null);
        assert_eq!(
            reached(&row),
            [("use.ts:7".to_owned(), false)],
            "{operation}: {row}"
        );
    }
}

/// Below the first level a caller's own callers are the calls of that
/// method, not of its family.
#[test]
fn a_deeper_level_lists_only_the_callers_own_calls() {
    if !require_node() {
        return;
    }
    let row = asked("callers", "leaf", 15, &serde_json::json!({"depth": 2}));
    let names = location_rows(&row)
        .iter()
        .map(|hit| hit["symbolName"].as_str().unwrap_or_default().to_owned())
        .collect::<Vec<_>>();
    for (name, listed) in [
        ("ofCircle", true),
        ("ofShape", true),
        ("ofBoth", true),
        ("ofSquare", false),
        ("ofNamed", false),
    ] {
        assert_eq!(names.iter().any(|at| at == name), listed, "{name}: {row}");
    }
}

/// A call whose time is spent asks for no more targets: every site stays
/// listed, and the row says how many are unchecked.
#[test]
fn sites_the_call_has_no_time_to_check_stay_listed_and_are_counted() {
    if !require_node() {
        return;
    }
    let (_dir, root, opened, execution) = family();
    let row = run_spent(
        &root,
        &execution,
        query(&root, "references", "area", 5, &serde_json::Value::Null),
    );
    let asked =
        std::fs::read_to_string(opened.with_file_name("definitions.txt")).unwrap_or_default();
    assert!(!asked.contains("use.ts:4"), "no target is asked: {asked}");
    let sites = reached(&row);
    for line in 2..=6 {
        let site = format!("use.ts:{line}");
        assert!(sites.iter().any(|(at, _)| *at == site), "{site}: {row}");
    }
    assert!(warnings(&row).contains("7 sites"), "{row}");
}
