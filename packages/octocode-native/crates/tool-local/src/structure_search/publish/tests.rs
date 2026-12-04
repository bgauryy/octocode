use super::*;
use serde_json::{Value, json};

/// Each row path a listing row names: a string entry and a group's entries
/// joined to `base` (its `dir` between), fields dropped. `base` is the path
/// the entries are named from; `.` names them as they are.
fn row_paths(data: &Value, base: &str) -> Vec<String> {
    let join = |dir: &str, name: &str| {
        let name = octocode_runtime_base::response::groups::entry_name(name);
        match dir {
            "" | "." => name.to_owned(),
            dir => format!("{dir}/{name}"),
        }
    };
    data["files"]
        .as_array()
        .expect("files")
        .iter()
        .flat_map(|item| match item {
            Value::String(entry) => vec![join(base, entry)],
            group => {
                let dir = join(base, group["dir"].as_str().expect("dir"));
                group["files"]
                    .as_array()
                    .expect("entries")
                    .iter()
                    .map(|entry| join(&dir, entry.as_str().expect("entry")))
                    .collect()
            }
        })
        .collect()
}

/// Named from `path`, a listing rebuilds exactly the row paths it named
/// before, in the same order: its own entries and each directory's lone entry
/// are strings, a directory with several entries stays a group named from
/// `path`, and no entry repeats the listed path.
#[test]
fn entries_named_from_path_rebuild_every_row_path() {
    for prefix in [".", "pkg/crates"] {
        let at = |dir: &str| {
            if prefix == "." {
                dir.to_owned()
            } else if dir.is_empty() {
                prefix.to_owned()
            } else {
                format!("{prefix}/{dir}")
            }
        };
        let tool_row = json!({
            "path": prefix,
            "files": [
                {"dir": at(""), "files": ["cli/", "io/", "README.md (10)"]},
                {"dir": at("cli"), "files": ["Cargo.toml (40)", "src/"]},
                {"dir": at("cli/src"), "files": ["main.rs (99)"]},
                {"dir": at("io/src"), "files": ["lib.rs", "read.rs"]},
            ],
        });
        let before = row_paths(&tool_row, ".");
        let mut named = tool_row.clone();
        named_from_path(&mut named);
        assert_eq!(row_paths(&named, prefix), before, "{named}");
        assert_eq!(
            named["files"],
            json!([
                "cli/",
                "io/",
                "README.md (10)",
                {"dir": "cli", "files": ["Cargo.toml (40)", "src/"]},
                "cli/src/main.rs (99)",
                {"dir": "io/src", "files": ["lib.rs", "read.rs"]},
            ]),
            "{prefix}"
        );
        if prefix != "." {
            assert!(!named["files"].to_string().contains(prefix), "{named}");
        }
        // A ranked listing's flat entries name their row paths.
        let mut flat = json!({
            "path": prefix,
            "files": [format!("{}/b.rs (9)", at("a")), at("z.rs (1)")],
        });
        let before = row_paths(&flat, ".");
        named_from_path(&mut flat);
        assert_eq!(flat["files"], json!(["a/b.rs (9)", "z.rs (1)"]), "{prefix}");
        assert_eq!(row_paths(&flat, prefix), before);
    }
}

/// Outside the workspace the row names its paths from its tree's `root`; a
/// `path` kept as the request spelled it (an absolute echo) names the same
/// directory, so the entries are named from it all the same.
#[test]
fn a_listing_outside_the_workspace_names_its_entries_from_path() {
    for path in ["/clones/repo/sub", "sub"] {
        let mut row = json!({
            "root": "/clones/repo",
            "path": path,
            "files": [
                {"dir": "sub", "files": ["a.rs", "b/"]},
                {"dir": "sub/b", "files": ["c.rs"]},
                "sub/d.rs (4)",
            ],
        });
        named_from_path(&mut row);
        assert_eq!(row["path"], path);
        assert_eq!(
            row["files"],
            json!(["a.rs", "b/", "b/c.rs", "d.rs (4)"]),
            "{path}"
        );
    }
}
