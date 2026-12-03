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
