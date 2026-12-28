use super::*;

#[test]
fn a_file_name_or_a_line_above_the_package_clause_constrains_a_file() {
    let dir = tempfile::tempdir().expect("dir");
    let held = |name: &str, content: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, content).expect("file");
        constrained(&path)
    };
    for name in ["a_windows.go", "a_linux_arm64.go", "a_b_js_test.go"] {
        assert!(held(name, "package a\n"), "{name}");
    }
    for constraint in ["//go:build !linux\n", "// +build tools\n", "//+build cgo\n"] {
        let content = format!("// License.\n\n{constraint}\npackage a\n");
        assert!(held("a.go", &content), "{constraint}");
    }
    for name in ["linux.go", "a_test.go", "a_windows_impl.go"] {
        assert!(!held(name, "// go:build notes\n\npackage a\n"), "{name}");
    }
    assert!(!held(
        "late.go",
        "package a\n\n//go:build linux\nfunc f() {}\n"
    ));
}
