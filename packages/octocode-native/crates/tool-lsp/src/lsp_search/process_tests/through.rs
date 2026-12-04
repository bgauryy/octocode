//! `through`: a `references` or `callers` site of a method that reaches it
//! through an interface method it implements names that declaration; a
//! direct call does not. Resolving it asks the server where each site of
//! the page goes, and changes no row, order or page.

use super::*;

/// `Head.Appender` (`head.go`) implements `Appendable.Appender`
/// (`storage.go`); `use.go` calls it directly (`direct`, line 4) and through
/// the interface (`viaInterface`, line 8).
const FILES: [(&str, &str); 4] = [
    ("go.mod", "module example.com/tsdb\n\ngo 1.21\n"),
    (
        "storage.go",
        "package tsdb\n\ntype Appendable interface {\n\tAppender() int\n}\n",
    ),
    (
        "head.go",
        "package tsdb\n\ntype Head struct{}\n\nfunc (h *Head) Appender() int { return 1 }\n",
    ),
    (
        "use.go",
        "package tsdb\n\nfunc direct(h *Head) int {\n\treturn h.Appender()\n}\n\nfunc viaInterface(a Appendable) int {\n\treturn a.Appender()\n}\n",
    ),
];

/// A gopls-like server: references and incoming calls of the concrete
/// method include the call through the interface. `__THROUGH__` is its
/// definition answer at that call (a JS expression). Every definition
/// request is logged as `<file>:<line>` in `definitions.txt`.
const ANSWERS: &str = r#"
  const head = file('head.go'), use = file('use.go'), storage = file('storage.go');
  const named = (uri) => uri.split('/').pop();
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true } };
    case 'textDocument/definition': {
      const at_ = named(p.textDocument.uri) + ':' + p.position.line;
      fs.appendFileSync(__dirname + '/definitions.txt', at_ + '\n');
      if (at_ === 'use.go:7') return __THROUGH__;
      return [{ uri: head, range: at(4, 15, 8) }];
    }
    case 'textDocument/references':
      return [
        { uri: storage, range: at(3, 1, 8) },
        { uri: head, range: at(4, 15, 8) },
        { uri: use, range: at(3, 10, 8) },
        { uri: use, range: at(7, 10, 8) },
      ];
    case 'textDocument/prepareCallHierarchy':
      return [{ name: 'Appender', kind: 6, uri: head, range: at(4, 0, 42), selectionRange: at(4, 15, 8) }];
    case 'callHierarchy/incomingCalls':
      return [
        { from: { name: 'direct', kind: 12, uri: use, range: { start: { line: 2, character: 0 }, end: { line: 4, character: 1 } }, selectionRange: at(2, 5, 6) }, fromRanges: [at(3, 10, 8)] },
        { from: { name: 'viaInterface', kind: 12, uri: use, range: { start: { line: 6, character: 0 }, end: { line: 8, character: 1 } }, selectionRange: at(6, 5, 12) }, fromRanges: [at(7, 10, 8)] },
      ];
    default:
      return null;
  }
"#;

/// The interface method's own place, as the definition answer names it.
const RESOLVED: &str = "[{ uri: storage, range: at(3, 1, 8) }]";

/// Every page of `operation` on `Head.Appender`, `limit` rows a page, from a
/// server whose definition at the interface call answers `through`; and
/// the definition requests it was asked, in order.
fn pages(
    operation: &str,
    limit: Option<u64>,
    through: &str,
) -> (Vec<serde_json::Value>, Vec<String>) {
    let (_dir, root, opened, execution) = repository_fixture(
        &FILES,
        &ANSWERS.replace("__THROUGH__", through),
        (&[".go"], "go"),
    );
    let mut query = serde_json::json!({
        "operation": operation, "path": root.join("head.go").to_string_lossy(),
        "symbolName": "Appender", "line": 5, "workspaceRoot": root.to_string_lossy()
    });
    if let Some(limit) = limit {
        query["limit"] = serde_json::json!(limit);
    }
    let pool = fake_server_pool();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let mut rows = Vec::new();
    let mut next = Some(query);
    while let Some(query) = next.take() {
        let query: LspSearchQuery = serde_json::from_value(query).expect("query");
        let row = runtime
            .block_on(crate::lsp_search::execute(
                query,
                &octocode_runtime_base::execution::cancel::NeverCancel,
                &pool,
                &paths,
                &execution,
                None,
                crate::lsp_search::test_answers(),
            ))
            .expect("row");
        assert_row_contract(ToolId::LspSearch, &row);
        next = row.pointer("/next/nextPage/input/queries/0").cloned();
        // Rows of two fixtures compare by what lies under their roots.
        let shown = row
            .to_string()
            .replace(&*root.to_string_lossy(), "ROOT");
        rows.push(serde_json::from_str(&shown).expect("row"));
        assert!(rows.len() <= 8, "the walk ends");
    }
    runtime.block_on(pool.clear_all());
    let asked = std::fs::read_to_string(opened.with_file_name("definitions.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    (rows, asked)
}

/// Each site of `row` as `(file, line, through)`: a references row's
/// location, or a call row's call site.
fn sites(row: &serde_json::Value) -> Vec<(String, u64, Option<serde_json::Value>)> {
    let mut found = Vec::new();
    for file in row["files"].as_array().into_iter().flatten() {
        let path = file["path"].as_str().expect("path");
        let name = Path::new(path)
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();
        for hit in file["matches"].as_array().into_iter().flatten() {
            match hit["sites"].as_array() {
                Some(calls) => found.extend(calls.iter().map(|site| {
                    (
                        name.clone(),
                        site["line"].as_u64().expect("line"),
                        site.get("through").cloned(),
                    )
                })),
                None => found.push((
                    name.clone(),
                    hit["line"].as_u64().expect("line"),
                    hit.get("through").cloned(),
                )),
            }
        }
    }
    found
}

/// `row` with every `through` taken out, and its continuation, whose
/// snapshot digests the fixture's own paths.
fn unmarked(row: &serde_json::Value) -> serde_json::Value {
    let mut row = row.clone();
    row.as_object_mut().expect("row").shift_remove("next");
    fn strip(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                fields.shift_remove("through");
                fields.values_mut().for_each(strip);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut row);
    if let Some(warnings) = row
        .get_mut("warnings")
        .and_then(serde_json::Value::as_array_mut)
    {
        warnings.retain(|warning| {
            !warning
                .as_str()
                .is_some_and(|text| text.contains("through"))
        });
        if warnings.is_empty() {
            row.as_object_mut().expect("row").shift_remove("warnings");
        }
    }
    row
}

#[test]
fn a_site_reached_through_an_interface_names_its_declaration_and_a_direct_call_does_not() {
    if !require_node() {
        return;
    }
    let interface = serde_json::json!({"symbolName": "Appender", "line": 4, "path": "ROOT/storage.go"});
    for operation in ["references", "callers"] {
        let (rows, _) = pages(operation, None, RESOLVED);
        let [row] = rows.as_slice() else {
            panic!("one page: {rows:?}");
        };
        let found = sites(row);
        let site = |line: u64| {
            found
                .iter()
                .find(|(file, at, _)| file == "use.go" && *at == line)
                .unwrap_or_else(|| panic!("use.go:{line} in {row}"))
        };
        assert_eq!(site(4).2, None, "{operation}: the direct call: {row}");
        assert_eq!(
            site(8).2.as_ref(),
            Some(&interface),
            "{operation}: the interface call: {row}"
        );
        // Declarations (the anchor's and the interface method's own) are
        // not calls: no dispatch to name.
        for (file, line, through) in &found {
            if file != "use.go" {
                assert_eq!(through, &None, "{operation}: {file}:{line}: {row}");
            }
        }
    }
}

#[test]
fn resolving_through_keeps_every_row_its_order_and_its_pages() {
    if !require_node() {
        return;
    }
    for operation in ["references", "callers"] {
        for limit in [None, Some(1)] {
            let (marked, asked) = pages(operation, limit, RESOLVED);
            // A server that cannot say where the interface call goes leaves
            // it unmarked: the row still stands.
            let (unresolved, _) = pages(operation, limit, "null");
            assert_eq!(
                marked.len(),
                unresolved.len(),
                "{operation} {limit:?}: no extra pages"
            );
            for (marked, unresolved) in marked.iter().zip(&unresolved) {
                assert_eq!(
                    unmarked(marked),
                    unmarked(unresolved),
                    "{operation} {limit:?}"
                );
            }
            let marks = marked
                .iter()
                .flat_map(sites)
                .filter(|(_, _, through)| through.is_some())
                .count();
            assert_eq!(marks, 1, "{operation} {limit:?}: {marked:?}");
            let none = unresolved
                .iter()
                .flat_map(sites)
                .filter(|(_, _, through)| through.is_some())
                .count();
            assert_eq!(none, 0, "{operation} {limit:?}: {unresolved:?}");
            // One definition request per call site returned, each asked once
            // over the whole walk, beside the anchor's own.
            for site in ["use.go:3", "use.go:7"] {
                assert_eq!(
                    asked.iter().filter(|asked| *asked == site).count(),
                    1,
                    "{operation} {limit:?}: {asked:?}"
                );
            }
            assert!(
                asked
                    .iter()
                    .all(|asked| asked.starts_with("use.go:") || asked.starts_with("head.go:")),
                "{operation} {limit:?}: only the page's sites and the anchor: {asked:?}"
            );
        }
    }
}
