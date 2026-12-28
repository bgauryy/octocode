use super::*;

#[test]
fn scripts_link_only_literal_same_language_loads() {
    for (ext, caller, definition, other) in [
        (
            "sh",
            "source ./dep.sh\nentry() { leaf; }\n",
            "leaf() { echo 1; }\n",
            "other() { leaf; }\n",
        ),
        (
            "bash",
            ". ./dep.bash\nentry() { leaf; }\n",
            "leaf() { echo 1; }\n",
            "other() { leaf; }\n",
        ),
        (
            "ps1",
            ". './dep.ps1'\nfunction entry { leaf }\n",
            "function leaf { return 1 }\n",
            "function other { leaf }\n",
        ),
        (
            "php",
            "<?php require_once './dep.php';\nfunction entry() { return leaf(); }\n",
            "<?php function leaf() { return 1; }\n",
            "<?php function other() { return leaf(); }\n",
        ),
    ] {
        let src = format!("entry.{ext}");
        let dep = format!("dep.{ext}");
        let other_file = format!("other.{ext}");
        let temp = fixture(&[
            (&src, caller),
            (&dep, definition),
            (&format!("decoy/{dep}"), definition),
            (&other_file, other),
        ]);
        let root = ingested(&temp);
        assert_eq!(
            files(&ask(root, "dependents", Some(&dep))),
            [src.as_str()],
            "{ext}"
        );
        assert_eq!(
            call_edges(root, &format!("{src}#entry")),
            [edge(&format!("{dep}#leaf"), "import-glob", "medium")],
            "{ext}",
        );
        assert!(
            call_edges(root, &format!("{other_file}#other")).is_empty(),
            "{ext}"
        );
    }
}

#[test]
fn kotlin_imports_bind_a_qualified_export_independently_of_path() {
    let temp = fixture(&[
        (
            "main.kt",
            "package app\nimport widgets.leaf as action\nfun entry() = action()\n",
        ),
        ("src/Widgets.kt", "package widgets\nfun leaf() = 1\n"),
        ("widgets/leaf.kt", "package decoy\nfun leaf() = 2\n"),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        files(&ask(root, "dependents", Some("src/Widgets.kt"))),
        ["main.kt"]
    );
    assert_eq!(
        call_edges(root, "main.kt#entry"),
        [edge("src/Widgets.kt#leaf", "import", "high")],
    );
}

#[test]
fn kotlin_does_not_guess_between_competing_package_exports() {
    let temp = fixture(&[
        (
            "main.kt",
            "package app\nimport widgets.leaf\nfun entry() = leaf()\n",
        ),
        ("a/Widgets.kt", "package widgets\nfun leaf() = 1\n"),
        ("b/Widgets.kt", "package widgets\nfun leaf() = 2\n"),
    ]);
    let root = ingested(&temp);
    assert_eq!(unresolved_internal(root), 1);
    assert!(call_edges(root, "main.kt#entry").is_empty());
}

#[test]
fn scripts_never_guess_cross_language_or_escaped_paths() {
    let temp = fixture(&[
        (
            "main.sh",
            "source ./dep.php\nsource ../dep.sh\nentry() { leaf; }\n",
        ),
        ("dep.php", "<?php function leaf() { return 1; }\n"),
        ("dep.sh", "leaf() { echo 1; }\n"),
    ]);
    let root = ingested(&temp);
    for file in ["dep.php", "dep.sh"] {
        assert!(files(&ask(root, "dependents", Some(file))).is_empty());
    }
    assert!(call_edges(root, "main.sh#entry").is_empty());
}
