//! One path rule for every local reply: every path a row states is accepted
//! unchanged by the local tools' `path`. A row's `path`, `dir` and
//! `workspaceRoot`, a listing's entry, a `{dir, files}` group's entry
//! (`dir` + "/" + name) and a folder group's entry (`{"<folder>/": [names]}`:
//! folder + name, the one join a listing asks for) each name a file that
//! localFetch reads, or a directory that structureSearch lists, as written:
//! whatever tool and view stated it, whichever directory the call listed.
//! Outside the workspace each is named from the row's `root`.

use super::lsp_rows::{fake_server, node_available};
use crate::support::{Workspace, run};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// A workspace with nested directories, a file at its root and files two
/// levels down, so a listing of a subdirectory names entries below it.
fn fixture() -> Workspace {
    let workspace = Workspace::new();
    workspace.write("README.md", "# Fixture\n\nalpha and beta\n");
    workspace.write(
        "src/core/lib.rs",
        "pub fn alpha() -> u32 {\n    beta()\n}\n\npub fn beta() -> u32 {\n    1\n}\n",
    );
    workspace.write(
        "src/core/util.rs",
        "pub fn gamma() -> u32 {\n    beta()\n}\n",
    );
    workspace.write("src/main.rs", "fn main() {\n    let _ = beta();\n}\n");
    workspace.write("docs/guide/intro.md", "# Intro\n\nbeta here\n");
    // A file in every listed directory without the term, for filesWithout.
    workspace.write("src/core/none.rs", "pub fn delta() {}\n");
    workspace.write("src/none.rs", "pub fn epsilon() {}\n");
    workspace
}

/// The name a listing entry spells (`<name>[/][ (<fields>)]`), without the
/// `/` that marks a directory.
fn entry_path(entry: &str) -> &str {
    octocode_runtime_base::response::groups::entry_name(entry).trim_end_matches('/')
}

/// Every path `value` (a row's data) states: its path fields, each listing
/// entry, and each group entry joined to its `dir`. Calls (`next`,
/// `related`) are requests, not stated paths.
fn stated(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            if fields.get("tool").is_some_and(Value::is_string) && fields.get("input").is_some() {
                return;
            }
            let dir = fields.get("dir").and_then(Value::as_str);
            for (key, child) in fields {
                match (key.as_str(), child) {
                    ("next" | "related" | "hints" | "warnings", _) => {}
                    ("path" | "workspaceRoot" | "dir", Value::String(path)) => {
                        out.insert(path.clone());
                    }
                    ("files", Value::Array(entries)) => {
                        for entry in entries {
                            if let Some((folder, names)) = folder_group(entry) {
                                // An entry is its name, or `{name, …}` with
                                // the fields a view states beside it.
                                fn named(entry: &Value) -> Option<&str> {
                                    entry.as_str().or_else(|| entry.get("name")?.as_str())
                                }
                                for name in names.iter().filter_map(named) {
                                    out.insert(format!("{folder}{}", entry_path(name)));
                                }
                                continue;
                            }
                            match (entry, dir) {
                                (Value::String(name), Some(dir)) => {
                                    out.insert(format!("{dir}/{}", entry_path(name)));
                                }
                                (Value::String(name), None) => {
                                    out.insert(entry_path(name).to_owned());
                                }
                                (Value::Object(row), Some(dir)) if row.contains_key("name") => {
                                    let name = row["name"].as_str().expect("entry name");
                                    out.insert(format!("{dir}/{}", entry_path(name)));
                                }
                                (row, _) => stated(row, out),
                            }
                        }
                    }
                    (_, child) => stated(child, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| stated(item, out)),
        _ => {}
    }
}

/// A folder group's key (its folder and `/`) and its entries: an object of
/// one member whose key ends in `/`.
fn folder_group(entry: &Value) -> Option<(&str, &Vec<Value>)> {
    let fields = entry.as_object()?;
    let (folder, names) = fields.iter().next()?;
    (fields.len() == 1 && folder.ends_with('/'))
        .then(|| names.as_array().map(|names| (folder.as_str(), names)))
        .flatten()
}

/// The calls whose rows state paths: every local tool and view, from the
/// workspace root, a subdirectory and a nested one. A localFetch row states
/// only the path it was asked (dropped as an echo of the request).
fn calls() -> Vec<(&'static str, Value)> {
    let mut calls = Vec::new();
    for path in [".", "src", "src/core"] {
        calls.push((
            "localSearch",
            json!({"path": path, "matchString": ["beta"]}),
        ));
        for view in [
            "files",
            "filesWithout",
            "countLines",
            "countMatches",
            "relevance",
            "matchOnly",
        ] {
            calls.push((
                "localSearch",
                json!({"path": path, "matchString": ["beta"], "view": view}),
            ));
        }
        calls.push((
            "localSearch",
            json!({"path": path, "matchString": ["beta"], "contextLines": {"before": 1, "after": 1}}),
        ));
        calls.push((
            "structureSearch",
            json!({"operation": "tree", "path": path, "maxDepth": 3}),
        ));
        calls.push((
            "structureSearch",
            json!({"operation": "files", "path": path}),
        ));
        calls.push((
            "structureSearch",
            json!({"operation": "files", "path": path, "view": "details"}),
        ));
        calls.push((
            "structureSearch",
            json!({"operation": "files", "path": path, "sort": {"by": "bytes"}}),
        ));
        calls.push((
            "astSearch",
            json!({"operation": "match", "path": path, "rule": {"pattern": "beta()"}}),
        ));
        for view in ["files", "countMatches"] {
            calls.push((
                "astSearch",
                json!({"operation": "match", "path": path, "rule": {"pattern": "beta()"}, "view": view}),
            ));
        }
        calls.push(("astSearch", json!({"operation": "symbols", "path": path})));
    }
    calls
}

/// `path`, stated by `tool`, as every local tool takes it: a file reads, a
/// directory lists. Returns what failed: a stated path that names nothing
/// (a path the policy withholds, such as a skipped one, is refused, not
/// missing).
async fn accepted(
    runtime: &octocode_native::runtime::ToolRuntime,
    workspace: &Workspace,
    tool: &str,
    query: &Value,
    path: &str,
) -> Option<String> {
    let on_disk = workspace.workspace.join(path);
    let (reader, input) = if on_disk.is_dir() {
        (
            "structureSearch",
            json!({"operation": "tree", "path": path}),
        )
    } else {
        (
            "localFetch",
            json!({"path": path, "ranges": [{"startLine": 1, "endLine": 1}]}),
        )
    };
    let row = run(runtime, reader, input).await;
    (row.data()["errorCode"] == "notFound" || !on_disk.exists()).then(|| {
        format!(
            "{tool} {query} stated `{path}`; {reader} answered {}",
            row.data()
        )
    })
}

#[tokio::test]
async fn every_path_a_local_row_states_is_accepted_unchanged() {
    let workspace = fixture();
    let runtime = workspace.runtime(&[]);
    octocode_engine::stamp::settle_written_so_far();
    let mut failures = Vec::new();
    let mut checked = 0;
    for (tool, query) in calls() {
        let row = run(&runtime, tool, query.clone()).await;
        assert_ne!(row.status(), "error", "{tool} {query}: {}", row.data());
        let mut paths = BTreeSet::new();
        stated(row.data(), &mut paths);
        assert!(
            !paths.is_empty(),
            "{tool} {query} states no path: {}",
            row.data()
        );
        for path in paths {
            checked += 1;
            failures.extend(accepted(&runtime, &workspace, tool, &query, &path).await);
        }
    }
    runtime.close().await;
    assert!(checked > 100, "{checked} stated paths");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// lspSearch rows, content and the files view: each file and directory its
/// rows name is accepted unchanged, as the other local tools' are.
#[tokio::test]
async fn every_path_an_lsp_row_states_is_accepted_unchanged() {
    if !node_available() {
        return;
    }
    let workspace = fixture();
    workspace.write("Cargo.toml", "[package]\nname = \"fixture\"\n");
    fake_server(
        &workspace,
        &workspace.workspace,
        (".rs", "rust"),
        &[
            ("src/core/lib.rs", 4, 7),
            ("src/core/lib.rs", 1, 4),
            ("src/core/util.rs", 1, 4),
            ("src/main.rs", 1, 12),
        ],
        ("src/core/lib.rs", 4, 7),
    );
    let runtime = workspace.runtime(&[]);
    octocode_engine::stamp::settle_written_so_far();
    let mut failures = Vec::new();
    for view in ["content", "files"] {
        let query = json!({"operation": "references", "path": "src/core/lib.rs",
            "symbolName": "beta", "line": 5, "view": view});
        let row = run(&runtime, "lspSearch", query.clone()).await;
        assert_ne!(row.status(), "error", "{query}: {}", row.data());
        let mut paths = BTreeSet::new();
        stated(row.data(), &mut paths);
        assert!(paths.len() > 2, "{query}: {}", row.data());
        for path in paths {
            failures.extend(accepted(&runtime, &workspace, "lspSearch", &query, &path).await);
        }
    }
    runtime.close().await;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A relative path that names nothing says what it was resolved against (the
/// workspace root, never an absolute path), so a path copied from another
/// base (a listed directory, a row's `root`) is seen as such.
#[tokio::test]
async fn a_missing_relative_path_names_the_base_it_was_resolved_against() {
    let workspace = fixture();
    let runtime = workspace.runtime(&[]);
    octocode_engine::stamp::settle_written_so_far();
    let absolute = workspace.workspace.to_string_lossy().into_owned();
    for (tool, query) in [
        ("localFetch", json!({"path": "core/lib.rs"})),
        (
            "localSearch",
            json!({"path": "core", "matchString": ["beta"]}),
        ),
        (
            "structureSearch",
            json!({"operation": "tree", "path": "core"}),
        ),
        ("astSearch", json!({"operation": "symbols", "path": "core"})),
    ] {
        let row = run(&runtime, tool, query.clone()).await;
        assert_eq!(row.status(), "error", "{tool} {query}: {}", row.data());
        assert_eq!(
            row.data()["errorCode"],
            "notFound",
            "{tool}: {}",
            row.data()
        );
        let error = row.data()["error"].as_str().expect("error text");
        assert!(
            error.contains("(resolved against the workspace root)"),
            "{tool} {query}: {error}"
        );
        assert!(!error.contains(&absolute), "{tool} {query}: {error}");
    }
    runtime.close().await;
}

/// A note that names a file (the one project a directory search loaded)
/// names it as rows do, from the workspace, not from that project's root.
#[tokio::test]
async fn an_lsp_note_names_a_file_as_rows_do() {
    if !node_available() {
        return;
    }
    let workspace = Workspace::new();
    workspace.write("crate/Cargo.toml", "[package]\nname = \"c\"\n");
    workspace.write("crate/src/lib.rs", "pub fn beta() -> u32 {\n    1\n}\n");
    fake_server(
        &workspace,
        &workspace.workspace,
        (".rs", "rust"),
        &[("crate/src/lib.rs", 0, 7)],
        ("crate/src/lib.rs", 0, 7),
    );
    let runtime = workspace.runtime(&[]);
    octocode_engine::stamp::settle_written_so_far();
    let query = json!({"operation": "workspaceSymbol", "symbolName": "beta", "path": "crate"});
    let row = run(&runtime, "lspSearch", query.clone()).await;
    runtime.close().await;
    let text = row.outcome.structured_content.to_string();
    let at = text
        .find("the one project that holds ")
        .unwrap_or_else(|| panic!("{query}: the note names the project's file: {text}"));
    let named = &text[at + "the one project that holds ".len()..];
    assert!(named.starts_with("crate/src/lib.rs"), "{query}: {text}");
}

/// Outside the workspace every local tool and view (`localSearch`,
/// `structureSearch`, `astSearch`, `lspSearch`) names every path from its
/// row's `root`: each stated path, a folder group's folder + name included,
/// joined to that root names an existing file or directory and is accepted by
/// `localFetch` or `structureSearch`, from the tree's top, a subdirectory and
/// a nested one.
#[tokio::test]
async fn every_listed_entry_outside_the_workspace_is_its_folder_and_name_from_the_root() {
    let workspace = fixture();
    let outside = fixture();
    outside.write("Cargo.toml", "[package]\nname = \"outside\"\n");
    if node_available() {
        fake_server(
            &workspace,
            &outside.workspace,
            (".rs", "rust"),
            &[
                ("src/core/lib.rs", 4, 7),
                ("src/core/lib.rs", 1, 4),
                ("src/core/util.rs", 1, 4),
                ("src/main.rs", 1, 12),
            ],
            ("src/core/lib.rs", 4, 7),
        );
    }
    let runtime = workspace.runtime(&[(
        "ALLOWED_PATHS",
        format!(
            "{},{}",
            workspace.workspace.to_string_lossy(),
            outside.workspace.to_string_lossy()
        ),
    )]);
    octocode_engine::stamp::settle_written_so_far();
    let mut outside_calls = calls()
        .into_iter()
        .map(|(tool, mut query)| {
            let sub = match query["path"].as_str().unwrap_or(".") {
                "." => "",
                other => other,
            };
            query["path"] = json!(outside.workspace.join(sub));
            (tool, query)
        })
        .collect::<Vec<_>>();
    if node_available() {
        let lib = outside.workspace.join("src/core/lib.rs");
        for view in ["content", "files"] {
            outside_calls.push((
                "lspSearch",
                json!({
                    "operation": "references",
                    "path": lib,
                    "symbolName": "beta",
                    "line": 5,
                    "view": view
                }),
            ));
        }
    }
    let mut failures = Vec::new();
    let mut checked = 0;
    for (tool, query) in outside_calls {
        let row = run(&runtime, tool, query.clone()).await;
        assert_ne!(row.status(), "error", "{tool} {query}: {}", row.data());
        let root = row.data()["root"].as_str().unwrap_or_else(|| {
            panic!(
                "{tool} {query}: a row outside names its root: {}",
                row.data()
            )
        });
        let mut paths = BTreeSet::new();
        stated(row.data(), &mut paths);
        assert!(!paths.is_empty(), "{tool} {query}: {}", row.data());
        for path in paths {
            checked += 1;
            assert!(
                !std::path::Path::new(&path).is_absolute(),
                "{tool} {query} stated absolute `{path}` beside `{root}`: {}",
                row.data()
            );
            let joined = std::path::Path::new(root)
                .join(&path)
                .to_string_lossy()
                .into_owned();
            failures.extend(accepted(&runtime, &outside, tool, &query, &joined).await);
        }
    }
    runtime.close().await;
    assert!(checked > 100, "{checked} stated paths");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
