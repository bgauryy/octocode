use super::*;
use serde_json::{Value, json};

/// Each row path a listing row names: a string entry as it is, a group's
/// entries joined to its `dir` (the root's, `.` or empty, adds nothing),
/// fields dropped.
fn row_paths(data: &Value) -> Vec<String> {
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
            Value::String(entry) => vec![join("", entry)],
            // A tool row's `{dir, files}` group, or a published folder
            // group `{"<folder>/": [names]}`: entry path = folder + name.
            Value::Object(group) if group.contains_key("dir") => {
                let dir = group["dir"].as_str().expect("dir");
                group["files"]
                    .as_array()
                    .expect("entries")
                    .iter()
                    .map(|entry| join(dir, entry.as_str().expect("entry")))
                    .collect()
            }
            Value::Object(group) => {
                let [(folder, entries)] = group.iter().collect::<Vec<_>>()[..] else {
                    panic!("one folder per group: {item}");
                };
                assert!(folder.ends_with('/'), "{folder}");
                entries
                    .as_array()
                    .expect("entries")
                    .iter()
                    .map(|entry| {
                        let name = octocode_runtime_base::response::groups::entry_name(
                            entry.as_str().expect("entry"),
                        );
                        format!("{folder}{name}")
                    })
                    .collect()
            }
            other => panic!("an entry or a group: {other}"),
        })
        .collect()
}

/// A published listing names the row paths the tool listed, in the same
/// order, each without the listed `path`: the root's own entries and each
/// directory's lone entry are strings, a directory with several entries is
/// one folder group keyed by its row path and `/` (entry path = folder +
/// name), and the row states no `path` of its own (no entry is named from
/// it).
#[test]
fn every_entry_is_a_row_path() {
    for prefix in [".", "pkg/crates"] {
        let at = |dir: &str| match (prefix, dir) {
            (".", dir) => dir.to_owned(),
            (prefix, "") => prefix.to_owned(),
            (prefix, dir) => format!("{prefix}/{dir}"),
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
        let before = row_paths(&tool_row);
        let mut named = tool_row.clone();
        named_rows(&mut named);
        assert_eq!(row_paths(&named), before, "{named}");
        let folder = |dir: &str| format!("{}/", at(dir));
        let root_entries = if prefix == "." {
            vec![json!("cli/"), json!("io/"), json!("README.md (10)")]
        } else {
            vec![json!({folder(""): ["cli/", "io/", "README.md (10)"]})]
        };
        let mut expected = root_entries;
        expected.extend([
            json!({folder("cli"): ["Cargo.toml (40)", "src/"]}),
            json!(format!("{}/main.rs (99)", at("cli/src"))),
            json!({folder("io/src"): ["lib.rs", "read.rs"]}),
        ]);
        assert_eq!(named["files"], json!(expected), "{prefix}");
        assert!(named.get("path").is_none(), "{named}");
        // A ranked listing's flat entries are their row paths already.
        let mut flat = json!({
            "path": prefix,
            "files": [format!("{}/b.rs (9)", at("a")), at("z.rs (1)")],
        });
        let before = flat["files"].clone();
        named_rows(&mut flat);
        assert_eq!(flat["files"], before, "{prefix}");
        assert!(flat.get("path").is_none(), "{flat}");
    }
}

/// Outside the workspace the row names its paths from its tree's `root`
/// (`response::paths::shown_paths`), entries included; the `path` kept as
/// the request spelled it does not rename them.
#[test]
fn a_listing_outside_the_workspace_keeps_its_row_paths() {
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
        named_rows(&mut row);
        assert!(row.get("path").is_none(), "{row}");
        assert_eq!(row["root"], "/clones/repo");
        assert_eq!(
            row["files"],
            json!([{"sub/": ["a.rs", "b/"]}, "sub/b/c.rs", "sub/d.rs (4)"]),
            "{path}"
        );
    }
}

/// A fresh reply as the response publishes it: its paths shown as row paths,
/// its entries named ([`named_rows`]), and the members that only repeat
/// `asked` dropped (the first page of a fresh request).
fn fresh_reply(
    root: &std::path::Path,
    asked: &Value,
) -> (Value, octocode_runtime_base::policy::path::PathPolicy) {
    let (paths, security) = octocode_runtime_base::test_support::simple_policy(root);
    let row = octocode_runtime_base::test_support::opened(
        octocode_runtime_base::id::ToolId::StructureSearch,
        asked,
    );
    let query: octocode_tools_shared::structure_rows::ListingRow =
        serde_json::from_value(row.clone()).expect("typed row");
    let mut data = super::super::execute_structure(
        &query,
        &paths,
        &security,
        &octocode_runtime_base::execution::cancel::NeverCancel,
        None,
    )
    .expect("listing");
    octocode_runtime_base::response::paths::shown_paths(false, &mut data, &paths, &row);
    named_rows(&mut data);
    let data = octocode_runtime_base::response::pages::without_echoes(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &data,
        &row,
    )
    .unwrap_or(data);
    (data, paths)
}

/// Every entry of a fresh reply names an existing file or directory as it
/// stands (a group's entry joined to its `dir`), whatever directory was
/// listed: a copied entry opens with no other path.
#[test]
fn every_entry_of_a_fresh_reply_opens_as_written() {
    let root = octocode_runtime_base::test_support::Fixture::new();
    root.write("pkg/contract/tool_types.rs", "x");
    root.write("pkg/contract/schema.json", "{}");
    root.write("pkg/src/lib.rs", "y");
    root.write("top.md", "z");
    for asked in [
        json!({"operation": "tree", "path": "pkg", "maxDepth": 3}),
        json!({"operation": "tree", "path": ".", "maxDepth": 3}),
        json!({"operation": "files", "path": "pkg", "sort": {"by": "bytes"}}),
        json!({"operation": "files", "path": "pkg/contract"}),
    ] {
        let (reply, _) = fresh_reply(&root.0, &asked);
        let entries = row_paths(&reply);
        assert!(!entries.is_empty(), "{reply}");
        for entry in entries {
            assert!(
                root.0.join(entry.trim_end_matches('/')).exists(),
                "{entry} from {asked}: {reply}"
            );
        }
    }
}

/// Skipped paths are row paths, as entries are: each names an existing
/// directory or file as written.
#[test]
fn skipped_paths_are_row_paths() {
    let mut row = json!({
        "path": "pkg",
        "files": ["pkg/a.rs"],
        "skippedPaths": {"entries": [
            {"cause": "hidden", "path": "pkg/.cache"},
            {"cause": "ignored", "count": 2, "path": "pkg"},
        ]},
    });
    let before = row.clone();
    named_rows(&mut row);
    assert_eq!(row["files"], before["files"]);
    assert_eq!(row["skippedPaths"], before["skippedPaths"]);

    let root = octocode_runtime_base::test_support::Fixture::new();
    root.write("pkg/.cache/blob", "x");
    root.write("pkg/node_modules/dep/index.js", "x");
    root.write("pkg/src/lib.rs", "y");
    let asked = json!({"operation": "tree", "path": "pkg", "maxDepth": 2});
    let (reply, _) = fresh_reply(&root.0, &asked);
    let skipped = reply["skippedPaths"]["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("skipped: {reply}"));
    assert!(!skipped.is_empty(), "{reply}");
    for entry in skipped {
        let path = entry["path"].as_str().expect("path");
        assert!(root.0.join(path).exists(), "{path}: {reply}");
    }
}
