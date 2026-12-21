//! A server that answers a symbol under its own name alone
//! (rust-analyzer): uses under a renaming import's name, in its file or
//! through a re-export in others, are found by checking what each spelling
//! of that name defines. `callers` lists the calls among them, and names
//! the uses that are no call.

use super::*;

/// `price` (`base.rs`, line 1) renamed `p2` in `local.rs` and re-exported as
/// `cost` by `lib.rs`, which `via.rs` renames once more; `other.rs` has a
/// `cost` of its own.
const FILES: [(&str, &str); 7] = [
    (
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    (
        "src/lib.rs",
        "pub mod base;\npub mod direct;\npub mod local;\npub mod other;\npub mod via;\npub use crate::base::price as cost;\n",
    ),
    ("src/base.rs", "pub fn price(q: u32) -> u32 {\n    q\n}\n"),
    (
        "src/direct.rs",
        "use crate::base::price;\n\npub fn direct() -> u32 {\n    price(9)\n}\n\npub const KEPT: fn(u32) -> u32 = price;\n",
    ),
    (
        "src/local.rs",
        "use crate::base::price as p2;\n\npub fn aliased() -> u32 {\n    p2(1)\n}\n\npub fn top() -> u32 {\n    aliased()\n}\n",
    ),
    (
        "src/other.rs",
        "pub fn cost(q: u32) -> u32 {\n    q\n}\n\npub fn decoy() -> u32 {\n    crate::other::cost(1)\n}\n",
    ),
    (
        "src/via.rs",
        "use crate::cost;\nuse crate::cost as c3;\n\npub fn path_call() -> u32 {\n    crate::cost(3)\n}\n\npub fn name_call() -> u32 {\n    cost(4) + c3(5)\n}\n\npub const MAPPED: fn(u32) -> u32 = cost;\n",
    ),
];

/// A rust-analyzer-like server computed from the fixture's text: references
/// and incoming calls are the spellings of the declared name alone, and a
/// definition is the declaration under any name.
const ANSWERS: &str = r#"
  const files = ['lib', 'base', 'direct', 'local', 'other', 'via'].map((name) => file('src/' + name + '.rs'));
  const text = (uri) => fs.readFileSync(uri.slice(7), 'utf8').split('\n');
  const word = (uri, at_) => (/^\w+/.exec(text(uri)[at_.line].slice(at_.character)) || [''])[0];
  const spelled = (name) => files.flatMap((uri) => text(uri).flatMap((line, row) =>
    [...line.matchAll(new RegExp('\\b' + name + '\\b', 'g'))].map((hit) => ({ uri, row, character: hit.index, line }))));
  const declared = (name) => spelled(name).find((site) => new RegExp('fn ' + name + '\\(').test(site.line));
  const around = (site) => {
    for (let row = site.row; row >= 0; row--) {
      const name = /^pub fn (\w+)/.exec(text(site.uri)[row]);
      if (name) return { name: name[1], kind: 12, uri: site.uri, range: { start: { line: row, character: 0 }, end: { line: row + 2, character: 1 } }, selectionRange: at(row, 7, name[1].length) };
    }
  };
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true, documentSymbolProvider: true } };
    case 'textDocument/definition': {
      const name = word(p.textDocument.uri, p.position);
      const own = p.textDocument.uri.endsWith('other.rs') ? declared('cost') : declared(['p2', 'c3', 'cost'].includes(name) ? 'price' : name);
      return own ? [{ uri: own.uri, range: at(own.row, own.character, own.line.length) }] : [];
    }
    case 'textDocument/references':
      return spelled('price').filter((site) => !site.line.includes('fn price')).map((site) => ({ uri: site.uri, range: at(site.row, site.character, 5) }));
    case 'textDocument/documentSymbol':
      return text(p.textDocument.uri).flatMap((line, row) => /^pub fn/.test(line) ? [around({ uri: p.textDocument.uri, row })] : []).map(({ uri, ...symbol }) => symbol);
    case 'textDocument/prepareCallHierarchy':
      return [around({ uri: p.textDocument.uri, row: p.position.line })];
    case 'callHierarchy/incomingCalls':
      return spelled(p.item.name)
        .filter((site) => site.line.slice(site.character + p.item.name.length)[0] === '(' && !/fn /.test(site.line))
        .map((site) => ({ from: around(site), fromRanges: [at(site.row, site.character, p.item.name.length)] }));
    default:
      return null;
  }
"#;

fn rows(more: &serde_json::Value, operation: &str) -> serde_json::Value {
    let (_dir, root, _opened, execution) = repository_fixture(&FILES, ANSWERS, (&[".rs"], "rust"));
    run_once(&root, &execution, query(&root, more, operation))
}

fn query(root: &Path, more: &serde_json::Value, operation: &str) -> serde_json::Value {
    let mut query = serde_json::json!({
        "operation": operation, "path": root.join("src/base.rs").to_string_lossy(),
        "symbolName": "price", "line": 1, "workspaceRoot": root.to_string_lossy()
    });
    for (key, value) in more.as_object().into_iter().flatten() {
        query[key] = value.clone();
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

#[test]
fn callers_include_the_calls_under_a_renaming_imports_name() {
    if !require_node() {
        return;
    }
    let row = rows(&serde_json::Value::Null, "callers");
    assert_eq!(
        places(&row),
        [
            "direct.rs:4",
            "local.rs:4",
            "via.rs:5",
            "via.rs:9",
            "via.rs:9"
        ],
        "{row}"
    );
    assert!(row.get("isPartial").is_none(), "{row}");
    for hit in location_rows(&row) {
        let direct = hit["symbolName"] == "direct";
        assert_eq!(hit.get("source").is_none(), direct, "{hit}");
    }
}

#[test]
fn a_caller_under_an_alias_is_walked_like_any_other() {
    if !require_node() {
        return;
    }
    let row = rows(&serde_json::json!({"depth": 2}), "callers");
    let top = location_rows(&row)
        .into_iter()
        .find(|hit| hit["symbolName"] == "top")
        .unwrap_or_else(|| panic!("the caller of `aliased`: {row}"));
    assert_eq!(top["level"], 2, "{row}");
}

#[test]
fn references_include_every_use_under_an_alias_in_any_file() {
    if !require_node() {
        return;
    }
    let row = rows(
        &serde_json::json!({"includeDeclaration": false}),
        "references",
    );
    let found = places(&row);
    for place in [
        "direct.rs:7",
        "lib.rs:6",
        "local.rs:4",
        "via.rs:1",
        "via.rs:2",
        "via.rs:5",
        "via.rs:9",
        "via.rs:12",
    ] {
        assert!(found.iter().any(|at| at == place), "{place}: {row}");
    }
    assert!(!found.iter().any(|at| at.starts_with("other.rs")), "{row}");
    assert!(row.get("isPartial").is_none(), "{row}");
}

/// A use that is no call is no caller: the row names it and leads to every
/// use, once over the pages of the walk.
#[test]
fn callers_name_the_uses_that_are_no_call() {
    if !require_node() {
        return;
    }
    let (_dir, root, _opened, execution) = repository_fixture(&FILES, ANSWERS, (&[".rs"], "rust"));
    let pool = fake_server_pool();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let runtime = tokio::runtime::Runtime::new().expect("rt");
    let mut next = Some(query(&root, &serde_json::json!({"limit": 2}), "callers"));
    let mut told = Vec::new();
    while let Some(query) = next.take() {
        let row = runtime
            .block_on(crate::lsp_search::execute(
                serde_json::from_value(query).expect("query"),
                &octocode_runtime_base::execution::cancel::NeverCancel,
                &pool,
                &paths,
                &execution,
                None,
                crate::lsp_search::test_answers(),
            ))
            .expect("row");
        assert_row_contract(ToolId::LspSearch, &row);
        assert!(row.get("isPartial").is_none(), "{row}");
        let said = row["warnings"].to_string();
        told.push(["src/direct.rs:7", "src/via.rs:12"].map(|place| said.contains(place)));
        if told.len() == 1 {
            let leads = row["related"].as_array().expect("related");
            assert!(
                leads.iter().any(|lead| {
                    lead.pointer("/input/queries/0/operation")
                        == Some(&serde_json::json!("references"))
                }),
                "{row}"
            );
        }
        next = row.pointer("/next/nextPage/input/queries/0").cloned();
    }
    runtime.block_on(pool.clear_all());
    assert!(told.len() > 1, "{told:?}");
    assert_eq!(told[0], [true, true]);
    assert!(
        told[1..].iter().all(|said| *said == [false, false]),
        "{told:?}"
    );
}

/// A call with no time left checks no other file for the alias: the row is
/// partial and leads to a text search of the alias's own name.
#[test]
fn an_alias_the_call_has_no_time_to_follow_is_named_and_led_to() {
    if !require_node() {
        return;
    }
    for operation in ["callers", "references"] {
        let (_dir, root, _opened, execution) =
            repository_fixture(&FILES, ANSWERS, (&[".rs"], "rust"));
        let row = run_spent(
            &root,
            &execution,
            query(&root, &serde_json::Value::Null, operation),
        );
        assert_eq!(row["isPartial"], true, "{operation}: {row}");
        for alias in ["cost", "p2"] {
            assert!(
                row["warnings"].to_string().contains(alias),
                "{operation}: {row}"
            );
            assert!(
                row["related"]
                    .as_array()
                    .expect("related")
                    .iter()
                    .any(|lead| {
                        lead["tool"] == "localSearch" && lead["input"].to_string().contains(alias)
                    }),
                "{operation} {alias}: {row}"
            );
        }
    }
}
