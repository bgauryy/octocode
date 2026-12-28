use super::*;

fn site(path: &str, text: &str, line: usize) -> bool {
    is_import_site(path, &Source::new(text.to_owned()), line)
}

#[test]
fn rust_use_items_are_import_sites_and_declarations_are_not() {
    let text = "pub use repository::{FailedRepository, RepoFacts, Other};\n\nstruct RepoFacts {\n    a: u8,\n}\npub(crate) use x::y;\nuse a::{\n    One,\n    Two as Three,\n};\nfn Two() {}\n";
    assert!(site("a.rs", text, 1));
    assert!(!site("a.rs", text, 3));
    assert!(!site("a.rs", text, 4));
    assert!(site("a.rs", text, 6));
    assert!(site("a.rs", text, 8));
    assert!(site("a.rs", text, 9));
    assert!(!site("a.rs", text, 11));
}

#[test]
fn script_and_python_imports_are_import_sites() {
    assert!(site(
        "a.ts",
        "export { A } from './a';\nexport const B = 1;\n",
        1
    ));
    assert!(!site(
        "a.ts",
        "export { A } from './a';\nexport const B = 1;\n",
        2
    ));
    assert!(site("a.js", "import { A } from 'a';\n", 1));
    assert!(site("a.py", "from a import B\nclass C: pass\n", 1));
    assert!(!site("a.py", "from a import B\nclass C: pass\n", 2));
    assert!(!site("a.go", "import \"x\"\n", 1));
}

#[test]
fn the_warning_names_each_import_row_and_is_absent_without_one() {
    assert_eq!(warning(&[]), None);
    let text = warning(&["/w/a.rs:41".into(), "/w/b.rs:2".into()]).expect("warning");
    assert!(
        text.contains("/w/a.rs:41") && text.contains("/w/b.rs:2"),
        "{text}"
    );
}

/// The warning names each import row as the listed rows do: relative to the
/// workspace, never the host's absolute path.
#[tokio::test(flavor = "current_thread")]
async fn import_rows_are_named_relative_to_the_workspace() {
    use octocode_runtime_base::test_support::{Fixture, workspace_policy};
    let root = Fixture::new();
    let file = root.write("src/a.rs", "pub use x::y;\n");
    let paths = workspace_policy(&root.0);
    let rows = vec![serde_json::json!({"path": file.to_string_lossy(), "line": 1})];
    let found = import_rows(&mut SourceCache::new(&paths), &rows).await;
    assert_eq!(found, ["src/a.rs:1"]);
    let text = warning(&found).expect("warning");
    assert!(text.contains("src/a.rs:1"), "{text}");
    assert!(
        !text.contains(&root.0.to_string_lossy().into_owned()),
        "no absolute path: {text}"
    );
}
