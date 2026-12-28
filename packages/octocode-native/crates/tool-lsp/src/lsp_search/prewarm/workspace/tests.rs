use super::*;
use octocode_test_support::json_fixture;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write");
}

/// A workspace with configured light and heavy language servers.
fn fixture() -> (tempfile::TempDir, PathBuf, LspExecutionConfig) {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("canonical");
    let config = root.join("lsp-servers.json");
    write(
        &config,
        &json_fixture(
            r#"{
                "languageServers": {
                    ".ts": {
                        "command": "fake-ts",
                        "args": [],
                        "languageId": "typescript"
                    },
                    ".py": {"command": "fake-py", "args": [], "languageId": "python"},
                    ".java": {"command": "jdtls", "args": [], "languageId": "java"}
                }
            }"#,
        )
        .to_string(),
    );
    let execution = LspExecutionConfig {
        octocode_home: Some(root.to_path_buf()),
        ..LspExecutionConfig::with_path()
    };
    (dir, root, execution)
}

/// Per family, the server with the most files is warmed: the larger
/// package of two TypeScript packages, and the one Python project; files
/// no server answers start nothing.
#[test]
fn the_workspace_warms_its_largest_project_per_family() {
    let (_dir, root, execution) = fixture();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    write(&root.join("small/package.json"), "{}\n");
    write(&root.join("small/a.ts"), "export const a = 1;\n");
    write(&root.join("big/package.json"), "{}\n");
    for index in 0..3 {
        write(&root.join(format!("big/src/m{index}.ts")), "export {};\n");
    }
    write(
        &root.join("tool/pyproject.toml"),
        "[project]\nname = 'tool'\n",
    );
    write(&root.join("tool/main.py"), "x = 1\n");
    write(&root.join("README.md"), "docs\n");
    let plans = workspace_plans(&root, &paths, &execution, super::prewarm_capacity());
    let files = plans
        .iter()
        .map(|planned| {
            Path::new(&planned.file)
                .strip_prefix(&root)
                .expect("under root")
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(files, ["big/src/m0.ts", "tool/main.py"], "{files:?}");
}

/// A heavy server is never started for a lead, so the most common
/// eligible language still gets the workspace's only prewarm slot.
#[test]
fn a_heavy_server_does_not_consume_the_workspace_prewarm_slot() {
    let (_dir, root, execution) = fixture();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    write(&root.join("A.java"), "class A {}\n");
    write(&root.join("B.java"), "class B {}\n");
    write(&root.join("a.ts"), "export {};\n");
    let plans = workspace_plans(&root, &paths, &execution, 1);
    assert_eq!(plans.len(), 1);
    assert_eq!(Path::new(&plans[0].file), root.join("a.ts"));
    assert!(plan(&paths, &execution, &root.join("A.java")).is_none());
}

/// A workspace without a file any server answers plans no start.
#[test]
fn a_workspace_without_supported_files_starts_nothing() {
    let (_dir, root, execution) = fixture();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    write(&root.join("README.md"), "docs\n");
    write(&root.join("data/rows.csv"), "a,b\n");
    assert!(workspace_plans(&root, &paths, &execution, super::prewarm_capacity()).is_empty());
}

/// Every prewarm start is planned here: a lead's file, a read or search hit,
/// and each file of a workspace walk. Fetched code plans none.
#[test]
fn fetched_code_plans_no_start() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("canonical");
    std::fs::write(root.join("tsconfig.json"), "{}").expect("marker");
    std::fs::write(root.join("a.ts"), "export const a = 1;\n").expect("source");
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let open = LspExecutionConfig::with_path();
    assert!(plan(&paths, &open, &root.join("a.ts")).is_some());
    assert!(!workspace_plans(&root, &paths, &open, prewarm_capacity()).is_empty());
    let fetched = LspExecutionConfig {
        fetched_code_roots: vec![root.clone()],
        ..LspExecutionConfig::with_path()
    };
    assert!(plan(&paths, &fetched, &root.join("a.ts")).is_none());
    assert!(workspace_plans(&root, &paths, &fetched, prewarm_capacity()).is_empty());
}
