//! Which top-level names a module exports: Python `__all__`, Scala access.

use super::*;

/// `(name, exported)` of every declaration, in source order.
fn exported(source: &str, path: &str) -> Vec<(String, bool)> {
    facts_json(source, path)["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .map(|d| {
            (
                d["name"].as_str().expect("name").to_owned(),
                d["exported"].as_bool().expect("exported"),
            )
        })
        .collect()
}

fn is_exported(source: &str, path: &str, name: &str) -> bool {
    exported(source, path)
        .into_iter()
        .find(|(declared, _)| declared == name)
        .unwrap_or_else(|| panic!("declaration {name}"))
        .1
}

#[test]
fn python_dunder_all_decides_the_exported_names() {
    let source =
        "__all__ = ['_hid', 'shown']\n\ndef _hid(): pass\ndef shown(): pass\ndef extra(): pass\n";
    assert!(is_exported(source, "m.py", "_hid"), "listed, underscore");
    assert!(is_exported(source, "m.py", "shown"));
    assert!(!is_exported(source, "m.py", "extra"), "unlisted");
}

#[test]
fn python_dunder_all_accepts_tuples_and_augmented_assignment() {
    let source =
        "__all__ = (\"a\",)\n__all__ += ['_b']\n\ndef a(): pass\ndef _b(): pass\ndef c(): pass\n";
    assert!(is_exported(source, "m.py", "a"));
    assert!(is_exported(source, "m.py", "_b"));
    assert!(!is_exported(source, "m.py", "c"));
}

#[test]
fn python_without_dunder_all_keeps_the_underscore_convention() {
    let source = "def _hid(): pass\ndef extra(): pass\n";
    assert!(!is_exported(source, "m.py", "_hid"));
    assert!(is_exported(source, "m.py", "extra"));
}

#[test]
fn python_dunder_all_does_not_export_members() {
    let source = "__all__ = ['K', 'm']\n\nclass K:\n    def m(self): pass\n";
    assert!(is_exported(source, "m.py", "K"));
    assert!(!is_exported(source, "m.py", "m"));
}

#[cfg(feature = "tree-sitter-scala")]
#[test]
fn scala_public_members_of_objects_and_classes_are_exported() {
    let source = "object Util {\n  def greet(n: Int) = n\n  private def hid = 1\n  private[pkg] def scoped = 2\n  protected def prot = 3\n}\nclass C { def m = 1; private val v = 2 }\nprivate class P\ntrait T\n";
    let want = [
        ("Util", true),
        ("greet", true),
        ("hid", false),
        ("scoped", false),
        ("prot", false),
        ("C", true),
        ("m", true),
        ("v", false),
        ("P", false),
        ("T", true),
    ];
    for (name, expected) in want {
        assert_eq!(is_exported(source, "a.scala", name), expected, "{name}");
    }
}

#[cfg(feature = "tree-sitter-scala")]
#[test]
fn scala_members_of_private_objects_and_classes_are_not_exported() {
    let source = "private object Hidden {\n  def inside = 1\n}\nprivate class P { def m = 1 }\nprivate[pkg] object Scoped { def s = 1 }\nobject Open { def shown = 1 }\n";
    let want = [
        ("Hidden", false),
        ("inside", false),
        ("P", false),
        ("m", false),
        ("Scoped", false),
        ("s", false),
        ("Open", true),
        ("shown", true),
    ];
    for (name, expected) in want {
        assert_eq!(is_exported(source, "a.scala", name), expected, "{name}");
    }
}
