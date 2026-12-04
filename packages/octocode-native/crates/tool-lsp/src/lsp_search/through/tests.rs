//! What the declarations parse says a member dispatches through, across
//! languages: an interface or trait member, or one declared abstract.

use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::test_support::temp_workspace;

/// The member at zero-based `line` of `name` holding `text`, as
/// `(name, kind, dispatched)`.
fn member(name: &str, text: &str, line: u32) -> Option<(String, String, bool)> {
    let (_dir, root, paths) = temp_workspace();
    let path = root.join(name);
    std::fs::write(&path, text).expect("source");
    let path = canonical(&path.to_string_lossy());
    let mut sources = SourceCache::new(&paths);
    tokio::runtime::Runtime::new()
        .expect("rt")
        .block_on(Parses::default().member_at(&mut sources, &NeverCancel, &Place { path, line }))
        .expect("not cancelled")
        .map(|member| (member.name, member.kind, member.dispatched))
}

#[test]
fn an_interface_or_abstract_member_dispatches_and_a_concrete_method_does_not() {
    let go = "package tsdb\n\ntype Appendable interface {\n\tAppender() int\n}\n\ntype Head struct{}\n\nfunc (h *Head) Appender() int { return 1 }\n";
    assert_eq!(
        member("a.go", go, 3),
        Some(("Appender".into(), "method".into(), true))
    );
    assert_eq!(
        member("a.go", go, 8),
        Some(("Appender".into(), "method".into(), false))
    );
    let ts = "interface Port {\n  read(): string;\n}\nabstract class Base {\n  abstract run(): void;\n}\nclass Impl extends Base implements Port {\n  read() { return ''; }\n  run() {}\n}\n";
    for (line, dispatched) in [(1, true), (4, true), (7, false), (8, false)] {
        let found = member("a.ts", ts, line).unwrap_or_else(|| panic!("a.ts:{line}"));
        assert_eq!(found.1, "method", "a.ts:{line}");
        assert_eq!(found.2, dispatched, "a.ts:{line}");
    }
    let rust = "trait Store {\n    fn put(&self);\n}\nstruct Mem;\nimpl Store for Mem {\n    fn put(&self) {}\n}\n";
    assert_eq!(member("a.rs", rust, 1).map(|found| found.2), Some(true));
    assert_eq!(member("a.rs", rust, 5).map(|found| found.2), Some(false));
}
