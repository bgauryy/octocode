//! Rust trait dispatch: a method of `impl Trait for Type` is reached by the
//! calls of `Trait`'s member through `dyn Trait` or a generic bound, which
//! rust-analyzer lists as the trait member's callers and references, not
//! the impl method's. `callers` and `references` of the impl method list
//! them too, each marked `through` the trait member; a direct call is not.

use super::*;

/// `Context::deadline` (`context.rs`, line 4) implements `Check::deadline`
/// (`cancel.rs`, line 2); `use_it.rs` calls it directly (line 4) and
/// `cancel.rs` through `&dyn Check` (line 8).
const FILES: [(&str, &str); 5] = [
    (
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("src/lib.rs", "mod cancel;\nmod context;\nmod use_it;\n"),
    (
        "src/cancel.rs",
        "pub trait Check {\n    fn deadline(&self) -> u32 {\n        0\n    }\n}\n\npub fn deadline_of(check: &dyn Check) -> u32 {\n    check.deadline()\n}\n",
    ),
    (
        "src/context.rs",
        "pub struct Context;\n\nimpl crate::cancel::Check for Context {\n    fn deadline(&self) -> u32 {\n        1\n    }\n}\n",
    ),
    (
        "src/use_it.rs",
        "use crate::context::Context;\n\npub fn direct(context: &Context) -> u32 {\n    context.deadline()\n}\n",
    ),
];

/// A rust-analyzer-like server: the impl method's references and incoming
/// calls hold the direct call alone; the trait member's hold the `dyn`
/// call (and, among references, the impl's own name, as a server may list
/// an implementation of the member).
const ANSWERS: &str = r#"
  const cancel = file('src/cancel.rs'), context = file('src/context.rs'), use = file('src/use_it.rs');
  const named = (uri) => uri.split('/').pop() + ':' + p.position.line;
  const item = (uri, line) => ({ name: 'deadline', kind: 6, uri, range: at(line, 4, 40), selectionRange: at(line, 7, 8) });
  switch (msg.method) {
    case 'initialize':
      return { capabilities: { textDocumentSync: 1, definitionProvider: true, referencesProvider: true, callHierarchyProvider: true } };
    case 'textDocument/definition':
      switch (named(p.textDocument.uri)) {
        case 'context.rs:2': return [{ uri: cancel, range: at(0, 10, 5) }];
        case 'cancel.rs:7': return [{ uri: cancel, range: at(1, 7, 8) }];
        default: return [{ uri: context, range: at(3, 7, 8) }];
      }
    case 'textDocument/references':
      if (named(p.textDocument.uri) === 'cancel.rs:1')
        return [{ uri: cancel, range: at(7, 10, 8) }, { uri: context, range: at(3, 7, 8) }];
      return [{ uri: context, range: at(3, 7, 8) }, { uri: use, range: at(3, 12, 8) }];
    case 'textDocument/prepareCallHierarchy':
      return named(p.textDocument.uri) === 'cancel.rs:1' ? [item(cancel, 1)] : [item(context, 3)];
    case 'callHierarchy/incomingCalls':
      if (p.item.uri === cancel)
        return [{ from: { name: 'deadline_of', kind: 12, uri: cancel, range: { start: { line: 6, character: 0 }, end: { line: 8, character: 1 } }, selectionRange: at(6, 7, 11) }, fromRanges: [at(7, 10, 8)] }];
      return [{ from: { name: 'direct', kind: 12, uri: use, range: { start: { line: 2, character: 0 }, end: { line: 4, character: 1 } }, selectionRange: at(2, 7, 6) }, fromRanges: [at(3, 12, 8)] }];
    default:
      return null;
  }
"#;

#[test]
fn callers_and_references_of_an_impl_method_include_its_trait_dispatch() {
    if !require_node() {
        return;
    }
    let (_dir, root, _opened, execution) = repository_fixture(&FILES, ANSWERS, (&[".rs"], "rust"));
    let cancel = root.join("src/cancel.rs").to_string_lossy().into_owned();
    let through = serde_json::json!({"symbolName": "deadline", "line": 2, "path": cancel});
    for operation in ["callers", "references"] {
        let row = run_once(
            &root,
            &execution,
            serde_json::json!({
                "operation": operation, "path": root.join("src/context.rs").to_string_lossy(),
                "symbolName": "deadline", "line": 4, "workspaceRoot": root.to_string_lossy()
            }),
        );
        let found = listed_sites(&row);
        let at = |file: &str, line: u64| {
            found
                .iter()
                .find(|(name, at, _)| name == file && *at == line)
                .unwrap_or_else(|| panic!("{operation}: {file}:{line} in {row}"))
                .2
                .clone()
        };
        assert_eq!(
            at("use_it.rs", 4),
            None,
            "{operation}: a direct call: {row}"
        );
        assert_eq!(
            at("cancel.rs", 8),
            Some(through.clone()),
            "{operation}: the dyn call: {row}"
        );
        assert!(
            !found
                .iter()
                .any(|(name, line, _)| name == "cancel.rs" && *line == 2),
            "{operation}: the trait member's own declaration is no use: {row}"
        );
        assert!(row.get("isPartial").is_none(), "{operation}: {row}");
    }
}

/// rust-analyzer lists, among a trait member's calls, the direct calls of
/// every type that implements it: another type's is no call of this one's.
#[test]
fn another_types_call_of_the_trait_member_is_not_listed() {
    if !require_node() {
        return;
    }
    let files = FILES
        .iter()
        .copied()
        .chain([(
            "src/other.rs",
            "pub struct Other;\n\nimpl crate::cancel::Check for Other {\n    fn deadline(&self) -> u32 {\n        2\n    }\n}\n\npub fn other(other: &Other) -> u32 {\n    other.deadline()\n}\n",
        )])
        .collect::<Vec<_>>();
    // The trait member's answers gain the other type's direct call, which
    // the server defines at that type's own method.
    let answers = ANSWERS
        .replace(
            "case 'cancel.rs:7':",
            "case 'other.rs:9': return [{ uri: file('src/other.rs'), range: at(3, 7, 8) }];\n        case 'cancel.rs:7':",
        )
        .replace(
            "return [{ uri: cancel, range: at(7, 10, 8) },",
            "return [{ uri: file('src/other.rs'), range: at(9, 10, 8) }, { uri: cancel, range: at(7, 10, 8) },",
        )
        .replace(
            "fromRanges: [at(7, 10, 8)] }];",
            "fromRanges: [at(7, 10, 8)] }, { from: { name: 'other', kind: 12, uri: file('src/other.rs'), range: { start: { line: 8, character: 0 }, end: { line: 10, character: 1 } }, selectionRange: at(8, 7, 5) }, fromRanges: [at(9, 10, 8)] }];",
        );
    assert_eq!(answers.matches("src/other.rs").count(), 3, "{answers}");
    let (_dir, root, _opened, execution) = repository_fixture(&files, &answers, (&[".rs"], "rust"));
    for operation in ["callers", "references"] {
        let row = run_once(
            &root,
            &execution,
            serde_json::json!({
                "operation": operation, "path": root.join("src/context.rs").to_string_lossy(),
                "symbolName": "deadline", "line": 4, "workspaceRoot": root.to_string_lossy()
            }),
        );
        let files = listed_sites(&row)
            .into_iter()
            .map(|(file, _, through)| (file, through.is_some()))
            .collect::<Vec<_>>();
        assert!(
            files.contains(&("use_it.rs".into(), false)),
            "{operation}: {row}"
        );
        assert!(
            files.contains(&("cancel.rs".into(), true)),
            "{operation}: {row}"
        );
        assert!(
            !files.iter().any(|(file, _)| file == "other.rs"),
            "{operation}: the other type's call: {row}"
        );
        assert!(row.get("isPartial").is_none(), "{operation}: {row}");
    }
}
