//! structureSearch and ghStructure list one fixture tree, as a workspace and
//! as a repository, below a subdirectory, and name the same row paths with
//! the same groups, in the one folder-group form every listing publishes: a
//! directory with several entries on the page is a `{"<folder>/": [names]}`
//! group keyed by its full path (entry path = folder + name), a lone entry
//! its full path; no entry is named from the row's `path`.
use crate::support::{self, Workspace, call, row_data};
use octocode_runtime_base::response::groups::{entry_name, path_of};
use octocode_test_support::mock_http::GitRepository;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

const PATHS: [&str; 9] = [
    "README.md",
    "pkg/crates/cli/Cargo.toml",
    "pkg/crates/cli/src/main.rs",
    "pkg/crates/cli/src/args.rs",
    "pkg/crates/io/src/lib.rs",
    "pkg/crates/io/build.rs",
    "pkg/crates/lone/only.rs",
    "pkg/crates/top.md",
    "pkg/crates/notes.md",
];

/// Each folder a row lists as a `{"<folder>/": [names]}` group, by its
/// full path, and the full paths it names (each string entry, and each
/// group's folder joined to its names).
fn grouping(data: &Value) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut groups = BTreeSet::new();
    let mut named = BTreeSet::new();
    for item in data["files"].as_array().expect("files") {
        match item {
            Value::String(entry) => {
                named.insert(entry_name(entry).to_owned());
            }
            group => {
                let (key, entries) = group
                    .as_object()
                    .and_then(|group| group.iter().next())
                    .expect("a folder group");
                let dir = key.strip_suffix('/').unwrap_or(key).to_owned();
                for entry in entries.as_array().expect("entries") {
                    named.insert(path_of(&dir, entry_name(entry.as_str().expect("entry"))));
                }
                groups.insert(dir);
            }
        }
    }
    (groups, named)
}

#[tokio::test]
async fn a_listing_groups_its_directories_as_github_does() {
    let workspace = Workspace::new();
    for file in PATHS {
        workspace.write(file, file);
    }
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"default_branch": "main"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("/api/v3/repos/a/b/commits/(main|HEAD)$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"sha": SHA})))
        .mount(&server)
        .await;
    PATHS
        .iter()
        .fold(GitRepository::new(), |repo, file| repo.file(file, file))
        .mount_trees(&server, "a", "b", SHA)
        .await;
    let runtime = workspace.runtime(&support::github_api(&server));
    let local = call(
        &runtime,
        "structureSearch",
        json!({"operation": "tree", "path": "pkg/crates", "maxDepth": 9}),
    )
    .await
    .expect("structureSearch");
    let remote = call(
        &runtime,
        "ghStructure",
        json!({"operation": "tree", "owner": "a", "repo": "b", "path": "pkg/crates", "maxDepth": 9}),
    )
    .await
    .expect("ghStructure");
    let (local, remote) = (row_data(&local), row_data(&remote));
    // One form: the same full paths, the same folder groups (the listed
    // directory's own entries its group, keyed by its full path).
    let base = "pkg/crates";
    let (local_groups, local_named) = grouping(local);
    let (remote_groups, remote_named) = grouping(remote);
    assert_eq!(local_named, remote_named, "{local}\n{remote}");
    assert_eq!(local_groups, remote_groups, "{local}\n{remote}");
    assert!(remote_groups.contains(base), "{remote}");
    // A lone entry below the listed path is a string on both.
    let strings = |data: &Value| {
        data["files"]
            .as_array()
            .expect("files")
            .iter()
            .filter_map(Value::as_str)
            .map(|entry| entry_name(entry).to_owned())
            .collect::<BTreeSet<_>>()
    };
    for data in [local, remote] {
        assert!(strings(data).contains("pkg/crates/lone/only.rs"), "{data}");
    }
    // The repository listing restates no repository its request names.
    assert!(
        remote.get("owner").is_none() && remote.get("repo").is_none(),
        "{remote}"
    );
    runtime.close().await;
}
