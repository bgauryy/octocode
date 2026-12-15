//! ghStructure's `exclude` and `testCode` keep what structureSearch keeps:
//! one path fixture, as a workspace and as a repository, listed by both.
use super::*;
use octocode_runtime_base::response::groups::{entry_name, path_of};
use octocode_test_support::mock_http::GitRepository;
use std::collections::BTreeSet;

/// Every test-path convention class (a JS/TS name, test directories, a Go
/// and a Python spelling) beside production files, no Rust: a listing of
/// either tool judges these by path alone.
const PATHS: [&str; 14] = [
    "README.md",
    "docs/guide.md",
    "docs/api/ref.md",
    "src/app.ts",
    "src/app.test.ts",
    "src/__tests__/util.ts",
    "src/lib/core.ts",
    "src/lib/core.spec.ts",
    "test/helper.js",
    "e2e/run.ts",
    "pkg/server.go",
    "pkg/server_test.go",
    "lib/utils.py",
    "lib/test_utils.py",
];

/// The repo-relative paths a listing row set names, a folder with its `/`,
/// fields cut off.
fn listed(data: &serde_json::Value) -> BTreeSet<String> {
    data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| match row {
            serde_json::Value::String(entry) => vec![entry_name(entry).to_owned()],
            // A folder group `{"<folder>/": [names]}`: entry path = folder + name.
            group => {
                let (key, entries) = group
                    .as_object()
                    .and_then(|group| group.iter().next())
                    .expect("a folder group");
                let dir = key.strip_suffix('/').unwrap_or(key);
                entries
                    .as_array()
                    .expect("a group's files")
                    .iter()
                    .map(|entry| path_of(dir, entry_name(entry.as_str().expect("an entry"))))
                    .collect()
            }
        })
        .collect()
}

#[tokio::test]
async fn exclude_and_test_code_keep_what_structure_search_keeps() {
    let workspace = Workspace::new();
    for path in PATHS {
        workspace.write(path, path);
    }
    let server = MockServer::builder().start().await;
    mount_head_at_sha(&server).await;
    PATHS
        .iter()
        .fold(GitRepository::new(), |repo, path| repo.file(path, path))
        .mount_trees(&server, "a", "b", SHA)
        .await;
    let runtime = github(&workspace, &server);
    for filters in [
        json!({}),
        json!({"testCode": "exclude"}),
        json!({"testCode": "only"}),
        json!({"exclude": ["docs", "*.go"]}),
        json!({"exclude": ["!lib", "src/lib/*.ts"], "testCode": "exclude"}),
    ] {
        let mut local = json!({"operation": "files", "path": "."});
        let mut remote = json!({"operation": "tree", "owner": "a", "repo": "b", "maxDepth": 9});
        for (key, value) in filters.as_object().expect("filters") {
            local[key] = value.clone();
            remote[key] = value.clone();
        }
        let local = call(&runtime, "structureSearch", local)
            .await
            .expect("structureSearch");
        let remote = call(&runtime, "ghStructure", remote)
            .await
            .expect("ghStructure");
        let (local, remote) = (row_data(&local), row_data(&remote));
        let kept = listed(local);
        assert!(!kept.is_empty(), "{filters}: {local}");
        assert_eq!(listed(remote), kept, "{filters}\n{remote}\n{local}");
        // Each tool counts what testCode left out alike.
        assert_eq!(
            remote["testCodeExcluded"], local["testCodeExcluded"],
            "{filters}\n{remote}\n{local}"
        );
    }
    runtime.close().await;
}

/// Follow the advertised repair rather than accepting a valid but empty query.
#[tokio::test]
async fn shallow_folder_repair_lists_verified_children_only() {
    let workspace = Workspace::new();
    let server = MockServer::builder().start().await;
    mount_head_at_sha(&server).await;
    GitRepository::new()
        .file("src/lib/core.ts", "export {}")
        .file("src/lib/core.test.ts", "test")
        .file("src/other.ts", "other")
        .mount_trees(&server, "a", "b", SHA)
        .await;
    let runtime = github(&workspace, &server);
    let base = json!({"owner":"a","repo":"b","operation":"tree","path":"src",
        "maxDepth":1,"testCode":"exclude","include":["src/lib/**"]});
    for glob in ["src/lib/**", "lib/**", "/src/lib/**"] {
        let mut row = base.clone();
        row["include"] = json!([glob]);
        let empty = call(&runtime, "ghStructure", row).await.expect("tree");
        let data = row_data(&empty);
        let repair = &data["related"][0]["input"]["queries"][0];
        assert_eq!(repair["path"], "src/lib", "{data}");
        assert_eq!(repair["ref"], SHA);
        assert_eq!(repair["maxDepth"], 1);
        assert_eq!(repair["testCode"], "exclude");
        assert!(repair.get("include").is_none() && repair.get("materialize").is_none());
        let next = call(&runtime, "ghStructure", repair.clone())
            .await
            .expect("pinned child");
        assert_eq!(
            listed(row_data(&next)),
            BTreeSet::from(["src/lib/core.ts".to_owned()])
        );
    }
    for glob in ["missing/**", "other.ts/**"] {
        let mut row = base.clone();
        row["include"] = json!([glob]);
        let result = call(&runtime, "ghStructure", row).await.expect("tree");
        assert!(
            row_data(&result).get("related").is_none(),
            "{}",
            row_data(&result)
        );
    }
    let mut folder = base.clone();
    folder["include"] = json!(["lib/"]);
    let result = call(&runtime, "ghStructure", folder).await.expect("folder");
    assert!(
        row_data(&result)["warnings"]
            .to_string()
            .contains("maxDepth"),
        "{}",
        row_data(&result)
    );
    for exclude in ["lib", "lib/core.ts"] {
        let mut row = base.clone();
        row["exclude"] = json!([exclude]);
        let empty = call(&runtime, "ghStructure", row).await.expect("tree");
        let data = row_data(&empty);
        assert!(data.get("related").is_none(), "{data}");
        assert!(data["hints"].is_array(), "{data}");
    }
    runtime.close().await;
}
