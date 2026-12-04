//! structureSearch and ghStructure state a listing in one form: one fixture
//! tree, as a workspace and as a repository, listed below a subdirectory by
//! both. Each names its entries from the listed `path` (stated once, or
//! dropped as the request's echo): the listed directory's own entries are
//! strings, a directory below it with several entries on the page is a
//! `{dir, files}` group whose `dir` is named from `path`, and a lone entry
//! is a string, so both name the same row paths with the same groups.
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

/// Each directory a row lists as a `{dir, files}` group, as a repo path
/// (`base` + its `dir`), and the row paths it names (`base` joined to each
/// string entry and each group's entries).
fn grouping(data: &Value, base: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut groups = BTreeSet::new();
    let mut named = BTreeSet::new();
    for item in data["files"].as_array().expect("files") {
        match item {
            Value::String(entry) => {
                named.insert(path_of(base, entry_name(entry)));
            }
            group => {
                let dir = path_of(base, group["dir"].as_str().expect("dir"));
                for entry in group["files"].as_array().expect("entries") {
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
    // The listed path is stated once, as the request's (or dropped as its
    // echo), and no entry repeats it.
    let base = "pkg/crates";
    for data in [local, remote] {
        assert_eq!(data["path"].as_str().unwrap_or(base), base, "{data}");
        assert!(!data["files"].to_string().contains(base), "{data}");
    }
    let (local_groups, local_named) = grouping(local, base);
    let (remote_groups, remote_named) = grouping(remote, base);
    assert_eq!(local_named, remote_named, "{local}\n{remote}");
    assert_eq!(local_groups, remote_groups, "{local}\n{remote}");
    // The listed directory's own entries are strings named from `path`, and
    // so is a lone entry below it, on both.
    for data in [local, remote] {
        let strings = data["files"]
            .as_array()
            .expect("files")
            .iter()
            .filter_map(Value::as_str)
            .map(entry_name)
            .collect::<BTreeSet<_>>();
        for own in ["top.md", "notes.md", "cli/", "io/", "lone/", "lone/only.rs"] {
            assert!(strings.contains(own), "{own}: {data}");
        }
    }
    // The repository listing names the repository it lists on its first
    // page, not only the request.
    assert_eq!(
        (remote["owner"].as_str(), remote["repo"].as_str()),
        (Some("a"), Some("b")),
        "{remote}"
    );
    runtime.close().await;
}
