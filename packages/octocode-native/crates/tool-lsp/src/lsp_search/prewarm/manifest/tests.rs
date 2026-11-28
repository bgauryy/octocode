use super::*;
use octocode_test_support::json_fixture;
use serde_json::json;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write");
}

/// A workspace whose `.rs`, `.ts`, `.py` and `.zig` files map to configured
/// servers; `.zig` is a language with no built-in route, rooted by its
/// entry's `rootMarkers`. The manifests that start the first three are
/// the built-in project markers.
fn fixture() -> (tempfile::TempDir, PathBuf, LspExecutionConfig) {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("canonical");
    write(
        &root.join("lsp-servers.json"),
        &json_fixture(
            r#"{
                "languageServers": {
                    ".rs": {"command": "fake-rs", "args": [], "languageId": "rust"},
                    ".ts": {"command": "fake-ts", "args": [], "languageId": "typescript"},
                    ".py": {"command": "fake-py", "args": [], "languageId": "python"},
                    ".zig": {
                        "command": "fake-zig",
                        "args": [],
                        "languageId": "zig",
                        "rootMarkers": ["build.zig.zon"]
                    }
                }
            }"#,
        )
        .to_string(),
    );
    let execution = LspExecutionConfig {
        octocode_home: Some(root.clone()),
        invocation_dir: Some(root.clone()),
        ..LspExecutionConfig::with_path()
    };
    (dir, root, execution)
}

/// The workspace-relative files of the starts `data` plans.
fn planned(
    root: &Path,
    execution: &LspExecutionConfig,
    query: &Value,
    data: &Value,
) -> Vec<String> {
    let paths = octocode_runtime_base::test_support::workspace_policy(root);
    manifest_plans(&paths, execution, &named_paths(query, data))
        .iter()
        .map(|planned| {
            Path::new(&planned.file)
                .strip_prefix(root)
                .expect("under root")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

/// A structureSearch listing that names `Cargo.toml` starts the Rust server
/// once, on the package's first source file; the details view, a flat
/// ranked listing and a search hit on the manifest name it too.
#[test]
fn a_row_naming_cargo_toml_warms_its_server_once() {
    let (_dir, root, execution) = fixture();
    write(&root.join("Cargo.toml"), "[package]\nname = \"a\"\n");
    write(&root.join("src/lib.rs"), "pub fn a() {}\n");
    write(&root.join("README.md"), "docs\n");
    let query = json!({"operation": "tree", "path": "."});
    for data in [
        json_fixture(
            r#"{"path": ".", "files": [{"dir": ".", "files": ["Cargo.toml", "README.md", "src/"]}]}"#,
        ),
        json_fixture(
            r#"{"path": ".", "files": [{"dir": ".", "files": ["Cargo.toml (21, 2 lines, 2026-11-28T00:00:00Z)"]}]}"#,
        ),
        json_fixture(r#"{"path": ".", "files": ["src/lib.rs", "Cargo.toml"]}"#),
        json_fixture(r#"{"files": [{"path": "Cargo.toml", "matches": []}]}"#),
    ] {
        assert_eq!(
            planned(&root, &execution, &query, &data),
            ["src/lib.rs"],
            "{data}"
        );
    }
}

/// A user entry's `rootMarkers` are manifests too: a listing naming
/// `build.zig.zon` starts that entry's server on a `.zig` file of its project.
#[test]
fn a_custom_root_marker_warms_its_entrys_server() {
    let (_dir, root, execution) = fixture();
    write(&root.join("tools/build.zig.zon"), ".{ .name = .tools }\n");
    write(&root.join("tools/src/main.zig"), "pub fn main() void {}\n");
    let data = json_fixture(
        r#"{"path": ".", "files": [{"dir": "tools", "files": ["build.zig.zon", "src/"]}]}"#,
    );
    assert_eq!(
        planned(&root, &execution, &json!({}), &data),
        ["tools/src/main.zig"]
    );
}

/// A row that names no manifest starts nothing: a listing of sources and
/// docs, or a search hit in a source file.
#[test]
fn a_row_without_a_manifest_warms_nothing() {
    let (_dir, root, execution) = fixture();
    write(&root.join("Cargo.toml"), "[package]\nname = \"a\"\n");
    write(&root.join("src/lib.rs"), "pub fn a() {}\n");
    write(&root.join("README.md"), "docs\n");
    for data in [
        json_fixture(r#"{"path": ".", "files": [{"dir": ".", "files": ["README.md", "src/"]}]}"#),
        json_fixture(r#"{"files": [{"path": "src/lib.rs"}]}"#),
        json_fixture(r#"{"path": "README.md"}"#),
    ] {
        assert!(
            planned(&root, &execution, &json!({}), &data).is_empty(),
            "{data}"
        );
    }
}

/// Dependencies and build output are no project: a manifest under a
/// default-excluded or vendored directory starts nothing, and the file a
/// manifest warms never comes from one.
#[test]
fn manifests_and_sources_under_excluded_directories_warm_nothing() {
    let (_dir, root, execution) = fixture();
    write(&root.join("node_modules/lodash/package.json"), "{}\n");
    write(&root.join("node_modules/lodash/index.ts"), "export {};\n");
    write(
        &root.join("target/debug/build/x/Cargo.toml"),
        "[package]\nname = \"x\"\n",
    );
    write(
        &root.join("target/debug/build/x/src/lib.rs"),
        "pub fn x() {}\n",
    );
    write(
        &root.join("vendor/dep/Cargo.toml"),
        "[package]\nname = \"dep\"\n",
    );
    write(&root.join("vendor/dep/src/lib.rs"), "pub fn dep() {}\n");
    let listing = json_fixture(
        r#"{"path": ".", "files": [
            {"dir": "node_modules/lodash", "files": ["package.json"]},
            {"dir": "target/debug/build/x", "files": ["Cargo.toml"]},
            {"dir": "vendor/dep", "files": ["Cargo.toml"]}
        ]}"#,
    );
    assert!(planned(&root, &execution, &json!({}), &listing).is_empty());
    // A project whose only sources sit in its dependencies and build output.
    write(&root.join("web/package.json"), "{}\n");
    write(&root.join("web/node_modules/dep/index.ts"), "export {};\n");
    write(&root.join("web/dist/out.ts"), "export {};\n");
    let web =
        json_fixture(r#"{"path": ".", "files": [{"dir": "web", "files": ["package.json"]}]}"#);
    assert!(planned(&root, &execution, &json!({}), &web).is_empty());
    write(&root.join("web/src/app.ts"), "export const app = 1;\n");
    assert_eq!(
        planned(&root, &execution, &json!({}), &web),
        ["web/src/app.ts"]
    );
}

/// The manifests of one Cargo workspace (its root and every member) resolve
/// to one server, which starts once.
#[test]
fn a_workspace_and_its_members_warm_one_server() {
    let (_dir, root, execution) = fixture();
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    );
    let mut entries = vec![json!({"dir": ".", "files": ["Cargo.toml", "crates/"]})];
    for member in 0..20 {
        let dir = format!("crates/m{member:02}");
        write(
            &root.join(&dir).join("Cargo.toml"),
            &format!("[package]\nname = \"m{member:02}\"\n"),
        );
        write(&root.join(&dir).join("src/lib.rs"), "pub fn m() {}\n");
        entries.push(json!({"dir": dir, "files": ["Cargo.toml", "src/"]}));
    }
    let data = json!({"path": ".", "files": entries});
    assert_eq!(
        planned(&root, &execution, &json!({}), &data),
        ["crates/m00/src/lib.rs"]
    );
}

/// One row starts at most [`MAX_PREWARM_KEYS`] servers, however many
/// projects it names.
#[test]
fn one_row_starts_at_most_the_prewarm_bound() {
    let (_dir, root, execution) = fixture();
    write(&root.join("rs/Cargo.toml"), "[package]\nname = \"a\"\n");
    write(&root.join("rs/src/lib.rs"), "pub fn a() {}\n");
    write(&root.join("ts/package.json"), "{}\n");
    write(&root.join("ts/src/a.ts"), "export {};\n");
    write(&root.join("py/pyproject.toml"), "[project]\nname = 'p'\n");
    write(&root.join("py/main.py"), "x = 1\n");
    write(&root.join("zig/build.zig.zon"), ".{ .name = .zig }\n");
    write(&root.join("zig/main.zig"), "pub fn main() void {}\n");
    let data = json_fixture(
        r#"{"path": ".", "files": [
            {"dir": "rs", "files": ["Cargo.toml"]},
            {"dir": "ts", "files": ["package.json"]},
            {"dir": "py", "files": ["pyproject.toml"]},
            {"dir": "zig", "files": ["build.zig.zon"]}
        ]}"#,
    );
    assert_eq!(
        planned(&root, &execution, &json!({}), &data).len(),
        MAX_PREWARM_KEYS
    );
}
